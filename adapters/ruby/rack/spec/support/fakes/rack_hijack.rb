# frozen_string_literal: true

require "rack/mock"

# A Rack env for a WebSocket upgrade, standing in for the server's: `rack.hijack` returns the
# client socket, and there is no `rack.hijack_io`, which Rack 3 dropped from the spec.
#
# It stands in for the server on two facts that the specs over a real socket check on real Puma
# (spec/integration/connection_spec.rb, integration_spec.rb, through TunnelHarness):
# - the app reads from and writes_nonblock to the IO the hijack returns;
# - the server writes nothing for the response the app returns.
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
