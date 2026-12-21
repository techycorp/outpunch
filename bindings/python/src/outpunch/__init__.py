from outpunch import _core
from outpunch._core import ClientConfig, run

__all__ = ["ClientConfig", "run", "run_connection"]


async def run_connection(config: ClientConfig) -> None:
    """Run one tunnel connection until it ends; raises RuntimeError if it fails.

    Raises ValueError if a duration in config (reconnect_delay, request_timeout, ping_interval,
    idle_timeout) is NaN, infinite, negative or too large.
    """
    await _core.run_connection(config)
