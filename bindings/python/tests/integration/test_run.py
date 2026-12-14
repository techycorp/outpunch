import asyncio
import threading

import pytest
from support.ws_server import HoldingServer, auth_error

from outpunch import ClientConfig, run_connection

# How long the client may take to reach the server, and a cancelled task to settle.
CONNECT_S = 10.0
# How long something that happens at once in the right world may take.
PROMPT_S = 5.0
HOLD_S = 3600.0
# When a test drops a held connection it still waits on; past CONNECT_S, so a right world never
# reaches it.
BOUND_S = 30.0


def held(url: str) -> ClientConfig:
    """A config whose ping and idle timeouts are an hour, so only the test ends the connection."""
    return ClientConfig(
        server_url=url,
        secret="secret",
        service="svc",
        ping_interval=HOLD_S / 2,
        idle_timeout=HOLD_S,
    )


# The binding turns a failed connection into RuntimeError. Nothing here reads the OS's error text,
# and a listener on port 1 would fail the handshake with RuntimeError too.
async def test_run_connection_must_raise_runtime_error_when_server_unreachable():
    config = ClientConfig(
        server_url="ws://127.0.0.1:1/ws",
        secret="secret",
        service="svc",
        forward_to="http://localhost:8080",
    )
    with pytest.raises(RuntimeError):
        await asyncio.wait_for(run_connection(config), 30)


# The client's error reaches the caller's loop as a RuntimeError carrying the client's text
# (outpunch-client's "auth rejected: {message}"), through a future bound to that loop.
async def test_run_connection_must_raise_runtime_error_with_the_client_error_text():
    with HoldingServer(lambda server: auth_error(server, "no such service")) as server:
        config = ClientConfig(server_url=server.url, secret="secret", service="svc")
        with pytest.raises(RuntimeError) as raised:
            await asyncio.wait_for(run_connection(config), 30)
    assert str(raised.value) == "auth rejected: no such service"


async def test_run_connection_must_leave_the_caller_loop_free_while_connected():
    loop = asyncio.get_running_loop()
    # Filled on the server thread, once it has the client's auth message.
    answered: list[bool] = []

    def probe_then_reject(server: HoldingServer) -> None:
        ran = threading.Event()
        loop.call_soon_threadsafe(ran.set)
        answered.append(ran.wait(PROMPT_S))
        auth_error(server, "probed")

    with HoldingServer(probe_then_reject) as server:
        with pytest.raises(RuntimeError, match="auth rejected: probed"):
            await asyncio.wait_for(run_connection(held(server.url)), CONNECT_S)
    assert answered == [True], "the caller's loop ran nothing while the connection was up"


async def test_cancelling_the_task_awaiting_run_connection_must_close_its_connection():
    with HoldingServer() as server:
        # The client waits for its auth reply without a timeout, so a run_connection that blocks
        # this loop would hang the test; the drop ends the connection and gives the loop back.
        bound = threading.Timer(BOUND_S, server.drop)
        bound.start()
        try:
            task = asyncio.ensure_future(run_connection(held(server.url)))
            authed = await asyncio.to_thread(server.wait_handled, CONNECT_S)
            assert not server.dropped.is_set(), "run_connection blocked the caller's loop"
            if not authed:
                raise RuntimeError(f"the client never sent its auth message: {server.error!r}")
            if not server.is_open():
                raise RuntimeError("the connection wasn't open before the cancel")
            task.cancel()
            bound.cancel()
            with pytest.raises(asyncio.CancelledError):
                await asyncio.wait_for(task, CONNECT_S)
            closed = await asyncio.to_thread(server.wait_closed, PROMPT_S)
        finally:
            bound.cancel()
    assert closed, "the server read no EOF (or reset) after the cancel"
