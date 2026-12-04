# frozen_string_literal: true

# Smoke test for an installed outpunch-ruby gem. Local servers only, no network.
#
#   ruby connect-check.rb                 the gem loads, makes a real WebSocket connection, and
#                                         refuses a TLS certificate that no trust store holds
#   ruby connect-check.rb --trusted-tls   Linux only: the gem completes TLS to a server whose CA is
#                                         trusted through SSL_CERT_FILE (the system trust store
#                                         setting its verifier reads on Linux). A separate process,
#                                         so the CA is in place before the gem first loads roots.

require "outpunch"
require "digest"
require "json"
require "openssl"
require "socket"
require "tmpdir"

WEBSOCKET_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"

def connection_error(url)
  Outpunch.run_connection(Outpunch::ClientConfig.new(url, "secret", "smoke", nil, nil, nil))
  abort "#{url}: connection unexpectedly completed"
rescue RuntimeError => e
  e.message
end

# One unmasked text frame, as a server sends it (payload under 126 bytes).
def text_frame(text)
  [0x81, text.bytesize].pack("CC") + text
end

# The payload of one masked frame, as a client sends it.
def read_client_frame(socket)
  length = socket.read(2).bytes[1] & 0x7f
  length = socket.read(2).unpack1("n") if length == 126
  length = socket.read(8).unpack1("Q>") if length == 127
  mask = socket.read(4).bytes
  socket.read(length).bytes.each_with_index.map { |byte, i| byte ^ mask[i % 4] }.pack("C*")
end

# Runs the block in a child process and returns a lambda that waits for the block's string result.
# The servers run in children so the check works with gems up to 0.6.0, whose run_connection holds
# the GVL (no other thread of this process runs while it connects).
def in_child
  reader, writer = IO.pipe
  pid = fork do
    reader.close
    writer.write(yield)
  rescue StandardError => e
    writer.write("server failed: #{e.class}: #{e.message}")
  ensure
    writer.close
    exit!(0)
  end
  writer.close
  lambda do
    result = reader.read
    Process.wait(pid)
    result
  end
end

# Completes the WebSocket upgrade on an accepted socket (plain or TLS), reads the client's first
# message and answers auth_error, which ends run_connection with "auth rejected: <reply>". Returns
# the client's message.
def serve_websocket(socket, reply)
  request = +""
  request << socket.gets until request.end_with?("\r\n\r\n")
  key = request[/^Sec-WebSocket-Key: *(\S+)/i, 1]
  accept = [Digest::SHA1.digest(key + WEBSOCKET_GUID)].pack("m0")
  socket.write("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n" \
               "Sec-WebSocket-Accept: #{accept}\r\n\r\n")
  message = read_client_frame(socket)
  socket.write(text_frame(JSON.generate(type: "auth_error", message: reply)))
  wait_for_close(socket)
  message
ensure
  socket.close
end

# Waits up to 5 s for the client to close. A TLS client may close without close_notify, which
# OpenSSL reports as an error; either way the exchange is over.
def wait_for_close(socket)
  IO.select([socket.to_io], nil, nil, 5) && socket.read_nonblock(4096, exception: false)
rescue OpenSSL::SSL::SSLError, IOError, SystemCallError
  nil
end

def websocket_server(reply)
  server = TCPServer.new("127.0.0.1", 0)
  received = in_child { serve_websocket(server.accept, reply) }
  port = server.addr[1]
  server.close
  [port, received]
end

# A certificate made now: a CA when `ca`, otherwise a server certificate for 127.0.0.1. Signed by
# `issuer` ([cert, key]), or by itself.
def certificate(ca: false, issuer: nil)
  key = OpenSSL::PKey::RSA.new(2048)
  cert = OpenSSL::X509::Certificate.new
  cert.version = 2
  cert.serial = rand(1 << 64)
  cert.subject = OpenSSL::X509::Name.parse(ca ? "/CN=outpunch smoke test CA" : "/CN=127.0.0.1")
  issuer_cert, issuer_key = issuer || [cert, key]
  cert.issuer = issuer_cert.subject
  cert.public_key = key.public_key
  cert.not_before = Time.now - 60
  cert.not_after = Time.now + 3600
  extensions = OpenSSL::X509::ExtensionFactory.new(issuer_cert, cert)
  if ca
    cert.add_extension(extensions.create_extension("basicConstraints", "CA:TRUE", true))
    cert.add_extension(extensions.create_extension("keyUsage", "keyCertSign,cRLSign", true))
  else
    cert.add_extension(extensions.create_extension("basicConstraints", "CA:FALSE", true))
    cert.add_extension(extensions.create_extension("extendedKeyUsage", "serverAuth"))
    cert.add_extension(extensions.create_extension("subjectAltName", "IP:127.0.0.1"))
  end
  cert.sign(issuer_key, OpenSSL::Digest.new("SHA256"))
  [cert, key]
end

# Serves one TLS connection with the given certificate. With a reply, it then speaks WebSocket and
# the result is the client's message; without, the result is how the handshake ended.
def tls_server(cert, key, reply: nil)
  context = OpenSSL::SSL::SSLContext.new
  context.cert = cert
  context.key = key
  server = TCPServer.new("127.0.0.1", 0)
  result = in_child do
    tls = OpenSSL::SSL::SSLServer.new(server, context).accept
    reply ? serve_websocket(tls, reply) : (tls.close || "completed")
  rescue OpenSSL::SSL::SSLError => e
    "aborted by the client (#{e.message})"
  end
  port = server.addr[1]
  server.close
  [port, result]
end

def expect_auth_message(received)
  auth = JSON.parse(received.call)
  abort "server did not get the auth message: #{auth}" unless auth["type"] == "auth" && auth["service"] == "smoke"
end

def default_checks
  # Positive control: with nothing wrong, the gem connects, sends its auth message and reads the reply.
  port, received = websocket_server("smoke check")
  reply = connection_error("ws://127.0.0.1:#{port}/ws")
  abort "plain WebSocket connection failed: #{reply}" unless reply == "auth rejected: smoke check"
  expect_auth_message(received)

  port, handshake = tls_server(*certificate)
  refused = connection_error("wss://127.0.0.1:#{port}/ws")
  abort "untrusted certificate not refused: #{refused}" unless refused.include?("invalid peer certificate")
  ended = handshake.call
  abort "TLS handshake with the untrusted certificate completed" if ended == "completed"

  puts "smoke test passed on Ruby #{RUBY_VERSION}: connected over ws://, refused the untrusted " \
       "certificate (#{refused}); server side: #{ended}"
end

def trusted_tls_check
  abort "--trusted-tls is Linux only: elsewhere the verifier ignores SSL_CERT_FILE" unless RUBY_PLATFORM.include?("linux")
  ca = certificate(ca: true)
  ca_file = File.join(Dir.mktmpdir("outpunch-smoke-"), "ca.pem")
  File.write(ca_file, ca.first.to_pem)
  ENV["SSL_CERT_FILE"] = ca_file

  port, received = tls_server(*certificate(issuer: ca), reply: "smoke tls")
  reply = connection_error("wss://127.0.0.1:#{port}/ws")
  abort "TLS to a server with a trusted CA failed: #{reply}" unless reply == "auth rejected: smoke tls"
  expect_auth_message(received)

  puts "trusted TLS check passed on Ruby #{RUBY_VERSION}: completed TLS and the WebSocket exchange " \
       "with a CA trusted through SSL_CERT_FILE"
end

ARGV == ["--trusted-tls"] ? trusted_tls_check : default_checks
