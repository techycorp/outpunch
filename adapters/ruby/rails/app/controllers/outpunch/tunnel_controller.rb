# frozen_string_literal: true

class Outpunch::TunnelController < OutpunchRails.configuration.base_controller.constantize
  skip_before_action :verify_authenticity_token, raise: false

  def proxy
    service_name = params[:service_name]
    # From the route, never from a query or body parameter.
    service_path = request.path_parameters[:service_path].to_s

    return render_error(400, "Service name required") if service_name.blank?

    raw_path = raw_path(service_name)
    return render_error(400, "Invalid path") if ambiguous_path?(service_path, raw_path)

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
    payload = {
      request_id: request_id,
      method: request.method,
      path: service_path,
      query: request.query_parameters,
      raw_path: raw_path,
      # With no raw path the client uses the decoded path and query, so no raw query either.
      raw_query: raw_path && request.query_string.presence,
      headers: OutpunchRails.extract_proxy_headers(request.headers),
      # What a new client forwards instead of :headers.
      header_pairs: OutpunchRails.extract_proxy_header_pairs(request.headers),
      body: body
    }

    sent = payload.slice(:path, :query, :headers, :raw_path, :raw_query, :header_pairs).deep_dup
    # Hooks match the path with encoded slashes treated as Rails' router treats literal ones:
    # repeats squeezed, none at either end.
    hook_path = service_path.squeeze("/").delete_prefix("/").delete_suffix("/")
    run_hook(:before_proxy, service_name, hook_path, payload)
    # A hook that edited only the fields older clients read must still take effect, so the newer
    # fields that would override them are not sent.
    old_url = edited_only?(payload, sent, %i[path query], %i[raw_path raw_query])
    old_headers = edited_only?(payload, sent, %i[headers], %i[header_pairs])

    response_data = OutpunchRails.handle_request(
      service: service_name,
      method: payload[:method],
      path: escape_path(payload[:path]),
      query: payload[:query],
      headers: payload[:headers],
      body: payload[:body],
      raw_path: old_url ? nil : payload[:raw_path],
      raw_query: old_url ? nil : payload[:raw_query],
      header_pairs: old_headers ? nil : payload[:header_pairs]
    )
    result = OutpunchRails.success_response(response_data)

    received = result.slice(:headers, :header_pairs).deep_dup
    run_hook(:after_proxy, service_name, hook_path, payload, result: result)
    result[:header_pairs] = nil if edited_only?(result, received, %i[headers], %i[header_pairs])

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

  # Whether the client's URL parser could turn the path into another one than the hooks match: it
  # resolves dot segments, reads "\" as "/", cuts at "#" and drops control characters and spaces.
  # Dot segments count as the client's own climb check reads them: "\" separates, tabs and line
  # breaks are ignored, ";" ends a segment. The path is decoded once more first, which only protects
  # services that decode twice: what is sent keeps "%252e" encoded.
  def ambiguous_path?(path, raw_path)
    return true if raw_path&.b&.match?(/[\\#\x00-\x20\x7f]/n)

    ::Rack::Utils.unescape_path(path.b).delete("\t\r\n").split(%r{[/\\]})
                 .any? { |segment| %w[. ..].include?(segment[/\A[^;]*/n]) }
  end

  # A decoded path with the characters that would change its meaning in a URL percent-encoded:
  # clients paste the path into the URL as it is.
  def escape_path(path)
    path.to_s.gsub(/[%?#\\\x00-\x20\x7f]/) { |char| format("%%%02X", char.ord) }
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

  # Whether a hook changed some of the `old` fields of `now` (against `before`) and none of the
  # `new` ones.
  def edited_only?(now, before, old, new)
    now.slice(*old) != before.slice(*old) && now.slice(*new) == before.slice(*new)
  end

  # Headers that describe one hop, not the response Rails sends. The core has already dropped the
  # client's hop-by-hop headers; these are never written, even when a hook adds one.
  SKIPPED_RESPONSE_HEADERS = %w[connection keep-alive transfer-encoding].freeze

  # Writes the local service's headers: the pairs, every value of a repeated name kept, or the
  # map from a client that predates them.
  def render_tunnel_result(result)
    pairs = result[:header_pairs] || (result[:headers] || {}).to_a
    body = result[:body].to_s
    pairs.group_by { |key, _| key.downcase }.each do |name, named|
      next if SKIPPED_RESPONSE_HEADERS.include?(name)
      values = named.map(&:last)
      # A hook may have set an Integer.
      values = values.map(&:to_s) if name == "content-length"
      next if name == "content-length" && !keep_content_length?(values, body)
      next @tunnel_cache_control = header_value(values) if name == "cache-control"

      # Rails' cookie handling looks up "Set-Cookie" by its canonical spelling.
      response.headers[name.split("-").map(&:capitalize).join("-")] = header_value(values)
    end
    untyped = response.headers["Content-Type"].blank?
    render body: result[:body], status: result[:status]
    return unless untyped

    # Without the type render gave it; a host after_action or rescue_from may still set one.
    response.headers.delete("Content-Type")
    @tunnel_untyped = true
  end

  # The Rack response. Rails rewrites Cache-Control when it commits the response
  # (`max-age=60` becomes `max-age=60, private`) and expects one string there, so the local
  # service's goes in only here, after the commit, as sent. The commit also gives a response still
  # without a Content-Type text/html, taken out here.
  def to_a
    untyped = @tunnel_untyped && response.headers["Content-Type"].blank?
    status, headers, body = super
    headers.delete_if { |key, _| key.casecmp?("content-type") } if untyped
    if @tunnel_cache_control
      name = headers.keys.find { |key| key.casecmp?("cache-control") } || "cache-control"
      headers[name] = @tunnel_cache_control
    end
    [status, headers, body]
  end

  # Whether there is one Content-Length, which is the body's length (a hook may have rewritten the
  # body) or, on a HEAD, whose body is empty, any number: the length a GET would get.
  def keep_content_length?(values, body)
    values == [body.bytesize.to_s] || (request.head? && values.one? && values.first.match?(/\A\d+\z/))
  end

  # Rack 3 takes the values of a repeated header as an array, Rack 2 as one string with a
  # newline between them.
  def header_value(values)
    return values.first if values.one?

    Gem::Version.new(::Rack.release) >= Gem::Version.new("3") ? values : values.join("\n")
  end

  def render_error(status, message)
    result = OutpunchRails.error_response(status, message)
    render json: JSON.parse(result[:body]), status: result[:status]
  end
end
