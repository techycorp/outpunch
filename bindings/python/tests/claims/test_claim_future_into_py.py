# Claim:    _core.run_connection(), called in a running asyncio loop, returns an asyncio.Future
#           bound to that loop (BOUND); the loop keeps running other callbacks while the
#           connection is up (OFF_LOOP); awaiting the future raises the exception the Rust
#           future returned, unchanged in type and message (RAISES).
# Scope:    pyo3-async-runtimes' tokio future_into_py, through outpunch._core.run_connection()
#           (the extension's function itself, not any Python wrapper) against a local
#           WebSocket server on 127.0.0.1 (a stand-in for our own server) that rejects the auth
#           with a marker message; the loop is probed from the server thread once it has the
#           auth message, answered within 5 s. What RAISES compares against is our own code's
#           error: outpunch-client's "auth rejected: {message}" mapped to RuntimeError by
#           bindings/python/src/lib.rs (that mapping has its own ordinary test in
#           tests/integration/test_run.py); the claim is that it crosses into Python as built.
# Relied on by: every async caller: `await run_connection(config)` in their loop (BOUND), the
#           loop staying free for their other work while the tunnel runs (OFF_LOOP), and
#           failures reaching them as the RuntimeError with the client's text (RAISES); and
#           outpunch.run_connection (bindings/python/src/outpunch/__init__.py), the async def
#           wrapper that creates this future inside its coroutine on the running loop (BOUND),
#           awaits it so the loop stays free (OFF_LOOP) and lets its error through unchanged
#           (RAISES).
# Fails if: BOUND: the future is bound to another loop (`other_loop`: run_connection called on
#           a loop of its own in a thread, as pyo3-asyncio's global-loop design did): get_loop()
#           isn't the caller's loop. OFF_LOOP: the Rust future runs on the caller's thread
#           (`loop_blocking`: the call blocks until the connection ends): the server's probe
#           of the loop goes unanswered. RAISES: the error is dropped (`swallowed`: the future
#           resolves to None), rewrapped (`rewrapped`: another type and text) or given another text
#           (`retexted`: a RuntimeError, but prefixed). RAISES needs
#           BOUND: a future of another loop can't be awaited from this one.
# Control:  none of its own: positive claims. The unreachable value (`refuse`: the call raises
#           before any connect) errors.
#
# Claim:    cancelling the asyncio task that awaits _core.run_connection()'s future drops the Rust
#           future: its connection closes.
# Scope:    as above, with a server that holds the connection unanswered and a client whose
#           ping and idle timeouts are an hour, so nothing else closes it; "closes" is the
#           server reading EOF (or a reset) within 5 s of the cancel. The connection is checked
#           open right before the cancel.
# Relied on by: callers that stop a tunnel by cancelling the task that awaits it: without it
#           the connection would stay up, forwarding requests, after the caller gave up on it;
#           and outpunch.run_connection (bindings/python/src/outpunch/__init__.py), whose task's
#           cancel cancels the future it awaits.
# Fails if: the cancel doesn't reach the Rust future (`detached`: the connection runs on a loop
#           of its own and the caller's future is only fed its result, as pyo3-asyncio before
#           0.15): the server reads no EOF and the assertion fails.
# Control:  none of its own: a positive claim (an effect, EOF, must be seen). The unreachable
#           value errors; the preconditions (auth received, connection open before the cancel)
#           error in a broken setup.
"""The future_into_py claims: how _core.run_connection()'s awaitable behaves in the caller's loop.

Worlds considered and not modelled: a future that never completes on failure (a hang), which the
10 s `wait_for` turns into a TimeoutError, failing RAISES like `swallowed` does; a cancel that
reaches the Rust future only at its next wake-up, which here never comes (the server is silent),
so it is `detached`'s observable."""

from __future__ import annotations

import asyncio
import queue
import threading
from collections.abc import Awaitable, Callable
from dataclasses import dataclass

import nmax
from support.cargo_lock import locked_version
from support.ws_server import HoldingServer, auth_error

from outpunch._core import ClientConfig, run_connection

Start = Callable[[ClientConfig], Awaitable[None]]

MARKER = "rejected by the claim's server ✓ 42"
# How long the client may take to reach the server, and a future to settle.
SETTLE_S = 10.0
# How long something that happens at once in the right world may take.
PROMPT_S = 5.0
HOLD_S = 3600.0


def config(url: str) -> ClientConfig:
    return ClientConfig(
        server_url=url,
        secret="secret",
        service="svc",
        ping_interval=HOLD_S / 2,
        idle_timeout=HOLD_S,
    )


def refuse(config: ClientConfig) -> Awaitable[None]:
    raise ConnectionRefusedError(f"unreachable: nothing runs {config.server_url}")


def real_start() -> Start:
    return run_connection


def unreachable_start() -> Start:
    return refuse


def runtimes_version(start: Start) -> str:
    del start
    return locked_version("pyo3-async-runtimes")


FUTURE_INTO_PY = nmax.subject(
    about="cargo:pyo3-async-runtimes",
    real=real_start,
    unreachable=unreachable_start,
    version_probe=runtimes_version,
)


def on_own_loop(config: ClientConfig, started: Callable[[asyncio.Future[None]], None]) -> None:
    """Runs the real run_connection on a new loop in a new thread, handing its future to
    `started` from that thread, and returns once the connection ended."""

    async def connect() -> None:
        future = run_connection(config)
        started(future)
        try:
            await future
        except Exception:  # noqa: BLE001 - the outcome reaches the caller through `started`
            pass

    asyncio.run(connect())


@nmax.stand_in(FUTURE_INTO_PY)
def other_loop() -> Start:
    def start(config: ClientConfig) -> Awaitable[None]:
        handed: queue.Queue[asyncio.Future[None]] = queue.Queue()
        threading.Thread(target=on_own_loop, args=(config, handed.put), daemon=True).start()
        return handed.get(timeout=SETTLE_S)

    return start


@nmax.stand_in(FUTURE_INTO_PY)
def loop_blocking() -> Start:
    def start(config: ClientConfig) -> Awaitable[None]:
        loop = asyncio.get_running_loop()
        inner: list[asyncio.Future[None]] = []
        connection = threading.Thread(target=on_own_loop, args=(config, inner.append))
        connection.start()
        connection.join(SETTLE_S * 3)
        out: asyncio.Future[None] = loop.create_future()
        settle_from(inner[0] if inner else None, out)
        return out

    return start


def settle_from(inner: asyncio.Future[None] | None, out: asyncio.Future[None]) -> None:
    """Give `out` the outcome of the finished `inner` (None: no connection was made)."""
    error = inner.exception() if inner is not None and inner.done() else None
    if error is not None:
        out.set_exception(error)
    else:
        out.set_result(None)


def relayed(transform: Callable[[asyncio.Future[None], asyncio.Future[None]], None]) -> Start:
    """A start whose future is fed from the real one through `transform`, on the caller's loop."""

    def start(config: ClientConfig) -> Awaitable[None]:
        out: asyncio.Future[None] = asyncio.get_running_loop().create_future()
        run_connection(config).add_done_callback(lambda inner: transform(inner, out))
        return out

    return start


@nmax.stand_in(FUTURE_INTO_PY)
def swallowed() -> Start:
    def drop(inner: asyncio.Future[None], out: asyncio.Future[None]) -> None:
        del inner
        out.set_result(None)

    return relayed(drop)


@nmax.stand_in(FUTURE_INTO_PY)
def rewrapped() -> Start:
    def rewrap(inner: asyncio.Future[None], out: asyncio.Future[None]) -> None:
        out.set_exception(Exception(f"rust future failed: {inner.exception()}"))

    return relayed(rewrap)


@nmax.stand_in(FUTURE_INTO_PY)
def retexted() -> Start:
    def retext(inner: asyncio.Future[None], out: asyncio.Future[None]) -> None:
        out.set_exception(RuntimeError(f"rust future failed: {inner.exception()}"))

    return relayed(retext)


@nmax.stand_in(FUTURE_INTO_PY)
def detached() -> Start:
    def start(config: ClientConfig) -> Awaitable[None]:
        loop = asyncio.get_running_loop()
        out: asyncio.Future[None] = loop.create_future()

        def settle(inner: asyncio.Future[None]) -> None:
            if not out.done():
                settle_from(inner, out)

        def started(inner: asyncio.Future[None]) -> None:
            inner.add_done_callback(lambda f: forward(loop, settle, f))

        threading.Thread(target=on_own_loop, args=(config, started), daemon=True).start()
        return out

    return start


def forward(
    loop: asyncio.AbstractEventLoop,
    settle: Callable[[asyncio.Future[None]], None],
    inner: asyncio.Future[None],
) -> None:
    try:
        loop.call_soon_threadsafe(settle, inner)
    except RuntimeError:
        pass  # the caller's loop already closed


@dataclass(frozen=True)
class Rejected:
    """What one rejected connection showed."""

    authed: bool
    bound: bool
    loop_answered: bool
    raised: BaseException | None


async def rejected(start: Start) -> Rejected:
    loop = asyncio.get_running_loop()
    answers: list[bool] = []

    def probe_then_reject(server: HoldingServer) -> None:
        answered = threading.Event()
        loop.call_soon_threadsafe(answered.set)
        answers.append(answered.wait(PROMPT_S))
        auth_error(server, MARKER)

    with HoldingServer(probe_then_reject) as server:
        future = start(config(server.url))
        bound = isinstance(future, asyncio.Future) and future.get_loop() is loop
        raised: BaseException | None = None
        try:
            await asyncio.wait_for(future, SETTLE_S)
        except Exception as e:  # noqa: BLE001 - the claim reads whatever was raised
            raised = e
        authed = await asyncio.to_thread(server.wait_handled, SETTLE_S)
    return Rejected(authed, bound, answers == [True], raised)


@nmax.claim(
    FUTURE_INTO_PY,
    clauses={
        "BOUND": "_core.run_connection(), called in a running asyncio loop, returns an "
        "asyncio.Future bound to that loop",
        "OFF_LOOP": "the loop keeps running other callbacks while the connection is up",
        "RAISES": "awaiting the future raises the exception the Rust future returned, unchanged "
        "in type and message",
    },
    scope=(
        "tokio future_into_py through outpunch._core.run_connection() against a local "
        "WebSocket server on "
        "127.0.0.1 that rejects the auth with a marker; the loop is probed from the server "
        "thread once it has the auth message, answered within 5 s; the exception compared is "
        "our own code's RuntimeError('auth rejected: <marker>')"
    ),
    version=">=0.28.0, <0.29",
    needs={"RAISES": ["BOUND"]},
    control=None,
    fails_if={
        "BOUND": [other_loop],
        "OFF_LOOP": [loop_blocking],
        "RAISES": [swallowed, rewrapped, retexted],
    },
)
def run_connection_future(start: Start, t: nmax.Run) -> None:
    seen = asyncio.run(rejected(start))
    if not seen.authed:
        raise RuntimeError("the client never sent its auth message to the server")
    with t.clause("BOUND"):
        assert seen.bound, "the future isn't an asyncio.Future of the caller's loop"
    with t.clause("OFF_LOOP"):
        assert seen.loop_answered, "the caller's loop ran nothing while the connection was up"
    with t.clause("RAISES"):
        assert seen.raised is not None, "awaiting the future raised nothing"
        assert type(seen.raised) is RuntimeError, repr(seen.raised)
        assert str(seen.raised) == f"auth rejected: {MARKER}", repr(seen.raised)


@dataclass(frozen=True)
class Cancelled:
    """What cancelling one held connection's task showed."""

    authed: bool
    open_before: bool
    closed: bool


async def cancelled(start: Start) -> Cancelled:
    async def wait_on(awaitable: Awaitable[None]) -> None:
        await awaitable

    with HoldingServer() as server:
        task = asyncio.ensure_future(wait_on(start(config(server.url))))
        authed = await asyncio.to_thread(server.wait_handled, SETTLE_S)
        open_before = authed and server.is_open()
        task.cancel()
        try:
            await asyncio.wait_for(task, SETTLE_S)
        except asyncio.CancelledError:
            pass
        closed = authed and await asyncio.to_thread(server.wait_closed, PROMPT_S)
    return Cancelled(authed, open_before, closed)


@nmax.claim(
    FUTURE_INTO_PY,
    statement=(
        "cancelling the asyncio task that awaits _core.run_connection()'s future drops the Rust "
        "future: its connection closes"
    ),
    scope=(
        "tokio future_into_py through outpunch._core.run_connection() against a local "
        "WebSocket server on "
        "127.0.0.1 that holds the connection unanswered, with hour-long ping and idle timeouts; "
        "closes means the server reads EOF or a reset within 5 s of the cancel; the connection "
        "is checked open right before it"
    ),
    version=">=0.28.0, <0.29",
    control=None,
    fails_if=[detached],
)
def cancel_drops_the_connection(start: Start, t: nmax.Run) -> None:
    seen = asyncio.run(cancelled(start))
    if not (seen.authed and seen.open_before):
        raise RuntimeError(f"the connection wasn't up and open before the cancel: {seen}")
    with t.asserting():
        assert seen.closed, "the server read no EOF after the cancel"
