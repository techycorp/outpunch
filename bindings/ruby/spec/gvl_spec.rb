# frozen_string_literal: true

require "spec_helper"
require "digest"
require "json"
require "socket"
require "timeout"

# The client runs for the life of the tunnel. While it waits on the network it must not hold the
# GVL (every other thread of the host would stop), an interrupt that raises must end it, and one
# that raises nothing must leave the connection alone.
RSpec.describe "Outpunch.run_connection" do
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

    # What ended the server's watch: "signalled while connected", "client disconnected", or
    # "held for N s".
    def verdict
      result = verdict_reader.read
      Process.wait(pid)
      result
    end
  end

  def config(port)
    Outpunch::ClientConfig.new("ws://127.0.0.1:#{port}/ws", "secret", "gvl", nil, nil, nil)
  end

  def text_frame(text)
    [0x81, text.bytesize].pack("CC") + text
  end

  def read_client_frame(socket)
    length = socket.read(2).bytes[1] & 0x7f
    mask = socket.read(4).bytes
    socket.read(length).bytes.each_with_index.map { |byte, i| byte ^ mask[i % 4] }.pack("C*")
  end

  def authenticate(socket)
    request = +""
    request << socket.gets until request.end_with?("\r\n\r\n")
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
      client = server.accept
      authenticate(client) if auth
      signal_reader.read_nonblock(4096, exception: false)
      ready_writer.write(".")
      verdict = watch(client, signal_reader, hold)
      begin
        client.write([0x88, 0].pack("CC")) if auth
      rescue SystemCallError
        nil
      end
      client.close
      verdict_writer.write(verdict)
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
    end

    expect { Outpunch.run_connection(config(server.port)) }.to raise_error(RuntimeError)

    expect(server.verdict).to eq("signalled while connected")
  ensure
    ticker&.kill
  end

  it "ends promptly when Timeout fires" do
    server = tunnel_server(auth: true, hold: 5)

    expect { Timeout.timeout(0.5) { Outpunch.run_connection(config(server.port)) } }.to raise_error(Timeout::Error)

    expect(server.verdict).to eq("client disconnected")
  end

  it "ends promptly when its thread is killed" do
    server = tunnel_server(auth: true, hold: 5)
    client = Thread.new { Outpunch.run_connection(config(server.port)) }
    server.wait_until_authenticated

    client.kill
    expect(client.join(5)).to eq(client)

    expect(server.verdict).to eq("client disconnected")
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
    expect(client.join(5)&.value).to be_nil
  end
end
