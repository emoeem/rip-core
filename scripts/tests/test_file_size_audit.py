#!/usr/bin/env python3
"""Regression tests for scripts/file_size_audit.py (E9.1, stdlib only).

What can silently lie here:
  - grading is off-by-one / thresholds not inclusive;
  - `--check` returns 0 while an error-level file exists (or 1 on warn only);
  - the ratchet compares against the wrong baseline (absolute instead of
    recorded), so a file that shrank is still red, or growth passes;
  - the exclusion list leaks generated/vendored material into the audit.

Each case builds a throwaway git repository (the tool reads `git ls-files`
and `git log`), so the tests never depend on this repo's own size.

Run: python3 scripts/tests/test_file_size_audit.py
"""
from __future__ import annotations

import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "file_size_audit.py"


def load_module():
    spec = importlib.util.spec_from_file_location("rip_file_size_audit", SCRIPT)
    module = importlib.util.module_from_spec(spec)  # type: ignore[arg-type]
    assert spec and spec.loader
    spec.loader.exec_module(module)  # type: ignore[union-attr]
    return module


AUDIT = load_module()


def git(repo: Path, *args: str) -> None:
    subprocess.run(
        ["git", "-c", "user.email=test@example.com", "-c", "user.name=test", *args],
        cwd=repo,
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


class RepoFixture(unittest.TestCase):
    """Temporary git repo with one commit holding the given files."""

    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.repo = Path(self._tmp.name)
        git(self.repo, "init", "-q")

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def write(self, rel: str, lines: int, body: str = "x") -> Path:
        path = self.repo / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("\n".join([body] * lines) + "\n", encoding="utf-8")
        return path

    def commit(self, message: str = "fixture") -> None:
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-q", "-m", message)

    def run_tool(self, *args: str) -> subprocess.CompletedProcess:
        return subprocess.run(
            [sys.executable, str(SCRIPT), "--root", str(self.repo), *args],
            capture_output=True,
            text=True,
        )

    def scan(self, *args: str) -> dict:
        out = self.repo / "audit.json"
        proc = self.run_tool("--json", str(out), *args)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        return json.loads(out.read_text(encoding="utf-8"))


class LevelTest(unittest.TestCase):
    def test_thresholds_are_inclusive(self) -> None:
        self.assertEqual(AUDIT.level_for(799, 800, 1500), "ok")
        self.assertEqual(AUDIT.level_for(800, 800, 1500), "warn")
        self.assertEqual(AUDIT.level_for(1499, 800, 1500), "warn")
        self.assertEqual(AUDIT.level_for(1500, 800, 1500), "error")
        self.assertEqual(AUDIT.level_for(10, 800, 1500), "ok")



class GradingTest(RepoFixture):
    def test_cli_grades_each_file(self) -> None:
        self.write("src/big.rs", 12)
        self.write("src/mid.rs", 7)
        self.write("src/small.rs", 3)
        self.commit()
        data = self.scan("--warn", "5", "--error", "10")
        levels = {f["path"]: f["level"] for f in data["files"]}
        self.assertEqual(levels["src/big.rs"], "error")
        self.assertEqual(levels["src/mid.rs"], "warn")
        self.assertEqual(levels["src/small.rs"], "ok")
        self.assertEqual(data["error_count"], 1)
        self.assertEqual(data["warn_count"], 1)


class CheckModeTest(RepoFixture):
    def test_check_fails_on_error_level(self) -> None:
        self.write("src/big.rs", 12)
        self.commit()
        proc = self.run_tool("--check", "--warn", "5", "--error", "10")
        self.assertEqual(proc.returncode, 1, proc.stdout + proc.stderr)
        self.assertIn("OVER", proc.stdout)
        self.assertIn("src/big.rs", proc.stdout)

    def test_check_passes_with_only_warnings(self) -> None:
        self.write("src/mid.rs", 7)
        self.commit()
        proc = self.run_tool("--check", "--warn", "5", "--error", "10")
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        self.assertIn("file size check OK", proc.stdout)


class RatchetTest(RepoFixture):
    def test_ratchet_flags_only_growth(self) -> None:
        self.write("src/big.rs", 12)
        self.write("src/other.rs", 11)
        self.commit()
        ratchet = self.repo / "ratchet.json"
        proc = self.run_tool("--ratchet", str(ratchet), "--warn", "5", "--error", "10")
        self.assertEqual(proc.returncode, 0, proc.stderr)
        baseline = json.loads(ratchet.read_text(encoding="utf-8"))
        self.assertEqual(baseline["files"], {"src/big.rs": 12, "src/other.rs": 11})

        # Shrinking a recorded file must not fail, even though it is still
        # above the absolute error threshold.
        self.write("src/big.rs", 10)
        self.write("src/other.rs", 9)
        self.commit("shrink")
        proc = self.run_tool("--check", "--ratchet", str(ratchet), "--warn", "5", "--error", "10")
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)

        # Growing one file past its recorded size must fail, and name it.
        self.write("src/other.rs", 12)
        self.commit("grow")
        proc = self.run_tool("--check", "--ratchet", str(ratchet), "--warn", "5", "--error", "10")
        self.assertEqual(proc.returncode, 1, proc.stdout + proc.stderr)
        self.assertIn("GREW", proc.stdout)
        self.assertIn("src/other.rs", proc.stdout)
        self.assertNotIn("src/big.rs", proc.stdout)

    def test_ratchet_flags_new_error_file_not_in_baseline(self) -> None:
        self.write("src/big.rs", 12)
        self.commit()
        ratchet = self.repo / "ratchet.json"
        self.run_tool("--ratchet", str(ratchet), "--warn", "5", "--error", "10")

        self.write("src/newcomer.rs", 30)  # brand new god-file
        self.commit("new file")
        proc = self.run_tool("--check", "--ratchet", str(ratchet), "--warn", "5", "--error", "10")
        self.assertEqual(proc.returncode, 1, proc.stdout + proc.stderr)
        self.assertIn("NEW", proc.stdout)
        self.assertIn("src/newcomer.rs", proc.stdout)


class ExclusionTest(RepoFixture):
    def test_excluded_paths_are_not_scanned(self) -> None:
        self.write("src/keep.rs", 3)
        for rel in (
            "target/debug/gen.rs",
            "vendor/crate/src/lib.rs",
            "web/node_modules/pkg/index.js",
            "containerfiles/x/third_party/lib/dep.c",
            "legacy/old.rs",
            "migrations/sources-snapshot/snap.rs",
            "Cargo.lock",
            "web/dist/app.min.js",
            "containerfiles/dict/jieba.dict.utf8",
            "docs/knowledge-governance/vulnerability-review-batch-001.json",
            "schemas/sarif/sarif-schema-2.1.0.json",
            "docs/api/api-inventory.json",
            "web/package-lock.json",
            "web/pnpm-lock.yaml",
            "integrations/rtis/backups/rtis.py.pre-m5.bak",
            "assets/logo.png",
        ):
            path = self.repo / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("x\n" * 40, encoding="utf-8")
        self.commit()

        data = self.scan("--warn", "5", "--error", "10")
        paths = {f["path"] for f in data["files"]}
        self.assertEqual(paths, {"src/keep.rs"})


if __name__ == "__main__":
    unittest.main(verbosity=2)
