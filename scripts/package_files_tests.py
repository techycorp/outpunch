"""Tests for package_files.py: python scripts/package_files_tests.py"""

import io
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

from package_files import check, license_errors, readme_errors

ROOT_LICENSE = b"MIT License\n\nCopyright (c) the authors\n"


class PackageFiles(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        _ = (self.root / "LICENSE").write_bytes(ROOT_LICENSE)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def package(self, package_dir: str, files: dict[str, bytes]) -> str:
        for name, content in files.items():
            path = self.root / package_dir / name
            path.parent.mkdir(parents=True, exist_ok=True)
            _ = path.write_bytes(content)
        return package_dir


class LicenseErrors(PackageFiles):
    def test_copies_equal_to_the_root_license_pass(self) -> None:
        dirs = [self.package("crates/a", {"LICENSE": ROOT_LICENSE}), self.package("bindings/b", {"LICENSE": ROOT_LICENSE})]
        self.assertEqual(license_errors(self.root, dirs), [])

    def test_a_copy_that_differs_fails(self) -> None:
        dirs = [self.package("crates/a", {"LICENSE": ROOT_LICENSE}), self.package("bindings/b", {"LICENSE": b"other\n"})]
        self.assertEqual(license_errors(self.root, dirs), ["bindings/b: LICENSE differs from the root LICENSE"])

    def test_a_missing_copy_fails(self) -> None:
        dirs = [self.package("crates/a", {"Cargo.toml": b""})]
        self.assertEqual(license_errors(self.root, dirs), ["crates/a: MISSING LICENSE"])

    def test_a_symlinked_copy_fails(self) -> None:
        # npm packs no LICENSE that is a symlink, even to an identical file.
        dirs = [self.package("bindings/b", {"package.json": b"{}"})]
        (self.root / "bindings/b/LICENSE").symlink_to(self.root / "LICENSE")
        self.assertEqual(license_errors(self.root, dirs), ["bindings/b: LICENSE is a symlink, not a copy"])

    def test_a_missing_root_license_fails(self) -> None:
        (self.root / "LICENSE").unlink()
        dirs = [self.package("crates/a", {"LICENSE": ROOT_LICENSE})]
        self.assertEqual(license_errors(self.root, dirs), ["LICENSE: missing at the repo root"])


class ReadmeErrors(PackageFiles):
    def test_readmes_the_manifests_name_pass_when_present(self) -> None:
        dirs = [
            self.package("bindings/python", {"pyproject.toml": b'[project]\nreadme = "README.md"\n', "README.md": b"# x\n"}),
            self.package("crates/a", {"Cargo.toml": b'[package]\nreadme = "docs/README.md"\n', "docs/README.md": b"# a\n"}),
            self.package("crates/b", {"Cargo.toml": b"[package]\nreadme = false\n"}),
            self.package("bindings/node", {"package.json": b"{}"}),
        ]
        self.assertEqual(readme_errors(self.root, dirs), [])

    def test_a_readme_named_by_pyproject_must_exist(self) -> None:
        dirs = [self.package("bindings/python", {"pyproject.toml": b'[project]\nreadme = "README.md"\n'})]
        self.assertEqual(readme_errors(self.root, dirs), ["bindings/python: README.md, named in pyproject.toml, is missing"])

    def test_a_readme_named_in_a_pyproject_table_must_exist(self) -> None:
        dirs = [self.package("bindings/python", {"pyproject.toml": b'[project]\nreadme = { file = "README.rst" }\n'})]
        self.assertEqual(readme_errors(self.root, dirs), ["bindings/python: README.rst, named in pyproject.toml, is missing"])

    def test_a_readme_named_by_cargo_must_exist(self) -> None:
        dirs = [self.package("crates/a", {"Cargo.toml": b'[package]\nreadme = "README.md"\n'})]
        self.assertEqual(readme_errors(self.root, dirs), ["crates/a: README.md, named in Cargo.toml, is missing"])

    def test_a_named_readme_must_be_utf8(self) -> None:
        files = {"pyproject.toml": b'[project]\nreadme = "README.md"\n', "README.md": b"\xff\xfe bad"}
        dirs = [self.package("bindings/python", files)]
        self.assertEqual(readme_errors(self.root, dirs), ["bindings/python: README.md, named in pyproject.toml, is not UTF-8 text"])


class Check(PackageFiles):
    def test_a_clean_tree_exits_0(self) -> None:
        dirs = [self.package("crates/a", {"LICENSE": ROOT_LICENSE})]
        self.assertEqual(check(self.root, dirs), 0)

    def test_any_error_exits_1(self) -> None:
        dirs = [self.package("crates/a", {"LICENSE": ROOT_LICENSE, "Cargo.toml": b'[package]\nreadme = "R.md"\n'})]
        self.assertEqual(check(self.root, dirs), 1)

    def test_a_missing_root_license_is_an_error_line(self) -> None:
        (self.root / "LICENSE").unlink()
        dirs = [self.package("crates/a", {"LICENSE": ROOT_LICENSE})]
        out = io.StringIO()
        with redirect_stdout(out):
            code = check(self.root, dirs)
        self.assertEqual((code, out.getvalue().splitlines()[0]), (1, "::error::LICENSE: missing at the repo root"))


if __name__ == "__main__":
    unittest.main()
