"""A child process whose main thread blocks in one call, for the detach claims.

    python blocking_child.py <mode> <server-url> <inside-fd>

The main thread installs Python's SIGINT wakeup fd, starts two helper threads, then blocks:

- `run`: `outpunch.run()` against the server URL (the real subject: PyO3's detach). The test sees
  it is inside when the server receives the client's auth message.
- `sleep`: `time.sleep`, a native call that releases the GIL and returns to the interpreter on a
  signal. It prints `BLOCKING` just before.
- `gil_held`: one `write()` through `ctypes.PyDLL`, which keeps the GIL for the whole call, of
  more bytes than any pipe holds, to `<inside-fd>`. The parent reads its first bytes, which
  proves the main thread is inside the call, then never reads again, so the call never returns.
- `exit`: returns at once (the unreachable value).

Helper threads, both with SIGINT blocked so a process-directed SIGINT goes to the main thread
unless the subject started threads of its own (tokio's workers, in `run`):

- each `poke` line on stdin is answered with `ALIVE`: the line can only be printed once the
  helper holds the GIL;
- a byte on the wakeup fd (written by Python's C-level signal handler) prints `SIGNAL-RECORDED`.

If the call returns, the main thread prints `RETURNED` at once. On KeyboardInterrupt it first
waits (bounded) for the signal helper, so `SIGNAL-RECORDED` comes before `INTERRUPTED`, then stays
alive (still answering pokes) until killed, so a connection that closes afterwards was closed by
the call, not by the process exiting."""

from __future__ import annotations

import ctypes
import os
import signal
import sys
import threading
import time

from outpunch import ClientConfig, run

# Larger than any pipe's buffer (Linux 64 KiB by default, macOS at most 64 KiB).
UNDRAINABLE = 8 * 1024 * 1024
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


def block(mode: str, url: str, inside_fd: int) -> None:
    if mode == "run":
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
    elif mode == "sleep":
        say("BLOCKING")
        time.sleep(HOLD_S)
    elif mode == "gil_held":
        data = b"x" * UNDRAINABLE
        ctypes.PyDLL(None).write(inside_fd, data, len(data))


def main() -> None:
    mode, url, inside_fd = sys.argv[1], sys.argv[2], int(sys.argv[3])
    wakeup_r, wakeup_w = os.pipe()
    os.set_blocking(wakeup_w, False)
    signal.set_wakeup_fd(wakeup_w, warn_on_full_buffer=False)
    threading.Thread(target=answer_pokes, daemon=True).start()
    reporter = threading.Thread(target=report_signal, args=(wakeup_r,), daemon=True)
    reporter.start()
    if mode == "exit":
        return
    try:
        block(mode, url, inside_fd)
    except KeyboardInterrupt:
        # The signal helper speaks first, so a reader of SIGNAL-RECORDED never skips this line.
        reporter.join(10)
        say("INTERRUPTED")
        threading.Event().wait(HOLD_S)
        return
    say("RETURNED")


if __name__ == "__main__":
    main()
