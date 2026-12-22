# frozen_string_literal: true

require_relative "rack/version"
require_relative "hook_halt"
require_relative "rack/hooks"
require_relative "rack/server"
require_relative "rack/connection"
require_relative "rack/middleware"

module Outpunch
  module Rack
    class Configuration
      attr_accessor :secret, :timeout, :client_idle_timeout, :base_controller, :authorize_service, :hooks,
                    :route_prefix, :max_body_size
      # Where outpunch's log events go: a Logger (or anything with #add and #level); nil leaves
      # Outpunch.logger as it is (stderr unless set elsewhere; Rails.logger under the Rails engine);
      # false sends them to stderr.
      attr_accessor :logger

      def initialize
        @timeout = 25
        @client_idle_timeout = 90
        @base_controller = "ActionController::API"
        @hooks = Outpunch::Rack::Hooks
        @route_prefix = "/outpunch"
        @max_body_size = Server::DEFAULT_MAX_BODY_SIZE
      end
    end

    class << self
      def configure
        yield configuration
        @server = nil # reset server so it picks up new config
        apply_logger
      end

      # Applies configuration.logger to Outpunch.logger (see Configuration#logger).
      def apply_logger
        logger = configuration.logger
        Outpunch.logger = (logger || nil) unless logger.nil?
      end

      def configuration
        @configuration ||= Configuration.new
      end

      def server
        @server ||= Server.new(
          secret: configuration.secret,
          timeout: configuration.timeout,
          client_idle_timeout: configuration.client_idle_timeout,
          max_body_size: configuration.max_body_size
        )
      end

      # Delegates — convenience access for application code.

      def connected?(service_name)
        server.connected?(service_name)
      end

      def handle_request(**kwargs)
        server.handle_request(**kwargs)
      end

      def success_response(data)
        server.success_response(data)
      end

      def error_response(status, message)
        server.error_response(status, message)
      end

      def extract_proxy_headers(headers)
        server.extract_proxy_headers(headers)
      end

      def extract_proxy_header_pairs(env)
        server.extract_proxy_header_pairs(env)
      end
    end
  end
end
