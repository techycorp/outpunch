import asyncio

import pytest
from support.ws_server import HoldingServer, auth_error

from outpunch import ClientConfig, run_connection


# Own code only: the binding turns a failed connection into RuntimeError. Nothing here reads the
# OS's error text, and a listener on port 1 would fail the handshake with RuntimeError too, so
# this relies on no claim (the refusal itself is tests/claims/test_claim_run_connection.py).
# It runs on every platform, Windows included, where claim files aren't collected.
async def test_run_connection_must_raise_runtime_error_when_server_unreachable():
    config = ClientConfig(
        server_url="ws://127.0.0.1:1/ws",
        secret="secret",
        service="svc",
        forward_to="http://localhost:8080",
    )
    with pytest.raises(RuntimeError):
        await asyncio.wait_for(run_connection(config), 30)


# Own code: the binding turns the client's error into a RuntimeError carrying the client's text
# (outpunch-client's "auth rejected: {message}"). How that exception crosses into Python is
# pyo3-async-runtimes' part, the RAISES clause in tests/claims/test_claim_future_into_py.py.
async def test_run_connection_must_raise_runtime_error_with_the_client_error_text():
    with HoldingServer(lambda server: auth_error(server, "no such service")) as server:
        config = ClientConfig(server_url=server.url, secret="secret", service="svc")
        with pytest.raises(RuntimeError) as raised:
            await asyncio.wait_for(run_connection(config), 30)
    assert str(raised.value) == "auth rejected: no such service"
