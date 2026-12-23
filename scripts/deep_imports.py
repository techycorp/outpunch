"""Fail on an import that climbs too far: past one level up, use a fully qualified name.

    python scripts/deep_imports.py    part of `just lint` and CI's release-guard job

Reads every file git tracks, or would (new, not ignored). What a language allows:
    TypeScript, JavaScript    one `../` in a relative string (any import form, mocks, new URL);
                              further, package.json's `#js/*`, which shipped code (SHIPPED_TS) must
                              not use: it resolves only in this repo
    Rust                      one `super::`, one `../` in include_str! and the like or after
                              CARGO_MANIFEST_DIR; no `#[path]` out of its folder
    Cargo.toml, Gemfile       one `../` in a path
    Ruby                      no `../` in require, require_relative or load
    Python                    no relative import
    Shell                     one `../` in source
Comment lines are skipped. ALLOWED lists the exceptions; one that is no longer used fails too.
Standard library only, like version.py and license.py.
"""

import ast
import posixpath
import re
import subprocess
import sys
import tomllib
from collections.abc import Callable, Iterator, Mapping
from pathlib import Path, PurePosixPath
from typing import NamedTuple

ROOT = Path(__file__).resolve().parent.parent

GEMFILE_REASON = "Bundler finds a gem of this repo only by path; the code requires it by name"
CARGO_REASON = "a crate outside the Ruby extension's workspace is found only by path; the code uses its name"

# (file, target): why no fully qualified form exists
ALLOWED = {
    ("adapters/ruby/rack/Gemfile", "../../../bindings/ruby"): GEMFILE_REASON,
    ("adapters/ruby/rails/Gemfile", "../../../bindings/ruby"): GEMFILE_REASON,
    ("adapters/ruby/rails/Gemfile.rails8", "../../../bindings/ruby"): GEMFILE_REASON,
    ("bindings/ruby/ext/outpunch/Cargo.toml", "../../../../crates/outpunch"): CARGO_REASON,
    ("bindings/ruby/ext/outpunch/Cargo.toml", "../../../../crates/outpunch-client"): CARGO_REASON,
}

# What the npm package is built from
SHIPPED_TS = "bindings/node/js/"

RELATIVE_STRING = re.compile(r"""(['"`])(?P<target>\.{1,2}/[^'"`\n]*|\.\.)\1""")
ALIAS_IMPORT = re.compile(r"""\b(?:from|import|require)\s*\(?\s*(['"`])(?P<target>#[^'"`\n]+)\1""")
SUPER_SUPER = re.compile(r"\bsuper\s*::\s*(?:\{[^;]*?\bsuper\b|super\b)")
PATH_ATTRIBUTE = re.compile(r'#\[[^\]]*\bpath\s*=\s*"(?P<target>[^"]*)"')
INCLUDE = re.compile(r'\binclude(?:_str|_bytes)?!\s*\(\s*"(?P<target>[^"]*)"')
MANIFEST_DIR = re.compile(r'"CARGO_MANIFEST_DIR"\s*\)\s*(?:,|\)\s*\.join\()\s*"(?P<target>[^"]*)"')
RUBY_REQUIRE = re.compile(r"""(?<![.\w])(?:require|require_relative|load)\b[^\n]*?(['"])(?P<target>\.{1,2}/[^'"\n]*)\1""")
SHELL_SOURCE = re.compile(r"""^\s*(?:source|\.)\s[^\n]*?(?P<target>(?:\.\./)+[^\s"']*)""", re.MULTILINE)

SLASH_COMMENT = re.compile(r"^[ \t]*//.*$", re.MULTILINE)
HASH_COMMENT = re.compile(r"^[ \t]*#.*$", re.MULTILINE)


class Hit(NamedTuple):
    line: int
    target: str


def climbs(target: str) -> int:
    return posixpath.normpath(target.lstrip("/")).split("/").count("..")


def matches(pattern: re.Pattern[str], text: str, most: int) -> list[Hit]:
    """Each match whose target climbs more than `most` levels."""
    found = [(m.start("target"), m["target"]) for m in pattern.finditer(text)]
    return [Hit(text.count("\n", 0, at) + 1, target) for at, target in found if climbs(target) > most]


def typescript_hits(path: str, text: str) -> list[Hit]:
    code = SLASH_COMMENT.sub("", text)
    aliases = matches(ALIAS_IMPORT, code, -1) if path.startswith(SHIPPED_TS) else []
    return matches(RELATIVE_STRING, code, 1) + aliases


def rust_hits(_path: str, text: str) -> list[Hit]:
    code = SLASH_COMMENT.sub("", text)
    supers = [Hit(code.count("\n", 0, m.start()) + 1, "super::super") for m in SUPER_SUPER.finditer(code)]
    return supers + matches(PATH_ATTRIBUTE, code, 0) + matches(INCLUDE, code, 1) + matches(MANIFEST_DIR, code, 1)


def path_values(node: object) -> Iterator[str]:
    match node:
        case dict():
            for key, value in node.items():
                if key == "path" and isinstance(value, str):
                    yield value
                yield from path_values(value)
        case list():
            for item in node:
                yield from path_values(item)
        case _:
            pass


def cargo_hits(_path: str, text: str) -> list[Hit]:
    targets = [t for t in path_values(tomllib.loads(text)) if climbs(t) > 1]
    lines = text.splitlines()
    return [Hit(next(n for n, line in enumerate(lines, 1) if t in line), t) for t in targets]


def gemfile_hits(_path: str, text: str) -> list[Hit]:
    return matches(RELATIVE_STRING, HASH_COMMENT.sub("", text), 1)


def ruby_hits(_path: str, text: str) -> list[Hit]:
    return matches(RUBY_REQUIRE, HASH_COMMENT.sub("", text), 0)


def python_hits(_path: str, text: str) -> list[Hit]:
    relative = [n for n in ast.walk(ast.parse(text)) if isinstance(n, ast.ImportFrom) and n.level]
    return [Hit(n.lineno, "." * n.level + (n.module or "")) for n in relative]


def shell_hits(_path: str, text: str) -> list[Hit]:
    return matches(SHELL_SOURCE, HASH_COMMENT.sub("", text), 1)


Reader = Callable[[str, str], list[Hit]]

BY_SUFFIX: Mapping[str, Reader] = {
    **dict.fromkeys((".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"), typescript_hits),
    **dict.fromkeys((".rb", ".gemspec", ".rake"), ruby_hits),
    **dict.fromkeys((".py", ".pyi"), python_hits),
    ".rs": rust_hits,
    ".sh": shell_hits,
}


def reader(path: str, text: str) -> Reader | None:
    file = PurePosixPath(path)
    shebang = text.partition("\n")[0] if text.startswith("#!") else ""
    if file.name == "Cargo.toml":
        return cargo_hits
    if file.name.startswith("Gemfile") and file.suffix != ".lock":
        return gemfile_hits
    if file.name == "Rakefile":
        return ruby_hits
    if "python" in shebang:
        return python_hits
    if shebang.endswith("sh"):
        return shell_hits
    return BY_SUFFIX.get(file.suffix)


def hits(path: str, text: str) -> list[Hit]:
    read = reader(path, text)
    return read(path, text) if read else []


def repo_files(root: Path) -> list[str]:
    cmd = ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"]
    listed = subprocess.run(cmd, cwd=root, capture_output=True, text=True, check=True).stdout
    return [path for path in listed.split("\0") if path and (root / path).is_file()]


def errors(root: Path, allowed: Mapping[tuple[str, str], str]) -> list[str]:
    found = [
        (path, hit)
        for path in repo_files(root)
        for hit in hits(path, (root / path).read_text(encoding="utf-8", errors="replace"))
    ]
    used = {(path, hit.target) for path, hit in found}
    return [
        *(
            f"{path}:{hit.line}: {hit.target} is not allowed here; the docstring of scripts/deep_imports.py says what is"
            for path, hit in found
            if (path, hit.target) not in allowed
        ),
        *(
            f"{path}: {target} is allowed but no longer used; remove it from ALLOWED"
            for path, target in allowed
            if (path, target) not in used
        ),
    ]


def check(root: Path) -> int:
    problems = errors(root, ALLOWED)
    print("\n".join([*(f"::error::{p}" for p in problems), f"deep imports: {len(problems)} errors, {len(ALLOWED)} allowed"]))
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(check(ROOT))
