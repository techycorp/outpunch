# frozen_string_literal: true

require "spec_helper"
require "digest"
require "json"
require "socket"
require "timeout"

# The client runs for the life of the tunnel. While it waits on the network it must not hold the
# GVL (every other thread of the host would stop), an interrupt that raises must end it, and one
# that raises nothing must leave the connection alone.
RSpec.describe "The Ruby client (Outpunch.run_connection, Outpunch.run)" do
  WEBSOCKET_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"

  TunnelServer = Struct.new(:port, :ready, :signal, :verdict_reader, :pid) do
    # Blocks until the server has authenticated the client.
    def wait_until_authenticated
      raise "server did not authenticate the client within 5 s" unless IO.select([ready], nil, nil, 5)

      ready.read(1)
    end

    # Ends the server's watch: the connection was open until now.
    def signal!
      signal.write(".")
    end

    # What ended the server's watch: "signalled while connected", "client disconnected",
    # "held for N s", or "no connection".
    def verdict
      raise "server gave no verdict within 15 s" unless IO.select([verdict_reader], nil, nil, 15)

      result = verdict_reader.read
      Process.wait(pid)
      self.pid = nil
      result
    end

    # Ends the server process if a failed spec left it running.
    def stop
      return unless pid

      Process.kill(:KILL, pid)
      Process.wait(pid)
    rescue Errno::ESRCH, Errno::ECHILD
      nil
    end
  end

  def config(port)
    Outpunch::ClientConfig.new("ws://127.0.0.1:#{port}/ws", "secret", "gvl", nil, nil, nil)
  end

  def text_frame(text)
    [0x81, text.bytesize].pack("CC") + text
  end

  # Raises EOFError when the client closes first.
  def read_exactly(socket, length)
    data = socket.read(length)
    raise EOFError unless data&.bytesize == length

    data
  end

  def read_client_frame(socket)
    length = read_exactly(socket, 2).bytes[1] & 0x7f
    mask = read_exactly(socket, 4).bytes
    read_exactly(socket, length).bytes.each_with_index.map { |byte, i| byte ^ mask[i % 4] }.pack("C*")
  end

  def authenticate(socket)
    request = +""
    request << (socket.gets or raise EOFError) until request.end_with?("\r\n\r\n")
    key = request[/^Sec-WebSocket-Key: *(\S+)/i, 1]
    accept = [Digest::SHA1.digest(key + WEBSOCKET_GUID)].pack("m0")
    socket.write("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n" \
                 "Sec-WebSocket-Accept: #{accept}\r\n\r\n")
    read_client_frame(socket)
    socket.write(text_frame(JSON.generate(type: "auth_ok")))
  end

  # Watches the connection until the client disconnects, the test signals, or `hold` seconds pass.
  # Frames from the client (pings) do not end the watch.
  def watch(client, signal, hold)
    deadline = Process.clock_gettime(Process::CLOCK_MONOTONIC) + hold
    loop do
      remaining = deadline - Process.clock_gettime(Process::CLOCK_MONOTONIC)
      ready, = IO.select([client, signal], nil, nil, [remaining, 0].max)
      return "held for #{hold} s" unless ready
      return "signalled while connected" if ready.include?(signal)
      return "client disconnected" if client.read_nonblock(4096, exception: false).nil?
    end
  rescue SystemCallError
    "client disconnected"
  end

  # Serves one connection and returns how the watch ended. Every wait is bounded.
  def serve(server, auth, ready, signal, hold)
    return "no connection" unless IO.select([server], nil, nil, 5)

    client = server.accept
    begin
      authenticate(client) if auth
    rescue IOError, SystemCallError
      return "client disconnected"
    end
    signal.read_nonblock(4096, exception: false)
    ready.write(".")
    verdict = watch(client, signal, hold)
    begin
      client.write([0x88, 0].pack("CC")) if auth
    rescue SystemCallError
      nil
    end
    verdict
  ensure
    client&.close
  end

  # A server in a child process: no thread of this process can be relied on while the client
  # might hold the GVL. It accepts one connection. With `auth`, it completes the WebSocket
  # handshake and answers auth_ok; without, it never answers the handshake. Then it watches the
  # connection and closes it (with a close frame after auth, which ends run_connection cleanly).
  def tunnel_server(auth:, hold:)
    server = TCPServer.new("127.0.0.1", 0)
    ready_reader, ready_writer = IO.pipe
    signal_reader, signal_writer = IO.pipe
    verdict_reader, verdict_writer = IO.pipe
    pid = fork do
      [ready_reader, signal_writer, verdict_reader].each(&:close)
      verdict_writer.write(serve(server, auth, ready_writer, signal_reader, hold))
    rescue StandardError => e
      verdict_writer.write("server failed: #{e.class}: #{e.message}")
    ensure
      exit!(0)
    end
    [ready_writer, signal_reader, verdict_writer].each(&:close)
    port = server.addr[1]
    server.close
    TunnelServer.new(port, ready_reader, signal_writer, verdict_reader, pid)
  end

  it "lets other Ruby threads run while it waits on the network" do
    server = tunnel_server(auth: false, hold: 3)
    ticker = Thread.new do
      loop do
        server.signal!
        sleep 0.01
      end
    rescue IOError, SystemCallError
      nil
    end

    expect { Outpunch.run_connection(config(server.port)) }.to raise_error(RuntimeError)

    expect(server.verdict).to eq("signalled while connected")
  ensure
    ticker&.kill
    server&.stop
  end

  it "ends promptly when Timeout fires" do
    server = tunnel_server(auth: true, hold: 5)

    expect { Timeout.timeout(1) { Outpunch.run_connection(config(server.port)) } }.to raise_error(Timeout::Error)

    expect(server.verdict).to eq("client disconnected")
  ensure
    server&.stop
  end

  it "ends promptly when its thread is killed" do
    server = tunnel_server(auth: true, hold: 5)
    client = Thread.new { Outpunch.run_connection(config(server.port)) }
    server.wait_until_authenticated

    client.kill
    expect(client.join(5)).to eq(client)

    expect(server.verdict).to eq("client disconnected")
  ensure
    server&.stop
  end

  # Outpunch.run reconnects forever, so a client that holds the GVL or ignores the kill would never
  # let this process run again: the client runs in a separate Ruby process that this one bounds
  # and kills. A fresh process, not a fork: macOS aborts a forked child of a multithreaded process
  # that then initializes Objective-C classes, which the client's proxy lookup does.
  RUN_HOST = <<~RUBY
    require "outpunch"
    config = Outpunch::ClientConfig.new(ARGV[0], "secret", "gvl", nil, nil, nil)
    client = Thread.new { Outpunch.run(config) }
    $stdin.read(1)
    client.kill
    print(client.join(5) ? "ended" : "still running 5 s after the kill")
    $stdout.flush
    exit!(0) # a client thread that survived the kill must not hold up the exit
  RUBY

  # All of `io` up to EOF, or what arrived so far when `seconds` run out.
  def read_within(io, seconds)
    deadline = Process.clock_gettime(Process::CLOCK_MONOTONIC) + seconds
    data = +""
    loop do
      remaining = deadline - Process.clock_gettime(Process::CLOCK_MONOTONIC)
      return data.empty? ? "no result within #{seconds} s" : data unless remaining.positive? && IO.select([io], nil, nil, remaining)

      chunk = io.read_nonblock(4096, exception: false)
      return data if chunk.nil?

      data << chunk unless chunk == :wait_readable
    end
  end

  it "ends Outpunch.run (the reconnecting client) promptly when its thread is killed" do
    server = tunnel_server(auth: true, hold: 5)
    lib = File.expand_path("../../lib", __dir__)
    host = IO.popen([RbConfig.ruby, "-I", lib, "-e", RUN_HOST, "ws://127.0.0.1:#{server.port}/ws"], "r+")
    server.wait_until_authenticated

    host.write("k")
    host.close_write
    ended = read_within(host, 15)
    expect(ended).to eq("ended")
    expect(server.verdict).to eq("client disconnected")
  ensure
    if host
      begin
        Process.kill(:KILL, host.pid)
      rescue Errno::ESRCH
        nil
      end
      host.close
    end
    server&.stop
  end

  it "keeps the connection through interrupts that raise nothing" do
    server = tunnel_server(auth: true, hold: 5)
    client = Thread.new { Outpunch.run_connection(config(server.port)) }
    server.wait_until_authenticated

    busy = Array.new(2) do
      Thread.new do
        deadline = Process.clock_gettime(Process::CLOCK_MONOTONIC) + 0.5
        nil while Process.clock_gettime(Process::CLOCK_MONOTONIC) < deadline
      end
    end
    50.times do
      client.wakeup
      sleep 0.01
    end
    busy.each(&:join)
    expect(client).to be_alive

    server.signal!
    expect(server.verdict).to eq("signalled while connected")
    expect(client.join(5)).to eq(client)
    expect(client.value).to be_nil
  ensure
    client&.kill
    server&.stop
  end
end
