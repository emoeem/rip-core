#!/usr/bin/env python3
"""Regression tests for the E8 API inventory / baseline tooling (stdlib only).

Covers the parts that can silently lie:
  - declaration folding across continuation lines (multi-line const arrays,
    fn signatures with `where` clauses) must not swallow the next item;
  - the baseline builder is deterministic and sorted;
  - check mode reports ADDITIVE for a new item and BREAKING for a removed one;
  - the inventory resolves workspace-inherited version/edition/MSRV and does not
    count `experiments/` copies as workspace crates.

Run: python3 scripts/tests/test_public_api_snapshot.py
"""
from __future__ import annotations

import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def load(name: str, rel: str):
    spec = importlib.util.spec_from_file_location(name, ROOT / rel)
    module = importlib.util.module_from_spec(spec)  # type: ignore[arg-type]
    assert spec and spec.loader
    spec.loader.exec_module(module)  # type: ignore[union-attr]
    return module


SNAPSHOT = load("rip_public_api_snapshot", "scripts/public_api_snapshot.py")
INVENTORY = load("rip_api_inventory", "scripts/api_inventory.py")


class DeclarationFoldingTest(unittest.TestCase):
    def test_multi_line_const_array_is_one_declaration(self) -> None:
        lines = [
            'pub const PREFIXES: &[&str] = &[',
            '    "ripartifact:",',
            '    "file:"];',
            "",
            'pub const AFTER: u8 = 1;',
        ]
        decl, _ = SNAPSHOT.normalize_declaration(lines, 0)
        self.assertIn("PREFIXES", decl)
        self.assertNotIn("AFTER", decl, "folding must stop at the closing `;`")
        self.assertEqual(decl.count('"'), 4)

    def test_fn_signature_with_where_clause(self) -> None:
        lines = [
            "pub fn convert<T>(",
            "    value: T,",
            ") -> Result<T, String>",
            "where",
            "    T: Clone,",
            "{",
            "    Ok(value)",
            "}",
        ]
        decl, _ = SNAPSHOT.normalize_declaration(lines, 0)
        self.assertTrue(decl.startswith("pub fn convert<T>("))
        self.assertIn("where T: Clone", decl)
        self.assertNotIn("Ok(value)", decl, "body must not be folded into the declaration")

    def test_string_literals_do_not_unbalance_brackets(self) -> None:
        self.assertEqual(SNAPSHOT._scan_depth('pub const A: &str = "]}>";', 0), 0)
        self.assertEqual(SNAPSHOT._scan_depth('let s = "a\\"b]";', 0), 0)


class InventoryTest(unittest.TestCase):
    def test_workspace_inheritance_and_scope(self) -> None:
        inv = INVENTORY.collect()
        self.assertGreaterEqual(inv["crate_count"], 30)
        names = [c["name"] for c in inv["crates"]]
        self.assertEqual(len(names), len(set(names)), "crates must be deduplicated")
        self.assertFalse(
            any(n.startswith("experiments") for n in names),
            "experiments/ copies are not workspace crates",
        )
        by_name = {c["name"]: c for c in inv["crates"]}
        contracts = by_name["knowledge-contracts"]
        self.assertEqual(contracts["version"], "0.2.0", "version.workspace = true must resolve")
        self.assertEqual(contracts["edition"], "2021")
        self.assertEqual(contracts["msrv"], "1.99")
        self.assertGreater(contracts["public_item_count"], 50)

    def test_no_contract_crate_depends_on_database(self) -> None:
        inv = INVENTORY.collect()
        for crate in inv["crates"]:
            if crate["name"].endswith("-contracts") or crate["name"] == "report-contract":
                self.assertNotIn(
                    "database",
                    crate["runtime_dependencies"],
                    f"{crate['name']} must stay free of the database crate (E7)",
                )
                self.assertNotIn("rusqlite", crate["runtime_dependencies"])


class BaselineCheckTest(unittest.TestCase):
    def _run(self, args: list[str]) -> subprocess.CompletedProcess:
        return subprocess.run(
            [sys.executable, str(ROOT / "scripts" / "public_api_snapshot.py"), *args],
            check=False,
            capture_output=True,
            text=True,
            cwd=ROOT,
        )

    def test_deterministic_and_roundtrip_clean(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            a = Path(tmp) / "a.txt"
            b = Path(tmp) / "b.txt"
            self.assertEqual(self._run(["--write", str(a)]).returncode, 0)
            self.assertEqual(self._run(["--write", str(b)]).returncode, 0)
            self.assertEqual(a.read_text(), b.read_text(), "baseline must be deterministic")
            result = self._run(["--check", str(a)])
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_removed_item_is_breaking(self) -> None:
        """A line present in the baseline but gone from the code = BREAKING."""
        with tempfile.TemporaryDirectory() as tmp:
            baseline = Path(tmp) / "baseline.txt"
            self.assertEqual(self._run(["--write", str(baseline)]).returncode, 0)
            text = baseline.read_text()
            marker = "pub const fn cancel_requestable"
            self.assertIn(marker, text)
            # Drop the current line from the baseline and re-add it as if the
            # baseline was recorded before the item disappeared from the code:
            # baseline keeps a declaration the source no longer has.
            mutated = text.replace(
                "tool-state-machine\tsrc/lib.rs\tfn\t" + marker,
                "tool-state-machine\tsrc/lib.rs\tfn\tpub fn __gone(item: u8) -> u8\t"
                + marker,
            )
            self.assertNotEqual(mutated, text)
            baseline.write_text(mutated)
            result = self._run(["--check", str(baseline)])
            self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
            self.assertIn("BREAKING", result.stdout)
            self.assertIn("__gone", result.stdout)

    def test_new_item_is_additive(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            baseline = Path(tmp) / "baseline.txt"
            self.assertEqual(self._run(["--write", str(baseline)]).returncode, 0)
            text = baseline.read_text()
            mutated = "\n".join(
                line
                for line in text.splitlines()
                if "pub const fn cancel_requestable" not in line
            )
            baseline.write_text(mutated + "\n")
            result = self._run(["--check", str(baseline)])
            self.assertEqual(result.returncode, 1)
            self.assertIn("ADDITIVE", result.stdout)

    def test_missing_baseline_is_exit_2(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            result = self._run(["--check", str(Path(tmp) / "nope.txt")])
            self.assertEqual(result.returncode, 2)


if __name__ == "__main__":
    unittest.main(verbosity=2)
