#!/usr/bin/env python3
"""Regression tests for the E8.4 compile-time asset manifest (stdlib only).

Covers the failure modes that would make the manifest silently lie:
  - a referenced asset missing from the manifest table;
  - a row without a real sha256/byte count (or an empty reference point);
  - default mode drifting from its original "verify only" semantics;
  - a missing asset no longer failing the run.

Run: python3 scripts/tests/test_compile_asset_manifest.py
"""
from __future__ import annotations

import hashlib
import json
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "core_compile_asset_audit.py"

INCLUDE = re.compile(r"include_(?:str|bytes)!\s*\(")
STRING = re.compile(r'"((?:\\.|[^"\\])*)"')
CFG_TEST = re.compile(r"#\[cfg\(test\)\]")


def run_audit(*args: str, cwd: Path | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(SCRIPT), *args],
        cwd=str(cwd or ROOT),
        capture_output=True,
        text=True,
    )


def balanced_expression(text: str, open_paren: int) -> str:
    depth = 0
    cursor = open_paren
    while cursor < len(text):
        char = text[cursor]
        if char == '"':
            cursor += 1
            while cursor < len(text) and text[cursor] != '"':
                cursor += 2 if text[cursor] == "\\" else 1
        elif char == "(":
            depth += 1
        elif char == ")":
            depth -= 1
            if depth == 0:
                return text[open_paren + 1 : cursor]
        cursor += 1
    raise AssertionError("unterminated include macro")


def mask_cfg_test(text: str) -> str:
    """Blank out `#[cfg(test)]`-gated items so test-only includes are ignored."""
    chars = list(text)
    for match in CFG_TEST.finditer(text):
        cursor = match.end()
        end = None
        while cursor < len(text):
            if text.startswith("//", cursor):
                newline = text.find("\n", cursor + 2)
                cursor = len(text) if newline < 0 else newline + 1
                continue
            if text.startswith("/*", cursor):
                close = text.find("*/", cursor + 2)
                cursor = len(text) if close < 0 else close + 2
                continue
            char = text[cursor]
            if char == '"':
                cursor += 1
                while cursor < len(text) and text[cursor] != '"':
                    cursor += 2 if text[cursor] == "\\" else 1
            elif char == "{":
                end = balanced_expression_end(text, cursor)
                break
            elif char == ";":
                end = cursor + 1
                break
            cursor += 1
        if end is None:
            continue
        for index in range(match.start(), end):
            if chars[index] != "\n":
                chars[index] = " "
    return "".join(chars)


def balanced_expression_end(text: str, open_brace: int) -> int:
    depth = 0
    cursor = open_brace
    while cursor < len(text):
        if text.startswith("//", cursor):
            newline = text.find("\n", cursor + 2)
            cursor = len(text) if newline < 0 else newline + 1
            continue
        if text.startswith("/*", cursor):
            close = text.find("*/", cursor + 2)
            cursor = len(text) if close < 0 else close + 2
            continue
        char = text[cursor]
        if char == '"':
            cursor += 1
            while cursor < len(text) and text[cursor] != '"':
                cursor += 2 if text[cursor] == "\\" else 1
        elif char == "'" and cursor + 2 < len(text) and text[cursor + 2] == "'":
            cursor += 3
        elif char == "{":
            depth += 1
        elif char == "}":
            depth -= 1
            if depth == 0:
                return cursor + 1
        cursor += 1
    raise AssertionError("unbalanced braces")


def crate_root(source: Path) -> Path:
    for parent in source.parents:
        if (parent / "Cargo.toml").is_file() and parent.parent.name == "crates":
            return parent
    raise AssertionError(f"no crate root for {source}")


def independent_targets() -> set[Path]:
    """Resolve include paths without importing the audit module.

    Test-only fixtures live under `tests/fixtures` and are excluded: the audit
    deliberately ignores `#[cfg(test)]` items, and this lightweight resolver
    does not implement cfg stripping.
    """
    found: set[Path] = set()
    for source in sorted((ROOT / "crates").glob("*/src/**/*.rs")):
        text = mask_cfg_test(source.read_text(encoding="utf-8", errors="replace"))
        for match in INCLUDE.finditer(text):
            expression = balanced_expression(text, match.end() - 1)
            strings = [
                value.encode().decode("unicode_escape")
                for value in STRING.findall(expression)
            ]
            if not strings:
                continue
            if "CARGO_MANIFEST_DIR" in expression:
                parts = [value for value in strings if value != "CARGO_MANIFEST_DIR"]
                target = (crate_root(source) / "".join(parts).lstrip("/")).resolve()
            else:
                target = (source.parent / strings[0]).resolve()
            found.add(target)
    return found


def unique_expected() -> set[Path]:
    sys.path.insert(0, str(ROOT / "scripts"))
    import core_compile_asset_audit as audit  # noqa: PLC0415

    assets, errors = audit.scan()
    assert errors == [], errors
    return {asset.target for asset in assets}


class CompileAssetManifestTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.tmp = tempfile.TemporaryDirectory()
        cls.dir = Path(cls.tmp.name)
        cls.md = cls.dir / "COMPILE-ASSET-MANIFEST.md"
        cls.json_path = cls.dir / "compile-asset-manifest.json"
        cls.result = run_audit(
            "--manifest", str(cls.md), "--json", str(cls.json_path)
        )
        cls.manifest = (
            json.loads(cls.json_path.read_text(encoding="utf-8"))
            if cls.json_path.is_file()
            else None
        )

    @classmethod
    def tearDownClass(cls) -> None:
        cls.tmp.cleanup()

    def test_manifest_mode_succeeds_and_writes_both_files(self) -> None:
        self.assertEqual(self.result.returncode, 0, self.result.stderr)
        self.assertIn("CORE_COMPILE_ASSETS=PASS", self.result.stdout)
        self.assertTrue(self.md.is_file())
        self.assertTrue(self.json_path.is_file())
        self.assertIsNotNone(self.manifest)

    def test_manifest_covers_every_referenced_asset(self) -> None:
        rows = {row["path"] for row in self.manifest["assets"]}
        expected = {
            path.relative_to(ROOT).as_posix() for path in unique_expected()
        }
        self.assertEqual(rows, expected, "manifest rows must match resolved assets")

        # Independent resolver: every production include path must be covered.
        for target in independent_targets():
            rel = target.relative_to(ROOT).as_posix()
            self.assertIn(rel, rows, f"missing referenced asset in manifest: {rel}")

        self.assertEqual(
            self.manifest["summary"]["unique_assets"], len(self.manifest["assets"])
        )

    def test_every_row_has_hash_size_and_reference_point(self) -> None:
        risky = {"无（源码内）", "需随包分发（>1KiB 或二进制）"}
        for row in self.manifest["assets"]:
            with self.subTest(asset=row["path"]):
                target = ROOT / row["path"]
                self.assertTrue(target.is_file(), row["path"])
                payload = target.read_bytes()
                self.assertEqual(row["size_bytes"], len(payload))
                self.assertGreater(row["size_bytes"], 0)
                self.assertRegex(row["sha256"], r"^[0-9a-f]{64}$")
                self.assertEqual(row["sha256"], hashlib.sha256(payload).hexdigest())
                self.assertEqual(row["sha256_12"], row["sha256"][:12])
                self.assertTrue(row["crate"])
                self.assertTrue(row["license"]["judgement"])
                self.assertIn(row["redistribution"], risky)
                self.assertTrue(row["references"], row["path"])
                for ref in row["references"]:
                    self.assertTrue(ref["file"], row["path"])
                    self.assertGreater(ref["line"], 0, row["path"])
                    self.assertIn(
                        ref["kind"], {"include_str!", "include_bytes!", "其他"}
                    )
                    self.assertTrue(ref["expression"].strip())

    def test_markdown_table_has_one_row_per_asset_and_no_empty_cells(self) -> None:
        text = self.md.read_text(encoding="utf-8")
        table_rows = [
            line
            for line in text.splitlines()
            if line.startswith("| ") and not line.startswith("| 资源相对路径")
        ]
        data_rows = [line for line in table_rows if "`" in line]
        self.assertEqual(len(data_rows), len(self.manifest["assets"]))
        for line in data_rows:
            cells = [cell.strip() for cell in line.strip("|").split("|")]
            self.assertEqual(len(cells), 8, line)
            for cell in cells:
                self.assertTrue(cell, f"empty cell in: {line}")

    def test_default_mode_keeps_original_semantics(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            result = run_audit(cwd=Path(tmp))
            leftovers = sorted(Path(tmp).iterdir())
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("CORE_COMPILE_ASSETS=PASS", result.stdout)
        self.assertIn("resolved", result.stdout)
        self.assertNotIn("COMPILE_ASSET_MANIFEST", result.stdout)
        self.assertEqual(leftovers, [], "default mode must not write files")

    def test_missing_asset_still_fails_fast(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            workspace = Path(tmp)
            (workspace / "scripts").mkdir()
            shutil.copy2(SCRIPT, workspace / "scripts" / "core_compile_asset_audit.py")
            crate = workspace / "crates" / "demo"
            (crate / "src").mkdir(parents=True)
            (crate / "Cargo.toml").write_text(
                '[package]\nname = "demo"\nversion = "0.0.0"\n', encoding="utf-8"
            )
            (crate / "src" / "lib.rs").write_text(
                'pub const ASSET: &str = include_str!("../assets/missing.json");\n',
                encoding="utf-8",
            )
            manifest = workspace / "out" / "manifest.md"
            result = subprocess.run(
                [
                    sys.executable,
                    str(workspace / "scripts" / "core_compile_asset_audit.py"),
                    "--manifest",
                    str(manifest),
                ],
                cwd=str(workspace),
                capture_output=True,
                text=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("CORE_COMPILE_ASSETS=FAIL", result.stdout)
            self.assertIn("missing compile-time asset", result.stderr)
            self.assertFalse(manifest.exists(), "failed run must not write a manifest")


if __name__ == "__main__":
    unittest.main(verbosity=2)
