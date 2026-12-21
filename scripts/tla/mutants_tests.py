"""Tests for scripts/tla/mutants, with a fake TLC: python scripts/tla/mutants_tests.py"""

import importlib.util
import io
import tempfile
import unittest
from contextlib import redirect_stdout
from importlib.machinery import SourceFileLoader
from pathlib import Path

_loader = SourceFileLoader("mutants", str(Path(__file__).with_name("mutants")))
_spec = importlib.util.spec_from_loader("mutants", _loader)
assert _spec is not None
mutants = importlib.util.module_from_spec(_spec)
_loader.exec_module(mutants)

SPEC = """---- MODULE M ----
Good == TRUE
====
"""
MUTATED = SPEC.replace("TRUE", "Bad")
CFG = """CONSTANTS
    N = 2

SPECIFICATION Spec

INVARIANTS
    Inv
    Other

PROPERTIES
    Live
"""
ONLY_INV = "CONSTANTS\n    N = 2\n\nSPECIFICATION Spec\n\n\n\nINVARIANTS\n    Inv\n"
PASS = "Model checking completed. No error has been found.\n"


def violated(name: str) -> str:
    return f"Error: Invariant {name} is violated.\n"


class FakeTlc:
    """TLC as a function of the spec text: the mutated spec (holding `Bad`) gets `mutant`, the original `base`,
    or `broken` when its config holds `broken_marker`."""

    def __init__(self, base: str, mutant: str, broken_marker: str = "", broken: str = "") -> None:
        self.base = base
        self.mutant = mutant
        self.broken_marker = broken_marker
        self.broken = broken
        self.calls: list[tuple[str, str]] = []

    def __call__(self, spec: Path, cfg: Path) -> str:
        spec_text, cfg_text = spec.read_text(), cfg.read_text()
        # Records each run for the assertions on what was checked, in order.
        self.calls.append((spec_text, cfg_text))
        if "Bad" in spec_text:
            return self.mutant
        return self.broken if self.broken_marker and self.broken_marker in cfg_text else self.base

    def specs(self) -> list[str]:
        return [spec for spec, _ in self.calls]


class Mutants(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.spec = self.root / "M.tla"
        self.cfg = self.root / "M.cfg"
        _ = self.spec.write_text(SPEC)
        _ = self.cfg.write_text(CFG)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def mutations(self, mutations: tuple[tuple[str, str], ...], cfgs: dict[str, Path]) -> Path:
        blocks = (
            f"## name: {name}\n## spec: {self.spec}\n## cfg: {cfgs.get(name, self.cfg)}\n## expect: {expect}\n"
            "--- old\nGood == TRUE\n--- new\nGood == Bad\n===\n"
            for name, expect in mutations
        )
        path = self.root / "mutations.txt"
        _ = path.write_text("Header line.\n\n" + "\n".join(blocks))
        return path

    def run_check(
        self, tlc: FakeTlc, *mutations: tuple[str, str], cfgs: dict[str, Path] | None = None
    ) -> tuple[int, list[str]]:
        """Exit code and printed lines; `cfgs` maps a mutant's name to a config other than M.cfg."""
        out = io.StringIO()
        with redirect_stdout(out):
            code = mutants.check(self.mutations(mutations, cfgs or {}), tlc=tlc, work=self.root / "work")
        return code, out.getvalue().splitlines()


class Check(Mutants):
    def test_a_caught_mutant_with_a_passing_baseline_exits_0(self) -> None:
        code, lines = self.run_check(FakeTlc(base=PASS, mutant=violated("Inv")), ("m", "Inv"))
        self.assertEqual((code, lines), (0, ["ok    caught by Inv: m"]))

    def test_a_surviving_mutant_exits_1(self) -> None:
        code, lines = self.run_check(FakeTlc(base=PASS, mutant=PASS), ("m", "Inv"))
        self.assertEqual((code, lines), (1, ["FAIL  survived Inv: m"]))


class Baseline(Mutants):
    def test_a_baseline_that_violates_the_property_exits_1_without_running_the_mutant(self) -> None:
        tlc = FakeTlc(base=violated("Inv"), mutant=violated("Inv"))
        code, lines = self.run_check(tlc, ("m", "Inv"))
        expected = f"FAIL  baseline: unmutated {self.spec} does not pass Inv under {self.cfg}; mutant not run: m"
        self.assertEqual((code, lines[:1], tlc.specs()), (1, [expected], [SPEC]))

    def test_a_baseline_that_does_not_finish_exits_1(self) -> None:
        code, lines = self.run_check(FakeTlc(base="Error: parse error\n", mutant=violated("Inv")), ("m", "Inv"))
        self.assertEqual((code, lines[0].startswith("FAIL  baseline:")), (1, True))

    def test_a_failed_baseline_keeps_tlc_output_and_prints_its_last_20_lines(self) -> None:
        output = "".join(f"line {n}\n" for n in range(1, 31))
        code, lines = self.run_check(FakeTlc(base=output, mutant=violated("Inv")), ("m", "Inv"))
        kept = self.root / "work" / "base1" / "tlc.out"
        self.assertEqual(
            (code, lines[1:], kept.read_text() if kept.exists() else None),
            (1, [f"      output: {kept}", *(f"      line {n}" for n in range(11, 31))], output),
        )

    def test_a_failed_baseline_skips_only_its_own_configs_mutants(self) -> None:
        broken_cfg = self.root / "Broken.cfg"
        _ = broken_cfg.write_text(CFG.replace("N = 2", "N = 3"))
        tlc = FakeTlc(base=PASS, mutant=violated("Inv"), broken_marker="N = 3", broken=violated("Inv"))
        code, lines = self.run_check(tlc, ("m1", "Inv"), ("m2", "Inv"), cfgs={"m1": broken_cfg})
        failed = f"FAIL  baseline: unmutated {self.spec} does not pass Inv under {broken_cfg}; mutant not run: m1"
        self.assertEqual(
            (code, [line for line in lines if not line.startswith("      ")], tlc.specs()),
            (1, [failed, "ok    caught by Inv: m2"], [SPEC, SPEC, MUTATED]),
        )

    def test_the_baseline_runs_the_unmutated_spec_under_the_mutants_config(self) -> None:
        tlc = FakeTlc(base=PASS, mutant=violated("Inv"))
        _ = self.run_check(tlc, ("m", "Inv"))
        self.assertEqual(tlc.calls, [(SPEC, ONLY_INV), (MUTATED, ONLY_INV)])

    def test_one_baseline_per_spec_and_config_checks_every_property_its_mutants_expect(self) -> None:
        tlc = FakeTlc(base=PASS, mutant=violated("Inv") + "Temporal properties were violated.\n")
        code, lines = self.run_check(tlc, ("m1", "Inv"), ("m2", "Live"), ("m3", "Inv"))
        only_live = ONLY_INV.replace("INVARIANTS\n    Inv", "PROPERTIES\n    Live")
        both = ONLY_INV + "\nPROPERTIES\n    Live\n"
        self.assertEqual(
            (code, lines, tlc.calls),
            (
                0,
                ["ok    caught by Inv: m1", "ok    caught by Live: m2", "ok    caught by Inv: m3"],
                [(SPEC, both), (MUTATED, ONLY_INV), (MUTATED, only_live), (MUTATED, ONLY_INV)],
            ),
        )


if __name__ == "__main__":
    unittest.main()
