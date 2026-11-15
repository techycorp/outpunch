# frozen_string_literal: true

# Where outpunch's log events go (docs/logging.md). Without a logger they print to stderr at
# info. `Outpunch.logger = logger` sends them to that logger instead; its level decides what
# outpunch emits, re-read at least once a second.
module Outpunch
  # Severities, as Ruby's Logger numbers them (Logger itself is not required: from Ruby 3.5 it
  # is no longer a default gem).
  SEVERITIES = { debug: 0, info: 1, warn: 2, error: 3 }.freeze
  LEVEL_NAMES = %w[DEBUG INFO WARN ERROR].freeze
  # How long the drain thread waits for events before re-reading the logger's level.
  LOG_POLL_S = 1.0

  @logger = nil
  @log_level = SEVERITIES[:info]
  @log_drain = nil
  @log_lock = Mutex.new

  module ForkHook
    def _fork
      pid = super
      Outpunch.send(:after_fork_in_child) if pid.zero?
      pid
    end
  end
  Process.singleton_class.prepend(ForkHook)

  class << self
    attr_reader :logger

    # Sends outpunch's events to `logger` (a Logger, Rails.logger or anything with #add and
    # #level). nil returns to stderr.
    def logger=(logger)
      @log_lock.synchronize do
        previous = @logger
        @logger = logger
        apply_level(logger ? logger_level(logger) : @log_level)
        _log_to_queue(!logger.nil?)
        flush_to(previous) if previous && logger.nil?
        start_log_drain if logger
      end
    end

    # The lowest severity printed to stderr when no logger is set (1, Logger::INFO, by default).
    def log_level=(severity)
      @log_level = severity
      apply_level(severity) unless @logger
    end

    # Writes every queued event to the logger now, on the calling thread. Events are otherwise
    # written by a background thread; call this before exit, or in tests.
    def flush_log
      @log_lock.synchronize { flush_to(@logger) if @logger }
    end

    # An event from Ruby code, in the same format as the native ones.
    def log(level, target, message, **fields)
      severity = SEVERITIES.fetch(level)
      text = ([message] + fields.map { |k, v| "#{k}=#{format_value(v)}" }).join(" ")
      if (logger = @logger)
        logger.add(severity, "#{target}: #{text}")
      elsif severity >= @log_level
        $stderr.puts "#{time_of_day} #{LEVEL_NAMES.fetch(severity).rjust(5)} #{target}: #{text}"
      end
    end

    private

    def start_log_drain
      return if @log_drain&.alive?

      @log_drain = Thread.new do
        Thread.current.name = "outpunch-log"
        while (logger = @logger)
          sync_level(logger)
          next unless _wait_for_log_records(LOG_POLL_S)

          @log_lock.synchronize { flush_to(@logger || logger) }
        end
      end
    end

    def flush_to(logger)
      write(logger, _take_log_records)
    end

    def write(logger, records)
      records.each { |severity, line| logger.add(severity, line) }
    rescue StandardError => e
      warn "outpunch: logger raised #{e.class}: #{e.message}"
    end

    def sync_level(logger)
      level = logger_level(logger)
      apply_level(level) unless level == @applied_level
    end

    def apply_level(severity)
      @applied_level = severity
      self._log_level = severity
    end

    def logger_level(logger)
      logger.respond_to?(:level) ? logger.level : SEVERITIES[:info]
    end

    def after_fork_in_child
      _reset_log_queue
      @log_lock = Mutex.new
      @log_drain = nil
      start_log_drain if @logger
    end

    def format_value(value)
      text = value.to_s
      value.is_a?(String) && text !~ /\A[\w.:\/-]+\z/ ? text.inspect : text
    end

    def time_of_day
      Time.now.utc.strftime("%H:%M:%S.%6NZ")
    end
  end
end
