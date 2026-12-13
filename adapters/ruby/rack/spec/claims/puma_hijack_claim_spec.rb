# frozen_string_literal: true

require "spec_helper"
require "io/wait"
require "socket"
require "puma"
require "puma/configuration"

# Puma's Rack full hijack, run on a real Puma in this process. Not tests of our code: when one
# fails, Puma changed or we misunderstood it.
#
# What depends on them: Outpunch::Rack::Middleware hijacks the WebSocket upgrade, hands the IO
# `rack.hijack` returns to Outpunch::Rack::Connection#run, and returns [200, {}, []], which the
# server must not send; Connection reads the client's frames from that IO (`readpartial`) and
# writes to it (`write_nonblock` once `wait_writable`, under a write timeout). The fake Rack env in
# spec/support/fakes/rack_hijack.rb stands in for the server's on those two facts.
#
# One subject, gem:puma: the real value boots Puma (RealPuma); the stand-ins are a server faked
# by FakeRackHijack's env over a UNIX socket pair, each built to behave as its world says.
module PumaHijackClaims
  PING = "ping"
  PONG = "pong"
  APP_BYTES = "bytes written by the app on the hijacked socket"
  # What Outpunch::Rack::Middleware returns after a full hijack.
  RESPONSE = [200, {}, []].freeze
  UPGRADE = "GET /ws HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n"
  LIMIT = 30

  # What one C10 exchange saw: what the app read from the hijacked IO, what write_nonblock
  # returned, and everything the client received until the IO closed.
  Seen = Struct.new(:read, :nonblock, :received, keyword_init: true)

  # A one-shot signal with a bounded wait (Queue#pop(timeout:) needs Ruby 3.2, and CI runs 3.1).
  class Flag
    def initialize
      @reader, @writer = IO.pipe
    end

    def set = @writer.write("x")
    def wait(limit) = !@reader.wait_readable(limit).nil?
    def close = [@reader, @writer].each(&:close)
  end

  def self.now = Process.clock_gettime(Process::CLOCK_MONOTONIC)

  # C10's app side, the same in every world: says it has the IO the hijack returned, reads the
  # client's PING from it, writes PONG with write_nonblock once it's writable, then closes it.
  # Returns [what it read, what write_nonblock returned]; nil for what the IO can't do.
  def self.app_side(io, hijacked)
    hijacked.set
    read = begin
      io.readpartial(PING.bytesize) if io.respond_to?(:readpartial)
    rescue IOError
      nil
    end
    writable = io.respond_to?(:write_nonblock) && io.respond_to?(:wait_writable) && io.wait_writable(LIMIT)
    [read, writable ? io.write_nonblock(PONG, exception: false) : nil]
  ensure
    io.close
  end

  # C10's client side: once the app has the IO, sends PING, then reads until the IO closes.
  def self.client_side(client, hijacked)
    raise "no hijack after #{LIMIT} s" unless hijacked.wait(LIMIT)

    client.write(PING)
    read_all(client)
  end

  # C11's app: hijacks, writes APP_BYTES, and closes the IO either before it returns RESPONSE
  # (close: :before_return) or once the server says the response is finished
  # (close: :on_response_finished, through rack.response_finished).
  def self.hijack_app(close:)
    lambda do |env|
      io = env["rack.hijack"].call
      io.write(APP_BYTES)
      if close == :before_return
        io.close
      else
        env["rack.response_finished"] << ->(*) { io.close }
      end
      RESPONSE
    end
  end

  # Everything `io` gives until it closes, for at most LIMIT s.
  def self.read_all(io)
    out = +""
    deadline = now + LIMIT
    loop do
      raise "the IO stayed open #{LIMIT} s" unless io.wait_readable([deadline - now, 0].max)

      chunk = io.read_nonblock(4096, exception: false)
      break if chunk.nil?

      out << chunk unless chunk == :wait_readable
    end
    out
  end

  # C10: a server faked by FakeRackHijack's env: the hijack returns the app's end of a pair the
  # block makes ([app's end, client's end]).
  class Fake
    include FakeRackHijack

    def initialize(&pair)
      @pair = pair
    end

    def exchange
      app_io, client = @pair.call
      hijacked = Flag.new
      env = websocket_upgrade_env(socket: app_io)
      app = Thread.new { PumaHijackClaims.app_side(env["rack.hijack"].call, hijacked) }
      received = PumaHijackClaims.client_side(client, hijacked)
      raise "the app side ran #{LIMIT} s" unless app.join(LIMIT)

      read, nonblock = app.value
      Seen.new(read: read, nonblock: nonblock, received: received)
    ensure
      client&.close
      hijacked&.close
    end
  end

  # C10's client end in the READ world: reads what the app wrote to the pipe; what it sends goes
  # nowhere, since the app's end can't read.
  class PipeClient
    def initialize(reader)
      @reader = reader
      @sink = File.open(File::NULL, "w")
    end

    def write(data) = @sink.write(data)
    def wait_readable(timeout) = @reader.wait_readable(timeout)
    def read_nonblock(*args, **opts) = @reader.read_nonblock(*args, **opts)

    def close
      @sink.close
      @reader.close
    end
  end

  # C10's app end in the SOCKET world: reads and writes the socket, and nothing else.
  class Stream
    def initialize(socket)
      @socket = socket
    end

    def readpartial(*args) = @socket.readpartial(*args)
    def write(data) = @socket.write(data)
    def close = @socket.close
  end

  # C11: a server faked by FakeRackHijack's env over a UNIX socket pair, running rack.response_finished
  # after the app returns, as Puma does. With writes_response, it then writes its own response for
  # what the app returned first, and a write to a closed IO fails quietly, as Puma's does.
  class FakeServer
    include FakeRackHijack

    def initialize(writes_response:)
      @writes_response = writes_response
    end

    def finish_after_hijack(close:)
      app_io, client = UNIXSocket.pair
      finished = []
      env = websocket_upgrade_env(socket: app_io).merge("rack.response_finished" => finished)
      server = Thread.new do
        status, headers, = PumaHijackClaims.hijack_app(close: close).call(env)
        write_response(app_io, status) if @writes_response
        finished.reverse_each { |callback| callback.call(env, status, headers, nil) }
      end
      received = PumaHijackClaims.read_all(client)
      raise "the server side ran #{LIMIT} s" unless server.join(LIMIT)

      received
    ensure
      client&.close
      app_io&.close
    end

    private

    def write_response(io, status)
      io.write("HTTP/1.1 #{status} OK\r\ncontent-length: 0\r\n\r\n")
    rescue IOError, Errno::EPIPE
      nil
    end
  end

  # Real Puma on 127.0.0.1, booted through Puma::Launcher as `puma` and `rails server` boot it.
  class RealPuma
    def exchange
      hijacked = Flag.new
      done = Flag.new
      results = Thread::Queue.new
      app = lambda do |env|
        results << begin
          PumaHijackClaims.app_side(env["rack.hijack"].call, hijacked)
        rescue StandardError => e
          e
        end
        done.set
        RESPONSE
      end
      with_puma(app) do |port|
        client = TCPSocket.new("127.0.0.1", port)
        client.write(UPGRADE)
        received = PumaHijackClaims.client_side(client, hijacked)
        raise "the app side ran #{LIMIT} s" unless done.wait(LIMIT)

        result = results.pop
        raise result if result.is_a?(Exception)

        read, nonblock = result
        Seen.new(read: read, nonblock: nonblock, received: received)
      ensure
        client&.close
      end
    ensure
      hijacked&.close
      done&.close
    end

    def finish_after_hijack(close:)
      with_puma(PumaHijackClaims.hijack_app(close: close)) do |port|
        client = TCPSocket.new("127.0.0.1", port)
        client.write(UPGRADE)
        PumaHijackClaims.read_all(client)
      ensure
        client&.close
      end
    end

    private

    # Boots Puma with the app on an ephemeral port; yields the port once Puma says it booted, then
    # stops Puma.
    def with_puma(app)
      config = ::Puma::Configuration.new do |c|
        c.bind "tcp://127.0.0.1:0"
        c.app app
        c.threads 1, 4
      end
      launcher = ::Puma::Launcher.new(config, log_writer: ::Puma::LogWriter.null)
      booted = Flag.new
      launcher.events.after_booted { booted.set }
      thread = Thread.new { launcher.run }
      raise "Puma didn't boot within #{LIMIT} s" unless booted.wait(LIMIT)

      port = launcher.connected_ports.first or raise "Puma booted with no port"
      yield port
    ensure
      launcher&.stop
      thread&.join(LIMIT)
      booted&.close
    end
  end

  # A server nobody can reach.
  class Unreachable
    def exchange = raise(Errno::ECONNREFUSED, "127.0.0.1")
    def finish_after_hijack(close:) = raise(Errno::ECONNREFUSED, "127.0.0.1 (close: #{close})")
  end

  HIJACK = Nmax.subject(about: "gem:puma", real: -> { RealPuma.new }, unreachable: -> { Unreachable.new },
                        version_probe: ->(_server) { ::Puma::Const::PUMA_VERSION })
  VERSION = ">= 8.0.2, < 9"

  # C10 ------------------------------------------------------------------------------------------

  CLIENT_SOCKET = Nmax.stand_in(HIJACK, :client_socket) { Fake.new { UNIXSocket.pair } }
  WRITE_END = Nmax.stand_in(HIJACK, :write_end) do
    Fake.new do
      reader, writer = IO.pipe
      [writer, PipeClient.new(reader)]
    end
  end
  NO_NONBLOCK = Nmax.stand_in(HIJACK, :no_nonblock) do
    Fake.new do
      app_end, client = UNIXSocket.pair
      [Stream.new(app_end), client]
    end
  end

  # Claim:    the app reads, from the IO a full hijack returns, the bytes the client sends after the
  #           hijack; and on that IO, write_nonblock once wait_writable says so reaches the client
  # Scope:    Puma 8.0.2 in this process on 127.0.0.1 over plain TCP, booted through Puma::Launcher;
  #           one upgrade request, the client sending only after the hijack
  # Relied on by: Outpunch::Rack::Middleware and Connection#run (readpartial; write_nonblock and
  #           wait_writable in Connection#write); spec/support/fakes/rack_hijack.rb
  # Fails if: READ, the IO can't read (write_end: a pipe's write end, which writes); SOCKET, the IO
  #           has no write_nonblock or wait_writable (no_nonblock: a stream over the socket with
  #           readpartial, write and close only, as a server wrapping the socket would give)
  # Control:  none; the unreachable stand-in refuses the connection
  #
  # Not modelled: a write-only stream with neither (it fails both clauses, so it can't isolate one);
  # bytes the client sends with the upgrade request itself, which Puma may have read into its own
  # buffer before the hijack (the client sends only after the hijack, as outpunch's client does after
  # the handshake); TLS (Puma::MiniSSL), out of scope; `write` without a write timeout and `close`,
  # which Connection also calls.
  Nmax.claim(HIJACK, :full_hijack_returns_the_client_socket,
             clauses: {
               READ: "the app reads, from the IO a full hijack returns, the bytes the client sends after the hijack",
               SOCKET: "on that IO, write_nonblock once wait_writable says so reaches the client"
             },
             scope: "Puma 8.0.2 in this process on 127.0.0.1 over plain TCP, booted through Puma::Launcher; one " \
                    "upgrade request, the client sending only after the hijack",
             version: VERSION, control: :none, faithful: [CLIENT_SOCKET],
             fails_if: { READ: [WRITE_END], SOCKET: [NO_NONBLOCK] }) do |server, t|
    seen = server.exchange
    t.clause(:READ) { expect(seen.read).to eq(PING) }
    t.clause(:SOCKET) { expect([seen.nonblock, seen.received]).to eq([PONG.bytesize, PONG]) }
  end

  # C11 ------------------------------------------------------------------------------------------

  HONOURS_HIJACK = Nmax.stand_in(HIJACK, :honours_hijack) { FakeServer.new(writes_response: false) }
  WRITES_RESPONSE = Nmax.stand_in(HIJACK, :writes_its_response) { FakeServer.new(writes_response: true) }

  # Claim:    after a full hijack, Puma writes nothing of its own to the socket for the response the
  #           app returns
  # Scope:    Puma 8.0.2 in this process on 127.0.0.1 over plain TCP, booted through Puma::Launcher;
  #           the app returns [200, {}, []], as Outpunch::Rack::Middleware does, and keeps the socket
  #           open until rack.response_finished, which Puma runs after it would have written a response
  # Relied on by: Outpunch::Rack::Middleware, which returns [200, {}, []] while Connection owns the
  #           socket; a byte from Puma would corrupt the WebSocket stream
  # Fails if: NOTHING_EXTRA, the server writes its own response after the app returns
  #           (writes_its_response: a status line and headers after the app's bytes)
  # Control:  none; before the clause, the app's own bytes must reach the client, so a setup where
  #           nothing reaches it can't pass; the unreachable stand-in refuses the connection
  Nmax.claim(HIJACK, :full_hijack_server_writes_nothing_of_its_own,
             statement: "after a full hijack, Puma writes nothing of its own to the socket for the response the app " \
                        "returns",
             scope: "Puma 8.0.2 in this process on 127.0.0.1 over plain TCP, booted through Puma::Launcher; the app " \
                    "returns [200, {}, []], as Outpunch::Rack::Middleware does, and keeps the socket open until " \
                    "rack.response_finished",
             version: VERSION, control: :none, faithful: [HONOURS_HIJACK],
             fails_if: [WRITES_RESPONSE]) do |server, t|
    received = server.finish_after_hijack(close: :on_response_finished)
    raise "the client didn't receive the app's bytes: #{received.inspect}" unless received.start_with?(APP_BYTES)

    t.asserting { expect(received).to eq(APP_BYTES) }
  end
end
