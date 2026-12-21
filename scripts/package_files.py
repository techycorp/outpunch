"""Check the files each published package ships beside its code, without building anything.

    python scripts/package_files.py    CI's package-files job

Every package directory's LICENSE must equal the root LICENSE, and every readme a package
manifest names (`readme` in Cargo.toml or pyproject.toml) must exist as UTF-8 text. It takes
seconds, so a change to only a LICENSE or a published package's README runs this instead of
the package's suites (scripts/ci_paths.py); license-shipped, which builds every package, runs
weekly (slow.yml). Packages are those
license.py finds. Standard library only, like license.py.
"""

import sys
import tomllib
from collections.abc import Iterable
from pathlib import Path

from license import PACKAGE_DIRS, ROOT, verdict

# Each manifest and the table that holds its `readme` key.
MANIFESTS = {"Cargo.toml": "package", "pyproject.toml": "project"}


def copy_verdict(copy: Path, expected: bytes) -> str:
    # npm packs no LICENSE that is a symlink, so a link ships no LICENSE even if it reads the same.
    if copy.is_symlink():
        return "LICENSE is a symlink, not a copy"
    return verdict(copy.read_bytes() if copy.is_file() else None, expected)


def license_errors(root: Path, package_dirs: Iterable[str]) -> list[str]:
    if not (root / "LICENSE").is_file():
        return ["LICENSE: missing at the repo root"]
    expected = (root / "LICENSE").read_bytes()
    verdicts = {d: copy_verdict(root / d / "LICENSE", expected) for d in package_dirs}
    return [f"{d}: {v}" for d, v in verdicts.items() if v != "LICENSE ok"]


def named_readme(manifest: Path, table: str) -> str | None:
    # Cargo's `readme = true` or `false`, or no key, names no file a build would fail without.
    readme = tomllib.loads(manifest.read_text()).get(table, {}).get("readme")
    file = readme.get("file") if isinstance(readme, dict) else readme
    return file if isinstance(file, str) else None


def readme_problem(path: Path) -> str | None:
    if not path.is_file():
        return "is missing"
    try:
        _ = path.read_bytes().decode("utf-8")
    except UnicodeDecodeError:
        return "is not UTF-8 text"
    return None


def readme_errors(root: Path, package_dirs: Iterable[str]) -> list[str]:
    named = [
        (d, manifest, readme)
        for d in package_dirs
        for manifest, table in MANIFESTS.items()
        if (root / d / manifest).is_file() and (readme := named_readme(root / d / manifest, table))
    ]
    problems = [(d, manifest, readme, readme_problem(root / d / readme)) for d, manifest, readme in named]
    return [f"{d}: {readme}, named in {manifest}, {problem}" for d, manifest, readme, problem in problems if problem]


def check(root: Path, package_dirs: Iterable[str]) -> int:
    dirs = list(package_dirs)
    errors = license_errors(root, dirs) + readme_errors(root, dirs)
    print("\n".join([*(f"::error::{e}" for e in errors), f"{len(dirs)} package directories, {len(errors)} errors"]))
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(check(ROOT, PACKAGE_DIRS))
