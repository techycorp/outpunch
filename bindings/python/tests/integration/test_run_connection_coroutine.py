import asyncio
import inspect

import pytest

import outpunch
from outpunch import ClientConfig, run_connection


def unreachable() -> ClientConfig:
    return ClientConfig(
        server_url="ws://127.0.0.1:1/ws",
        secret="secret",
        service="svc",
        forward_to="http://localhost:8080",
    )


# Own code only: run_connection is a coroutine function, so asyncio.run accepts its result and the
# connection's own error comes out. The match on outpunch-client's "could not connect" prefix
# tells it apart from a RuntimeError raised before any connect ("no running event loop"). Nothing
# listens on port 1 here; a listener there would fail the handshake instead, and this test loudly.
def test_run_connection_must_be_a_coroutine_function():
    assert inspect.iscoroutinefunction(outpunch.run_connection)


def test_asyncio_run_must_raise_the_connection_runtime_error():
    with pytest.raises(RuntimeError, match="could not connect"):
        asyncio.run(run_connection(unreachable()))
