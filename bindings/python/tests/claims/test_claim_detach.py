# Claim:    while run() blocks with its connection up, it doesn't hold the GIL: another Python
#           thread takes it and runs.
# Scope:    outpunch.run() called on the main thread of a child Python (the test's interpreter),
#           connected to a local WebSocket server on 127.0.0.1 that holds the connection
#           without answering the auth message (a stand-in for our own server); the other
#           thread is a helper started before run(), which must answer a poke within 5 s.
#           Checked at one moment while run() blocks, not for its whole life. The mechanism is
#           PyO3's Python::detach around tokio's block_on (bindings/python/src/lib.rs).
# Relied on by: run()'s docstring ("a blocking call that releases the GIL"); anyone running
#           run() on one thread while Python keeps working on others. Also the SIGINT claim
#           below, whose signal helper must run while run() blocks.
# Fails if: run() holds the GIL while it blocks (`gil_holding_write`: a native call through
#           ctypes.PyDLL, which keeps the GIL, blocked in a write to a pipe the test stops
#           reading after its first byte): the helper never gets the GIL, so no ALIVE arrives
#           and `alive` is False.
# Control:  none of its own; a positive claim. The unreachable value (`exits`: the child's main
#           thread returns at once) errors on the precondition that the main thread entered its
#           blocking call. The faithful `releasing_sleep` (time.sleep, which releases the GIL)
#           passes with the same measurement.
#
# Claim:    a SIGINT that Python recorded while run() blocks raises no KeyboardInterrupt within
#           5 s.
# Scope:    as above, with SIGINT sent to the child's pid, as Ctrl-C sends it to the foreground
#           process. "Recorded" is Python's C-level handler having run: the child's wakeup fd
#           (signal.set_wakeup_fd) got the byte. The helper threads block SIGINT, so it lands on
#           the main thread or one of tokio's worker threads (a user's own threads might take it
#           too; that changes nothing while the main thread can't return to the interpreter).
#           The mechanism: Python runs a signal's handler only on the main thread, between
#           bytecodes, and run()'s Python::detach around block_on never returns.
# Relied on by: nothing that works: run() runs forever, and users expect Ctrl-C to stop it.
#           This claim records that it doesn't (a product bug, docs/future.md), so a fix turns
#           it red, to be rewritten with the fix.
# Fails if: the main thread returns to the interpreter on the signal (`releasing_sleep`:
#           time.sleep returns on EINTR and Python raises KeyboardInterrupt): the child prints
#           INTERRUPTED and the assertion fails. That is the only reachable alternative: if
#           run() returned for any reason, Python would raise the pending KeyboardInterrupt at
#           the next bytecode, which is the same observable.
# Control:  the allowed case, in the same run, as preconditions outside the clause: the signal
#           must be recorded (a setup where it never arrives errors), and the child must still
#           be running afterwards. The assertion checks the interrupt's own signature, the
#           INTERRUPTED line printed from `except KeyboardInterrupt`, never just silence.
"""The detach claims: the GIL and SIGINT while run() blocks.

Both run a child process (tests/support/blocking_child.py) whose main thread blocks in one call
and whose helper threads report what they can do meanwhile. The subject's value names that call.

Worlds considered and not modelled: a run() that returns on its own (a server that closes the
connection makes run() reconnect, still inside block_on); a free-threaded Python, which has no
GIL to release (CI and the gate use GIL builds); a run() that returns quietly on SIGINT, which
isn't reachable while Python's default SIGINT handler is installed (see the second Fails if)."""

from __future__ import annotations

from collections.abc import Callable
from dataclasses import dataclass

import nmax
from support.cargo_lock import locked_version
from support.child import Child
from support.ws_server import HoldingServer

# How long the main thread may take to enter its blocking call, and the signal to be recorded.
ENTER_S = 10.0
# How long something that happens at once in the right world may take.
PROMPT_S = 5.0


@dataclass(frozen=True)
class Blocker:
    """What the child's main thread blocks in, and how the test sees it has entered the call."""

    mode: str
    entered: Callable[[Child, HoldingServer], bool]


def connected(child: Child, server: HoldingServer) -> bool:
    """run() is inside block_on once the server has the client's auth message."""
    del child
    return server.wait_handled(ENTER_S)


def announced(child: Child, server: HoldingServer) -> bool:
    del server
    return child.expect("BLOCKING", ENTER_S)


def writing(child: Child, server: HoldingServer) -> bool:
    del server
    return child.read_inside(ENTER_S)


def real_run() -> Blocker:
    return Blocker("run", connected)


def exits() -> Blocker:
    return Blocker("exit", announced)


def pyo3_version(blocker: Blocker) -> str:
    del blocker
    return locked_version("pyo3")


DETACH = nmax.subject(
    about="cargo:pyo3", real=real_run, unreachable=exits, version_probe=pyo3_version
)


@nmax.stand_in(DETACH)
def releasing_sleep() -> Blocker:
    """time.sleep: releases the GIL, and returns to the interpreter on a signal."""
    return Blocker("sleep", announced)


@nmax.stand_in(DETACH)
def gil_holding_write() -> Blocker:
    """One write() through ctypes.PyDLL, which keeps the GIL, that never completes."""
    return Blocker("gil_held", writing)


def enter(blocker: Blocker, child: Child, server: HoldingServer) -> None:
    if not blocker.entered(child, server):
        raise RuntimeError(
            f"{blocker.mode}: the main thread never entered its blocking call; "
            f"server error: {server.error!r}; child stderr: {''.join(child.stderr)[-500:]}"
        )


@nmax.claim(
    DETACH,
    statement=(
        "while run() blocks with its connection up, it doesn't hold the GIL: another Python "
        "thread takes it and runs"
    ),
    scope=(
        "outpunch.run() on the main thread of a child Python, connected to a local WebSocket "
        "server on 127.0.0.1 that holds the connection unanswered; the other thread is a helper "
        "started before run(), which must answer a poke within 5 s; checked at one moment while "
        "run() blocks; the mechanism is PyO3's Python::detach around tokio's block_on"
    ),
    version=">=0.28.2, <0.29",
    control=None,
    faithful=[releasing_sleep],
    fails_if=[gil_holding_write],
)
def run_releases_the_gil(blocker: Blocker, t: nmax.Run) -> None:
    with HoldingServer() as server, Child(blocker.mode, server.url) as child:
        enter(blocker, child, server)
        child.poke()
        alive = child.expect("ALIVE", PROMPT_S)
    with t.asserting():
        assert alive, "no other Python thread ran while the main thread blocked"


@nmax.claim(
    DETACH,
    statement="a SIGINT that Python recorded while run() blocks raises no KeyboardInterrupt within 5 s",
    scope=(
        "outpunch.run() on the main thread of a child Python, connected to a local WebSocket "
        "server on 127.0.0.1 that holds the connection unanswered; SIGINT sent to the child's "
        "pid, as Ctrl-C sends it; recorded means the child's wakeup fd got the byte; the helper "
        "threads block SIGINT; the mechanism: Python runs handlers only on the main thread "
        "between bytecodes, and run()'s Python::detach around tokio's block_on never returns"
    ),
    version=">=0.28.2, <0.29",
    control=None,
    fails_if=[releasing_sleep],
)
def sigint_does_not_interrupt_run(blocker: Blocker, t: nmax.Run) -> None:
    with HoldingServer() as server, Child(blocker.mode, server.url) as child:
        enter(blocker, child, server)
        child.interrupt()
        if not child.expect("SIGNAL-RECORDED", ENTER_S):
            raise RuntimeError(f"{blocker.mode}: the child's Python never recorded the SIGINT")
        interrupted = child.expect("INTERRUPTED", PROMPT_S)
        if not interrupted and not child.running():
            raise RuntimeError(f"{blocker.mode}: the child stopped without KeyboardInterrupt")
    with t.asserting():
        assert not interrupted, "the main thread raised KeyboardInterrupt"
