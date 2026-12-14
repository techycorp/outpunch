# frozen_string_literal: true

require "io/wait"
require "spec_helper"
require_relative "../support/gvl_probe"

# What Ruby's C API does for calls made without the GVL, observed on the running Ruby through a
# small C probe (spec/support/gvl_probe.c) that calls it directly, as ext/outpunch/src/gvl.rs does
# through rb-sys. gvl.rs's without_gvl relies on both facts (retry a function that didn't run;
# cancel through the unblocking function, then let rb_thread_check_ints raise), and so does the
# model of it, spec/RubyGvl.tla (A1-A3).
RSpec.describe "Ruby's C API without the GVL" do
  limit = 5

  before(:context) { GvlProbeBuild.load! }

  def wait_entered(reader, limit)
    raise "the probe's function wasn't entered within #{limit} s" unless reader.wait_readable(limit)

    reader.read(1)
  end

  def joined(thread, limit)
    raise "the probe's thread ran #{limit} s" unless thread.join(limit)

    thread.value
  end

  # Runs the probe's two-call path (call_with_raise_pending) on a new thread, calling Thread#raise
  # while the first call blocks if `raise` is set. Returns [first call returned, second call's
  # function ran, second call returned, what the thread ended with].
  define_method(:two_calls) do |raise:|
    entered_r, entered_w = IO.pipe
    go_r, go_w = IO.pipe
    thread = Thread.new do
      GvlProbe.call_with_raise_pending(entered_w.fileno, go_r.fileno, limit * 1000)
      :returned
    rescue StandardError => e
      e.message
    end
    wait_entered(entered_r, limit)
    thread.raise(RuntimeError, "stop") if raise
    go_w.write("g")
    value = joined(thread, limit)
    [*GvlProbe.last_pending, value]
  ensure
    [entered_r, entered_w, go_r, go_w].each { |io| io&.close }
  end

  # Blocks a new thread in the probe (block_then_check_ints) for up to `ms` and, once it is in,
  # calls the block with it. Returns [unblocking function called, function returned,
  # rb_thread_call_without_gvl2 returned, rb_thread_check_ints returned, what the thread ended with].
  define_method(:blocked) do |ms, &interrupt|
    entered_r, entered_w = IO.pipe
    thread = Thread.new do
      GvlProbe.block_then_check_ints(ms, entered_w.fileno)
      :returned
    rescue StandardError => e
      e.message
    end
    wait_entered(entered_r, limit)
    interrupt.call(thread)
    value = joined(thread, limit + (ms / 1000.0))
    [*GvlProbe.last_block, value]
  ensure
    [entered_r, entered_w].each { |io| io&.close }
  end

  describe "rb_thread_call_without_gvl2 with an interrupt pending at entry" do
    it "doesn't call its function after Thread#wakeup" do
      expect(GvlProbe.call_after_wakeup(false)).to be(true), "with nothing pending the function didn't run"

      expect(GvlProbe.call_after_wakeup(true)).to be(false)
    end

    it "doesn't call its function with a Thread#raise exception pending, and returns rather than raises" do
      _, ran_without_raise, = two_calls(raise: false)
      expect(ran_without_raise).to be(true), "with no Thread#raise the second call's function didn't run"

      first_returned, ran, returned, value = two_calls(raise: true)

      expect(first_returned).to be(true)
      expect(value).to eq("stop")
      expect(ran).to be(false)
      expect(returned).to be(true)
    end
  end

  it "Thread#raise on a blocked call calls its unblocking function, the call returns, and " \
     "rb_thread_check_ints raises" do
    baseline_unblocked, = blocked(50) { nil }
    expect(baseline_unblocked).to be(false), "with no interrupt the unblocking function was called"

    unblocked, func_returned, call_returned, after_check, value = blocked(limit * 1000) do |thread|
      thread.raise(RuntimeError, "stop")
    end

    expect(unblocked).to be(true)
    expect([func_returned, call_returned]).to eq([true, true])
    expect([after_check, value]).to eq([false, "stop"])
  end
end
