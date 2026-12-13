# frozen_string_literal: true

require "spec_helper"
require "fileutils"
require "rbconfig"
require "tmpdir"

# Facts about Ruby's C API for calls made without the GVL, observed on the running Ruby through a
# small C probe (spec/claims/support/gvl_probe.c), not through the outpunch binding. They are not
# tests of our code: when one fails, Ruby changed or we misunderstood it. The real value compiles
# the probe, so the real tier needs a C compiler; the fast tier runs canned observations only.
#
# What depends on them: without_gvl and call_without_gvl in ext/outpunch/src/gvl.rs (retry when the
# function did not run, cancel through the unblocking function, then rb_thread_check_ints) and the
# model of them in spec/RubyGvl.tla (assumptions A1-A3).
#
# One subject, ruby:c-api: the real value is the compiled probe (RealProbe); every stand-in is a
# canned set of observations (Canned), because the running Ruby can't be made to misbehave.
module RubyGvlClaims
  LIMIT = 30
  LIMIT_MS = LIMIT * 1000

  # C23: what calls made with an interrupt pending at entry did. `nothing_pending_ran`, the call
  # with nothing pending ran its function; `wakeup_ran`, the call after rb_thread_wakeup ran it;
  # `no_raise_ran`, the same two-call path run once with no Thread#raise ran its second call's
  # function (the positive control for `raise_ran`); `first_returned`, the blocking call during
  # which Thread#raise was called returned; `raise_ran` and `raise_returned`, the next call, made
  # with that exception pending, ran its function and returned; `raised`, what the thread ended with.
  Pending = Struct.new(:nothing_pending_ran, :wakeup_ran, :no_raise_ran, :first_returned, :raise_ran,
                       :raise_returned, :raised, keyword_init: true)

  # C24: whether a call after holding the GVL ran its function, with no other thread and with a
  # rival waiting for the GVL.
  Held = Struct.new(:alone_ran, :with_rival_ran, keyword_init: true)

  # C25, C26: a call blocked without the GVL, interrupted. `unblocked`, its unblocking function was
  # called; `func_returned`, the function returned; `call_returned`, rb_thread_call_without_gvl2
  # returned; `after_check`, rb_thread_check_ints returned; `value`, what the thread ended with
  # (:returned, or the message of the exception it raised); `alone_unblocked`, whether the
  # unblocking function was called in a baseline run of the same call, blocked BASELINE_MS with no
  # interrupt.
  Blocked = Struct.new(:unblocked, :func_returned, :call_returned, :after_check, :value, :alone_unblocked,
                       keyword_init: true)
  BASELINE_MS = 50

  # The probe, compiled once per process into a temporary directory.
  module Build
    def self.load!
      @load ||= begin
        dir = Dir.mktmpdir("gvl_probe")
        at_exit { FileUtils.rm_rf(dir) }
        FileUtils.cp(File.expand_path("support/gvl_probe.c", __dir__), dir)
        File.write(File.join(dir, "extconf.rb"), %(require "mkmf"\ncreate_makefile("gvl_probe")\n))
        Dir.chdir(dir) do
          system(RbConfig.ruby, "extconf.rb", out: File::NULL, exception: true)
          system("make", out: File::NULL, exception: true)
        end
        require File.join(dir, "gvl_probe")
        true
      end
    end
  end

  # A one-shot signal with a bounded wait (Queue#pop(timeout:) needs Ruby 3.2, and CI runs 3.1).
  class Flag
    def initialize
      @reader, @writer = IO.pipe
    end

    def set = @writer.write("x")
    def wait(limit) = !@reader.wait_readable(limit).nil?
    def close = [@reader, @writer].each(&:close)
  end

  # Waits up to LIMIT s for the probe's entry byte on `reader`.
  def self.wait_entered(reader)
    raise "the probe's function wasn't entered within #{LIMIT} s" unless reader.wait_readable(LIMIT)

    reader.read(1)
  end

  # Joins `thread` for at most LIMIT s; its value.
  def self.joined(thread)
    raise "the probe's thread ran #{LIMIT} s" unless thread.join(LIMIT)

    thread.value
  end

  # The probe itself, on the running Ruby.
  class RealProbe
    def initialize
      Build.load!
    end

    def pending
      nothing = GvlProbe.call_after_wakeup(false)
      wakeup = GvlProbe.call_after_wakeup(true)
      _, no_raise_ran, = two_calls(raise: false)
      first, ran, returned, raised = two_calls(raise: true)
      Pending.new(nothing_pending_ran: nothing, wakeup_ran: wakeup, no_raise_ran: no_raise_ran, first_returned: first,
                  raise_ran: ran, raise_returned: returned, raised: raised)
    end

    # The probe's two-call path (call_with_raise_pending), with or without a Thread#raise while the
    # first call blocks: [first call returned, second call's function ran, second call returned,
    # what the thread ended with].
    def two_calls(raise:)
      entered_r, entered_w = IO.pipe
      go_r, go_w = IO.pipe
      thread = Thread.new do
        GvlProbe.call_with_raise_pending(entered_w.fileno, go_r.fileno, LIMIT_MS)
        :returned
      rescue StandardError => e
        e.message
      end
      RubyGvlClaims.wait_entered(entered_r)
      thread.raise(RuntimeError, "stop") if raise
      go_w.write("g")
      value = RubyGvlClaims.joined(thread)
      [*GvlProbe.last_pending, value]
    ensure
      [entered_r, entered_w, go_r, go_w].each { |io| io&.close }
    end

    def held
      alone = GvlProbe.call_after_holding_gvl(300)
      started = Flag.new
      stop = false
      rival = Thread.new do
        started.set
        nil until stop
      end
      raise "the rival didn't start within #{LIMIT} s" unless started.wait(LIMIT)

      Held.new(alone_ran: alone, with_rival_ran: GvlProbe.call_after_holding_gvl(300))
    ensure
      stop = true
      rival&.join(LIMIT)
      started&.close
    end

    # A baseline run, blocked BASELINE_MS with no interrupt; then a thread blocked in the probe and,
    # once it is in, interrupted with `interrupt`.
    def interrupt_blocked(&interrupt)
      block(BASELINE_MS) { nil }
      alone_unblocked, = GvlProbe.last_block
      value = block(LIMIT_MS, &interrupt)
      unblocked, func_returned, call_returned, after_check = GvlProbe.last_block
      Blocked.new(unblocked: unblocked, func_returned: func_returned, call_returned: call_returned,
                  after_check: after_check, value: value, alone_unblocked: alone_unblocked)
    end

    # Blocks a thread in the probe for up to `ms`, calls `interrupt` with it once it is in; what the
    # thread ended with.
    def block(ms, &interrupt)
      entered_r, entered_w = IO.pipe
      thread = Thread.new do
        GvlProbe.block_then_check_ints(ms, entered_w.fileno)
        :returned
      rescue StandardError => e
        e.message
      end
      RubyGvlClaims.wait_entered(entered_r)
      interrupt.call(thread)
      RubyGvlClaims.joined(thread)
    ensure
      [entered_r, entered_w].each { |io| io&.close }
    end

    def raised_while_blocked = interrupt_blocked { |t| t.raise(RuntimeError, "stop") }
    def woken_while_blocked = interrupt_blocked(&:wakeup)
  end

  # Canned observations: each method answers its own, and raises for one not given.
  class Canned
    def initialize(**observed)
      @observed = observed
    end

    %i[pending held raised_while_blocked woken_while_blocked].each do |name|
      define_method(name) { @observed.fetch(name) }
    end
  end

  # A Ruby with no C compiler: the probe never loads.
  class NoProbe
    %i[pending held raised_while_blocked woken_while_blocked].each do |name|
      define_method(name) { raise LoadError, "cannot load such file -- gvl_probe" }
    end
  end

  C_API = Nmax.subject(about: "ruby:c-api", real: -> { RealProbe.new }, unreachable: -> { NoProbe.new },
                       version_probe: ->(_) { RUBY_VERSION })

  VERSION = ">= 3.3.5, < 3.4"
  SCOPE = "the running Ruby (MRI) on macOS or Linux, through a C probe calling rb_thread_call_without_gvl2 and " \
          "rb_thread_check_ints directly, as ext/outpunch/src/gvl.rs does through rb-sys"

  # C23 ------------------------------------------------------------------------------------------

  SKIPS_AND_RETURNS = Pending.new(nothing_pending_ran: true, wakeup_ran: false, no_raise_ran: true,
                                  first_returned: true, raise_ran: false, raise_returned: true, raised: "stop")
  SKIPPED_FAITHFUL = Nmax.stand_in(C_API, :skips_and_returns) { Canned.new(pending: SKIPS_AND_RETURNS) }
  RUNS_AFTER_WAKEUP = Nmax.stand_in(C_API, :runs_after_wakeup) do
    Canned.new(pending: SKIPS_AND_RETURNS.dup.tap { |p| p.wakeup_ran = true })
  end
  RUNS_WITH_EXCEPTION = Nmax.stand_in(C_API, :runs_with_exception_pending) do
    Canned.new(pending: SKIPS_AND_RETURNS.dup.tap { |p| p.raise_ran = true })
  end
  RAISES_AT_ENTRY = Nmax.stand_in(C_API, :raises_at_entry) do
    Canned.new(pending: SKIPS_AND_RETURNS.dup.tap { |p| p.raise_returned = false })
  end

  # Claim:    rb_thread_call_without_gvl2 doesn't call its function when the thread has an interrupt
  #           pending at entry, from Thread#wakeup or from Thread#raise; and with a Thread#raise
  #           exception pending, it returns rather than raises
  # Scope:    SCOPE above; the wakeup is the thread's own rb_thread_wakeup with no Ruby code before
  #           the call; the exception is queued by Thread#raise from another thread while this one
  #           was blocked in an earlier rb_thread_call_without_gvl2, whose function ignores its
  #           unblocking function and returns when the spec says so, with no interrupt check between
  #           the two calls
  # Relied on by: gvl.rs's without_gvl (a function that didn't run is retried after
  #           rb_thread_check_ints) and RubyGvl.tla's A1
  # Fails if: SKIPPED, the function runs after a wakeup (runs_after_wakeup) or with an exception
  #           pending (runs_with_exception_pending); RETURNS, the call raises the pending exception
  #           itself (raises_at_entry: the probe's flag after the call stays unset)
  # Control:  none; before the clauses, the same call with nothing pending must run its function, the
  #           two-call path run with no Thread#raise must run its second call's function (so a path
  #           whose second call never runs for another reason can't pass SKIPPED), and the queued
  #           exception must reach the thread (it ends with "stop"); the unreachable stand-in is a
  #           probe that never loads
  Nmax.claim(C_API, :without_gvl2_skips_its_function_when_an_interrupt_is_pending,
             clauses: {
               SKIPPED: "rb_thread_call_without_gvl2 doesn't call its function when the thread has an interrupt " \
                        "pending at entry, from Thread#wakeup or from Thread#raise",
               RETURNS: "and with a Thread#raise exception pending, it returns rather than raises"
             },
             scope: SCOPE, version: VERSION, control: :none, faithful: [SKIPPED_FAITHFUL],
             fails_if: { SKIPPED: [RUNS_AFTER_WAKEUP, RUNS_WITH_EXCEPTION], RETURNS: [RAISES_AT_ENTRY] }) do |probe, t|
    seen = probe.pending
    raise "with nothing pending the function didn't run" unless seen.nothing_pending_ran
    raise "with no Thread#raise the two-call path's second function didn't run" unless seen.no_raise_ran
    raise "the first blocking call didn't return" unless seen.first_returned
    raise "the thread ended with #{seen.raised.inspect}, not the queued exception" unless seen.raised == "stop"

    t.clause(:SKIPPED) { expect([seen.wakeup_ran, seen.raise_ran]).to eq([false, false]) }
    t.clause(:RETURNS) { expect(seen.raise_returned).to be(true) }
  end

  # C24 ------------------------------------------------------------------------------------------

  TIMER_PENDING = Nmax.stand_in(C_API, :timer_pending) { Canned.new(held: Held.new(alone_ran: true, with_rival_ran: false)) }
  NONE_PENDING = Nmax.stand_in(C_API, :none_pending) { Canned.new(held: Held.new(alone_ran: true, with_rival_ran: true)) }

  # The real probe with no rival thread: the second hold has nothing waiting for the GVL either.
  class NoRival
    def held
      Held.new(alone_ran: GvlProbe.call_after_holding_gvl(300), with_rival_ran: GvlProbe.call_after_holding_gvl(300))
    end
  end
  NO_RIVAL = Nmax.perturbation(C_API, :no_rival) do |real|
    raise "no_rival: the real value is a #{real.class}, not the probe" unless real.is_a?(RealProbe)

    NoRival.new
  end

  # The real probe with a rival that exists but is blocked (Thread.stop), so it doesn't wait for the
  # GVL during the second hold.
  class BlockedRival
    def held
      alone = GvlProbe.call_after_holding_gvl(300)
      rival = Thread.new { Thread.stop }
      deadline = Process.clock_gettime(Process::CLOCK_MONOTONIC) + LIMIT
      Thread.pass until rival.stop? || Process.clock_gettime(Process::CLOCK_MONOTONIC) > deadline
      raise "the rival didn't block within #{LIMIT} s" unless rival.stop?

      Held.new(alone_ran: alone, with_rival_ran: GvlProbe.call_after_holding_gvl(300))
    ensure
      rival&.wakeup if rival&.alive?
      rival&.join(LIMIT)
    end
  end
  BLOCKED_RIVAL = Nmax.perturbation(C_API, :blocked_rival) do |real|
    raise "blocked_rival: the real value is a #{real.class}, not the probe" unless real.is_a?(RealProbe)

    BlockedRival.new
  end

  # Claim:    a thread that holds the GVL while another thread waits for it gets an interrupt pending
  #           from the VM timer
  # Scope:    SCOPE above; the holder spins in C for 300 ms without checking interrupts, against one
  #           rival thread spinning in Ruby; the pending interrupt is seen as the next
  #           rb_thread_call_without_gvl2 skipping its function (C23). Its only failure mode is a false
  #           red: if Ruby's timer thread doesn't get the CPU within about 200 ms of the 300 ms hold,
  #           nothing is pending and the claim goes red; it can't go green falsely
  # Relied on by: gvl.rs's without_gvl retry loop (the timer interrupt is the common reason the
  #           function didn't run) and RubyGvl.tla's A2 (the VM timer only ORs a flag)
  # Fails if: the timer leaves nothing pending (none_pending: the call after holding runs its function);
  #           and, on the real probe, no thread waits for the GVL: none at all (the perturbation
  #           no_rival), or a rival that exists but is blocked (blocked_rival, the nearest world)
  # Control:  none; before the clause, holding the GVL with no rival must leave nothing pending (the
  #           call runs its function); the unreachable stand-in is a probe that never loads
  Nmax.claim(C_API, :vm_timer_interrupts_a_gvl_holder_while_another_thread_waits,
             statement: "a thread that holds the GVL while another thread waits for it gets an interrupt pending " \
                        "from the VM timer",
             scope: "#{SCOPE}; the holder spins in C for 300 ms against one rival spinning in Ruby. Its only failure " \
                    "mode is a false red: if Ruby's timer thread doesn't get the CPU within about 200 ms of the hold, " \
                    "nothing is pending and the claim goes red",
             version: VERSION, control: :none, faithful: [TIMER_PENDING],
             fails_if: [NONE_PENDING, NO_RIVAL, BLOCKED_RIVAL]) do |probe, t|
    seen = probe.held
    raise "with no rival the call after holding the GVL didn't run its function" unless seen.alone_ran

    t.asserting { expect(seen.with_rival_ran).to be(false) }
  end

  # C25, C26 -------------------------------------------------------------------------------------

  RAISED = Blocked.new(unblocked: true, func_returned: true, call_returned: true, after_check: false, value: "stop",
                       alone_unblocked: false)
  WOKEN = Blocked.new(unblocked: true, func_returned: true, call_returned: true, after_check: true, value: :returned,
                      alone_unblocked: false)

  # Before the clauses of C25 and C26: with no interrupt, the unblocking function isn't called, so
  # UBF shows it runs because of the interrupt.
  def self.baseline!(seen)
    raise "with no interrupt the unblocking function was called" unless seen.alone_unblocked == false
  end

  # Faithful for both claims: C26's faithful stand-ins must be its control's too.
  BLOCKED_FAITHFUL = Nmax.stand_in(C_API, :blocked_faithful) do
    Canned.new(raised_while_blocked: RAISED, woken_while_blocked: WOKEN)
  end
  RAISE_NO_UBF = Nmax.stand_in(C_API, :raise_skips_the_ubf) do
    Canned.new(raised_while_blocked: RAISED.dup.tap { |b| b.unblocked = false })
  end
  RAISE_IN_CALL = Nmax.stand_in(C_API, :raise_in_the_call) do
    Canned.new(raised_while_blocked: RAISED.dup.tap { |b| b.call_returned = false })
  end
  RAISE_LOST = Nmax.stand_in(C_API, :raise_lost_by_check_ints) do
    Canned.new(raised_while_blocked: RAISED.dup.tap { |b| b.after_check = true; b.value = :returned })
  end

  # Claim:    Thread#raise on a thread blocked in rb_thread_call_without_gvl2 calls its unblocking
  #           function, lets the function return, and the exception is raised by rb_thread_check_ints
  # Scope:    SCOPE above; the function waits (up to LIMIT s) for its unblocking function; Thread#raise
  #           comes from another thread once the probe signals that the function was entered
  # Relied on by: gvl.rs's without_gvl (cancel through the unblocking function, a normal return, then
  #           thread_check_ints raises) and RubyGvl.tla's A2 and A3
  # Fails if: UBF, the unblocking function isn't called (raise_skips_the_ubf); RETURNS, the call raises
  #           the exception itself, so the flag after it stays unset (raise_in_the_call); BY_CHECK,
  #           rb_thread_check_ints returns and the thread ends normally (raise_lost_by_check_ints)
  # Control:  none; before the clauses, a baseline run of the same call blocked 50 ms with no
  #           interrupt must not call the unblocking function; the unreachable stand-in is a probe
  #           that never loads
  RAISE_CLAIM = Nmax.claim(C_API, :thread_raise_unblocks_and_raises_from_check_ints,
                           clauses: {
                             UBF: "Thread#raise on a thread blocked in rb_thread_call_without_gvl2 calls its " \
                                  "unblocking function",
                             RETURNS: "lets the function and the call return",
                             BY_CHECK: "and the exception is raised by rb_thread_check_ints"
                           },
                           scope: SCOPE, version: VERSION, needs: { BY_CHECK: [:RETURNS] }, control: :none,
                           faithful: [BLOCKED_FAITHFUL],
                           fails_if: { UBF: [RAISE_NO_UBF], RETURNS: [RAISE_IN_CALL], BY_CHECK: [RAISE_LOST] }) do |probe, t|
    seen = probe.raised_while_blocked
    RubyGvlClaims.baseline!(seen)
    t.clause(:UBF) { expect(seen.unblocked).to be(true) }
    t.clause(:RETURNS) { expect([seen.func_returned, seen.call_returned]).to eq([true, true]) }
    t.clause(:BY_CHECK) { expect([seen.after_check, seen.value]).to eq([false, "stop"]) }
  end

  WAKE_NO_UBF = Nmax.stand_in(C_API, :wakeup_skips_the_ubf) do
    Canned.new(woken_while_blocked: WOKEN.dup.tap { |b| b.unblocked = false })
  end
  WAKE_RAISES = Nmax.stand_in(C_API, :wakeup_raises) do
    Canned.new(woken_while_blocked: WOKEN.dup.tap { |b| b.after_check = false; b.value = "interrupted" })
  end

  # Claim:    Thread#wakeup on a thread blocked in rb_thread_call_without_gvl2 calls its unblocking
  #           function, and rb_thread_check_ints then raises nothing
  # Scope:    as for Thread#raise
  # Relied on by: gvl.rs's without_gvl (a wakeup cancels the function, and the call is not ended
  #           with an exception) and RubyGvl.tla's Wakeup
  # Fails if: UBF, the unblocking function isn't called (wakeup_skips_the_ubf); NOTHING_RAISED,
  #           rb_thread_check_ints raises (wakeup_raises)
  # Control:  thread_raise_unblocks_and_raises_from_check_ints: the same probe, on the same real
  #           value, raises from rb_thread_check_ints when asked to, so "raises nothing" isn't a
  #           probe that can't raise; and, before the clauses, the no-interrupt baseline as for
  #           Thread#raise
  Nmax.claim(C_API, :thread_wakeup_unblocks_and_raises_nothing,
             clauses: {
               UBF: "Thread#wakeup on a thread blocked in rb_thread_call_without_gvl2 calls its unblocking function",
               NOTHING_RAISED: "and rb_thread_check_ints then raises nothing"
             },
             scope: SCOPE, version: VERSION, control: RAISE_CLAIM, faithful: [BLOCKED_FAITHFUL],
             fails_if: { UBF: [WAKE_NO_UBF], NOTHING_RAISED: [WAKE_RAISES] }) do |probe, t|
    seen = probe.woken_while_blocked
    RubyGvlClaims.baseline!(seen)
    t.clause(:UBF) { expect(seen.unblocked).to be(true) }
    t.clause(:NOTHING_RAISED) { expect([seen.after_check, seen.value]).to eq([true, :returned]) }
  end
end
