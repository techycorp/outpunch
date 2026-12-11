"""Check that every published package ships the root LICENSE, or sync the copies.

    python scripts/license.py check   build or pack each package and compare its LICENSE
    python scripts/license.py sync    copy the root LICENSE into every package directory

cargo, npm, maturin and gem build package only files inside the package directory, so each
package directory holds a copy of the root LICENSE. Standard library only, like version.py.
"""

import io
import json
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LICENSE = ROOT / "LICENSE"

# Packages are found, not listed, so a new crate, npm platform package or gem is checked too.
CRATES = sorted(
    p.parent.name
    for p in (ROOT / "crates").glob("*/Cargo.toml")
    if "publish = false" not in p.read_text()
)
NPM_DIRS = ["bindings/node"] + sorted(
    str(p.relative_to(ROOT)) for p in (ROOT / "bindings/node/npm").iterdir() if p.is_dir()
)
PYTHON_DIR = "bindings/python"
GEMSPECS = sorted(
    str(p.relative_to(ROOT))
    for p in [*ROOT.glob("bindings/*/*.gemspec"), *ROOT.glob("adapters/*/*/*.gemspec")]
)
PACKAGE_DIRS = (
    [f"crates/{c}" for c in CRATES]
    + NPM_DIRS
    + [PYTHON_DIR]
    + [str(Path(g).parent) for g in GEMSPECS]
)

# What each artifact ships as LICENSE, or None when it ships none.
Shipped = dict[str, bytes | None]


def run(cmd: list[str], cwd: Path) -> str:
    return subprocess.run(cmd, cwd=cwd, check=True, capture_output=True, text=True).stdout


def read_if_listed(listing: set[str], package_dir: str) -> bytes | None:
    # cargo and npm copy the file verbatim, so the listed file's content is the source copy.
    return (ROOT / package_dir / "LICENSE").read_bytes() if "LICENSE" in listing else None


def crate_license(crate: str) -> Shipped:
    listing = set(run(["cargo", "package", "--list", "--allow-dirty", "-p", crate], ROOT).split())
    return {f"crate {crate}": read_if_listed(listing, f"crates/{crate}")}


def npm_license(package_dir: str) -> Shipped:
    out = run(["npm", "pack", "--dry-run", "--json", "--ignore-scripts"], ROOT / package_dir)
    listing = {f["path"] for f in json.loads(out)[0]["files"]}
    return {f"npm {package_dir}": read_if_listed(listing, package_dir)}


def tar_member(t: tarfile.TarFile, member: tarfile.TarInfo | str) -> bytes | None:
    f = t.extractfile(member)
    return f.read() if f else None


def sdist_license(sdist: Path) -> bytes | None:
    with tarfile.open(sdist) as t:
        top_level = [m for m in t.getmembers() if m.name.count("/") == 1 and m.name.endswith("/LICENSE")]
        return tar_member(t, top_level[0]) if top_level else None


def wheel_license(wheel: Path) -> bytes | None:
    with zipfile.ZipFile(wheel) as z:
        names = [n for n in z.namelist() if ".dist-info/" in n and n.endswith("/LICENSE")]
        return z.read(names[0]) if names else None


def python_license(work: Path) -> Shipped:
    out = work / "python"
    run(["uv", "build", "--out-dir", str(out), str(ROOT / PYTHON_DIR)], ROOT)
    (sdist,) = out.glob("*.tar.gz")
    (wheel,) = out.glob("*.whl")
    return {f"python sdist {sdist.name}": sdist_license(sdist), f"python wheel {wheel.name}": wheel_license(wheel)}


def gem_data_license(gem: Path) -> bytes | None:
    with tarfile.open(gem) as outer:
        data = tar_member(outer, "data.tar.gz")
    if data is None:
        sys.exit(f"{gem.name} has no data.tar.gz")
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as t:
        return tar_member(t, "LICENSE") if "LICENSE" in t.getnames() else None


def gem_license(gemspec: str, work: Path) -> Shipped:
    spec = ROOT / gemspec
    gem = work / f"{spec.stem}.gem"
    run(["gem", "build", spec.name, "--output", str(gem)], spec.parent)
    return {f"gem {spec.stem}": gem_data_license(gem)}


def collect(work: Path) -> Shipped:
    return {
        **{k: v for crate in CRATES for k, v in crate_license(crate).items()},
        **{k: v for d in NPM_DIRS for k, v in npm_license(d).items()},
        **python_license(work),
        **{k: v for g in GEMSPECS for k, v in gem_license(g, work).items()},
    }


def verdict(found: bytes | None, expected: bytes) -> str:
    if found is None:
        return "MISSING LICENSE"
    return "LICENSE ok" if found == expected else "LICENSE differs from the root LICENSE"


def check() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        shipped = collect(Path(tmp))
    expected = LICENSE.read_bytes()
    verdicts = {package: verdict(found, expected) for package, found in shipped.items()}
    print("\n".join(f"{v:40} {package}" for package, v in verdicts.items()))
    failing = sum(v != "LICENSE ok" for v in verdicts.values())
    print(f"{len(verdicts)} artifacts, {failing} failing")
    return 1 if failing else 0


def sync() -> int:
    for package_dir in PACKAGE_DIRS:
        shutil.copyfile(LICENSE, ROOT / package_dir / "LICENSE")
    print(f"copied LICENSE to {len(PACKAGE_DIRS)} package directories")
    return 0


if __name__ == "__main__":
    commands = {"check": check, "sync": sync}
    if len(sys.argv) != 2 or sys.argv[1] not in commands:
        sys.exit(__doc__)
    sys.exit(commands[sys.argv[1]]())
