# frozen_string_literal: true

require "spec_helper"
require "io/wait"
require "logger"
require "socket"
require "stringio"

RSpec.describe Outpunch::Rack::Connection do
  let(:conn) { described_class.new(double("native connection")) }

  describe "#url" do
    it "builds a ws:// URL from the rack env" do
      conn.instance_variable_set(:@env, {
        "rack.url_scheme" => "http", "HTTP_HOST" => "example.com", "REQUEST_URI" => "/ws"
      })
      expect(conn.url).to eq("ws://example.com/ws")
    end

    it "builds a wss:// URL for https" do
      conn.instance_variable_set(:@env, {
        "rack.url_scheme" => "https", "HTTP_HOST" => "example.com", "REQUEST_URI" => "/ws"
      })
      expect(conn.url).to eq("wss://example.com/ws")
    end

    it "falls back to localhost when HTTP_HOST is absent" do
      conn.instance_variable_set(:@env, { "rack.url_scheme" => "http", "REQUEST_URI" => "/ws" })
      expect(conn.url).to include("localhost")
    end
  end

  describe "#write to a client that stopped reading" do
    # A socket that reports itself writable but never takes a byte; records each wait's timeout.
    let(:full_socket) do
      Class.new do
        attr_reader :waits

        def initialize = @waits = []
        def write_nonblock(_data, exception:) = :wait_writable

        def wait_writable(timeout)
          @waits << timeout
          self
        end

        def closed? = false
        def close; end
      end.new
    end
    let(:native) { double("native connection", id: 7, service: "svc", close: nil) }
    let(:log) { StringIO.new }

    after { Outpunch.logger = nil }

    it "waits out the rest of the write timeout, then closes the connection and logs it" do
      Outpunch.logger = Logger.new(log)
      stalled = described_class.new(native, write_timeout: 2.5)
      stalled.instance_variable_set(:@io, full_socket)
      # The write starts at 100.0 (deadline 102.5), waits at 101.0, and finds the deadline
      # passed at 103.0.
      allow(stalled).to receive(:monotonic_now).and_return(100.0, 101.0, 103.0)

      stalled.write("frame")
      Outpunch.flush_log

      expect(full_socket.waits).to eq([1.5])
      expect(native).to have_received(:close)
      expect(log.string).to match(
        /WARN -- : outpunch_rack: client stopped reading; closing connection conn=7 service=svc wait_s=2$/
      )
    end
  end

  describe "#env" do
    it "returns empty hash before run is called" do
      expect(conn.env).to eq({})
    end
  end

  # R31 in spec/REQUIREMENTS.md: the client's idle check counts the pong that websocket-driver, built
  # as #run builds it, writes through #write. That a ping is also a sign of life (R30) is the
  # "keeps a client that only sends pings" spec below.
  describe "a client ping" do
    limit = 5

    # The native connection's interface, as #run uses it: run and next_outgoing block until close.
    let(:native_class) do
      Class.new do
        def initialize
          @closed_r, @closed_w = IO.pipe
        end

        def id = 1
        def service = "svc"
        def push_message(_data) = nil
        def heartbeat = nil
        def run = @closed_r.wait_readable

        def next_outgoing
          @closed_r.wait_readable
          nil
        end

        def close
          @closed_w.write("x")
        rescue IOError
          nil
        end
      end
    end

    # The next `length` bytes from `io`, or what arrived before `seconds` ran out.
    def read_within(io, length, seconds)
      deadline = Process.clock_gettime(Process::CLOCK_MONOTONIC) + seconds
      data = +""
      while data.bytesize < length
        remaining = deadline - Process.clock_gettime(Process::CLOCK_MONOTONIC)
        break unless remaining.positive? && io.wait_readable(remaining)

        chunk = io.read_nonblock(length - data.bytesize, exception: false)
        break if chunk.nil?

        data << chunk unless chunk == :wait_readable
      end
      data
    end

    # The handshake response, up to its blank line, read within `seconds`.
    def handshake_within(io, seconds)
      deadline = Process.clock_gettime(Process::CLOCK_MONOTONIC) + seconds
      response = +""
      until response.end_with?("\r\n\r\n")
        remaining = deadline - Process.clock_gettime(Process::CLOCK_MONOTONIC)
        byte = remaining.positive? ? read_within(io, 1, remaining) : ""
        break if byte.empty?

        response << byte
      end
      response
    end

    it "is answered with a pong carrying its payload" do
      native = native_class.new
      app_io, client = UNIXSocket.pair
      env = websocket_upgrade_env(socket: app_io).merge(
        "HTTP_SEC_WEBSOCKET_KEY" => "dGhlIHNhbXBsZSBub25jZQ==", "HTTP_SEC_WEBSOCKET_VERSION" => "13"
      )
      runner = Thread.new { described_class.new(native, write_timeout: limit).run(env, app_io) }
      expect(handshake_within(client, limit)).to start_with("HTTP/1.1 101")

      client.write([0x89, 0x81, 1, 2, 3, 4, "p".ord ^ 1].pack("C*"))

      expect(read_within(client, 3, limit).bytes).to eq([0x8A, 0x01, "p".ord])
    ensure
      native&.close
      runner&.join(limit)
      client&.close
    end
  end

  describe "over a real socket", :tunnel do
    let(:secret) { "test-secret" }
    let(:server) { Outpunch::Rack::Server.new(secret: secret, timeout: 5) }
    let(:port)   { start_tunnel_server(server) }

    it "registers the service after a valid auth" do
      authed_client(port, service: "svc", token: secret)
      expect(server.connected?("svc")).to be true
    end

    it "sends auth_error and closes the socket for a bad token" do
      client = tunnel_client(port, service: "svc", token: "wrong")

      expect(client.next_message&.fetch("type")).to eq("auth_error")
      expect(client.closed?).to be true
      expect(server.connected?("svc")).to be false
    end

    it "unregisters the service when the client disconnects" do
      client = authed_client(port, service: "svc", token: secret)

      client.close
      expect(client.closed?).to be true

      expect(eventually { !server.connected?("svc") }).to be true
    end

    # F7 in spec/FINDINGS.md.
    context "when the client stays connected but stops reading" do
      let(:server) { Outpunch::Rack::Server.new(secret: secret, timeout: 0.5) }

      let(:log) { StringIO.new }

      it "closes the connection once a write has waited longer than the request timeout" do
        Outpunch.logger = Logger.new(log)
        socket = stalled_client(port, service: "svc", token: secret)
        expect(server.connected?("svc")).to be true

        body = "x" * (256 * 1024)
        started = Process.clock_gettime(Process::CLOCK_MONOTONIC)
        requests = Array.new(100) { request_thread(server, "svc", method: "POST", body: body) }
        requests.each(&:join)

        expect(eventually { !server.connected?("svc") }).to be true
        # A lower bound only: it mostly reflects the 0.5 s request timeout the requests wait out.
        # The unit spec "waits out the rest of the write timeout" covers Rack's write deadline.
        expect(Process.clock_gettime(Process::CLOCK_MONOTONIC) - started).to be >= 0.5
        Outpunch.flush_log
        expect(log.string).to match(
          /WARN -- : outpunch_(rack|ruby): client stopped reading; closing connection conn=\d+ service=svc wait_s=\d+$/
        )
      ensure
        socket&.close
        Outpunch.logger = nil
      end
    end

    # R30 in spec/FINDINGS.md / spec/REQUIREMENTS.md.
    context "with a short client idle timeout" do
      let(:server) { Outpunch::Rack::Server.new(secret: secret, timeout: 5, client_idle_timeout: 0.5) }

      it "evicts a client that sends nothing, not even a ping" do
        socket = stalled_client(port, service: "svc", token: secret)
        expect(server.connected?("svc")).to be true

        expect(eventually { !server.connected?("svc") }).to be true
      ensure
        socket&.close
      end

      it "keeps a client that only sends pings" do
        socket = stalled_client(port, service: "svc", token: secret)

        20.times do
          send_ping(socket)
          sleep 0.1
        end
        expect(server.connected?("svc")).to be true
      ensure
        socket&.close
      end
    end

    it "relays requests with string query and header values" do
      client = authed_client(port, service: "svc", token: secret)
      thread = request_thread(server, "svc", method: "POST", path: "api/x",
                                             query: { page: 2 }, headers: { "X-Id" => 7 }, body: "data")
      request = client.next_message
      client.respond(request, status: 201, body: "done")

      expect(request).to include("method" => "POST", "path" => "api/x", "body" => "data",
                                 "query" => { "page" => "2" }, "headers" => { "X-Id" => "7" })
      expect(thread.value).to include("status" => 201, "body" => "done")
    end

    it "relays the raw path and query string unchanged" do
      client = authed_client(port, service: "svc", token: secret)
      thread = request_thread(server, "svc", path: "files/a/b", query: { "q" => "a&b" },
                                             raw_path: "files/a%2Fb", raw_query: "q=a%26b&a[]=1&a[]=2&flag")
      request = client.next_message
      client.respond(request, status: 200, body: "ok")
      thread.value

      expect(request).to include("raw_path" => "files/a%2Fb", "raw_query" => "q=a%26b&a[]=1&a[]=2&flag",
                                 "path" => "files/a/b", "query" => { "q" => "a&b" })
    end

    it "sends no raw fields when none are given" do
      client = authed_client(port, service: "svc", token: secret)
      thread = request_thread(server, "svc")
      request = client.next_message
      client.respond(request, status: 200, body: "ok")
      thread.value

      expect(request.keys & %w[raw_path raw_query]).to eq([])
    end

    it "relays header pairs as given, the value's bytes kept" do
      client = authed_client(port, service: "svc", token: secret)
      thread = request_thread(server, "svc", header_pairs: [%w[COOKIE a=1], %w[COOKIE b=2], ["X-BYTES", "Jos\xE9".b]])
      request = client.next_message
      client.respond(request, status: 200, body: "ok")
      thread.value

      expect(request["header_pairs"]).to eq([%w[COOKIE a=1], %w[COOKIE b=2], ["X-BYTES", "Sm9z6Q==", "base64"]])
    end

    it "forwards a header added after extraction even when the caller named it in Connection" do
      client = authed_client(port, service: "svc", token: secret)
      pairs = server.extract_proxy_header_pairs("HTTP_CONNECTION" => "x-user-id", "HTTP_X_USER_ID" => "forged")
      pairs.reject! { |name, _| name.casecmp?("x-user-id") }
      pairs << %w[X-User-Id 42]
      thread = request_thread(server, "svc", header_pairs: pairs)
      request = client.next_message
      client.respond(request, status: 200, body: "ok")
      thread.value

      expect(request["header_pairs"]).to eq([%w[X-User-Id 42]])
    end

    it "sends no raw query when it is empty" do
      client = authed_client(port, service: "svc", token: secret)
      thread = request_thread(server, "svc", raw_path: "x", raw_query: "")
      request = client.next_message
      client.respond(request, status: 200, body: "ok")
      thread.value

      expect([request["raw_path"], request.key?("raw_query")]).to eq(["x", false])
    end
  end
end
