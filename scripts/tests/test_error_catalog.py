#!/usr/bin/env python3
"""A3 统一错误码表的回归测试。

覆盖：真仓库码表与源码一致、码空间形状、唯一性、类别封闭、
篡改即红/还原即绿（负控）、新增 crate 未登记域即红、生成物与 JSON 同步。
"""

from __future__ import annotations

import json
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "generate_error_catalog.py"
CATALOG = ROOT / "crates" / "error-codes" / "catalog" / "error-codes.json"
GENERATED = ROOT / "crates" / "error-codes" / "src" / "generated_catalog.rs"

CLASSES = {
    "validation", "not_found", "conflict", "permission",
    "timeout", "cancelled", "unavailable", "internal",
}


def run(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(SCRIPT), *args],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )


class ErrorCatalogTest(unittest.TestCase):
    def test_repository_catalog_matches_source(self) -> None:
        result = run("--check")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("error_catalog: OK", result.stdout)

    def test_catalog_shape_and_uniqueness(self) -> None:
        doc = json.loads(CATALOG.read_text(encoding="utf-8"))
        codes = doc["codes"]
        self.assertEqual(doc["count"], len(codes))
        self.assertGreater(len(codes), 200, "码表条数明显偏少")

        ids = [c["code"] for c in codes]
        self.assertEqual(len(ids), len(set(ids)), "存在重复码")
        self.assertEqual(ids, sorted(ids), "码表必须按码字典序")

        for c in codes:
            self.assertEqual(c["code"], f"rip.{c['area']}.{c['enum']}.{c['variant']}")
            self.assertIn(c["class"], CLASSES, f"{c['code']} 类别越界")
            self.assertRegex(c["area"], r"^[a-z][a-z0-9-]*$")
            self.assertRegex(c["enum"], r"^[a-z][a-z0-9_]*$")
            self.assertRegex(c["variant"], r"^[a-z][a-z0-9_]*$")

    def test_generated_rust_is_in_sync_with_json(self) -> None:
        text = GENERATED.read_text(encoding="utf-8")
        doc = json.loads(CATALOG.read_text(encoding="utf-8"))
        for c in doc["codes"]:
            self.assertIn(f'code: "{c["code"]}"', text, f"{c['code']} 没进编译期码表")
        self.assertIn(f"共 {doc['count']} 条", text)

    def test_tampered_class_fails_and_revert_restores(self) -> None:
        """负控：把一条记录的类别改错，--check 必须红；还原后必须绿。"""
        with tempfile.TemporaryDirectory() as tmp:
            bak = pathlib.Path(tmp) / "bak.json"
            shutil.copy2(CATALOG, bak)
            try:
                doc = json.loads(CATALOG.read_text(encoding="utf-8"))
                first = doc["codes"][0]
                wrong = "internal" if first["class"] != "internal" else "validation"
                first["class"] = wrong
                CATALOG.write_text(json.dumps(doc, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")

                result = run("--check")
                self.assertNotEqual(result.returncode, 0, "篡改类别后仍绿 → 判据无判别力")
                self.assertIn("类别变化", result.stdout)
            finally:
                shutil.copy2(bak, CATALOG)

            self.assertEqual(run("--check").returncode, 0, "还原后应恢复绿")

    def test_removed_entry_fails_and_revert_restores(self) -> None:
        """负控：删掉一条码 = 源码里删了变体没说，必须红。"""
        with tempfile.TemporaryDirectory() as tmp:
            bak = pathlib.Path(tmp) / "bak.json"
            shutil.copy2(CATALOG, bak)
            try:
                doc = json.loads(CATALOG.read_text(encoding="utf-8"))
                dropped = doc["codes"].pop(0)["code"]
                doc["count"] = len(doc["codes"])
                CATALOG.write_text(json.dumps(doc, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
                result = run("--check")
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(dropped, result.stdout, "报错应点名缺失的码")
            finally:
                shutil.copy2(bak, CATALOG)
            self.assertEqual(run("--check").returncode, 0)

    def test_unregistered_crate_area_is_rejected(self) -> None:
        """未登记的 crate 目录名带下划线 → AREA 违规必须红（逼你显式登记域）。"""
        fake = ROOT / "crates" / "fake_crate_x" / "src"
        fake.mkdir(parents=True, exist_ok=True)
        f = fake / "lib.rs"
        f.write_text("pub enum FakeError {\n    Oops,\n}\n", encoding="utf-8")
        try:
            result = run("--check")
            self.assertNotEqual(result.returncode, 0, "未登记域竟然通过了")
            self.assertIn("[AREA]", result.stderr + result.stdout)
        finally:
            shutil.rmtree(ROOT / "crates" / "fake_crate_x", ignore_errors=True)
        self.assertEqual(run("--check").returncode, 0, "清掉假 crate 后应恢复绿")

    def test_json_mode_shape(self) -> None:
        result = run("--check", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        payload = json.loads(result.stdout)
        self.assertTrue(payload["ok"])
        self.assertEqual(payload["diffs"], [])
        self.assertGreater(payload["count"], 200)


if __name__ == "__main__":
    unittest.main(verbosity=2)
