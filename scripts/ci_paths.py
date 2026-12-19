"""Pick the CI suite groups a change affects, from the paths it changes.

    git diff --name-only --no-renames BASE HEAD | python scripts/ci_paths.py
    python scripts/ci_paths.py diff RANGE "$GITHUB_OUTPUT"   CI's changes job
    python scripts/ci_paths.py verdict <<<"$NEEDS"          CI's ci-ok job, NEEDS = toJSON(needs)

Takes the changed paths (one per line on stdin, or `git diff` of RANGE) and prints, or appends to
the output file, one `group=true|false` line per group, the format of $GITHUB_OUTPUT. An empty
list, or a range git can't diff, runs everything. `verdict` exits 1 unless the changes job set
every group to true or false and each suite job succeeded, or was skipped with its group off.
Standard library only, like version.py and license.py.

Groups and the CI jobs they gate (.github/workflows/ci.yml):
    rust       rust-test, rust-lint
    python     python-test
    node       node-test
    ruby       ruby-test, ruby-platform-gem, ruby-source-gem
    license    license-shipped
    release    release-guard
    packaging  package-files
    scripts    scripts-test

Docs, spec/, agent instructions and the README of a package we don't publish run nothing. A
LICENSE (the root or a package's copy) or a .md in a published package's directory runs only
packaging, which checks in seconds what such a change can break (scripts/package_files.py).
"""

import json
import subprocess
import sys
from collections.abc import Iterable, Mapping
from pathlib import Path, PurePosixPath

from license import PACKAGE_DIRS as PUBLISHED_PACKAGE_DIRS

GROUPS = ("rust", "python", "node", "ruby", "license", "release", "packaging", "scripts")
EVERYTHING = frozenset(GROUPS)
NOTHING: frozenset[str] = frozenset()

# No CI suite reads these. AGENTS.md and CLAUDE.md are agent instructions, not docs, but nothing in
# CI exercises them, so running suites for them would prove nothing. spec/ holds the TLA+ models,
# which run locally only (just tla-all).
UNTESTED_DIRS = ("docs/", "spec/")
AGENT_INSTRUCTIONS = ("AGENTS.md", "CLAUDE.md")

# The directories of the packages we publish, as license.py finds them (crates/outpunch-sim, with
# publish = false, is not one).
PUBLISHED_DIRS = tuple(f"{d}/" for d in PUBLISHED_PACKAGE_DIRS)

# Workspace members outside crates/: `cargo test` and clippy build them, and their lib_tests.rs
# run under rust-test.
RUST_BINDINGS = {"bindings/python/": "python", "bindings/node/": "node"}
BINDINGS = {**RUST_BINDINGS, "bindings/ruby/": "ruby", "adapters/ruby/": "ruby"}

# A package directory's files decide what that package ships and how it is released:
# license-shipped builds every package, release-guard checks versions and the release scripts.
PACKAGED = frozenset({"license", "release"})

# A LICENSE copy, or a README a published package ships: no suite reads them, and what they can
# break, scripts/package_files.py checks without a build.
PACKAGE_FILES = frozenset({"packaging"})


def is_untested(path: str) -> bool:
    name = PurePosixPath(path).name
    published = path.startswith(PUBLISHED_DIRS)
    return name in AGENT_INSTRUCTIONS or path.startswith(UNTESTED_DIRS) or (name.endswith(".md") and not published)


def is_package_file(path: str) -> bool:
    name = PurePosixPath(path).name
    return name == "LICENSE" or (name.endswith(".md") and path.startswith(PUBLISHED_DIRS))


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
    if is_package_file(path):
        return PACKAGE_FILES
    # crates/ is the core every binding builds on; everything unmapped is a shared input
    # (Cargo.toml, Cargo.lock, justfile, scripts/, .github/, mise.toml, toolchain pins) or unknown.
    found = binding_groups(path)
    return EVERYTHING if found is None else found


def groups_for(paths: Iterable[str]) -> frozenset[str]:
    changed = [p.strip() for p in paths if p.strip()]
    return frozenset().union(*(groups_for_path(p) for p in changed)) if changed else EVERYTHING


def render(groups: frozenset[str]) -> str:
    return "\n".join(f"{group}={str(group in groups).lower()}" for group in GROUPS)


JOBS = {
    "scripts-test": "scripts",
    "rust-test": "rust",
    "rust-lint": "rust",
    "release-guard": "release",
    "license-shipped": "license",
    "package-files": "packaging",
    "python-test": "python",
    "ruby-test": "ruby",
    "ruby-platform-gem": "ruby",
    "ruby-source-gem": "ruby",
    "node-test": "node",
}

# ci-ok's input, toJSON(needs): {job: {"result": ..., "outputs": {...}}}
Needs = Mapping[str, Mapping[str, object]]


def diff_names(revision_range: str) -> list[str] | None:
    # --no-renames lists a renamed file's old path too, so moving a file out of crates/ still counts.
    cmd = ["git", "diff", "--name-only", "--no-renames", revision_range]
    result = subprocess.run(cmd, capture_output=True, text=True)
    return result.stdout.splitlines() if result.returncode == 0 else None


def group_states(needs: Needs) -> dict[str, object]:
    outputs = needs.get("changes", {}).get("outputs")
    return dict(outputs) if isinstance(outputs, Mapping) else {}


def verdict(needs: Needs) -> list[str]:
    states = group_states(needs)
    results = {job: str(need.get("result")) for job, need in needs.items()}
    suites = {job: result for job, result in results.items() if job in JOBS}
    return [
        *([] if results.get("changes") == "success" else [f"changes: {results.get('changes')}"]),
        *(f"changes: output {g}={states.get(g)!r}, not true or false" for g in GROUPS if states.get(g) not in ("true", "false")),
        *(f"{job}: no group in JOBS (scripts/ci_paths.py)" for job in results if job != "changes" and job not in JOBS),
        *(f"{job}: missing from ci-ok's needs" for job in JOBS if job not in results),
        *(f"{job}: {result}" for job, result in suites.items() if result not in ("success", "skipped")),
        *(f"{job}: skipped while {JOBS[job]} is on" for job, r in suites.items() if r == "skipped" and states.get(JOBS[job]) == "true"),
    ]


def write_groups(revision_range: str, output: Path) -> None:
    names = diff_names(revision_range)
    if names is None:
        print(f"::warning::could not diff {revision_range}; running every suite")
    print("\n".join([f"Changed paths ({revision_range}):", *(names or [])]))
    groups = render(groups_for(names or []))
    with output.open("a") as f:
        _ = f.write(groups + "\n")
    print(groups)


def check_needs(raw: str) -> int:
    needs: Needs = json.loads(raw)
    print("\n".join(f"{job} {need.get('result')}" for job, need in needs.items()))
    errors = verdict(needs)
    print("\n".join(f"::error::{e}" for e in errors))
    return 1 if errors else 0


if __name__ == "__main__":
    match sys.argv[1:]:
        case []:
            print(render(groups_for(sys.stdin.read().splitlines())))
        case ["diff", revision_range, output]:
            write_groups(revision_range, Path(output))
        case ["verdict"]:
            sys.exit(check_needs(sys.stdin.read()))
        case _:
            sys.exit(__doc__)
