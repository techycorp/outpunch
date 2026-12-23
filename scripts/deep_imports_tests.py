"""Tests for deep_imports.py: python scripts/deep_imports_tests.py"""

import subprocess
import tempfile
import unittest
from pathlib import Path

from deep_imports import errors, hits

# (file, its text, the target reported)
TOO_DEEP = [
    ("a/x.test.ts", "import { a } from '../../js/a.js';\n", "../../js/a.js"),
    ("a/x.ts", "import {\n  a,\n} from\n  '../../../a.ts';\n", "../../../a.ts"),
    ("a/x.ts", "import './../../setup.js';\n", "./../../setup.js"),
    ("a/x.ts", "export * from '../b/../../c.js';\n", "../b/../../c.js"),
    ("a/x.ts", "export * from '../..';\n", "../.."),
    ("a/x.mjs", "const a = await import(`../../a.js`);\n", "../../a.js"),
    ("a/x.cjs", 'const a = require("../../a");\n', "../../a"),
    ("a/x.ts", "vi.mock('../../a.js');\n", "../../a.js"),
    ("a/x.ts", "new URL('../../package.json', import.meta.url);\n", "../../package.json"),
    ("src/a.rs", "use super::super::host::build;\n", "super::super"),
    ("src/a.rs", "fn f(x: super :: super::X) {}\n", "super::super"),
    ("src/a.rs", "use super::{\n    b,\n    super::c,\n};\n", "super::super"),
    ("src/a.rs", '#[path = "../b.rs"]\nmod b;\n', "../b.rs"),
    ("src/a.rs", '#[cfg_attr(test, path = "../../b.rs")]\nmod b;\n', "../../b.rs"),
    ("src/a.rs", 'const A: &str = include_str!("../../a.txt");\n', "../../a.txt"),
    ("src/a.rs", 'concat!(env!("CARGO_MANIFEST_DIR"), "/../../target")\n', "/../../target"),
    ("src/a.rs", 'Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs")\n', "../../docs"),
    ("c/Cargo.toml", '[dependencies]\nb = { version = "1", path = "../../b" }\n', "../../b"),
    ("c/Cargo.toml", '[target."cfg(unix)".dev-dependencies.b]\npath = "../../b"\n', "../../b"),
    ("a/Gemfile", 'gem "b", path: "../../b"\n', "../../b"),
    ("a/Gemfile.rails8", 'eval_gemfile "../../Gemfile"\n', "../../Gemfile"),
    ("lib/a.rb", 'require_relative "../b"\n', "../b"),
    ("spec/a.rb", "require File.expand_path('../../lib/b', __dir__)\n", "../../lib/b"),
    ("a.gemspec", 'require_relative "../lib/version"\n', "../lib/version"),
    ("pkg/a.py", "from .b import c\n", ".b"),
    ("pkg/a.py", "def f():\n    from ... import c\n", "..."),
    ("scripts/a", "#!/usr/bin/env python\nfrom ..b import c\n", "..b"),
    ("a/b.sh", 'source "$(dirname "$0")/../../lib.sh"\n', "../../lib.sh"),
    ("a/b", "#!/usr/bin/env bash\n. ../../lib.sh\n", "../../lib.sh"),
    ("bindings/node/js/a.ts", "import { b } from '#js/b.js';\n", "#js/b.js"),
    ("bindings/node/js/a.ts", "const b = await import('#js/b.js');\n", "#js/b.js"),
]

FINE = [
    ("a/x.ts", "import a from './a.js';\nimport b from '../b.js';\nimport { c } from 'outpunch';\n"),
    ("a/x.ts", "import a from '../b/../c.js';\n"),
    ("a/x.ts", "// import a from '../../a.js';\n"),
    ("bindings/node/tests/a.ts", "import { b } from '#js/b.js';\n"),
    ("src/a.rs", "use super::b;\nuse super::*;\nuse super::{c, d};\nuse crate::e;\npub(super) fn f() {}\n"),
    ("src/a.rs", "// super::super\n/// super::super\n"),
    ("src/a.rs", '#[path = "a_tests.rs"]\nmod tests;\nconst A: &str = include_str!("../a.txt");\n'),
    ("src/a.rs", 'let raw_path = "a/../../x";\nlet path = "../../x";\n'),
    ("src/a.rs", 'concat!(env!("CARGO_MANIFEST_DIR"), "/../b")\n'),
    ("c/Cargo.toml", '# b = { path = "../../b" }\n[dependencies]\nb = { path = "../b" }\nc = { workspace = true }\n'),
    ("a/Gemfile", 'gem "b", path: "../b"\n# gem "c", path: "../../c"\n'),
    ("a/Gemfile.lock", "PATH\n  remote: ../../../b\n"),
    ("lib/a.rb", 'require "b/c"\nrequire_relative "b/c"\n'),
    ("lib/a.rb", '# require_relative "../b"\nFile.expand_path("../../lib", __dir__)\n'),
    ("spec/a.rb", 'Gem::Specification.load(File.expand_path("../../a.gemspec", __dir__))\n'),
    ("pkg/a.py", 'from pkg.b import c\nimport json\nX = "from ..b import c"\n'),
    ("a/b.sh", '. ./lib.sh\nsource ../lib.sh\nroot=$(cd "$(dirname "$0")/../../.." && pwd)\n'),
    ("README.md", "import a from '../../a.js'\n"),
]


class Hits(unittest.TestCase):
    def test_an_import_that_climbs_too_far_is_reported(self) -> None:
        for path, text, target in TOO_DEEP:
            with self.subTest(path=path, text=text):
                self.assertEqual([h.target for h in hits(path, text)], [target])

    def test_other_imports_pass(self) -> None:
        for path, text in FINE:
            with self.subTest(path=path, text=text):
                self.assertEqual(hits(path, text), [])

    def test_a_hit_names_the_line_of_its_target(self) -> None:
        self.assertEqual([h.line for h in hits("x.ts", "import {\n  a,\n} from\n  '../../a.ts';\n")], [4])
        self.assertEqual([h.line for h in hits("Cargo.toml", '[dependencies]\n\nb = { path = "../../b" }\n')], [3])


class Errors(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        _ = subprocess.run(["git", "init", "--quiet"], cwd=self.root, check=True)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def write(self, path: str, text: str) -> None:
        file = self.root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        _ = file.write_text(text)

    def test_a_deep_import_in_a_new_file_fails(self) -> None:
        self.write("a/b/x.ts", "\nimport c from '../../c.js';\n")
        self.assertEqual(errors(self.root, {}), ["a/b/x.ts:2: ../../c.js is not allowed here; the docstring of scripts/deep_imports.py says what is"])

    def test_an_ignored_file_is_not_read(self) -> None:
        self.write(".gitignore", "dist/\n")
        self.write("dist/b/x.ts", "import c from '../../c.js';\n")
        self.write("a/b/x.ts", "import c from '../../c.js';\n")
        self.assertEqual(len(errors(self.root, {})), 1)

    def test_an_allowed_target_passes_only_in_its_file(self) -> None:
        self.write("a/b/Gemfile", 'gem "c", path: "../../c"\n')
        self.write("a/d/Gemfile", 'gem "c", path: "../../c"\n')
        found = errors(self.root, {("a/b/Gemfile", "../../c"): "no other form"})
        self.assertEqual(found, ["a/d/Gemfile:1: ../../c is not allowed here; the docstring of scripts/deep_imports.py says what is"])

    def test_an_allowed_target_no_longer_used_fails(self) -> None:
        self.write("a/b/Gemfile", 'gem "c"\n')
        found = errors(self.root, {("a/b/Gemfile", "../../c"): "no other form"})
        self.assertEqual(found, ["a/b/Gemfile: ../../c is allowed but no longer used; remove it from ALLOWED"])


if __name__ == "__main__":
    _ = unittest.main()
