# frozen_string_literal: true

require "spec_helper"
require "socket"
require "io/wait"

# Facts about Ruby's socket IO, observed on the running Ruby. Not tests of our code: when one
# fails, Ruby (or the OS under it) changed or we misunderstood it.
#
# What depends on them: Outpunch::Rack::Connection#write_within, which writes with
# write_nonblock(exception: false) and, on :wait_writable, waits with wait_writable(remaining), so
# a client that stops reading can't block a write past the write timeout: a nil from wait_writable
# means the time ran out (F7 in spec/FINDINGS.md).
#
# One subject, ruby:io: the real value makes real sockets (RealIO); the stand-ins are canned
# observations, because the running Ruby can't be made to misbehave.
module RubyIoClaims
  LIMIT = 30
  # write_nonblock is retried until it refuses, up to this many bytes in all; macOS took about
  # 400 KB on loopback, 2026-12-13.
  CAP = 64 << 20
  CHUNK = "x" * 65_536
  # The timeout C32 passes to wait_writable.
  TIMEOUT = 0.3

  # C31: the first write_nonblock's answer, and the answer that ended the writes: :wait_writable,
  # a count of 0, "raised <class>", or :cap when CAP bytes went in without a refusal.
  Refused = Struct.new(:first, :outcome, keyword_init: true)

  # C32: wait_writable on a fresh socket (`writable_at_once`); whether a write_nonblock then
  # refused (`filled`); whether wait_writable(TIMEOUT) on the full socket returned within
  # TIMEOUT + LIMIT s (`returned`), what it returned (`result`) and after how long by the
  # monotonic clock (`elapsed`).
  Waited = Struct.new(:writable_at_once, :filled, :returned, :result, :elapsed, keyword_init: true)

  def self.now = Process.clock_gettime(Process::CLOCK_MONOTONIC)

  # Writes CHUNKs until write_nonblock answers anything but a positive count; that answer.
  def self.write_until_refused(socket)
    total = 0
    loop do
      answer = begin
        socket.write_nonblock(CHUNK, exception: false)
      rescue StandardError => e
        "raised #{e.class}"
      end
      return answer unless answer.is_a?(Integer) && answer.positive?

      total += answer
      return :cap if total > CAP
    end
  end

  # The sockets themselves, on the running Ruby.
  class RealIO
    # A connected loopback TCP pair whose peer never reads, as a client that stopped reading leaves
    # the hijacked socket Connection writes to.
    def refused
      server = TCPServer.new("127.0.0.1", 0)
      client = TCPSocket.new("127.0.0.1", server.addr[1])
      peer = server.accept
      first = client.write_nonblock("x", exception: false)
      Refused.new(first: first, outcome: RubyIoClaims.write_until_refused(client))
    ensure
      [client, peer, server].each { |s| s&.close }
    end

    # A UNIX socket pair whose peer never reads: once a write refuses, nothing frees room until the
    # peer reads, so the socket stays unwritable (on loopback TCP, macOS moved data on to the peer
    # and made the socket writable again after the first refusal in 284 of 300 runs, 2026-12-13;
    # seen on macOS loopback only, Linux not tried).
    def waited
      socket, peer = UNIXSocket.pair
      at_once = socket.wait_writable(LIMIT)
      filled = RubyIoClaims.write_until_refused(socket) == :wait_writable
      waiter = Thread.new do
        started = RubyIoClaims.now
        result = socket.wait_writable(TIMEOUT)
        [result, RubyIoClaims.now - started]
      end
      returned = !waiter.join(TIMEOUT + LIMIT).nil?
      result, elapsed = waiter.value if returned
      Waited.new(writable_at_once: !!at_once, filled: filled, returned: returned, result: result, elapsed: elapsed)
    ensure
      waiter&.kill
      [socket, peer].each { |s| s&.close }
    end
  end

  # Canned observations: each method answers its own.
  class Canned
    def initialize(**observed)
      @observed = observed
    end

    %i[refused waited].each { |name| define_method(name) { @observed.fetch(name) } }
  end

  # A process allowed no sockets (a sandbox): each one raises.
  class NoSockets
    %i[refused waited].each do |name|
      define_method(name) { raise Errno::EPERM, "socket(2)" }
    end
  end

  IO_ = Nmax.subject(about: "ruby:io", real: -> { RealIO.new }, unreachable: -> { NoSockets.new },
                     version_probe: ->(_) { RUBY_VERSION })
  VERSION = ">= 3.3.5, < 3.4"

  # C31 ------------------------------------------------------------------------------------------

  WAITS = Nmax.stand_in(IO_, :refuses_with_wait_writable) do
    Canned.new(refused: Refused.new(first: 1, outcome: :wait_writable))
  end
  RAISES = Nmax.stand_in(IO_, :raises_wait_writable) do
    Canned.new(refused: Refused.new(first: 1, outcome: "raised IO::EAGAINWaitWritable"))
  end
  ZERO = Nmax.stand_in(IO_, :returns_zero) { Canned.new(refused: Refused.new(first: 1, outcome: 0)) }
  NEVER = Nmax.stand_in(IO_, :never_refuses) { Canned.new(refused: Refused.new(first: 1, outcome: :cap)) }

  # Claim:    write_nonblock with exception: false returns :wait_writable once a socket's buffers are
  #           full because the peer is not reading
  # Scope:    the running Ruby on loopback TCP (macOS in the real tier), default buffer sizes,
  #           64 KiB writes, up to CAP bytes
  # Relied on by: Connection#write_within's :wait_writable branch
  # Fails if: write_nonblock raises IO::WaitWritable despite exception: false (raises_wait_writable);
  #           returns 0 (returns_zero); keeps accepting data, so the writes reach CAP
  #           (never_refuses). A write_nonblock that blocked would hang the real run; no stand-in can
  #           show a hang, and nmax has no timeout, so it is not modelled.
  # Control:  none; before the clause, the first write must be accepted (1 byte), so a socket that
  #           refuses everything can't pass; the unreachable stand-in is a process allowed no sockets
  Nmax.claim(IO_, :write_nonblock_returns_wait_writable_when_the_peer_stops_reading,
             statement: "write_nonblock with exception: false returns :wait_writable once a socket's buffers are " \
                        "full because the peer is not reading",
             scope: "the running Ruby on loopback TCP (macOS in the real tier), default buffer sizes, 64 KiB " \
                    "writes, up to 64 MiB",
             version: VERSION, control: :none, faithful: [WAITS], fails_if: [RAISES, ZERO, NEVER]) do |io, t|
    seen = io.refused
    raise "the first write wasn't accepted: #{seen.first.inspect}" unless seen.first == 1

    t.asserting { expect(seen.outcome).to eq(:wait_writable) }
  end

  # C32 ------------------------------------------------------------------------------------------

  # The uncovered real use: Connection waits on a TCP socket, the claim on a UNIX socket pair.
  TCP_WAITS_ALIKE = Nmax.assumption(
    :wait_writable_times_out_on_tcp_as_on_a_unix_socket,
    about: "ruby:io",
    statement: "wait_writable with a timeout, on a TCP socket that stays unwritable, returns nil, not before the " \
               "timeout, as on a UNIX socket pair",
    context: "Connection#write_within waits on the hijacked TCP socket; the claim " \
             "wait_writable_returns_nil_after_its_timeout runs on a UNIX socket pair, because on loopback TCP macOS " \
             "made the socket writable again after the first refusal in 284 of 300 runs (exploratory run, Ruby " \
             "3.3.5, macOS arm64, 2026-12-13), so 'stays unwritable' couldn't be set up deterministically. Formed " \
             "from reading Ruby 3.3.5's source: the wait polls the descriptor with no regard to its socket type, " \
             "and waits again after a timeout until its monotonic clock is past the end. https://github.com/ruby/ruby/blob/v3_3_5/thread.c: on Linux and FreeBSD (USE_POLL, :240-245) rb_thread_wait_for_single_fd (:4326) ppolls in a loop while wait_retryable (:4367); on macOS it is the select path (:4466, select_single :4419, rb_thread_fd_select, do_select :4228) looping while wait_retryable (:4260). wait_retryable (:4177) waits again after a timeout until hrtime_update_expire (:1278) sees the monotonic clock (getclockofday, :1238) past the end"
  )

  TIMED_OUT = Waited.new(writable_at_once: true, filled: true, returned: true, result: nil, elapsed: TIMEOUT + 0.001)
  TIMES_OUT = Nmax.stand_in(IO_, :times_out) { Canned.new(waited: TIMED_OUT) }
  RETURNS_IO = Nmax.stand_in(IO_, :returns_the_io) do
    Canned.new(waited: TIMED_OUT.dup.tap { |w| w.result = :io })
  end
  EARLY = Nmax.stand_in(IO_, :returns_early) do
    Canned.new(waited: TIMED_OUT.dup.tap { |w| w.elapsed = TIMEOUT - 0.04 })
  end
  HANGS = Nmax.stand_in(IO_, :never_returns) do
    Canned.new(waited: TIMED_OUT.dup.tap { |w| w.returned = false; w.elapsed = nil })
  end

  # Claim:    wait_writable with a timeout, on a socket that stays unwritable, returns; it returns nil;
  #           and not before the timeout has passed
  # Scope:    the running Ruby on a UNIX socket pair (macOS in the real tier), timeout 0.3 s, measured
  #           on the monotonic clock around the call; not TCP: on macOS loopback TCP the socket didn't
  #           stay unwritable after the first refusal (see RealIO#waited; Linux not tried). How long
  #           past the timeout it returns is not claimed; that TCP behaves alike is the assumption
  #           TCP_WAITS_ALIKE.
  # Relied on by: Connection#write_within, which closes the connection (stop_stalled) when
  #           wait_writable(remaining) is falsy, and so needs it to return, falsy, once the time runs out
  # Fails if: RETURNS, it never returns (never_returns: the call is still waiting after TIMEOUT +
  #           LIMIT s); NIL, it returns the IO at the timeout (returns_the_io); NOT_EARLY, it returns
  #           nil 40 ms early (returns_early)
  # NOT_EARLY can't flake: Ruby 3.3.5 waits again after a timeout until its monotonic clock is past
  #           the call's end, and the spec's clock starts before that call's. Both paths do it
  #           (https://github.com/ruby/ruby/blob/v3_3_5/thread.c): Linux and FreeBSD (USE_POLL,
  #           :240-245) ppoll in rb_thread_wait_for_single_fd (:4326), looping while wait_retryable
  #           (:4367); macOS selects, through rb_thread_wait_for_single_fd (:4466), select_single
  #           (:4419), rb_thread_fd_select and do_select (:4228), looping while wait_retryable
  #           (:4260). wait_retryable (:4177) waits again until hrtime_update_expire (:1278) sees
  #           CLOCK_MONOTONIC (getclockofday, :1238) past the end.
  # Control:  none; before the clauses, wait_writable on the fresh socket must return it, and a write
  #           must have refused; the unreachable stand-in is a process allowed no sockets
  Nmax.claim(IO_, :wait_writable_returns_nil_after_its_timeout,
             clauses: {
               RETURNS: "wait_writable with a timeout, on a socket that stays unwritable, returns",
               NIL: "it returns nil",
               NOT_EARLY: "and not before the timeout has passed"
             },
             scope: "the running Ruby on a UNIX socket pair (macOS in the real tier), timeout 0.3 s on the monotonic " \
                    "clock; not TCP, where on macOS loopback the socket didn't stay unwritable after the first refusal; " \
                    "how long past " \
                    "the timeout it returns is not claimed",
             version: VERSION, needs: { NIL: [:RETURNS], NOT_EARLY: [:RETURNS] }, depends_on: [TCP_WAITS_ALIKE],
             control: :none,
             faithful: [TIMES_OUT],
             fails_if: { RETURNS: [HANGS], NIL: [RETURNS_IO], NOT_EARLY: [EARLY] }) do |io, t|
    seen = io.waited
    raise "wait_writable on the fresh socket didn't return it" unless seen.writable_at_once
    raise "no write_nonblock refused, so the socket never filled" unless seen.filled

    t.clause(:RETURNS) { expect(seen.returned).to be(true) }
    t.clause(:NIL) { expect([seen.returned, seen.result]).to eq([true, nil]) }
    t.clause(:NOT_EARLY) do
      expect(seen.elapsed).to be_a(Float)
      expect(seen.elapsed).to be >= TIMEOUT
    end
  end
end
