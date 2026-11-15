# frozen_string_literal: true

require "spec_helper"
require "json"
require "logger"
require "stringio"

RSpec.describe "Outpunch logging" do
  let(:io) { StringIO.new }
  let(:logger) { Logger.new(io).tap { |l| l.formatter = proc { |sev, _, _, msg| "#{sev} #{msg}\n" } } }
  let(:server) { Outpunch::Server.new("log-secret", 5.0, nil) }

  after { Outpunch.logger = nil }

  def auth(token, service = "svc")
    conn = server.create_connection
    runner = Thread.new { conn.run }
    conn.push_message(JSON.generate(type: "auth", token: token, service: service))
    reply = JSON.parse(conn.next_outgoing)
    [conn, runner, reply]
  end

  def lines
    Outpunch.flush_log
    io.string.lines(chomp: true)
  end

  it "sends the server's lifecycle events to the logger, with the target in the line" do
    Outpunch.logger = logger
    conn, runner, reply = auth("log-secret")
    expect(reply["type"]).to eq("auth_ok")
    conn.close
    runner.join

    expect(lines).to include(
      a_string_matching(/\AINFO outpunch::server: client authenticated conn=\d+ service=svc\z/),
      a_string_matching(/\AINFO outpunch::server: service registered service=svc conn=\d+\z/),
      a_string_matching(/\AINFO outpunch::server: connection closed conn=\d+ service=svc reason=closed failed=0 duration_s=\d+\z/)
    )
  end

  it "emits only events at or above the logger's level" do
    logger.level = Logger::WARN
    Outpunch.logger = logger
    _, runner, reply = auth("wrong")
    runner.join
    expect(reply["type"]).to eq("auth_error")

    expect(lines).to include(a_string_matching(/\AWARN outpunch::server: auth rejected conn=\d+ reason=invalid_token\z/))
    expect(lines.grep(/\AINFO/)).to be_empty
  end

  it "follows a level change on the logger" do
    logger.level = Logger::WARN
    Outpunch.logger = logger
    logger.level = Logger::INFO
    Outpunch.logger = logger
    conn, runner, = auth("log-secret")
    conn.close
    runner.join

    expect(lines).to include(a_string_matching(/client authenticated/))
  end

  it "never logs the secret" do
    logger.level = Logger::DEBUG
    Outpunch.logger = logger
    conn, runner, = auth("log-secret")
    conn.close
    runner.join
    _, runner, = auth("log-secret-but-wrong")
    runner.join

    expect(lines).not_to be_empty
    expect(io.string).not_to include("log-secret")
  end

  it "routes Ruby-side events to the same logger" do
    logger.level = Logger::INFO
    Outpunch.logger = logger
    Outpunch.log(:warn, "outpunch_rack", "client stopped reading; closing connection",
                 conn: 3, service: "svc", wait_s: 25)
    Outpunch.log(:debug, "outpunch_rack", "websocket error", conn: 3, error: "bad frame")

    expect(lines).to eq(["WARN outpunch_rack: client stopped reading; closing connection conn=3 service=svc wait_s=25"])
  end

  it "quotes free text in Ruby-side events" do
    logger.level = Logger::DEBUG
    Outpunch.logger = logger
    Outpunch.log(:debug, "outpunch_rack", "websocket error", error: "bad frame")
    expect(lines).to eq(['DEBUG outpunch_rack: websocket error error="bad frame"'])
  end

  it "keeps logging in a forked child" do
    reader, writer = IO.pipe
    Outpunch.logger = Logger.new(writer).tap { |l| l.formatter = proc { |_, _, _, msg| "#{msg}\n" } }
    pid = fork do
      reader.close
      config = Outpunch::ClientConfig.new("ws://127.0.0.1:1/ws", "secret", "forked", nil, nil, nil)
      begin
        Outpunch.run_connection(config)
      rescue RuntimeError
        nil
      end
      Outpunch.flush_log
      writer.puts("drain alive: #{Outpunch.instance_variable_get(:@log_drain)&.alive?}")
      writer.close
      exit!(0)
    end
    writer.close
    Process.wait(pid)
    out = reader.read

    expect(out).to include("outpunch_client: connecting server=ws://127.0.0.1:1/ws service=forked")
    expect(out).to include("drain alive: true")
  ensure
    reader&.close
  end
end
