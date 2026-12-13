"""Drives tests/support/blocking_child.py from the test process, every wait bounded."""

from __future__ import annotations

import os
import queue
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path
from types import TracebackType

SCRIPT = Path(__file__).with_name("blocking_child.py")
# What `Child.first_of` answers when the child's stdout ended first.
ENDED = "<stdout ended>"


class Child:
    """One blocking child, killed on exit. Stateful: a process, its pipes and reader threads."""

    def __init__(self, mode: str, url: str) -> None:
        self._inside_r, inside_w = os.pipe()
        self.process = subprocess.Popen(
            [sys.executable, str(SCRIPT), mode, url, str(inside_w)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            pass_fds=(inside_w,),
            text=True,
        )
        os.close(inside_w)
        # None marks the end of the child's stdout.
        self._lines: queue.Queue[str | None] = queue.Queue()
        self.stderr: list[str] = []
        threading.Thread(target=self._read_stdout, daemon=True).start()
        threading.Thread(target=self._read_stderr, daemon=True).start()

    def __enter__(self) -> Child:
        return self

    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc: BaseException | None,
        tb: TracebackType | None,
    ) -> None:
        self.process.kill()
        self.process.wait(10)
        os.close(self._inside_r)

    def first_of(self, lines: tuple[str, ...], timeout: float) -> str | None:
        """The first of `lines` the child prints within `timeout` (other lines are skipped),
        ENDED if its stdout ends first, or None if neither happens in time."""
        deadline = time.monotonic() + timeout
        try:
            while (got := self._lines.get(timeout=max(0.0, deadline - time.monotonic()))) not in (
                lines
            ):
                if got is None:
                    self._lines.put(None)
                    return ENDED
            return got
        except queue.Empty:
            return None

    def expect(self, line: str, timeout: float) -> bool:
        """True if the child prints `line` within `timeout`; earlier lines are skipped."""
        return self.first_of((line,), timeout) == line

    def poke(self) -> None:
        assert self.process.stdin is not None
        self.process.stdin.write("poke\n")
        self.process.stdin.flush()

    def interrupt(self) -> None:
        """SIGINT to the child process, as Ctrl-C sends it to the foreground process."""
        os.kill(self.process.pid, signal.SIGINT)

    def running(self) -> bool:
        return self.process.poll() is None

    def read_inside(self, timeout: float) -> bool:
        """True if the first bytes of the child's `gil_held` write arrive within `timeout`. Reads
        only those, so the write can never finish."""
        ready = threading.Event()

        def read() -> None:
            if os.read(self._inside_r, 1):
                ready.set()

        threading.Thread(target=read, daemon=True).start()
        return ready.wait(timeout)

    def _read_stdout(self) -> None:
        assert self.process.stdout is not None
        for line in self.process.stdout:
            self._lines.put(line.strip())
        self._lines.put(None)

    def _read_stderr(self) -> None:
        assert self.process.stderr is not None
        self.stderr.extend(self.process.stderr)
