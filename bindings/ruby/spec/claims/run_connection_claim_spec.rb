# frozen_string_literal: true

require "spec_helper"
require "socket"

# Claim:    nothing listens on 127.0.0.1 port 1, so the OS refuses Outpunch.run_connection's connect there,
#           and the error names the refusal ("Connection refused")
# Scope:    loopback on macOS (the real tier's runs) and Linux (CI's fast tier runs the closed_port
#           stand-in, which is port 1 too), through the Ruby binding's run_connection (its
#           tokio-tungstenite connect) to a wss:// URL, on a thread joined for at most LIMIT s. The
#           refusal's words are the OS's (libc's strerror for ECONNREFUSED, "Connection refused"),
#           carried through Rust's io::Error, tungstenite's error type (its "IO error: …" Display,
#           re-exported by tokio-tungstenite), outpunch-client's "could not connect: {e}"
#           (crates/outpunch-client/src/lib.rs) and the binding's RuntimeError message. The wrong
#           world (a listener) runs at an ephemeral loopback port bound and held for the run,
#           not port 1: a non-root bind of 127.0.0.1:1 is refused. That the error is a RuntimeError is
#           the binding's own choice, checked outside the claim as own code.
# Relied on by: the binding's check, in this spec's body, that run_connection raises RuntimeError
#           when the server is unreachable. It replaces spec/integration/run_spec.rb ("raises
#           RuntimeError when server is unreachable", against 127.0.0.1:19999, assumed unused, and
#           asserting only raise_error(RuntimeError)). The Python binding's PY12 is its counterpart.
# Fails if: something listens there (listening_port: a listener that accepts and closes):
#           run_connection still raises RuntimeError, but "IO error: tls handshake eof", so the
#           assertion on the refusal fails. Seen in an exploratory run (2026-12-13, Ruby 3.3.5, macOS
#           arm64): wss:// and ws:// to port 1 gave "could not connect: IO error: Connection refused
#           (os error 61)"; a listener that closes gave "IO error: tls handshake eof" (wss) and
#           "WebSocket protocol error: Handshake not finished" (ws); "wss:///ws" gave "HTTP format
#           error: invalid format".
# Control:  none; the unreachable stand-in is a URL with no host, refused before any connect, and the
#           wrong world must fail the refusal assertion, so a setup where it can't fail is red.
#
# Worlds considered and not modelled: a port that drops packets (a firewall), where the connect
# hangs: loopback has none here, and the bounded join would end it with "no answer", an error, not
# the refusal.
module RunConnectionClaims
  LIMIT = 30
  REFUSED = "Connection refused"

  # A URL to connect to, and what to stop when the run ends.
  class Endpoint
    attr_reader :url

    def initialize(url, &stop)
      @url = url
      @stop = stop
    end

    def close = @stop&.call
  end

  # What run_connection to `url` raised, as "<class>: <message>", or nil if it returned.
  def self.connect_error(url)
    config = Outpunch::ClientConfig.new(url, "secret", "svc", nil, nil, nil)
    attempt = Thread.new do
      Outpunch.run_connection(config)
      nil
    rescue StandardError => e
      "#{e.class}: #{e.message}"
    end
    return attempt.value if attempt.join(LIMIT)

    attempt.kill
    raise "run_connection gave no answer within #{LIMIT} s"
  end

  PORT_ONE = "wss://127.0.0.1:1/ws"

  LOOPBACK = Nmax.subject(about: "os:tcp-loopback", real: -> { Endpoint.new(PORT_ONE) },
                          unreachable: -> { Endpoint.new("wss:///ws") })

  # Port 1, outside the ephemeral range, so no other process is handed it, and nothing here listens.
  CLOSED_PORT = Nmax.stand_in(LOOPBACK, :closed_port) { Endpoint.new(PORT_ONE) }

  # A listener that accepts each connection and closes it at once, at an ephemeral loopback port it
  # holds for the run (bound to port 0, so no other process can take it).
  LISTENING_PORT = Nmax.stand_in(LOOPBACK, :listening_port) do
    listener = TCPServer.new("127.0.0.1", 0)
    server = Thread.new do
      loop { listener.accept.close }
    rescue IOError
      nil
    end
    Endpoint.new("wss://127.0.0.1:#{listener.addr[1]}/ws") do
      listener.close
      raise "the listener's thread didn't stop within #{LIMIT} s" unless server.join(LIMIT)
    end
  end

  Nmax.claim(LOOPBACK, :run_connection_is_refused,
             statement: "nothing listens on 127.0.0.1 port 1, so the OS refuses Outpunch.run_connection's " \
                        "connect there, and the error names the refusal (\"Connection refused\")",
             scope: "loopback on macOS and Linux, through the Ruby binding's run_connection to a wss:// URL; the " \
                    "refusal's words are the OS's (libc strerror), through Rust's io::Error, tungstenite's error type " \
                    "(\"IO error: …\", re-exported by tokio-tungstenite), " \
                    "outpunch-client's \"could not connect: {e}\" and the binding's RuntimeError; the " \
                    "wrong world (a listener) runs at an ephemeral loopback port, not port 1, because a non-root " \
                    "bind of 127.0.0.1:1 is refused",
             version: :any, control: :none, faithful: [CLOSED_PORT], fails_if: [LISTENING_PORT]) do |endpoint, t|
    raised = RunConnectionClaims.connect_error(endpoint.url)
    # Own code, outside the claim: the binding raises RuntimeError for any failure.
    raise "run_connection raised #{raised}, not a RuntimeError" unless raised.nil? || raised.start_with?("RuntimeError: ")

    t.asserting do
      expect(raised).not_to be_nil, "run_connection returned"
      expect(raised).to include(REFUSED)
    end
  end
end
