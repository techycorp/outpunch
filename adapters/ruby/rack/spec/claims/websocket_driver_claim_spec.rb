# frozen_string_literal: true

require "spec_helper"
require "websocket/driver"

# Facts about websocket-driver, observed on the installed gem. Not tests of our code: when one
# fails, websocket-driver changed or we misunderstood it.
#
# What depends on them: Outpunch::Rack::Connection counts a client ping as a sign of life (R30 in
# spec/REQUIREMENTS.md) through the driver's :ping event, and relies on the driver to answer it.
#
# One subject, gem:websocket-driver: the real value runs the installed driver in server mode, built
# as Connection#run builds it (WebSocket::Driver.rack over an object with env, url and write, then
# start); the stand-ins are canned observations.
module WebsocketDriverClaims
  PAYLOAD = "p"

  # What a server-side driver did with one masked client ping: the :ping events' data, and the
  # bytes it wrote after its handshake.
  Answered = Struct.new(:pings, :written, keyword_init: true)

  # An in-memory "socket" that records what the driver writes, with the env and url Connection gives.
  class RecordingSocket
    attr_reader :written

    def initialize
      @written = +""
    end

    def env
      { "HTTP_UPGRADE" => "websocket", "HTTP_CONNECTION" => "Upgrade", "HTTP_HOST" => "localhost",
        "HTTP_SEC_WEBSOCKET_KEY" => "dGhlIHNhbXBsZSBub25jZQ==", "HTTP_SEC_WEBSOCKET_VERSION" => "13",
        "REQUEST_METHOD" => "GET", "PATH_INFO" => "/ws" }
    end

    def url
      "ws://localhost/ws"
    end

    def write(data)
      @written << data.b
    end
  end

  def self.masked_ping(payload)
    mask = [1, 2, 3, 4]
    bytes = payload.bytes.each_with_index.map { |b, i| b ^ mask[i % 4] }
    ([0x89, 0x80 | bytes.size] + mask + bytes).pack("C*")
  end

  # The installed driver.
  class RealDriver
    def answer_ping(payload)
      socket = RecordingSocket.new
      driver = WebSocket::Driver.rack(socket)
      pings = []
      driver.on(:ping) { |event| pings << event.data }
      driver.start
      socket.written.clear
      driver.parse(WebsocketDriverClaims.masked_ping(payload))
      Answered.new(pings: pings, written: socket.written.bytes)
    end
  end

  class Canned
    def initialize(answered)
      @answered = answered
    end

    def answer_ping(_payload) = @answered
  end

  # A bundle without websocket-driver.
  class NoDriver
    def answer_ping(_payload) = raise(LoadError, "cannot load such file -- websocket/driver")
  end

  DRIVER = Nmax.subject(about: "gem:websocket-driver", real: -> { RealDriver.new }, unreachable: -> { NoDriver.new },
                        version_probe: ->(_) { Gem.loaded_specs.fetch("websocket-driver").version.to_s })

  PONG = [0x8A, 0x01, PAYLOAD.ord].freeze
  EMITS_AND_ECHOES = Nmax.stand_in(DRIVER, :emits_and_echoes) { Canned.new(Answered.new(pings: [PAYLOAD], written: PONG)) }
  SILENT = Nmax.stand_in(DRIVER, :answers_without_an_event) { Canned.new(Answered.new(pings: [], written: PONG)) }
  OTHER_PAYLOAD = Nmax.stand_in(DRIVER, :pongs_another_payload) do
    Canned.new(Answered.new(pings: [PAYLOAD], written: [0x8A, 0x00]))
  end

  # Claim:    a server-side websocket-driver emits :ping for a client ping, and writes a pong frame with
  #           the same payload
  # Scope:    websocket-driver 0.8.0 in this process, built as Connection#run builds it, over an
  #           in-memory socket; one masked client ping with a 1-byte payload
  # Relied on by: Outpunch::Rack::Connection's :ping handler (the heartbeat, R30) and the pong the
  #           driver writes for it (clients waiting for one would reconnect)
  # Fails if: EMITS, the driver answers without emitting :ping (answers_without_an_event); ECHOES, its
  #           pong carries another payload (pongs_another_payload: an empty pong)
  # Control:  none; the unreachable stand-in is a bundle without the gem
  Nmax.claim(DRIVER, :server_driver_emits_ping_and_echoes_a_pong,
             clauses: {
               EMITS: "a server-side websocket-driver emits :ping for a client ping",
               ECHOES: "and writes a pong frame with the same payload"
             },
             scope: "websocket-driver 0.8.0 in this process, built as Connection#run builds it, over an in-memory " \
                    "socket; one masked client ping with a 1-byte payload",
             version: ">= 0.8.0, < 0.9", control: :none, faithful: [EMITS_AND_ECHOES],
             fails_if: { EMITS: [SILENT], ECHOES: [OTHER_PAYLOAD] }) do |driver, t|
    seen = driver.answer_ping(PAYLOAD)
    t.clause(:EMITS) { expect(seen.pings).to eq([PAYLOAD]) }
    t.clause(:ECHOES) { expect(seen.written).to eq(PONG) }
  end
end
