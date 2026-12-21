"""Tests for version.py: python scripts/version_tests.py"""

import subprocess
import unittest

from version import ROOT, locked_gemfiles


def repo_gemfiles() -> set[str]:
    listed = subprocess.run(
        ["git", "ls-files", "--cached", "--others", "--exclude-standard", "--", ":(glob)**/Gemfile*"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.split()
    return {path for path in listed if not path.endswith(".lock")}


class LockCommands(unittest.TestCase):
    def test_bump_refreshes_the_lockfile_of_every_gemfile(self) -> None:
        gemfiles = repo_gemfiles()
        self.assertIn("adapters/ruby/rails/Gemfile", gemfiles)
        self.assertEqual(gemfiles - locked_gemfiles(), set())


if __name__ == "__main__":
    _ = unittest.main()
