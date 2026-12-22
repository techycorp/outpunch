# frozen_string_literal: true

require "spec_helper"

RSpec.describe Outpunch::TunnelController, type: :request do
  let(:service_name) { "testservice" }
  let(:service_path) { "api/test" }

  # Stubs the tunnel as connected; the block receives handle_request's kwargs and
  # returns the client's response data.
  def connect_tunnel(&responder)
    allow(OutpunchRails).to receive(:connected?).with(service_name).and_return(true)
    responder ||= ->(_kwargs) { { "status" => 200, "body" => "ok", "headers" => {} } }
    allow(OutpunchRails).to receive(:handle_request) { |**kwargs| responder.call(kwargs) }
  end

  # Runs the example with the controller extended by `body`, as a host's base controller could.
  def host_controller(&body)
    stub_const("Outpunch::TunnelController", Class.new(described_class, &body))
  end

  before do
    Outpunch::Rack::Hooks.clear!
    OutpunchRails.configuration.authorize_service = nil
  end

  after do
    Outpunch::Rack::Hooks.clear!
    OutpunchRails.configuration.authorize_service = nil
  end

  describe "GET /outpunch/:service_name/*service_path" do
    context "when tunnel is not connected" do
      it "returns 502" do
        get "/outpunch/#{service_name}/#{service_path}"

        expect(response.status).to eq(502)
        expect(JSON.parse(response.body)["error"]).to include("offline")
      end
    end

    context "when authorize_service blocks the request" do
      before do
        connect_tunnel
        OutpunchRails.configuration.authorize_service = ->(_svc, _req) { false }
      end

      it "returns 403" do
        get "/outpunch/#{service_name}/#{service_path}"

        expect(response.status).to eq(403)
        expect(JSON.parse(response.body)["error"]).to include("not allowed")
      end
    end

    context "when authorize_service allows the request" do
      before do
        connect_tunnel
        OutpunchRails.configuration.authorize_service = ->(_svc, _req) { true }
      end

      it "proxies the request and returns the response" do
        get "/outpunch/#{service_name}/#{service_path}"

        expect(response.status).to eq(200)
        expect(response.body).to eq("ok")
      end
    end

    context "when connected with no authorize_service set" do
      before { connect_tunnel }

      it "proxies without authorization check" do
        get "/outpunch/#{service_name}/#{service_path}"

        expect(response.status).to eq(200)
      end
    end
  end

  describe "HTTP method forwarding" do
    %w[GET POST PUT PATCH DELETE].each do |http_method|
      it "forwards #{http_method}" do
        forwarded = nil
        connect_tunnel do |kwargs|
          forwarded = kwargs[:method]
          { "status" => 200, "body" => "ok", "headers" => {} }
        end

        send(http_method.downcase.to_sym, "/outpunch/#{service_name}/#{service_path}")

        expect(response.status).to eq(200)
        expect(forwarded).to eq(http_method)
      end
    end
  end

  describe "path forwarding" do
    it "keeps a file extension in the path" do
      forwarded = nil
      connect_tunnel do |kwargs|
        forwarded = kwargs[:path]
        { "status" => 200, "body" => "ok", "headers" => {} }
      end

      get "/outpunch/#{service_name}/files/report.pdf"

      expect(forwarded).to eq("files/report.pdf")
    end
  end

  describe "raw request target" do
    # The kwargs handle_request receives for a GET of `target`.
    def forwarded_for(target)
      forwarded = nil
      connect_tunnel do |kwargs|
        forwarded = kwargs
        { "status" => 200, "body" => "ok", "headers" => {} }
      end
      get target
      expect(response.status).to eq(200)
      forwarded
    end

    it "passes the path and query string as the caller wrote them" do
      forwarded = forwarded_for("/outpunch/#{service_name}/files/a%2Fb?q=a%26b&x=1&x=2&flag")

      expect(forwarded.slice(:raw_path, :raw_query))
        .to eq(raw_path: "files/a%2Fb", raw_query: "q=a%26b&x=1&x=2&flag")
    end

    it "keeps repeated bracket keys in the raw query" do
      encoded = forwarded_for("/outpunch/#{service_name}/x?a%5B%5D=1&a%5B%5D=2")
      literal = forwarded_for("/outpunch/#{service_name}/x?a[]=1&a[]=2&flag")

      expect([encoded[:raw_query], literal[:raw_query]]).to eq(["a%5B%5D=1&a%5B%5D=2", "a[]=1&a[]=2&flag"])
    end

    it "keeps an encoded slash, doubled slashes and a trailing slash in the raw path" do
      forwarded = forwarded_for("/outpunch/#{service_name}/a%2Fsecret//x/")

      expect(forwarded[:raw_path]).to eq("a%2Fsecret//x/")
    end

    it "passes an empty raw path when there is no path" do
      forwarded = forwarded_for("/outpunch/#{service_name}?a=1")

      expect(forwarded.slice(:raw_path, :raw_query)).to eq(raw_path: "", raw_query: "a=1")
    end

    it "passes no raw query when the query is empty" do
      forwarded = forwarded_for("/outpunch/#{service_name}/x?")

      expect(forwarded.slice(:raw_path, :raw_query)).to eq(raw_path: "x", raw_query: nil)
    end

    it "passes no raw path or query when the service name is encoded, so the client uses the decoded ones" do
      forwarded = forwarded_for("/outpunch/test%73ervice/x?a=1")

      expect(forwarded.slice(:path, :raw_path, :raw_query)).to eq(path: "x", raw_path: nil, raw_query: nil)
    end

    it "still passes the decoded path and query for old clients" do
      forwarded = forwarded_for("/outpunch/#{service_name}/a%2Fb?q=a%26b")

      expect(forwarded.slice(:path, :query)).to eq(path: "a/b", query: { "q" => "a&b" })
    end
  end

  describe "the path hooks match and the path the service gets" do
    let(:hook_calls) { [] }

    # The status of a GET of `target`, a request target exactly as written, with a hook registered
    # for `^api/generate-report$`; what the core is asked to send is in @forwarded.
    def status_of(target)
      @forwarded = nil
      connect_tunnel { |kwargs| @forwarded = kwargs; { "status" => 200, "body" => "ok", "headers" => {} } }
      path, query = target.split("?", 2)
      env = ::Rack::MockRequest.env_for("/").merge("PATH_INFO" => path, "QUERY_STRING" => query.to_s)
      status, _headers, body = Rails.application.call(env)
      body.close if body.respond_to?(:close)
      status
    end

    before do
      calls = hook_calls
      handler = Class.new do
        define_method(:before_proxy) { |path:, payload:, request:| calls << payload[:path] }
        define_method(:after_proxy) { |**| }
      end
      Outpunch::Rack::Hooks.register(service_name, /^api\/generate-report$/, handler)
    end

    %w[
      api/x/../generate-report api/./generate-report api/x/%2e%2e/generate-report api/x/.%2E/generate-report
      api/%2e/generate-report api/x%2F..%2Fgenerate-report api/x/%252e%252e/generate-report
      api/x/..%5Cgenerate-report api/x%5C..%5Cgenerate-report api/x/.%09./generate-report
      api/x/.%0D%0A./generate-report api/x/..;a=1/generate-report api/generate-report/.
      api\generate-report api/x\..\generate-report api/generate-report#x
    ].each do |path|
      it "answers 400 to #{path} and forwards nothing" do
        expect([status_of("/outpunch/#{service_name}/#{path}"), @forwarded]).to eq([400, nil])
      end
    end

    it "answers 400 to dot segments when the service name is encoded" do
      expect([status_of("/outpunch/test%73ervice/api/x/../generate-report"), @forwarded]).to eq([400, nil])
    end

    # `path` is what a client without the raw path pastes into its URL, `raw_path` what a newer one does.
    {
      "api/generate-report%3Fx" => "api/generate-report%3Fx",
      "api/generate-report%23x" => "api/generate-report%23x",
      "api/generate-report%20"  => "api/generate-report%20",
      "api/generate%252Dreport" => "api/generate%252Dreport",
      "api/generate-report%09"  => "api/generate-report%09",
      "api%5Cgenerate-report"   => "api%5Cgenerate-report",
      "100%25"                  => "100%25",
      "a%20b"                   => "a%20b",
      "a%2Fb"                   => "a/b",
      "u/https%3A%2F%2Fx.test"  => "u/https://x.test",
      "caf%C3%A9"               => "café",
      ".well-known/a..b/..."    => ".well-known/a..b/..."
    }.each do |sent, path|
      it "forwards #{sent} so that its URL decodes to the path the hooks saw" do
        plain = [status_of("/outpunch/#{service_name}/#{sent}"), @forwarded.slice(:path, :raw_path)]
        encoded_service = [status_of("/outpunch/test%73ervice/#{sent}"), @forwarded.slice(:path, :raw_path)]

        expect([plain, encoded_service, hook_calls])
          .to eq([[200, { path: path, raw_path: sent }], [200, { path: path, raw_path: nil }], []])
      end
    end

    it "encodes the decoded path a hook writes" do
      hooks = Module.new do
        def self.before_proxy(payload:, **) = payload[:path] = "a?b%2Fc"
        def self.after_proxy(**); end
      end
      OutpunchRails.configuration.hooks = hooks
      status_of("/outpunch/#{service_name}/x")

      expect(@forwarded.slice(:path, :raw_path)).to eq(path: "a%3Fb%252Fc", raw_path: nil)
    ensure
      OutpunchRails.configuration.hooks = Outpunch::Rack::Hooks
    end

    %w[
      api/generate-report api//generate-report api/generate-report/ api%2Fgenerate-report
      api%2F/generate-report %2Fapi/generate-report api/generate-report%2F
    ].each do |path|
      it "runs the hook for #{path}, however its slashes are written" do
        expect([status_of("/outpunch/#{service_name}/#{path}"), hook_calls.size]).to eq([200, 1])
      end
    end

    it "takes the path from the URL, not from a service_path parameter" do
      status = status_of("/outpunch/#{service_name}?service_path=api/generate-report")

      expect([status, @forwarded.slice(:path, :raw_path), hook_calls]).to eq([200, { path: "", raw_path: "" }, []])
    end

    # A host app may decide on params in a before_action (whether a path needs a login, say).
    it "gives the host app's before_action the service and path of the URL, whatever the other parameters say" do
      seen = []
      host_controller { before_action { seen << params.values_at(:service_name, :service_path) } }
      connect_tunnel
      forged = { service_name: "other", service_path: "api/geocode" }
      ["", "/api/test"].each do |path|
        get "/outpunch/#{service_name}#{path}?#{forged.to_query}"
        post "/outpunch/#{service_name}#{path}", params: forged.to_json, headers: { "CONTENT_TYPE" => "application/json" }
      end

      expect(seen).to eq([[service_name, ""]] * 2 + [[service_name, "api/test"]] * 2)
    end
  end

  describe "query parameter forwarding" do
    it "forwards query parameters" do
      forwarded = nil
      connect_tunnel do |kwargs|
        forwarded = kwargs[:query]
        { "status" => 200, "body" => "ok", "headers" => {} }
      end

      get "/outpunch/#{service_name}/#{service_path}?foo=bar"

      expect(response.status).to eq(200)
      expect(forwarded).to include("foo" => "bar")
    end
  end

  describe "max_body_size" do
    before { OutpunchRails.configuration.max_body_size = 10 }
    after  { OutpunchRails.configuration.max_body_size = Outpunch::Rack::Configuration.new.max_body_size }

    it "answers 413 with a JSON error and forwards nothing when the body is over the limit" do
      connect_tunnel

      post "/outpunch/#{service_name}/#{service_path}", params: "x" * 11

      expect(response.status).to eq(413)
      expect(JSON.parse(response.body)).to eq("error" => "Request body too large")
      expect(OutpunchRails).not_to have_received(:handle_request)
    end

    it "forwards a body at the limit" do
      forwarded = nil
      connect_tunnel do |kwargs|
        forwarded = kwargs[:body]
        { "status" => 200, "body" => "ok", "headers" => {} }
      end

      post "/outpunch/#{service_name}/#{service_path}", params: "x" * 10

      expect([response.status, forwarded]).to eq([200, "x" * 10])
    end
  end

  describe "error handling" do
    before { connect_tunnel }

    it "returns 504 on timeout" do
      allow(OutpunchRails).to receive(:handle_request).and_raise(Timeout::Error)

      get "/outpunch/#{service_name}/#{service_path}"

      expect(response.status).to eq(504)
      expect(JSON.parse(response.body)["error"]).to include("timeout")
    end

    it "returns 504 on a native tunnel timeout" do
      allow(OutpunchRails).to receive(:handle_request).and_raise(Outpunch::TunnelTimeoutError)

      get "/outpunch/#{service_name}/#{service_path}"

      expect(response.status).to eq(504)
    end

    it "returns 502 offline when the client disconnects before the request" do
      allow(OutpunchRails).to receive(:handle_request)
        .and_raise(Outpunch::NotConnectedError, "Service 'testservice' not connected")

      get "/outpunch/#{service_name}/#{service_path}"

      expect(response.status).to eq(502)
      expect(JSON.parse(response.body)["error"]).to eq("Service 'testservice' offline")
    end

    it "answers other errors with a fixed 502 and logs the details" do
      allow(OutpunchRails).to receive(:handle_request).and_raise(StandardError.new("boom at /internal/path"))
      allow(Outpunch).to receive(:log).and_call_original

      get "/outpunch/#{service_name}/#{service_path}"

      expect(response.status).to eq(502)
      expect(JSON.parse(response.body)).to eq("error" => "Tunnel request failed")
      expect(response.body).not_to include("boom")
      expect(Outpunch).to have_received(:log).with(
        :error, "outpunch_rails", "request failed", service: service_name, error_class: "StandardError"
      )
    end

    it "logs the text of outpunch's own errors" do
      allow(OutpunchRails).to receive(:handle_request).and_raise(Outpunch::TunnelError, "bad response from client")
      allow(Outpunch).to receive(:log).and_call_original

      get "/outpunch/#{service_name}/#{service_path}"

      expect(response.status).to eq(502)
      expect(Outpunch).to have_received(:log).with(
        :error, "outpunch_rails", "request failed",
        service: service_name, error_class: "Outpunch::TunnelError", error: "bad response from client"
      )
    end
  end

  describe "request headers" do
    it "forwards the Content-Type of a POST" do
      forwarded = nil
      connect_tunnel { |kwargs| forwarded = kwargs; { "status" => 200, "body" => "", "headers" => {} } }

      post "/outpunch/#{service_name}/#{service_path}", params: "{}",
           headers: { "CONTENT_TYPE" => "application/json" }

      expect(forwarded[:headers]["CONTENT-TYPE"]).to eq("application/json")
      expect(forwarded[:headers]).not_to have_key("CONTENT-LENGTH")
    end
  end

  describe "header pairs" do
    # Every value of a response header, whichever form the Rack version uses for repeats.
    def header_values(name)
      Array(response.headers[name]).flat_map { |v| v.split("\n") }
    end

    it "passes every request header as a pair, Content-Length and raw bytes included" do
      forwarded = nil
      connect_tunnel { |kwargs| forwarded = kwargs; { "status" => 200, "body" => "", "headers" => {} } }

      post "/outpunch/#{service_name}/#{service_path}", params: "",
           headers: { "X-Multi" => "one", "X-Bytes" => "Jos\xE9".b }

      expect(forwarded[:header_pairs]).to include(%w[X-MULTI one], ["X-BYTES", "Jos\xE9".b], %w[CONTENT-LENGTH 0])
    end

    it "writes every response header pair, repeats kept, instead of the map" do
      connect_tunnel do |_kwargs|
        { "status" => 200, "body" => "ok", "headers" => { "set-cookie" => "map=1" },
          "header_pairs" => [%w[set-cookie a=1], %w[x-multi one], %w[set-cookie b=2], %w[x-multi two]] }
      end

      get "/outpunch/#{service_name}/#{service_path}"

      expect([header_values("Set-Cookie"), header_values("X-Multi")]).to eq([%w[a=1 b=2], %w[one two]])
    end

    ["max-age=60", "s-maxage=300", "no-cache, no-store", "no-cache, max-age=0", "public, max-age=60"].each do |sent|
      it "keeps the local service's Cache-Control #{sent.inspect} as sent" do
        connect_tunnel do |_kwargs|
          { "status" => 200, "body" => "ok", "headers" => {}, "header_pairs" => [["cache-control", sent]] }
        end

        get "/outpunch/#{service_name}/#{service_path}"

        expect(response.headers["Cache-Control"]).to eq(sent)
      end
    end

    # Calls the app directly: the request-spec response parses Cache-Control as one string.
    it "writes every Cache-Control line of the local service" do
      connect_tunnel do |_kwargs|
        { "status" => 200, "body" => "ok", "headers" => {},
          "header_pairs" => [%w[cache-control max-age=60], %w[cache-control public]] }
      end

      status, headers, body = Rails.application.call(::Rack::MockRequest.env_for("/outpunch/#{service_name}/x"))
      body.close if body.respond_to?(:close)
      values = headers.select { |key, _| key.casecmp?("cache-control") }.values
                      .flat_map { |value| Array(value).flat_map { |v| v.split("\n") } }

      expect([status, values]).to eq([200, %w[max-age=60 public]])
    end

    it "keeps the local service's Content-Length for a HEAD request" do
      connect_tunnel do |_kwargs|
        { "status" => 200, "body" => "", "headers" => {},
          "header_pairs" => [%w[content-type application/pdf], %w[content-length 52341]] }
      end

      head "/outpunch/#{service_name}/#{service_path}"

      expect([response.status, response.headers["Content-Length"]]).to eq([200, "52341"])
    end

    # Calls the app directly: the request-spec response recomputes Content-Length from the body.
    it "keeps a Content-Length that matches the body and drops one that does not" do
      lengths = %w[2 99].map do |length|
        connect_tunnel do |_kwargs|
          { "status" => 200, "body" => "ok", "headers" => {}, "header_pairs" => [["content-length", length]] }
        end
        _status, headers, body = Rails.application.call(::Rack::MockRequest.env_for("/outpunch/#{service_name}/x"))
        body.close if body.respond_to?(:close)
        headers.find { |key, _| key.casecmp?("content-length") }&.last
      end

      expect(lengths).to eq(["2", nil])
    end

    # Rails removes a 304's Content-Length whatever the controller sets.
    {
      "in the map, with the wrong length"  => ["GET", 200, { "headers" => { "Content-Length" => "99" } }],
      "sent twice with different values"   => ["GET", 200, { "header_pairs" => [%w[content-length 2], %w[content-length 99]] }],
      "sent twice on a HEAD response"      => ["HEAD", 200, { "header_pairs" => [%w[content-length 5], %w[content-length 99]] }],
      "that is no number, on a HEAD"       => ["HEAD", 200, { "header_pairs" => [%w[content-length 5x]] }],
      "on a 304"                           => ["GET", 304, { "header_pairs" => [%w[content-length 52341]] }]
    }.each do |name, (method, status, headers)|
      it "leaves out a Content-Length #{name}" do
        connect_tunnel do |_kwargs|
          { "status" => status, "body" => method == "GET" && status == 200 ? "ok" : "", "headers" => {} }.merge(headers)
        end
        env = ::Rack::MockRequest.env_for("/outpunch/#{service_name}/x", method: method)
        got, sent, body = Rails.application.call(env)
        body.close if body.respond_to?(:close)

        expect([got, sent.find { |key, _| key.casecmp?("content-length") }]).to eq([status, nil])
      end
    end
  end

  # Calls the app directly: the request-spec response gives itself a Content-Type.
  describe "the response's Content-Type" do
    after { OutpunchRails.configuration.hooks = Outpunch::Rack::Hooks }

    # The status and every Content-Type of a response the local service sent with `headers`, after
    # an after_proxy hook running the given block.
    def status_and_type(headers, before: -> {}, &after)
      connect_tunnel { |_kwargs| { "status" => 200, "body" => "ok", "headers" => {} }.merge(headers) }
      hooks = Module.new
      hooks.define_singleton_method(:before_proxy) { |**| before.call }
      hooks.define_singleton_method(:after_proxy) { |result:, **| after&.call(result) }
      OutpunchRails.configuration.hooks = hooks
      status, sent, body = Rails.application.call(::Rack::MockRequest.env_for("/outpunch/#{service_name}/x"))
      body.close if body.respond_to?(:close)
      [status, sent.select { |key, _| key.casecmp?("content-type") }.values]
    end

    {
      "header pairs"              => { "header_pairs" => [%w[x-a 1]] },
      "an empty list of pairs"    => { "header_pairs" => [] },
      "the map of an old client"  => { "headers" => { "x-a" => "1" } }
    }.each do |name, headers|
      it "is absent when the local service sent none in #{name}" do
        expect(status_and_type(headers)).to eq([200, []])
      end
    end

    # ActionController::API gives a body text/plain when it renders; with ActionView's nil format, as
    # in ActionController::Base, the response gets text/html when it is committed.
    it "is absent when the local service sent none and the base controller renders views" do
      allow_any_instance_of(described_class).to receive(:rendered_format).and_return(nil)

      expect(status_and_type({})).to eq([200, []])
    end

    it "is the local service's, as sent" do
      types = [{ "header_pairs" => [%w[content-type application/pdf]] }, { "headers" => { "Content-Type" => "text/csv" } }]

      expect(types.map { |headers| status_and_type(headers) }).to eq([[200, ["application/pdf"]], [200, ["text/csv"]]])
    end

    it "is the one an after_proxy hook set" do
      pairs = status_and_type({ "header_pairs" => [] }) { |result| result[:header_pairs] << %w[content-type text/csv] }
      map = status_and_type({}) { |result| result[:headers]["content-type"] = "text/csv" }

      expect([pairs, map]).to eq([[200, ["text/csv"]], [200, ["text/csv"]]])
    end

    it "is JSON on the controller's own answers" do
      halted = status_and_type({}, before: -> { raise Outpunch::HookHalt.new(402, { error: "no" }) })
      failed = status_and_type({}) { |_result| raise "boom" }

      expect([halted, failed]).to eq([[402, ["application/json; charset=utf-8"]], [502, ["application/json; charset=utf-8"]]])
    end

    it "is the one a host after_action set" do
      host_controller { after_action { response.headers["Content-Type"] = "text/csv" } }

      expect(status_and_type({})).to eq([200, ["text/csv"]])
    end

    # Assigned, since Rails refuses a second render.
    it "is the one of a host's error answer when an after_action raised" do
      host_controller do
        after_action { raise "boom" }
        rescue_from(RuntimeError) do
          self.status = 500
          self.content_type = "application/json"
          self.response_body = '{"error":"host"}'
        end
      end

      expect(status_and_type({})).to eq([500, ["application/json; charset=utf-8"]])
    end

    it "is JSON on the error when the local service's response cannot be rendered" do
      expect(status_and_type({ "status" => Object.new })).to eq([502, ["application/json; charset=utf-8"]])
    end
  end

  describe "base64 response that is not a download" do
    it "keeps the upstream headers and sends no Content-Disposition" do
      connect_tunnel do |_kwargs|
        {
          "status"        => 302,
          "body"          => Base64.strict_encode64("<p>moved</p>"),
          "body_encoding" => "base64",
          "headers"       => {
            "content-type" => "text/html",
            "location"     => "/login",
            "set-cookie"   => "sid=1; Path=/",
            "etag"         => '"abc"'
          }
        }
      end

      get "/outpunch/#{service_name}/#{service_path}"

      expect(response.status).to eq(302)
      expect(response.body).to eq("<p>moved</p>")
      expect(response.headers["Location"]).to eq("/login")
      expect(response.headers["Set-Cookie"]).to include("sid=1")
      expect(response.headers["ETag"]).to eq('"abc"')
      expect(response.headers["Content-Type"]).to include("text/html")
      expect(response.headers["Content-Disposition"]).to be_nil
    end
  end

  describe "binary response handling" do
    it "decodes base64 body" do
      pdf_content = "%PDF-1.4 fake"
      encoded     = Base64.encode64(pdf_content)
      connect_tunnel do |_kwargs|
        {
          "status"        => 200,
          "body"          => encoded,
          "body_encoding" => "base64",
          "headers"       => { "content-type" => "application/pdf" }
        }
      end

      get "/outpunch/#{service_name}/#{service_path}"

      expect(response.status).to eq(200)
      expect(response.body).to eq(pdf_content)
    end

    it "passes content-disposition filename through" do
      encoded = Base64.encode64("data")
      connect_tunnel do |_kwargs|
        {
          "status"        => 200,
          "body"          => encoded,
          "body_encoding" => "base64",
          "headers"       => {
            "content-type"        => "application/pdf",
            "content-disposition" => 'attachment; filename="report.pdf"'
          }
        }
      end

      get "/outpunch/#{service_name}/#{service_path}"

      expect(response.status).to eq(200)
      expect(response.headers["Content-Disposition"]).to include("report.pdf")
    end
  end

  describe "hooks" do
    let(:hook_module) do
      Module.new do
        def self.calls; @calls ||= { before: [], after: [] }; end
        def self.reset!; @calls = { before: [], after: [] }; end

        def self.before_proxy(service_name:, path:, payload:, request:)
          calls[:before] << { path: path, payload: payload }
        end

        def self.after_proxy(service_name:, path:, payload:, result:, request:)
          calls[:after] << { path: path, result: result }
        end
      end
    end

    before do
      connect_tunnel
      OutpunchRails.configuration.hooks = hook_module
      hook_module.reset!
    end

    after { OutpunchRails.configuration.hooks = Outpunch::Rack::Hooks }

    it "calls before_proxy and after_proxy" do
      post "/outpunch/#{service_name}/#{service_path}"

      expect(hook_module.calls[:before].length).to eq(1)
      expect(hook_module.calls[:before].first[:path]).to eq(service_path)
      expect(hook_module.calls[:before].first[:payload]).to include(:request_id, :method, :path, :header_pairs)

      expect(hook_module.calls[:after].length).to eq(1)
      expect(hook_module.calls[:after].first[:result]).to include(:status, :body)
    end
  end

  describe "hooks that edit headers or the URL" do
    after { OutpunchRails.configuration.hooks = Outpunch::Rack::Hooks }

    # Installs hooks whose before_proxy and after_proxy run the given blocks, and returns the
    # kwargs handle_request receives for a `method` request of `target` with `headers`.
    def forwarded_with(before: ->(_payload) {}, after: ->(_result) {}, target: "/outpunch/#{service_name}/a%2Fb?q=1",
                       headers: {}, response: { "status" => 200, "body" => "ok", "headers" => {} }, method: :get)
      forwarded = nil
      connect_tunnel { |kwargs| forwarded = kwargs; response }
      hooks = Module.new
      hooks.define_singleton_method(:before_proxy) { |payload:, **| before.call(payload) }
      hooks.define_singleton_method(:after_proxy) { |result:, **| after.call(result) }
      OutpunchRails.configuration.hooks = hooks
      public_send(method, target, headers: headers)
      forwarded
    end

    it "keeps a header a before_proxy hook adds when the caller names it in Connection" do
      forwarded = forwarded_with(
        headers: { "Connection" => "x-user-id", "X-User-Id" => "forged" },
        before: lambda do |payload|
          payload[:header_pairs].reject! { |name, _| name.casecmp?("x-user-id") }
          payload[:header_pairs] << %w[X-User-Id 42]
        end
      )

      names = forwarded[:header_pairs].map { |name, _| name.downcase }
      expect([names.include?("connection"), forwarded[:header_pairs].select { |n, _| n.casecmp?("x-user-id") }])
        .to eq([false, [%w[X-User-Id 42]]])
    end

    it "sends no header pairs when a before_proxy hook changed only the header map" do
      forwarded = forwarded_with(
        headers: { "X-User-Id" => "forged" },
        before: ->(payload) { payload[:headers].delete("X-USER-ID") }
      )

      expect([forwarded[:header_pairs], forwarded[:headers].key?("X-USER-ID")]).to eq([nil, false])
    end

    it "keeps the header pairs when a before_proxy hook changed them too" do
      forwarded = forwarded_with(
        headers: { "X-User-Id" => "forged" },
        before: lambda do |payload|
          payload[:headers].delete("X-USER-ID")
          payload[:header_pairs].reject! { |name, _| name.casecmp?("x-user-id") }
        end
      )

      expect(forwarded[:header_pairs]).to be_an(Array).and(satisfy { |pairs| pairs.none? { |n, _| n == "X-USER-ID" } })
    end

    it "sends no raw path or query when a before_proxy hook changed only the decoded ones" do
      results = [->(p) { p[:path] = "other" }, ->(p) { p[:query] = { "q" => "2" } }].map do |edit|
        forwarded = forwarded_with(before: edit)
        [forwarded[:raw_path], forwarded[:raw_query]]
      end

      expect(results).to eq([[nil, nil], [nil, nil]])
    end

    it "keeps the raw path and query when a before_proxy hook changed none of the URL fields" do
      forwarded = forwarded_with(before: ->(p) { p[:body] = "x" })

      expect([forwarded[:raw_path], forwarded[:raw_query]]).to eq(["a%2Fb", "q=1"])
    end

    it "writes a Content-Length an after_proxy hook set as an Integer on a HEAD response" do
      forwarded_with(
        method: :head,
        response: { "status" => 200, "body" => "", "headers" => {}, "header_pairs" => [] },
        after: ->(result) { result[:header_pairs] << ["content-length", 52_341] }
      )

      expect([response.status, response.headers["Content-Length"]]).to eq([200, "52341"])
    end

    it "writes the header map when an after_proxy hook changed only the map" do
      forwarded_with(
        response: { "status" => 200, "body" => "ok", "headers" => { "x-secret" => "1", "x-kept" => "1" },
                    "header_pairs" => [%w[x-secret 1], %w[x-kept 1]] },
        after: ->(result) { result[:headers].delete("x-secret") }
      )

      expect([response.headers["X-Secret"], response.headers["X-Kept"]]).to eq([nil, "1"])
    end
  end

  describe "a before_proxy hook that raises HookHalt" do
    before { connect_tunnel }
    after  { OutpunchRails.configuration.hooks = Outpunch::Rack::Hooks }

    it "short-circuits with the hook's status + body and never forwards upstream" do
      OutpunchRails.configuration.hooks = Module.new do
        def self.before_proxy(service_name:, path:, payload:, request:)
          raise Outpunch::HookHalt.new(402, { error: "payment required" })
        end

        def self.after_proxy(**); end
      end

      get "/outpunch/#{service_name}/#{service_path}"

      expect(response.status).to eq(402)
      expect(JSON.parse(response.body)).to eq("error" => "payment required")
      expect(OutpunchRails).not_to have_received(:handle_request) # upstream never reached
    end

    it "preserves catch-all precedence: a plain StandardError from a hook still yields 502" do
      OutpunchRails.configuration.hooks = Module.new do
        def self.before_proxy(service_name:, path:, payload:, request:)
          raise StandardError, "hook boom"
        end

        def self.after_proxy(**); end
      end

      get "/outpunch/#{service_name}/#{service_path}"

      expect(response.status).to eq(502)
      expect(JSON.parse(response.body)).to eq("error" => "Tunnel request failed")
    end
  end
end
