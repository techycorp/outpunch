# frozen_string_literal: true

require "spec_helper"

# Facts about Ruby's fork, observed on the running Ruby. Not tests of our code: when one fails,
# Ruby changed or we misunderstood it. What depends on them: the Process._fork hook in
# lib/outpunch/logging.rb, which gives a forked child a fresh log queue and drain thread (Puma's
# cluster mode forks workers with Kernel#fork).
RSpec.describe "Ruby", :vendor do
  # Runs the block's fork call with a Process._fork hook installed; returns what the hook saw in
  # the parent and in the child.
  def observe_fork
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
    pid = yield(lambda {
      reader.close
      writer.puts(seen.inspect)
      writer.close
      exit!(0)
    })
    writer.close
    Process.wait(pid)
    [seen.dup, reader.read.strip]
  ensure
    reader&.close
    hook&.send(:define_method, :_fork) { super() }
  end

  # Claim:    Kernel#fork calls Process._fork, which returns 0 in the child and the child's pid in
  #           the parent.
  # Fails if: fork bypassed Process._fork (the hook would see nothing in either process) or it
  #           ran only in the parent (the child's list would be empty).
  it "calls Process._fork from Kernel#fork in both parent and child" do
    parent, child = observe_fork { |in_child| fork { in_child.call } }
    expect(parent.size).to eq(1)
    expect(parent.first).to be > 0
    expect(child).to eq("[0]")
  end

  # Claim:    Process.fork calls Process._fork the same way.
  # Fails if: Process.fork bypassed the hook.
  it "calls Process._fork from Process.fork in both parent and child" do
    parent, child = observe_fork { |in_child| Process.fork { in_child.call } }
    expect(parent.size).to eq(1)
    expect(parent.first).to be > 0
    expect(child).to eq("[0]")
  end
end
