# frozen_string_literal: true

class Outpunch::TunnelController < OutpunchRails.configuration.base_controller.constantize
  skip_before_action :verify_authenticity_token, raise: false

  def proxy
    service_name = params[:service_name]
    service_path = params[:service_path] || ""

    return render_error(400, "Service name required") if service_name.blank?

    if (auth = OutpunchRails.configuration.authorize_service)
      unless auth.call(service_name, request)
        return render_error(403, "Service '#{service_name}' not allowed for this product")
      end
    end

    unless OutpunchRails.connected?(service_name)
      return render_error(502, "Service '#{service_name}' offline")
    end

    # Reads one byte past the limit from the input stream; Rails parameter parsing and the app server may still buffer more.
    limit = OutpunchRails.configuration.max_body_size
    # Parameter parsing above may already have read the stream (Rails 8 leaves it at the end).
    request.body&.rewind
    body = request.body&.read(limit + 1) || ""
    return render_error(413, "Request body too large") if body.bytesize > limit

    request_id = SecureRandom.uuid
    raw_path = raw_path(service_name)
    payload = {
      request_id: request_id,
      method: request.method,
      path: service_path,
      query: request.query_parameters,
      raw_path: raw_path,
      # With no raw path the client uses the decoded path and query, so no raw query either.
      raw_query: raw_path && request.query_string.presence,
      headers: OutpunchRails.extract_proxy_headers(request.headers),
      body: body
    }

    run_hook(:before_proxy, service_name, service_path, payload)

    response_data = OutpunchRails.handle_request(
      service: service_name,
      method: payload[:method],
      path: payload[:path],
      query: payload[:query],
      headers: payload[:headers],
      body: payload[:body],
      raw_path: payload[:raw_path],
      raw_query: payload[:raw_query]
    )
    result = OutpunchRails.success_response(response_data)

    run_hook(:after_proxy, service_name, service_path, payload, result: result)

    render_tunnel_result(result)
  rescue Outpunch::HookHalt => e
    # A hook (e.g. before_proxy) deliberately short-circuited with its own status/body;
    # handle_request was never reached, so nothing was forwarded upstream. Must precede
    # the catch-all so a real hook halt isn't flattened into a generic 502.
    render json: e.body, status: e.status
  rescue Timeout::Error
    render_error(504, "Tunnel timeout for service '#{route_service}'")
  rescue Outpunch::NotConnectedError
    # The client went away between the connected? check and the request.
    render_error(502, "Service '#{route_service}' offline")
  rescue => e
    # The caller gets a fixed message. The log gets the exception's class, and its text only
    # for outpunch's own errors: other exceptions (a hook parsing the body, say) can quote
    # request data, which is never logged.
    fields = { service: route_service, error_class: e.class.name }
    fields[:error] = e.message if e.is_a?(Outpunch::TunnelError)
    Outpunch.log(:error, "outpunch_rails", "request failed", **fields)
    render_error(502, "Tunnel request failed")
  end

  private

  # The service name from the route, which does not parse the query string or body (either may
  # be what raised).
  def route_service
    request.path_parameters[:service_name].to_s
  end

  # The path after the service as the caller sent it, from the request target as it was before
  # Rails' router normalized PATH_INFO (squeezed slashes, dropped a trailing slash, upcased
  # escapes). nil when the target does not start with the route prefix and the service as routed
  # (an encoded service name, say); the client then uses the decoded path.
  def raw_path(service_name)
    target = request.original_fullpath.split("?", 2).first
    prefix = "#{request.get_header('ORIGINAL_SCRIPT_NAME')}#{OutpunchRails.configuration.route_prefix}/#{service_name}"
    return unless target.start_with?(prefix)

    rest = target.delete_prefix(prefix)
    return rest.delete_prefix("/") if rest.empty? || rest.start_with?("/")
  end

  def run_hook(type, service_name, path, payload, extra = {})
    hooks = OutpunchRails.configuration.hooks
    return unless hooks

    case type
    when :before_proxy
      hooks.before_proxy(service_name: service_name, path: path, payload: payload, request: request)
    when :after_proxy
      hooks.after_proxy(service_name: service_name, path: path, payload: payload, request: request, **extra)
    end
  end

  # Headers that describe the hop to the local service, not the response Rails sends.
  SKIPPED_RESPONSE_HEADERS = %w[connection keep-alive transfer-encoding content-length].freeze

  def render_tunnel_result(result)
    (result[:headers] || {}).each do |key, value|
      next if SKIPPED_RESPONSE_HEADERS.include?(key.downcase)

      # Rails' cookie handling looks up "Set-Cookie" by its canonical spelling.
      response.headers[key.split("-").map(&:capitalize).join("-")] = value
    end
    render body: result[:body], status: result[:status]
  end

  def render_error(status, message)
    result = OutpunchRails.error_response(status, message)
    render json: JSON.parse(result[:body]), status: result[:status]
  end
end
