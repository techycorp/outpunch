# frozen_string_literal: true

module Outpunch
  module Rack
    module Hooks
      HOOKS = {}

      def self.register(service_name, path_pattern, handler_class)
        HOOKS[service_name] ||= []
        HOOKS[service_name] << { pattern: path_pattern, handler_class: handler_class }
      end

      # path_pattern is matched against the path after the service, percent-decoded once, repeated
      # slashes squeezed and none at either end, encoded ones included. payload[:path] is decoded
      # too: a handler that rewrites it writes a decoded path, and the Rails controller encodes
      # what a URL needs encoded. The controller has already refused paths with dot segments.
      #
      # A handler may change payload before it is forwarded. Clients newer than 0.6.0 forward
      # payload[:raw_path] and payload[:raw_query] (the URL as the caller sent it) instead of
      # payload[:path] and payload[:query] when raw_path is set, and payload[:header_pairs]
      # ([name, value] arrays) instead of payload[:headers] when it is not nil. A hook that edits
      # only the older fields still has its way: the Rails controller then sends no raw fields, or
      # no pairs, so the client uses the edited ones. A hook that edits the newer fields too gets
      # them forwarded as it left them. In after_proxy, result[:header_pairs] is what the
      # controller writes, unless the hook edited only result[:headers], which is then written.
      # The caller's Connection header and the headers it names are already gone from the pairs.
      #
      # Names in the pairs look like "X-USER-ID". To set a header the caller may also send, first
      # remove every pair of that name (compare with casecmp?), then append yours: a pair only
      # appended travels next to the caller's. Clients of 0.6.0 and older read only the older
      # fields, so while any is in use make the same edit in both.
      def self.before_proxy(service_name:, path:, payload:, request:)
        find_handlers(service_name, path).each do |h|
          h[:handler_class].new.before_proxy(path: path, payload: payload, request: request)
        end
      end

      def self.after_proxy(service_name:, path:, payload:, result:, request:)
        find_handlers(service_name, path).each do |h|
          h[:handler_class].new.after_proxy(path: path, payload: payload, result: result, request: request)
        end
      end

      def self.clear!
        HOOKS.clear
      end

      def self.find_handlers(service_name, path)
        (HOOKS[service_name] || []).select { |h| path.match?(h[:pattern]) }
      end
      private_class_method :find_handlers
    end
  end
end
