# frozen_string_literal: true

require "spec_helper"
require "json"
require "timeout"

RSpec.describe Outpunch::Server do
  let(:server) { described_class.new("test-secret", 5.0, nil) }

  def authed_connection(service)
    conn = server.create_connection
    runner = Thread.new { conn.run }
    conn.push_message(JSON.generate(type: "auth", token: "test-secret", service: service))
    expect(JSON.parse(conn.next_outgoing)["type"]).to eq("auth_ok")
    [conn, runner]
  end

  def request(service, srv = server)
    srv.handle_request(service, "GET", "api/test", { "q" => "1" }, { "x-h" => "v" }, nil)
  end

  it "is not connected before a client authenticates" do
    expect(server.connected?("svc")).to be false
  end

  it "raises NotConnectedError when no client is connected" do
    expect { request("svc") }.to raise_error(Outpunch::NotConnectedError, /not connected/)
  end

  it "relays a request to the client and returns its response" do
    conn, runner = authed_connection("svc")
    expect(server.connected?("svc")).to be true

    client = Thread.new do
      req = JSON.parse(conn.next_outgoing)
      conn.push_message(JSON.generate(type: "response", request_id: req["request_id"],
                                      status: 201, headers: { "a" => "b" }, body: "hi"))
      req
    end

    result = request("svc")
    sent = client.value

    expect(sent).to include("method" => "GET", "path" => "api/test",
                            "query" => { "q" => "1" }, "headers" => { "x-h" => "v" })
    expect(result).to include("status" => 201, "headers" => { "a" => "b" }, "body" => "hi")
  ensure
    conn&.close
    runner&.join
  end

  it "relays header pairs both ways, with repeats, case and raw bytes kept" do
    conn, runner = authed_connection("svc")
    client = Thread.new do
      req = JSON.parse(conn.next_outgoing)
      conn.push_message(JSON.generate(type: "response", request_id: req["request_id"], status: 200,
                                      header_pairs: [%w[set-cookie a=1], %w[set-cookie b=2],
                                                     ["x-bytes", "Sm9z6Q==", "base64"]]))
      req
    end

    result = server.handle_request("svc", "GET", "x", {}, {}, nil, nil, nil,
                                   [%w[Cookie a=1], %w[cookie b=2], ["X-Bytes", "Jos\xE9".b]])
    sent = client.value

    expect(sent["header_pairs"]).to eq([%w[Cookie a=1], %w[cookie b=2], ["X-Bytes", "Sm9z6Q==", "base64"]])
    expect(result["header_pairs"]).to eq([%w[set-cookie a=1], %w[set-cookie b=2], ["x-bytes", "Jos\xE9".b]])
  ensure
    conn&.close
    runner&.join
  end

  it "keeps an empty pair list apart from none, both ways" do
    conn, runner = authed_connection("svc")
    client = Thread.new do
      2.times.map do |i|
        req = JSON.parse(conn.next_outgoing)
        extra = i.zero? ? { header_pairs: [] } : {}
        conn.push_message(JSON.generate(type: "response", request_id: req["request_id"], status: 200, **extra))
        req
      end
    end

    empty = server.handle_request("svc", "GET", "x", {}, {}, nil, nil, nil, [])
    none = server.handle_request("svc", "GET", "x", {}, {}, nil, nil, nil, nil)
    sent = client.value

    expect(sent.map { |req| req.fetch("header_pairs", :absent) }).to eq([[], :absent])
    expect([empty["header_pairs"], none["header_pairs"]]).to eq([[], nil])
  ensure
    conn&.close
    runner&.join
  end

  def sent_body(body)
    conn, runner = authed_connection("svc")
    client = Thread.new do
      req = JSON.parse(conn.next_outgoing)
      conn.push_message(JSON.generate(type: "response", request_id: req["request_id"], status: 200))
      req
    end
    server.handle_request("svc", "POST", "upload", {}, {}, body)
    client.value.slice("body", "body_encoding")
  ensure
    conn&.close
    runner&.join
  end

  it "sends a non-UTF-8 body as base64" do
    expect(sent_body("\xFF\xFE\x00".b)).to eq("body" => "//4A", "body_encoding" => "base64")
  end

  it "sends a UTF-8 body as text, with no body_encoding" do
    expect(sent_body("héllo")).to eq("body" => "héllo")
  end

  it "raises a Timeout::Error subclass when the client does not answer" do
    fast = described_class.new("test-secret", 0.1, nil)
    conn = fast.create_connection
    runner = Thread.new { conn.run }
    conn.push_message(JSON.generate(type: "auth", token: "test-secret", service: "svc"))
    conn.next_outgoing

    expect { request("svc", fast) }.to raise_error(Timeout::Error)
  ensure
    conn&.close
    runner&.join
  end

  # F5 in spec/FINDINGS.md.
  it "does not hand out a request whose caller already timed out" do
    fast = described_class.new("test-secret", 0.1, nil)
    conn = fast.create_connection
    runner = Thread.new { conn.run }
    conn.push_message(JSON.generate(type: "auth", token: "test-secret", service: "svc"))
    conn.next_outgoing

    expect { request("svc", fast) }.to raise_error(Timeout::Error)
    reader = Thread.new { conn.next_outgoing }
    expect(reader.join(0.5)).to be_nil
    conn.close
    expect(reader.value).to be_nil
  ensure
    conn&.close
    runner&.join
  end

  # F7 in spec/FINDINGS.md: the binding does not own the socket, so it detects a consumer that
  # stopped calling next_outgoing instead of a stuck write.
  it "closes the connection when a message waits for next_outgoing longer than the request timeout" do
    fast = described_class.new("test-secret", 0.2, nil)
    conn = fast.create_connection
    runner = Thread.new { conn.run }
    conn.push_message(JSON.generate(type: "auth", token: "test-secret", service: "svc"))
    conn.next_outgoing

    expect { request("svc", fast) }.to raise_error(Timeout::Error)
    sleep 0.1
    expect { request("svc", fast) }.to raise_error(Outpunch::TunnelError)
    expect(runner.join(1)).not_to be_nil
    expect(fast.connected?("svc")).to be false
  ensure
    conn&.close
    runner&.join
  end

  it "keeps the connection of a consumer that takes each message within the timeout" do
    fast = described_class.new("test-secret", 0.2, nil)
    conn = fast.create_connection
    runner = Thread.new { conn.run }
    conn.push_message(JSON.generate(type: "auth", token: "test-secret", service: "svc"))
    conn.next_outgoing
    client = Thread.new do
      3.times do
        req = JSON.parse(conn.next_outgoing)
        conn.push_message(JSON.generate(type: "response", request_id: req["request_id"],
                                        status: 200, headers: {}, body: "ok"))
      end
    end

    3.times do
      expect(request("svc", fast)).to include("status" => 200)
      sleep 0.3
    end
    client.join
    expect(fast.connected?("svc")).to be true
  ensure
    conn&.close
    runner&.join
  end

  it "rejects a bad token and ends the connection" do
    conn = server.create_connection
    runner = Thread.new { conn.run }
    conn.push_message(JSON.generate(type: "auth", token: "wrong", service: "svc"))

    expect(JSON.parse(conn.next_outgoing)["type"]).to eq("auth_error")
    expect(runner.join(1)).not_to be_nil
    expect(conn.next_outgoing).to be_nil
  end

  it "lets other Ruby threads run while a request is waiting" do
    conn, runner = authed_connection("svc")
    waiting = Thread.new do
      request("svc")
    rescue StandardError
      nil
    end

    ticks = 0
    5.times do
      sleep 0.01
      ticks += 1
    end

    expect(ticks).to eq(5)
    waiting.kill
    waiting.join
  ensure
    conn&.close
    runner&.join
  end

  it "can be interrupted by Timeout while waiting on a response" do
    conn, runner = authed_connection("svc")

    started = Process.clock_gettime(Process::CLOCK_MONOTONIC)
    expect { Timeout.timeout(0.2) { request("svc") } }.to raise_error(Timeout::Error)
    elapsed = Process.clock_gettime(Process::CLOCK_MONOTONIC) - started

    expect(elapsed).to be < 1
  ensure
    conn&.close
    runner&.join
  end

  it "can kill a thread blocked in next_outgoing" do
    conn = server.create_connection
    reader = Thread.new { conn.next_outgoing }
    sleep 0.05

    reader.kill
    expect(reader.join(1)).not_to be_nil
  end

  it "closes the connection when the thread running it is killed" do
    _conn, runner = authed_connection("svc")

    runner.kill
    expect(runner.join(1)).not_to be_nil
    expect(server.connected?("svc")).to be false
  end
end
