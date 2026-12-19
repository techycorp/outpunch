"""Tests for ci_paths.py: python scripts/ci_paths_tests.py"""

import json
import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from ci_paths import EVERYTHING, GROUPS, JOBS, diff_names, groups_for, groups_for_path, render, verdict

SCRIPT = Path(__file__).resolve().parent / "ci_paths.py"

NOTHING: frozenset[str] = frozenset()


class GroupsForPath(unittest.TestCase):
    def assert_groups(self, paths: list[str], expected: frozenset[str]) -> None:
        for path in paths:
            with self.subTest(path=path):
                self.assertEqual(groups_for_path(path), expected)

    def test_docs_run_nothing(self) -> None:
        self.assert_groups(
            [
                "README.md",
                "CHANGELOG.md",
                "CONTRIBUTING.md",
                "docs/decisions/0003-in-process-libraries-get-ordinary-tests.md",
                "docs/testing.md",
                "spec/FINDINGS.md",
                "spec/notes/multi-client.md",
            ],
            NOTHING,
        )

    def test_tla_models_run_nothing(self) -> None:
        self.assert_groups(
            ["spec/Tunnel.tla", "spec/AxumLate.cfg", "spec/models.txt", "spec/trace/check_traces.py"],
            NOTHING,
        )

    def test_agent_instructions_run_nothing(self) -> None:
        self.assert_groups(["AGENTS.md", "CLAUDE.md", "bindings/python/AGENTS.md"], NOTHING)

    def test_license_files_run_only_the_package_files_check(self) -> None:
        self.assert_groups(
            ["LICENSE", "bindings/python/LICENSE", "crates/outpunch/LICENSE", "adapters/ruby/rails/LICENSE"],
            frozenset({"packaging"}),
        )

    def test_published_package_readmes_run_only_the_package_files_check(self) -> None:
        self.assert_groups(
            ["bindings/python/README.md", "bindings/node/npm/darwin-x64/README.md", "crates/outpunch/README.md"],
            frozenset({"packaging"}),
        )

    def test_unpublished_package_readmes_run_nothing(self) -> None:
        self.assert_groups(["crates/outpunch-sim/README.md"], NOTHING)

    def test_core_crates_run_everything(self) -> None:
        self.assert_groups(
            ["crates/outpunch/src/lib.rs", "crates/outpunch-client/Cargo.toml", "crates/outpunch-axum/tests/integration/router.rs"],
            EVERYTHING,
        )

    def test_python_binding_runs_python(self) -> None:
        self.assert_groups(
            [
                "bindings/python/tests/unit/test_client.py",
                "bindings/python/src/outpunch/__init__.py",
                "bindings/python/pyproject.toml",
                "bindings/python/uv.lock",
                "bindings/python/tests/integration/test_run_gil.py",
            ],
            frozenset({"python", "license", "release"}),
        )

    def test_python_binding_rust_also_runs_rust(self) -> None:
        self.assert_groups(
            ["bindings/python/src/lib.rs", "bindings/python/src/lib_tests.rs", "bindings/python/Cargo.toml"],
            frozenset({"python", "rust", "license", "release"}),
        )

    def test_node_binding_runs_node(self) -> None:
        self.assert_groups(
            [
                "bindings/node/js/vite.ts",
                "bindings/node/tests/integration/tunnel.test.ts",
                "bindings/node/package-lock.json",
                "bindings/node/npm/darwin-x64/package.json",
            ],
            frozenset({"node", "license", "release"}),
        )

    def test_node_binding_rust_also_runs_rust(self) -> None:
        self.assert_groups(
            ["bindings/node/src/lib.rs", "bindings/node/build.rs", "bindings/node/Cargo.toml"],
            frozenset({"node", "rust", "license", "release"}),
        )

    def test_ruby_binding_and_adapters_run_ruby(self) -> None:
        self.assert_groups(
            [
                "bindings/ruby/lib/outpunch.rb",
                "bindings/ruby/ext/outpunch/src/lib.rs",
                "bindings/ruby/Cargo.lock",
                "bindings/ruby/Gemfile.lock",
                "adapters/ruby/rack/lib/outpunch/rack.rb",
                "adapters/ruby/rails/spec/unit/engine_spec.rb",
            ],
            frozenset({"ruby", "license", "release"}),
        )

    def test_shared_inputs_run_everything(self) -> None:
        self.assert_groups(
            [
                "Cargo.toml",
                "Cargo.lock",
                "justfile",
                "mise.toml",
                "rust-toolchain.toml",
                ".gitattributes",
                "scripts/version.py",
                "scripts/ci_paths.py",
                ".github/workflows/ci.yml",
                ".github/scripts/check-no-openssl.sh",
            ],
            EVERYTHING,
        )

    def test_unmapped_paths_run_everything(self) -> None:
        self.assert_groups([".gitignore", "something/new.txt", "tools/x.py"], EVERYTHING)


class GroupsFor(unittest.TestCase):
    def test_a_change_runs_the_union_of_its_paths(self) -> None:
        self.assertEqual(
            groups_for(["docs/testing.md", "bindings/python/tests/unit/test_client.py", "bindings/node/js/vite.ts"]),
            frozenset({"python", "node", "license", "release"}),
        )

    def test_a_doc_only_change_runs_nothing(self) -> None:
        self.assertEqual(groups_for(["docs/testing.md", "README.md", "AGENTS.md"]), NOTHING)

    def test_pr_26_runs_nothing(self) -> None:
        paths = ["README.md", "crates/outpunch-sim/README.md", "docs/glossary.md", "spec/README.md"]
        self.assertEqual(groups_for(paths), NOTHING)

    def test_a_package_readme_and_license_run_only_the_package_files_check(self) -> None:
        self.assertEqual(groups_for(["bindings/python/README.md", "LICENSE", "docs/x.md"]), frozenset({"packaging"}))

    def test_an_unknown_change_set_runs_everything(self) -> None:
        self.assertEqual(groups_for([]), EVERYTHING)
        self.assertEqual(groups_for(["", "  "]), EVERYTHING)


class Render(unittest.TestCase):
    def test_one_line_per_group_in_github_output_format(self) -> None:
        self.assertEqual(
            render(frozenset({"python", "release"})),
            "rust=false\npython=true\nnode=false\nruby=false\nlicense=false\nrelease=true\npackaging=false\nscripts=false",
        )

    def test_every_group_is_rendered(self) -> None:
        self.assertEqual(len(render(EVERYTHING).splitlines()), len(GROUPS))


def git(repo: Path, *args: str, stdin: str | None = None) -> str:
    # Plumbing only (no `git commit`), so no hook runs in the throwaway repo.
    identity = ["-c", "user.name=t", "-c", "user.email=t@t"]
    return subprocess.run(
        ["git", *identity, *args], cwd=repo, input=stdin, capture_output=True, text=True, check=True
    ).stdout.strip()


def commit(repo: Path, files: dict[str, str], parent: str | None = None) -> str:
    _ = git(repo, "read-tree", "--empty")
    for path, content in files.items():
        blob = git(repo, "hash-object", "-w", "--stdin", stdin=content)
        _ = git(repo, "update-index", "--add", "--cacheinfo", f"100644,{blob},{path}")
    tree = git(repo, "write-tree")
    return git(repo, "commit-tree", tree, "-m", "c", *(["-p", parent] if parent else []))


class DiffNames(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.repo = Path(self.tmp.name)
        _ = git(self.repo, "init", "-q")
        self.cwd = Path.cwd()
        os.chdir(self.repo)

    def tearDown(self) -> None:
        os.chdir(self.cwd)
        self.tmp.cleanup()

    def test_a_rename_lists_both_paths(self) -> None:
        body = "fn core() {}\n" * 20
        before = commit(self.repo, {"crates/outpunch/src/x.rs": body})
        after = commit(self.repo, {"docs/x.rs": body}, parent=before)
        self.assertEqual(sorted(diff_names(f"{before}..{after}") or []), ["crates/outpunch/src/x.rs", "docs/x.rs"])

    def test_a_range_git_cannot_diff_is_none(self) -> None:
        self.assertIsNone(diff_names("0000000000000000000000000000000000000000..HEAD"))

    def test_the_diff_command_appends_groups_to_the_output_file(self) -> None:
        before = commit(self.repo, {"docs/a.md": "a"})
        after = commit(self.repo, {"docs/a.md": "b", "bindings/node/js/vite.ts": "x"}, parent=before)
        out = self.repo / "github_output"
        _ = out.write_text("earlier=1\n")
        run = subprocess.run([sys.executable, str(SCRIPT), "diff", f"{before}..{after}", str(out)], capture_output=True)
        self.assertEqual(run.returncode, 0)
        self.assertEqual(out.read_text(), "earlier=1\n" + render(frozenset({"node", "license", "release"})) + "\n")

    def test_the_diff_command_exits_non_zero_when_it_cannot_write(self) -> None:
        missing = str(self.repo / "no" / "such" / "out")
        run = subprocess.run([sys.executable, str(SCRIPT), "diff", "HEAD..HEAD", missing], capture_output=True)
        self.assertNotEqual(run.returncode, 0)


def changes(outputs: dict[str, str], result: str = "success") -> dict[str, object]:
    return {"result": result, "outputs": outputs}


def all_jobs(result: str) -> dict[str, dict[str, object]]:
    return {job: {"result": result, "outputs": {}} for job in JOBS}


ALL_ON = {group: "true" for group in GROUPS}
ALL_OFF = {group: "false" for group in GROUPS}


class Verdict(unittest.TestCase):
    def test_every_job_succeeded(self) -> None:
        self.assertEqual(verdict({"changes": changes(ALL_ON), **all_jobs("success")}), [])

    def test_a_doc_only_run_skips_every_suite(self) -> None:
        self.assertEqual(verdict({"changes": changes(ALL_OFF), **all_jobs("skipped")}), [])

    def test_missing_outputs_fail(self) -> None:
        self.assertNotEqual(verdict({"changes": changes({}), **all_jobs("skipped")}), [])

    def test_an_output_other_than_true_or_false_fails(self) -> None:
        self.assertNotEqual(verdict({"changes": changes({**ALL_OFF, "rust": ""}), **all_jobs("skipped")}), [])

    def test_a_failed_changes_job_fails(self) -> None:
        self.assertNotEqual(verdict({"changes": changes(ALL_OFF, "failure"), **all_jobs("skipped")}), [])

    def test_a_failed_or_cancelled_suite_fails(self) -> None:
        for result in ("failure", "cancelled"):
            with self.subTest(result=result):
                needs = {"changes": changes(ALL_ON), **all_jobs("success"), "node-test": {"result": result}}
                self.assertNotEqual(verdict(needs), [])

    def test_a_suite_skipped_while_its_group_is_on_fails(self) -> None:
        needs = {"changes": changes({**ALL_OFF, "python": "true"}), **all_jobs("skipped")}
        self.assertNotEqual(verdict(needs), [])

    def test_a_suite_that_ci_ok_does_not_wait_for_fails(self) -> None:
        needs = {"changes": changes(ALL_OFF), **all_jobs("skipped")}
        del needs["ruby-test"]
        self.assertNotEqual(verdict(needs), [])

    def test_a_job_with_no_group_fails(self) -> None:
        needs = {"changes": changes(ALL_OFF), **all_jobs("skipped"), "new-job": {"result": "success"}}
        self.assertNotEqual(verdict(needs), [])

    def test_the_verdict_command_exits_1_when_the_outputs_are_missing(self) -> None:
        needs = json.dumps({"changes": changes({}), **all_jobs("skipped")})
        run = subprocess.run([sys.executable, str(SCRIPT), "verdict"], input=needs, capture_output=True, text=True)
        self.assertEqual(run.returncode, 1)

    def test_jobs_match_the_workflow(self) -> None:
        workflow = (SCRIPT.parent.parent / ".github/workflows/ci.yml").read_text()
        gated = re.findall(r"^  ([\w-]+):\n    needs: changes\n    if: needs\.changes\.outputs\.(\w+) == 'true'$", workflow, re.M)
        self.assertEqual(dict(gated), JOBS)


if __name__ == "__main__":
    unittest.main()
