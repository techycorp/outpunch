"""Pick the CI suite groups a change affects, from the paths it changes.

    git diff --name-only BASE HEAD | python scripts/ci_paths.py

Reads one changed path per line on stdin and prints one `group=true|false` line per group, the
format of $GITHUB_OUTPUT. An empty list (the diff could not be taken) runs everything.
Standard library only, like version.py and license.py.

Groups and the CI jobs they gate (.github/workflows/ci.yml):
    rust     rust-test, rust-lint
    python   python-test
    node     node-test, node-claims
    ruby     ruby-test, ruby-platform-gem, ruby-source-gem
    license  license-shipped
    release  release-guard
    scripts  scripts-test
"""

import sys
from collections.abc import Iterable
from pathlib import PurePosixPath

GROUPS = ("rust", "python", "node", "ruby", "license", "release", "scripts")
EVERYTHING = frozenset(GROUPS)
NOTHING: frozenset[str] = frozenset()

# No CI suite reads these. AGENTS.md and CLAUDE.md are agent instructions, not docs, but nothing in
# CI exercises them, so running suites for them would prove nothing. spec/ holds the TLA+ models,
# which run locally only (just tla-all).
UNTESTED_DIRS = ("docs/", "spec/")
AGENT_INSTRUCTIONS = ("AGENTS.md", "CLAUDE.md")

PACKAGE_DIRS = ("crates/", "bindings/", "adapters/")

# Workspace members outside crates/: `cargo test` and clippy build them, and their lib_tests.rs
# run under rust-test.
RUST_BINDINGS = {"bindings/python/": "python", "bindings/node/": "node"}
BINDINGS = {**RUST_BINDINGS, "bindings/ruby/": "ruby", "adapters/ruby/": "ruby"}

# The packaging check: every package directory's files decide what that package ships.
PACKAGED = frozenset({"license", "release"})


def is_untested(path: str) -> bool:
    name = PurePosixPath(path).name
    in_package = path.startswith(PACKAGE_DIRS)
    return name in AGENT_INSTRUCTIONS or path.startswith(UNTESTED_DIRS) or (name.endswith(".md") and not in_package)


def is_packaging_only(path: str) -> bool:
    # A package's LICENSE copy and README ship in the package but no suite reads them.
    name = PurePosixPath(path).name
    return name == "LICENSE" or (name.endswith(".md") and path.startswith(PACKAGE_DIRS))


def is_rust_source(path: str) -> bool:
    name = PurePosixPath(path).name
    return name.endswith(".rs") or name == "Cargo.toml"


def binding_groups(path: str) -> frozenset[str] | None:
    prefix = next((p for p in BINDINGS if path.startswith(p)), None)
    if prefix is None:
        return None
    rust = {"rust"} if prefix in RUST_BINDINGS and is_rust_source(path) else set()
    return frozenset({BINDINGS[prefix], *rust}) | PACKAGED


def groups_for_path(path: str) -> frozenset[str]:
    if is_untested(path):
        return NOTHING
    if is_packaging_only(path):
        return PACKAGED
    # crates/ is the core every binding builds on; everything unmapped is a shared input
    # (Cargo.toml, Cargo.lock, justfile, scripts/, .github/, mise.toml, toolchain pins) or unknown.
    found = binding_groups(path)
    return EVERYTHING if found is None else found


def groups_for(paths: Iterable[str]) -> frozenset[str]:
    changed = [p.strip() for p in paths if p.strip()]
    return frozenset().union(*(groups_for_path(p) for p in changed)) if changed else EVERYTHING


def render(groups: frozenset[str]) -> str:
    return "\n".join(f"{group}={str(group in groups).lower()}" for group in GROUPS)


if __name__ == "__main__":
    print(render(groups_for(sys.stdin.read().splitlines())))
