"""A child process whose main thread blocks in outpunch.run(), for the SIGINT and GIL tests.

    python blocking_child.py <server-url>

The main thread installs Python's SIGINT wakeup fd, starts two helper threads, then blocks in
`outpunch.run()` against the server URL. The test sees it is inside when the server receives the
client's auth message.

Helper threads, both with SIGINT blocked so a process-directed SIGINT goes to the main thread
unless run() started threads of its own (tokio's workers):

- each `poke` line on stdin is answered with `ALIVE`: the line can only be printed once the
  helper holds the GIL;
- a byte on the wakeup fd (written by Python's C-level signal handler) prints `SIGNAL-RECORDED`.

If run() returns, the main thread prints `RETURNED` at once. On KeyboardInterrupt it first waits
(bounded) for the signal helper, so `SIGNAL-RECORDED` comes before `INTERRUPTED`, then stays alive
(still answering pokes) until killed, so a connection that closes afterwards was closed by run(),
not by the process exiting."""

from __future__ import annotations

import os
import signal
import sys
import threading

from outpunch import ClientConfig, run

HOLD_S = 3600.0


def say(line: str) -> None:
    print(line, flush=True)


def answer_pokes() -> None:
    signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGINT})
    for line in sys.stdin:
        if line.strip() == "poke":
            say("ALIVE")


def report_signal(wakeup: int) -> None:
    signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGINT})
    if os.read(wakeup, 1):
        say("SIGNAL-RECORDED")


def block(url: str) -> None:
    run(
        ClientConfig(
            server_url=url,
            secret="secret",
            service="svc",
            reconnect_delay=HOLD_S,
            ping_interval=HOLD_S / 2,
            idle_timeout=HOLD_S,
        )
    )


def main() -> None:
    url = sys.argv[1]
    wakeup_r, wakeup_w = os.pipe()
    os.set_blocking(wakeup_w, False)
    signal.set_wakeup_fd(wakeup_w, warn_on_full_buffer=False)
    threading.Thread(target=answer_pokes, daemon=True).start()
    reporter = threading.Thread(target=report_signal, args=(wakeup_r,), daemon=True)
    reporter.start()
    try:
        block(url)
    except KeyboardInterrupt:
        # The signal helper speaks first, so a reader of SIGNAL-RECORDED never skips this line.
        reporter.join(10)
        say("INTERRUPTED")
        threading.Event().wait(HOLD_S)
        return
    say("RETURNED")


if __name__ == "__main__":
    main()
