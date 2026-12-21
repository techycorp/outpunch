# frozen_string_literal: true

# Where outpunch's log events go (docs/logging.md). Without a logger they print to stderr at
# info. `Outpunch.logger = logger` sends them to that logger instead, written by a background
# thread; the logger's level decides what outpunch emits, re-read before each batch and at least
# once a second.
module Outpunch
  # Severities, as Ruby's Logger numbers them (Logger itself is not required: from Ruby 3.5 it
  # is no longer a default gem).
  SEVERITIES = { debug: 0, info: 1, warn: 2, error: 3, fatal: 4, unknown: 5 }.freeze
  LEVEL_NAMES = %w[DEBUG INFO WARN ERROR FATAL ANY].freeze
  # How long the drain thread waits for events before re-reading the logger's level.
  LOG_POLL_S = 1.0

  @logger = nil
  @log_level = SEVERITIES[:info]
  @applied_level = @log_level
  @log_drain = nil
  @log_lock = Mutex.new

  # Relies on Kernel#fork and Process.fork calling Process._fork, 0 in the child
  # (https://docs.ruby-lang.org/en/3.3/Process.html#method-c-_fork); the fork spec in
  # spec/integration/logging_spec.rb checks Kernel#fork, which Puma's cluster mode uses.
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

    # Sends outpunch's events to `logger` (a Logger, Rails.logger or anything with #add; #level
    # may be an Integer severity or a name such as :info). nil returns to stderr.
    def logger=(logger)
      level = logger ? logger_level(logger) : @log_level
      @log_lock.synchronize do
        previous = @logger
        @logger = logger
        _log_to_queue(!logger.nil?)
        write(previous, _take_log_records) if previous && logger.nil?
        apply_level(level)
        start_log_drain if logger
      end
    end

    # The lowest severity printed to stderr when no logger is set (1, Logger::INFO, by default).
    def log_level=(severity)
      @log_level = severity_of(severity)
      apply_level(@log_level) unless @logger
    end

    # Writes every queued event to the logger now, on the calling thread. Events are otherwise
    # written by a background thread; call this before exit, or in tests.
    def flush_log
      @log_lock.synchronize { flush_to(@logger) if @logger }
    end

    # An event from Ruby code, in the same format as the native ones. Written on the calling
    # thread, so it carries that thread's log tags (Rails' request id); its order relative to
    # native events, which the background thread writes, is not kept.
    def log(level, target, message, **fields)
      severity = SEVERITIES.fetch(level)
      return if severity < @applied_level

      text = ([message] + fields.map { |k, v| "#{k}=#{format_value(v)}" }).join(" ")
      if (logger = @logger)
        logger.add(severity, "#{target}: #{text}")
      else
        $stderr.write("#{time_of_day} #{LEVEL_NAMES.fetch(severity).rjust(5)} #{target}: #{text}\n")
      end
    end

    private

    # Runs until the logger is unset. An error from the logger is reported to stderr and the
    # thread carries on: if it died, events would pile up and be dropped unseen.
    def start_log_drain
      return if @log_drain&.alive?

      @log_drain = Thread.new do
        Thread.current.name = "outpunch-log"
        while (logger = @logger)
          begin
            sync_level(logger)
            next unless _wait_for_log_records(LOG_POLL_S)

            @log_lock.synchronize { flush_to(@logger) if @logger }
          rescue StandardError => e
            report(e)
            sleep LOG_POLL_S
          end
        end
      end
    end

    # The level is synced before writing, so once a batch has reached the logger, a level
    # change made before it is in effect.
    def flush_to(logger)
      sync_level(logger)
      write(logger, _take_log_records)
    end

    def write(logger, records)
      records.each do |severity, line|
        logger.add(severity, line)
      rescue StandardError => e
        report(e)
      end
    end

    def report(error)
      $stderr.write("outpunch: logger raised #{error.class}: #{error.message}\n")
    end

    def sync_level(logger)
      level = logger_level(logger)
      apply_level(level) unless level == @applied_level
    end

    def apply_level(severity)
      self._log_level = severity
      @applied_level = severity
    end

    # The logger's level as a severity number; info if it has none or it can't be read.
    def logger_level(logger)
      severity_of(logger.respond_to?(:level) ? logger.level : nil)
    rescue StandardError
      SEVERITIES[:info]
    end

    def severity_of(level)
      case level
      when Integer then level
      when Symbol, String then SEVERITIES.fetch(level.to_s.downcase.to_sym, SEVERITIES[:info])
      else SEVERITIES[:info]
      end
    end

    def after_fork_in_child
      _reset_log_queue
      @log_lock = Mutex.new
      @log_drain = nil
      start_log_drain if @logger
    end

    def format_value(value)
      text = value.to_s
      value.is_a?(String) && text !~ %r{\A[\w.:/-]+\z} ? text.inspect : text
    end

    def time_of_day
      Time.now.utc.strftime("%H:%M:%S.%6NZ")
    end
  end
end
