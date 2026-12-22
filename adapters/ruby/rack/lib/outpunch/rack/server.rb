# frozen_string_literal: true

require "outpunch"
require "base64"
require "json"

module Outpunch
  module Rack
    # Ruby-facing wrapper around the native outpunch core server.
    class Server
      HOP_BY_HOP = %w[HOST CONNECTION UPGRADE TRANSFER-ENCODING].freeze
      BODY_KEYS = %w[CONTENT_TYPE CONTENT_LENGTH].freeze
      DEFAULT_MAX_BODY_SIZE = 10 * 1024 * 1024

      # client_idle_timeout: seconds a connected client may send nothing (not even a WebSocket
      # ping) before it is treated as gone; clients ping every 30 s by default.
      # max_body_size: the largest request body in bytes the HTTP side should forward; the Rails
      # controller answers 413 past it.
      def initialize(secret:, timeout: 25, client_idle_timeout: 90, max_body_size: DEFAULT_MAX_BODY_SIZE)
        raise ArgumentError, "outpunch secret must be set" if secret.nil? || secret.to_s.empty?

        @timeout = timeout.to_f
        @max_body_size = Integer(max_body_size)
        @native = Outpunch::Server.new(secret.to_s, @timeout, @max_body_size, client_idle_timeout.to_f)
      end

      attr_reader :max_body_size

      # A socket write that takes longer than the request timeout closes the connection.
      def create_connection
        Connection.new(@native.create_connection, write_timeout: @timeout)
      end

      def connected?(service_name)
        @native.connected?(service_name.to_s)
      end

      # Send a request through the tunnel and block until response or timeout.
      # raw_path: the path after the service as the caller sent it (percent-encoding intact, no
      # leading slash); raw_query: the query string after "?" as sent. Clients that know them
      # forward these instead of the decoded path and query.
      # Raises Outpunch::NotConnectedError (a RuntimeError) when no client is connected
      # and Outpunch::TunnelTimeoutError (a Timeout::Error) on timeout.
      def handle_request(service:, method:, path:, query:, headers:, body:, raw_path: nil, raw_query: nil,
                         header_pairs: nil)
        @native.handle_request(
          service.to_s,
          method.to_s,
          path.to_s,
          stringify(query),
          stringify(headers),
          body&.to_s,
          raw_path&.to_s,
          raw_query.to_s.empty? ? nil : raw_query.to_s,
          header_pairs&.map { |name, value| [name.to_s, value.to_s] }
        )
      end

      # Build a success result hash from raw tunnel response data.
      def success_response(data)
        body = data["body"]
        headers = (data["headers"] || {}).transform_keys(&:downcase)

        if data["body_encoding"] == "base64" && !body.nil? && !body.empty?
          body = Base64.decode64(body)
          body.force_encoding("BINARY")
        end

        {
          status: data["status"] || 200,
          body: body,
          headers: headers,
          # Every response header as [name, binary value], repeats kept; nil from clients that
          # predate them, which send only the map in :headers.
          header_pairs: data["header_pairs"],
          body_encoding: data["body_encoding"]
        }
      end

      # Build an error result hash.
      def error_response(status, message)
        {
          status: status,
          body: JSON.generate(error: message),
          headers: { "Content-Type" => "application/json" }
        }
      end

      # Extract and normalize HTTP headers from a Rack env hash.
      def extract_proxy_headers(headers)
        # Rack keeps the body's Content-Type outside the HTTP_ keys. Content-Length is not
        # forwarded: the client computes it from the body it sends.
        headers
          .to_h
          .select { |k, _| k.to_s.start_with?("HTTP_") || k.to_s == "CONTENT_TYPE" }
          .transform_keys { |k| k.to_s.delete_prefix("HTTP_").tr("_", "-") }
          .reject { |k, _| HOP_BY_HOP.include?(k) }
      end

      # Every request header in a Rack env as [name, value] pairs, in the env's order: the HTTP_
      # keys and CONTENT_TYPE and CONTENT_LENGTH, named as Rack gives them ("X-FOO"), values as
      # they are. The app server has already joined repeated headers into one value. HTTP_VERSION
      # is the request line's version, not a header. The caller's Connection header and the
      # headers it names are left out here, before a hook can add one of those names; the core
      # drops the other hop-by-hop headers and Host.
      def extract_proxy_header_pairs(env)
        env = env.to_h
        in_connection = env["HTTP_CONNECTION"].to_s.split(",").map { |name| name.strip.upcase.tr("_", "-") }
        env
          .select { |k, _| (k.to_s.start_with?("HTTP_") && k.to_s != "HTTP_VERSION") || BODY_KEYS.include?(k.to_s) }
          .map { |k, v| [k.to_s.delete_prefix("HTTP_").tr("_", "-"), v.to_s] }
          .reject { |name, _| name == "CONNECTION" || in_connection.include?(name) }
      end

      private

      def stringify(hash)
        (hash || {}).to_h.to_h { |k, v| [k.to_s, v.to_s] }
      end
    end
  end
end
