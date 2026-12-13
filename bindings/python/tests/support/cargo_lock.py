"""The version Cargo.lock pins for a crate: what the binding is built with (uv rebuilds it when
Cargo.lock changes, pyproject.toml's cache-keys). For nmax version probes."""

from __future__ import annotations

import re
from pathlib import Path

LOCK = Path(__file__).resolve().parents[4] / "Cargo.lock"


def locked_version(crate: str) -> str:
    """The single version Cargo.lock lists for `crate`; raises if it lists none or several."""
    versions = re.findall(
        rf'^name = "{re.escape(crate)}"\nversion = "([^"]+)"$', LOCK.read_text(), re.MULTILINE
    )
    if len(versions) != 1:
        raise LookupError(f"Cargo.lock lists {crate} at {versions or 'no version'}")
    return versions[0]
