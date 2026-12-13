# Claim:    nothing listens on 127.0.0.1 port 1, so the OS refuses run_connection's connect
#           there, and the error names the refusal ("Connection refused").
# Scope:    Linux and macOS loopback (the real tier recorded on macOS arm64; the fast tier also
#           runs port 1 in CI on ubuntu and macOS), through the Python binding's
#           `run_connection` (its tokio-tungstenite connect), awaited in a running event loop.
#           The faithful stand-in is port 1 itself, below the ephemeral range, so the OS never
#           hands it out. The wrong world (a listener) runs at an ephemeral loopback port, bound
#           and held for the run, not at port 1: a non-root bind of 127.0.0.1:1 is refused
#           (EACCES), and a listen on 0.0.0.0:1 from an unlisted Python could raise the macOS
#           firewall's prompt. That the error is a RuntimeError is the binding's own choice,
#           outside the claim: the body checks it outside `t.asserting()`, as own code. The
#           refusal is observed as the C library's "Connection refused" message, carried through
#           Rust's io::Error, tokio-tungstenite's error and outpunch-client's "could not connect:
#           {e}", so a dependency that stops passing the inner text on turns this red without
#           the OS changing.
# Relied on by: the binding's unreachable-server path: this claim replaces
#           tests/integration/test_run.py's test_run_connection_fails_when_server_unreachable,
#           which asserted only `pytest.raises(RuntimeError)`.
# Fails if: something listens there (`listening_port`: a listener that accepts and closes):
#           run_connection still raises RuntimeError, but "WebSocket protocol error: Handshake
#           not finished" (or "Connection reset by peer"), so the assertion on the refusal
#           fails. Exploratory runs (pilot, 2026-12-10, macOS): port 1 and a closed ephemeral
#           port gave "could not connect: IO error: Connection refused (os error 61)"; a URL with
#           no host gave "HTTP format error: invalid format"; an unresolvable host gave "failed to
#           lookup address information"; calling run_connection outside a running loop gave "no
#           running event loop".
# Control:  none of its own (`control=None`). A broken setup can't pass: the wrong world
#           (`listening_port`) must fail the refusal assertion and the unreachable value
#           (`nowhere`, refused before any connect) must fail too, so a setup where the
#           assertion can't fail, or one that refuses everything, is red. The assertion checks
#           the refusal's own text, never just "it raised".
"""PY12. The fast tier runs port 1 (faithful), a listener at an ephemeral loopback port (the wrong
world) and a hostless URL (unreachable); the real tier, under `nmax-real-guard`, runs port 1.

Worlds considered and not modelled: a port that drops packets (a firewall), where the connect
hangs: loopback has none here, and run_connection has no connect timeout of its own, so the 30 s
`wait_for` would end it with a TimeoutError, not the refusal; a URL the client refuses before
connecting, which is the unreachable stand-in."""

from __future__ import annotations

import asyncio
import socket
import threading
from collections.abc import Iterator

import nmax

from outpunch import ClientConfig, run_connection

REFUSED = "Connection refused"


def connect_error(url: str) -> str | None:
    """What run_connection to `url` raised, as "<type>: <message>", or None if it returned."""
    config = ClientConfig(
        server_url=url,
        secret="secret",
        service="svc",
        forward_to="http://localhost:8080",
    )

    async def attempt() -> None:
        await asyncio.wait_for(run_connection(config), 30)

    try:
        asyncio.run(attempt())
    except Exception as e:  # noqa: BLE001 - the claim reads whatever was raised
        return f"{type(e).__name__}: {e}"
    return None


def port_one() -> str:
    return "ws://127.0.0.1:1/ws"


def nowhere() -> str:
    """A URL with no host, which the client refuses before any connect: no DNS, no OS."""
    return "ws:///ws"


LOOPBACK = nmax.subject(about="os:tcp-loopback", real=port_one, unreachable=nowhere)


@nmax.stand_in(LOOPBACK)
def closed_port() -> str:
    """Port 1, outside the ephemeral range, so no other process is handed it between runs, and
    nothing here listens on it. (An ephemeral port bound and kept without listening isn't refused
    on macOS: the connect timed out after about 8 s, pilot, 2026-12-10.)"""
    return "ws://127.0.0.1:1/ws"


@nmax.stand_in(LOOPBACK)
def listening_port() -> Iterator[str]:
    """A listener that accepts each connection and closes it at once, at an ephemeral loopback
    port it holds for the run (bound to port 0, so no other process can take it)."""
    listener = socket.socket()
    listener.bind(("127.0.0.1", 0))
    listener.listen()
    stop = threading.Event()

    def serve() -> None:
        while not stop.is_set():
            try:
                accepted, _ = listener.accept()
            except OSError:
                return
            accepted.close()

    server = threading.Thread(target=serve, daemon=True)
    server.start()
    address = listener.getsockname()
    try:
        yield f"ws://127.0.0.1:{address[1]}/ws"
    finally:
        stop.set()
        # One more connection wakes the blocked accept, which then sees `stop`.
        socket.create_connection(address, timeout=5).close()
        server.join(timeout=5)
        listener.close()


@nmax.claim(
    LOOPBACK,
    statement=(
        "nothing listens on 127.0.0.1 port 1, so the OS refuses run_connection's connect there, "
        "and the error names the refusal"
    ),
    scope=(
        "Linux and macOS loopback (real tier recorded on macOS arm64), through the binding's "
        "run_connection awaited in a running event loop; the wrong world (a listener) runs at an "
        "ephemeral loopback port, not port 1, because a non-root bind of 127.0.0.1:1 is refused "
        "and a listen on 0.0.0.0:1 from an unlisted Python could raise the macOS firewall's prompt; "
        "the refusal is observed as the C library's \"Connection refused\" message, carried "
        "through Rust's io::Error, tokio-tungstenite's error and outpunch-client's \"could not "
        "connect: {e}\", so a dependency that stops passing the inner text on turns this red "
        "without the OS changing"
    ),
    version="any",
    control=None,
    faithful=[closed_port],
    fails_if=[listening_port],
)
def run_connection_is_refused(url: str, t: nmax.Run) -> None:
    raised = connect_error(url)
    # Own code, outside the claim: the binding raises RuntimeError for any failure.
    assert raised is None or raised.startswith("RuntimeError: "), raised
    with t.asserting():
        assert raised is not None, "run_connection returned"
        assert REFUSED in raised, raised
