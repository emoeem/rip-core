#!/usr/bin/env python3
"""E7.1 Kernel 类型泄漏扫描器的回归测试。

覆盖：真仓库干净、注入泄漏即红、还原即绿、注释提及不算泄漏、
例外表空理由被拒、JSON 输出结构。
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
SCRIPT = ROOT / "scripts" / "kernel_type_leak_scan.py"


def run(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(SCRIPT), *args],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )


class KernelLeakScanTest(unittest.TestCase):
    def test_repository_is_clean(self) -> None:
        result = run("--check")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("KERNEL_LEAK_SCAN=PASS", result.stdout)
        self.assertIn("0 leaks", result.stdout)

    def test_injected_leak_fails_and_revert_restores(self) -> None:
        target = ROOT / "crates" / "domain" / "src" / "lib.rs"
        with tempfile.TemporaryDirectory() as tmp:
            backup = pathlib.Path(tmp) / "lib.rs.bak"
            shutil.copy2(target, backup)
            try:
                with target.open("a", encoding="utf-8") as fh:
                    fh.write(
                        "\npub fn __leak_probe() {"
                        " let _ = database::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY; }\n"
                    )
                red = run("--check")
                self.assertEqual(red.returncode, 1, red.stdout)
                self.assertIn("crates/domain/src/lib.rs", red.stdout)
                self.assertIn("rusqlite", red.stdout)
            finally:
                shutil.copy2(backup, target)
        green = run("--check")
        self.assertEqual(green.returncode, 0, green.stdout)

    def test_comment_mention_is_not_a_leak(self) -> None:
        target = ROOT / "crates" / "domain" / "src" / "lib.rs"
        with tempfile.TemporaryDirectory() as tmp:
            backup = pathlib.Path(tmp) / "lib.rs.bak"
            shutil.copy2(target, backup)
            try:
                with target.open("a", encoding="utf-8") as fh:
                    fh.write("\n// 说明：本层不向上泄漏 rusqlite::Error / axum::Error\n")
                result = run("--check")
                self.assertEqual(result.returncode, 0, result.stdout)
            finally:
                shutil.copy2(backup, target)

    def test_allow_file_requires_reason(self) -> None:
        allow = ROOT / "scripts" / "kernel_leak_allow.txt"
        existed = allow.exists()
        backup = allow.read_text() if existed else None
        try:
            allow.write_text("crates/domain/src/lib.rs|rusqlite|\n", encoding="utf-8")
            result = run("--check")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("理由", result.stderr + result.stdout)
        finally:
            if existed and backup is not None:
                allow.write_text(backup, encoding="utf-8")
            elif allow.exists():
                allow.unlink()

    def test_json_output_shape(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out = pathlib.Path(tmp) / "leak.json"
            result = run("--json", str(out))
            self.assertEqual(result.returncode, 0, result.stdout)
            payload = json.loads(out.read_text(encoding="utf-8"))
            self.assertEqual(payload["schema"], "rip-kernel-leak-scan/1")
            self.assertEqual(len(payload["scanned_crates"]), 6)
            self.assertGreater(payload["scanned_files"], 20)
            self.assertEqual(payload["findings"], [])


if __name__ == "__main__":
    unittest.main()
