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

  # A logger that hands each line to the test as it is written, so a test can wait for the
  # background thread's delivery itself.
  class HandOffLogger
    attr_accessor :level

    def initialize(level = Logger::INFO)
      @level = level
      @lines = Thread::Queue.new
    end

    def add(severity, message)
      @lines << "#{Logger::SEV_LABEL[severity]} #{message}"
    end

    # The next line written, or nil if none arrives within `timeout` seconds. Polls: on Ruby 3.1,
    # Queue#pop(timeout:) is pop(non_block = true) and raises at once when the queue is empty.
    def next_line(timeout = 5)
      deadline = Process.clock_gettime(Process::CLOCK_MONOTONIC) + timeout
      loop do
        return @lines.pop(true)
      rescue ThreadError
        return nil if Process.clock_gettime(Process::CLOCK_MONOTONIC) >= deadline

        sleep 0.01
      end
    end
  end

  it "returns to stderr at log_level when the logger is unset" do
    logger.level = Logger::WARN
    Outpunch.logger = logger
    Outpunch.logger = nil

    expect { Outpunch.log(:info, "outpunch_rack", "after unset") }
      .to output(/ INFO outpunch_rack: after unset\n\z/).to_stderr
  end

  it "prints fatal and unknown events to stderr when no logger is set" do
    expect do
      Outpunch.log(:fatal, "outpunch_rack", "fatal event")
      Outpunch.log(:unknown, "outpunch_rack", "unknown event")
    end.to output(/ FATAL outpunch_rack: fatal event\n.* ANY outpunch_rack: unknown event\n\z/)
      .to_stderr
  end

  it "writes Ruby-side events on the calling thread, keeping its log tags" do
    Outpunch.logger = logger
    writer = nil
    logger.define_singleton_method(:add) { |*| writer = Thread.current }
    Outpunch.log(:warn, "outpunch_rails", "request failed", service: "svc")

    expect(writer).to equal(Thread.current)
  end

  describe "delivery by the background thread (no flush_log)" do
    let(:hand_off) { HandOffLogger.new }

    it "writes events to the logger as they are queued, not at the next poll" do
      # A drain thread left by an earlier example ends within one poll once the logger is unset;
      # the fresh one started below then waits an hour between polls, so only the queue's wake-up
      # can deliver within next_line's limit.
      Outpunch.logger = nil
      Outpunch.instance_variable_get(:@log_drain)&.join(2)
      stub_const("Outpunch::LOG_POLL_S", 3600.0)
      Outpunch.logger = hand_off
      conn, runner, = auth("log-secret")

      expect(hand_off.next_line).to match(/\AINFO outpunch::server: client authenticated conn=\d+ service=svc\z/)
    ensure
      conn&.close
      runner&.join
    end

    it "applies a change of the logger's level before writing the next batch" do
      hand_off.level = Logger::WARN
      Outpunch.logger = hand_off
      hand_off.level = Logger::INFO
      _, runner, = auth("wrong")
      runner.join
      expect(hand_off.next_line).to match(/\AWARN outpunch::server: auth rejected/)

      conn, runner, = auth("log-secret")
      expect(hand_off.next_line).to match(/\AINFO outpunch::server: client authenticated/)
    ensure
      conn&.close
      runner&.join
    end

    it "accepts a level given as a name, as semantic_logger's is" do
      hand_off.level = :warn
      Outpunch.logger = hand_off
      conn, runner, = auth("log-secret")
      _, rejected, = auth("wrong")
      rejected.join

      expect(hand_off.next_line).to match(/\AWARN outpunch::server: auth rejected/)
    ensure
      conn&.close
      runner&.join
    end

    it "keeps delivering after the logger raises" do
      calls = 0
      flaky = HandOffLogger.new
      flaky.define_singleton_method(:add) do |severity, message|
        calls += 1
        raise IOError, "disk full" if calls == 1

        super(severity, message)
      end
      Outpunch.logger = flaky
      expect do
        _, runner, = auth("wrong")
        runner.join
        conn, runner, = auth("log-secret")
        expect(flaky.next_line).to match(/client authenticated/)
        conn.close
        runner.join
      end.to output(/outpunch: logger raised IOError: disk full/).to_stderr_from_any_process
    end

    it "keeps delivering when reading the logger's level raises" do
      broken = HandOffLogger.new
      broken.define_singleton_method(:level) { raise NoMethodError, "no level" }
      Outpunch.logger = broken
      conn, runner, = auth("log-secret")

      expect(broken.next_line).to match(/client authenticated/)
    ensure
      conn&.close
      runner&.join
    end
  end

  # Puma's cluster mode forks with Kernel#fork.
  it "keeps logging in a forked child, through a new background thread" do
    reader, writer = IO.pipe
    hand_off = HandOffLogger.new
    Outpunch.logger = hand_off
    pid = fork do
      reader.close
      config = Outpunch::ClientConfig.new("ws://127.0.0.1:1/ws", "secret", "forked", nil, nil, nil)
      begin
        Outpunch.run_connection(config)
      rescue RuntimeError
        nil
      end
      writer.puts(hand_off.next_line.inspect)
      writer.close
      exit!(0)
    end
    writer.close
    Process.wait(pid)

    expect(reader.read).to include("INFO outpunch_client: connecting server=ws://127.0.0.1:1/ws service=forked")
  ensure
    reader&.close
  end
end
