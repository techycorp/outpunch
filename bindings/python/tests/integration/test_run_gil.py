"""run() releases the GIL while it blocks: our own binding's Python::detach around block_on.

The test runs a child Python (tests/support/blocking_child.py, mode `run`) whose main thread
blocks in outpunch.run() against a local WebSocket server that holds the connection unanswered
(a stand-in for our own server), then pokes the child's helper thread, which can answer only
once it holds the GIL. POSIX only, like the child; the file stays out of collection on Windows
(tests/conftest.py)."""

from __future__ import annotations

from support.child import Child
from support.ws_server import HoldingServer

# How long the child may take to connect: a child Python's start-up is slow on CI's macOS
# runners, and a green run never waits it out.
ENTER_S = 30.0
# How long something that happens at once in the right world may take.
PROMPT_S = 5.0


def test_run_must_let_other_python_threads_run_while_it_blocks():
    with HoldingServer() as server, Child("run", server.url) as child:
        if not server.wait_handled(ENTER_S):
            raise RuntimeError(
                f"run() never connected; server error: {server.error!r}; "
                f"child stderr: {''.join(child.stderr)[-500:]}"
            )
        child.poke()
        answer = child.first_of(("ALIVE", "RETURNED", "INTERRUPTED"), PROMPT_S)
    assert answer == "ALIVE", f"no other Python thread ran while run() blocked: {answer}"
