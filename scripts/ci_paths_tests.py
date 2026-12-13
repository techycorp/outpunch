"""Tests for ci_paths.py: python scripts/ci_paths_tests.py"""

import unittest

from ci_paths import EVERYTHING, GROUPS, groups_for, groups_for_path, render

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
                "docs/decisions/0002-claims-on-nmax.md",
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

    def test_license_files_run_the_license_check(self) -> None:
        self.assert_groups(
            ["LICENSE", "bindings/python/LICENSE", "crates/outpunch/LICENSE", "adapters/ruby/rails/LICENSE"],
            frozenset({"license", "release"}),
        )

    def test_package_readmes_run_the_license_check(self) -> None:
        self.assert_groups(
            ["bindings/python/README.md", "bindings/node/npm/darwin-x64/README.md", "crates/outpunch-sim/README.md"],
            frozenset({"license", "release"}),
        )

    def test_core_crates_run_everything(self) -> None:
        self.assert_groups(
            ["crates/outpunch/src/lib.rs", "crates/outpunch-client/Cargo.toml", "crates/outpunch-axum/tests/claims.rs"],
            EVERYTHING,
        )

    def test_python_binding_runs_python(self) -> None:
        self.assert_groups(
            [
                "bindings/python/tests/unit/test_client.py",
                "bindings/python/src/outpunch/__init__.py",
                "bindings/python/pyproject.toml",
                "bindings/python/uv.lock",
                "bindings/python/nmax-assumptions",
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
                "vendor-claims.toml",
                "nmax-assumptions",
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

    def test_an_unknown_change_set_runs_everything(self) -> None:
        self.assertEqual(groups_for([]), EVERYTHING)
        self.assertEqual(groups_for(["", "  "]), EVERYTHING)


class Render(unittest.TestCase):
    def test_one_line_per_group_in_github_output_format(self) -> None:
        self.assertEqual(
            render(frozenset({"python", "release"})),
            "rust=false\npython=true\nnode=false\nruby=false\nlicense=false\nrelease=true\nscripts=false",
        )

    def test_every_group_is_rendered(self) -> None:
        self.assertEqual(len(render(EVERYTHING).splitlines()), len(GROUPS))


if __name__ == "__main__":
    unittest.main()
