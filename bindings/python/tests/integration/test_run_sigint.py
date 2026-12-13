"""Ctrl-C during the blocking run(): our own binding's behaviour.

Each test runs a child Python (tests/support/blocking_child.py, mode `run`) whose main thread
blocks in outpunch.run() against a local WebSocket server that holds the connection unanswered
(a stand-in for our own server), then sends SIGINT to the child's pid, as Ctrl-C does. Python
having recorded the signal (its wakeup fd got the byte, SIGNAL-RECORDED) is the precondition:
without it, a missing interrupt would say nothing about run(). POSIX signals only; the file stays
out of collection on Windows (tests/conftest.py)."""

from __future__ import annotations

from support.child import Child
from support.ws_server import HoldingServer

# How long the child may take to connect, and its Python to record the signal: a child Python's
# start-up is slow on CI's macOS runners, and a green run never waits it out.
ENTER_S = 30.0
# How long something that happens at once in the right world may take.
PROMPT_S = 5.0


def interrupt_connected(server: HoldingServer, child: Child) -> None:
    """Wait until run() is connected, send SIGINT, and wait until the child's Python recorded it."""
    if not server.wait_handled(ENTER_S):
        raise RuntimeError(
            f"run() never connected; server error: {server.error!r}; "
            f"child stderr: {''.join(child.stderr)[-500:]}"
        )
    child.interrupt()
    recorded = child.first_of(("SIGNAL-RECORDED", "RETURNED", "INTERRUPTED"), ENTER_S)
    if recorded != "SIGNAL-RECORDED":
        raise RuntimeError(f"the child's Python never recorded the SIGINT: {recorded}")


def test_run_must_raise_keyboard_interrupt_on_sigint():
    with HoldingServer() as server, Child("run", server.url) as child:
        interrupt_connected(server, child)
        ending = child.first_of(("INTERRUPTED", "RETURNED"), PROMPT_S)
    assert ending == "INTERRUPTED", f"run() raised no KeyboardInterrupt: {ending}"


def test_run_must_close_its_connection_when_interrupted():
    with HoldingServer() as server, Child("run", server.url) as child:
        interrupt_connected(server, child)
        closed = server.wait_closed(PROMPT_S)
        # The child stays alive after KeyboardInterrupt: a close caused by its exit isn't run()'s.
        child.poke()
        if not child.expect("ALIVE", PROMPT_S):
            raise RuntimeError("the child wasn't alive after the close: its exit may have closed it")
    assert closed, "the server saw no close (EOF or reset) after the interrupt"
