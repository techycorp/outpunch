# frozen_string_literal: true

require "spec_helper"

RSpec.describe Outpunch::Rack::Server do
  let(:secret) { "test-secret-123" }
  let(:server) { described_class.new(secret: secret, timeout: 1) }
  let(:service_name) { "testservice" }

  describe ".new" do
    it "rejects a missing secret" do
      expect { described_class.new(secret: nil) }.to raise_error(ArgumentError, /secret/)
    end

    it "rejects an empty secret" do
      expect { described_class.new(secret: "") }.to raise_error(ArgumentError, /secret/)
    end
  end

  describe "#connected?" do
    it "starts disconnected" do
      expect(server.connected?(service_name)).to be false
    end
  end

  describe "#handle_request" do
    it "raises a RuntimeError when service not connected" do
      expect {
        server.handle_request(service: service_name, method: "GET", path: "test",
                              query: {}, headers: {}, body: "")
      }.to raise_error(RuntimeError, /not connected/)
    end
  end

  describe "#success_response" do
    it "builds response with defaults" do
      result = server.success_response({})
      expect(result[:status]).to eq(200)
      expect(result[:body]).to be_nil
      expect(result[:headers]).to eq({})
    end

    it "normalizes header keys to lowercase" do
      result = server.success_response(
        "status" => 200,
        "headers" => { "Content-Type" => "application/pdf" }
      )
      expect(result[:headers]).to have_key("content-type")
      expect(result[:headers]).not_to have_key("Content-Type")
    end

    it "passes the header pairs on as they are, an empty list as empty, nil when the client sent none" do
      pairs = [%w[set-cookie a=1], %w[set-cookie b=2], ["x-bytes", "Jos\xE9".b]]

      expect([server.success_response("header_pairs" => pairs)[:header_pairs],
              server.success_response("header_pairs" => [])[:header_pairs],
              server.success_response("header_pairs" => nil)[:header_pairs]]).to eq([pairs, [], nil])
    end

    it "decodes base64 body" do
      original = "Hello, World!"
      encoded = Base64.encode64(original)

      result = server.success_response(
        "status" => 200,
        "body" => encoded,
        "body_encoding" => "base64"
      )

      expect(result[:body]).to eq(original)
      expect(result[:body].encoding.name).to eq("ASCII-8BIT")
    end
  end

  describe "#error_response" do
    it "builds JSON error body" do
      result = server.error_response(502, "Gateway Error")
      expect(result[:status]).to eq(502)
      expect(JSON.parse(result[:body])).to eq({ "error" => "Gateway Error" })
      expect(result[:headers]["Content-Type"]).to eq("application/json")
    end
  end

  describe "#extract_proxy_headers" do
    it "forwards the Content-Type Rack keeps outside the HTTP_ keys" do
      rack_env = ::Rack::MockRequest.env_for(
        "/outpunch/svc/x", method: "POST", input: "{}",
        "CONTENT_TYPE" => "application/json", "HTTP_ACCEPT" => "text/html"
      )

      result = server.extract_proxy_headers(rack_env)

      expect(result["CONTENT-TYPE"]).to eq("application/json")
      expect(result["ACCEPT"]).to eq("text/html")
      expect(result).not_to have_key("CONTENT-LENGTH")
    end

    it "extracts and transforms HTTP_ headers" do
      headers = {
        "HTTP_AUTHORIZATION" => "Bearer token",
        "HTTP_HOST"          => "example.com",
        "HTTP_CONNECTION"    => "keep-alive",
        "HTTP_UPGRADE"       => "websocket",
        "HTTP_TRANSFER_ENCODING" => "chunked",
        "OTHER"              => "ignored"
      }

      result = server.extract_proxy_headers(headers)

      expect(result).to eq(
        "AUTHORIZATION" => "Bearer token",
      )
    end
  end

  describe "#extract_proxy_header_pairs" do
    it "lists every header in the env's order, Content-Type and Content-Length included, values as they are" do
      env = {
        "HTTP_HOST" => "example.com",
        "CONTENT_TYPE" => "text/plain",
        "HTTP_COOKIE" => "a=1, b=2",
        "CONTENT_LENGTH" => "0",
        "HTTP_X_BYTES" => "Jos\xE9".b,
        "HTTP_VERSION" => "HTTP/1.1",
        "rack.input" => StringIO.new
      }

      expect(server.extract_proxy_header_pairs(env)).to eq(
        [%w[HOST example.com], %w[CONTENT-TYPE text/plain], ["COOKIE", "a=1, b=2"], %w[CONTENT-LENGTH 0],
         ["X-BYTES", "Jos\xE9".b]]
      )
    end

    it "leaves out the caller's Connection header and every header it names, whatever the case" do
      env = { "HTTP_CONNECTION" => "X-User-Id, keep-alive,x_role", "HTTP_X_USER_ID" => "forged",
              "HTTP_KEEP_ALIVE" => "timeout=5", "HTTP_X_ROLE" => "admin", "HTTP_X_KEPT" => "1" }

      expect(server.extract_proxy_header_pairs(env)).to eq([%w[X-KEPT 1]])
    end
  end
end
