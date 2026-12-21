import math

import pytest

from outpunch import ClientConfig, run_connection

BAD_SECONDS = [
    pytest.param(math.nan, id="nan"),
    pytest.param(math.inf, id="infinity"),
    pytest.param(-1.0, id="negative"),
    pytest.param(1e300, id="too-large"),
]


@pytest.mark.parametrize("value", BAD_SECONDS)
async def test_run_connection_must_raise_value_error_for_a_duration_no_tunnel_can_use(value: float) -> None:
    c = ClientConfig(server_url="ws://127.0.0.1:9/ws", secret="s", service="svc", ping_interval=value)
    with pytest.raises(ValueError, match="ping_interval"):
        await run_connection(c)


def test_config_defaults():
    c = ClientConfig(server_url="ws://x", secret="s", service="svc")
    assert c.forward_to == "http://localhost:8080"
    assert c.reconnect_delay == 5.0
    assert c.request_timeout == 25.0
    assert c.ping_interval == 30.0
    assert c.idle_timeout == 75.0


def test_config_heartbeat_settings():
    c = ClientConfig(server_url="ws://x", secret="s", service="svc", ping_interval=10.0, idle_timeout=25.0)
    assert c.ping_interval == 10.0
    assert c.idle_timeout == 25.0


def test_config_custom_values():
    c = ClientConfig(
        server_url="wss://example.com/ws",
        secret="my-secret",
        service="my-app",
        forward_to="http://localhost:9000",
        reconnect_delay=10.0,
        request_timeout=30.0,
    )
    assert c.server_url == "wss://example.com/ws"
    assert c.secret == "my-secret"
    assert c.service == "my-app"
    assert c.forward_to == "http://localhost:9000"
    assert c.reconnect_delay == 10.0
    assert c.request_timeout == 30.0


def test_config_repr():
    c = ClientConfig(server_url="ws://x", secret="s", service="svc")
    r = repr(c)
    assert "ws://x" in r
    assert "svc" in r
    assert "http://localhost:8080" in r


def test_config_fields_mutable():
    c = ClientConfig(server_url="ws://x", secret="s", service="svc")
    c.forward_to = "http://localhost:3000"
    assert c.forward_to == "http://localhost:3000"
    c.reconnect_delay = 15.0
    assert c.reconnect_delay == 15.0
