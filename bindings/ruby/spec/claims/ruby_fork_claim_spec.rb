# frozen_string_literal: true

require "spec_helper"

# Facts about Ruby's fork, observed on the running Ruby. Not tests of our code: when one fails,
# Ruby changed or we misunderstood it.
#
# What depends on them: the Process._fork hook in lib/outpunch/logging.rb (ForkHook), which gives
# a forked child a fresh log queue and drain thread when _fork returns 0. Puma's cluster mode
# forks workers with Kernel#fork; other hosts may call Process.fork.
#
# The subject's real value forks (RealFork); the stand-ins are canned observations of one fork
# (Observed), because the running Ruby can't be made to misbehave. An observation holds the pid
# fork returned in the parent and what the hooked _fork returned in the parent and in the child.
#
# Wrong worlds, one clause each: CHILD, the hook doesn't run in the child (child_skipped);
# PARENT, _fork answers nil (parent_nil) or the parent's own pid (parent_own_pid) in the parent.
# Not modelled: fork bypassing _fork altogether (both lists empty), which fails both clauses, so
# it can't isolate either.
module RubyForkClaims
  LIMIT = 30

  Observed = Struct.new(:pid, :parent, :child, keyword_init: true)

  # Forks for real through `entry` (:kernel, Kernel#fork; :process, Process.fork) with a
  # Process._fork hook prepended as logging.rb prepends ForkHook; returns what the hook saw.
  class RealFork
    def observe(entry)
      seen = []
      hook = Module.new do
        define_method(:_fork) do
          pid = super()
          seen << pid
          pid
        end
      end
      Process.singleton_class.prepend(hook)
      reader, writer = IO.pipe
      in_child = lambda do
        reader.close
        writer.write(Marshal.dump(seen))
        writer.close
        exit!(0)
      end
      pid = entry == :kernel ? fork { in_child.call } : Process.fork { in_child.call }
      writer.close
      child = Marshal.load(read_to_eof(reader)) # rubocop:disable Security/MarshalLoad
      Process.wait(pid)
      Observed.new(pid: pid, parent: seen.dup, child: child)
    ensure
      reader&.close
      writer&.close unless writer.nil? || writer.closed?
      hook&.send(:define_method, :_fork) { super() }
    end

    private

    # Everything the child writes, until it exits; at most LIMIT s.
    def read_to_eof(reader)
      out = +""
      deadline = Process.clock_gettime(Process::CLOCK_MONOTONIC) + LIMIT
      loop do
        left = deadline - Process.clock_gettime(Process::CLOCK_MONOTONIC)
        raise "the child wrote for #{LIMIT} s without exiting" unless left.positive? && reader.wait_readable(left)

        chunk = reader.read_nonblock(4096, exception: false)
        break if chunk.nil?

        out << chunk unless chunk == :wait_readable
      end
      out
    end
  end

  # One canned observation, whatever the entry point.
  class Canned
    def initialize(observed)
      @observed = observed
    end

    def observe(_entry) = @observed
  end

  # A Ruby that can't fork (Windows, JRuby): fork raises NotImplementedError.
  class NoFork
    def observe(_entry) = raise(NotImplementedError, "fork() function is unimplemented on this machine")
  end

  CHILD_PID = 4242

  FORK = Nmax.subject(about: "ruby:fork", real: -> { RealFork.new }, unreachable: -> { NoFork.new },
                      version_probe: ->(_) { RUBY_VERSION })

  HOOKED_BOTH = Nmax.stand_in(FORK, :hooked_both) do
    Canned.new(Observed.new(pid: CHILD_PID, parent: [CHILD_PID], child: [0]))
  end
  CHILD_SKIPPED = Nmax.stand_in(FORK, :child_skipped) do
    Canned.new(Observed.new(pid: CHILD_PID, parent: [CHILD_PID], child: []))
  end
  PARENT_NIL = Nmax.stand_in(FORK, :parent_nil) do
    Canned.new(Observed.new(pid: CHILD_PID, parent: [nil], child: [0]))
  end
  PARENT_OWN_PID = Nmax.stand_in(FORK, :parent_own_pid) do
    Canned.new(Observed.new(pid: CHILD_PID, parent: [Process.pid], child: [0]))
  end

  CLAUSES = lambda do |entry|
    { CHILD: "#{entry} calls Process._fork, which returns 0 in the child", PARENT: "and the child's pid in the parent" }
  end

  SCOPE = "the running Ruby (MRI) on macOS or Linux, one fork from the main thread, with a hook prepended to " \
          "Process's singleton class as logging.rb prepends ForkHook"

  FAILS_IF = { CHILD: [CHILD_SKIPPED], PARENT: [PARENT_NIL, PARENT_OWN_PID] }.freeze

  BODY = lambda do |entry|
    proc do |fork, t|
      seen = fork.observe(entry)
      raise "fork returned #{seen.pid.inspect}, not a pid" unless seen.pid.is_a?(Integer) && seen.pid.positive?

      t.clause(:CHILD) { expect(seen.child).to include(0) }
      t.clause(:PARENT) { expect(seen.parent).to include(seen.pid) }
    end
  end

  # Claim:    Kernel#fork calls Process._fork, which returns 0 in the child and the child's pid in the parent
  # Scope:    SCOPE above
  # Relied on by: lib/outpunch/logging.rb's ForkHook (Puma cluster mode forks workers with Kernel#fork)
  # Fails if: CHILD, the hook doesn't run in the child: the child's list is empty (child_skipped);
  #           PARENT, _fork answers nil (parent_nil) or the parent's own pid (parent_own_pid) in the parent
  # Control:  none; the unreachable stand-in is a Ruby whose fork raises NotImplementedError
  Nmax.claim(FORK, :kernel_fork_calls_process_fork,
             clauses: CLAUSES.call("Kernel#fork"), scope: SCOPE, version: ">= 3.3.5, < 3.4", control: :none,
             faithful: [HOOKED_BOTH], fails_if: FAILS_IF, &BODY.call(:kernel))

  # Claim:    Process.fork calls Process._fork, which returns 0 in the child and the child's pid in the parent
  # Scope:    SCOPE above
  # Relied on by: lib/outpunch/logging.rb's ForkHook (hosts that fork with Process.fork)
  # Fails if: as for Kernel#fork
  # Control:  none; as for Kernel#fork
  Nmax.claim(FORK, :process_fork_calls_process_fork,
             clauses: CLAUSES.call("Process.fork"), scope: SCOPE, version: ">= 3.3.5, < 3.4", control: :none,
             faithful: [HOOKED_BOTH], fails_if: FAILS_IF, &BODY.call(:process))
end
