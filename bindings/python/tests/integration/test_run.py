import asyncio

import pytest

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
