# frozen_string_literal: true

require "rack/mock"

# A Rack env for a WebSocket upgrade, standing in for the server's: `rack.hijack` returns the
# client socket, and there is no `rack.hijack_io`, which Rack 3 dropped from the spec.
#
# It stands in for the server on two facts, nmax claims tested on real Puma in
# spec/claims/puma_hijack_claim_spec.rb:
# - full_hijack_returns_the_client_socket: the app reads from and writes_nonblock to the IO the hijack returns;
# - full_hijack_server_writes_nothing_of_its_own: the server writes nothing for the response the app returns.
module FakeRackHijack
  def websocket_upgrade_env(path = "/ws", socket: StringIO.new, on_hijack: nil)
    ::Rack::MockRequest.env_for(path).merge(
      "HTTP_UPGRADE"    => "websocket",
      "HTTP_CONNECTION" => "Upgrade",
      "rack.hijack?"    => true,
      "rack.hijack"     => lambda {
        on_hijack&.call
        socket
      }
    )
  end
end

RSpec.configure { |config| config.include FakeRackHijack }
