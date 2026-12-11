#!/usr/bin/env python3
"""E7.1 Kernel 类型泄漏扫描器的回归测试。

覆盖：真仓库干净、注入泄漏即红、还原即绿、注释提及不算泄漏、
例外表空理由被拒、JSON 输出结构；以及 E7.1 后半段的三条：
扫描面由分层表推导（新增契约 crate 自动入面）、driver 持有者按**依赖闭包**
排除（不制造假红）、清单级泄漏（driver 依赖 / 下穿依赖）也能判红。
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
            self.assertEqual(payload["schema"], "rip-kernel-leak-scan/2")
            self.assertEqual(payload["layers_source"], "docs/architecture-3.0/audit-f4/layers.json")
            self.assertGreater(payload["scanned_files"], 20)
            self.assertEqual(payload["findings"], [])
            # 扫描面来自分层表：不含 driver 持有者，含全部零依赖契约包。
            scanned = set(payload["scanned_crates"])
            for driver_owner in ("database", "intel-db", "rtis-search", "observability"):
                self.assertNotIn(driver_owner, scanned)
            for pure in ("domain", "error-codes", "knowledge-contracts", "report-contract"):
                self.assertIn(pure, scanned)

    def test_closure_excludes_transitive_driver_users(self) -> None:
        """audit-engine 自己没写 rusqlite，但依赖 database —— 闭包里有 driver，不该被扫。"""
        result = run("--list-crates")
        self.assertEqual(result.returncode, 0, result.stderr)
        listed = set(result.stdout.split())
        self.assertNotIn("audit-engine", listed)
        self.assertNotIn("quality-engine", listed)
        self.assertIn("domain", listed)

    def test_new_contract_crate_enters_scan_without_editing_script(self) -> None:
        """新加一个 L0 契约 crate 进分层表后，脚本不改也要把它纳入扫描面。"""
        layers_path = ROOT / "docs" / "architecture-3.0" / "audit-f4" / "layers.json"
        new_crate = ROOT / "crates" / "zz-probe-contract"
        layers_backup = layers_path.read_text(encoding="utf-8")
        try:
            (new_crate / "src").mkdir(parents=True)
            (new_crate / "Cargo.toml").write_text(
                '[package]\nname = "zz-probe-contract"\nversion = "0.0.0"\nedition = "2021"\n',
                encoding="utf-8",
            )
            (new_crate / "src" / "lib.rs").write_text("pub struct Ok1;\n", encoding="utf-8")

            doc = json.loads(layers_backup)
            doc["crates"]["zz-probe-contract"] = {"layer": 0, "owner": "contract", "role": "probe"}
            layers_path.write_text(json.dumps(doc, ensure_ascii=False, indent=2), encoding="utf-8")

            listed = run("--list-crates")
            self.assertEqual(listed.returncode, 0, listed.stderr)
            self.assertIn("zz-probe-contract", listed.stdout.split())

            # 同一 crate 里注入 driver token 必须判红 —— 证明「入面」不是白名单装饰。
            (new_crate / "src" / "lib.rs").write_text(
                "pub fn p(){ let _ = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY; }\n",
                encoding="utf-8",
            )
            red = run("--check")
            self.assertEqual(red.returncode, 1, red.stdout)
            self.assertIn("crates/zz-probe-contract/src/lib.rs", red.stdout)
        finally:
            layers_path.write_text(layers_backup, encoding="utf-8")
            shutil.rmtree(new_crate, ignore_errors=True)

    def test_manifest_level_leak_is_red(self) -> None:
        """把 driver 写进契约 crate 的 Cargo.toml（代码一行不写）也必须判红。

        这条正是基线存在的原因：加了 `rusqlite` 之后该 crate 的闭包不再纯，
        按推导会被踢出扫描面（纯推导下反而变绿）—— 基线把它钉在面上，
        于是报 BASELINE-STALE + 清单 driver 两条红。
        """
        manifest = ROOT / "crates" / "error-codes" / "Cargo.toml"
        backup = manifest.read_text(encoding="utf-8")
        try:
            # 追加到已有 [dependencies] 段（重复段会被 tomllib 判畸形，那是另一类失败）。
            patched = backup.replace('serde_json = "1.0"', 'serde_json = "1.0"\nrusqlite = "0.41"')
            self.assertNotEqual(patched, backup, "测试前置失效：error-codes 的依赖段变了")
            manifest.write_text(patched, encoding="utf-8")
            red = run("--check")
            self.assertEqual(red.returncode, 1, red.stdout)
            self.assertIn("crates/error-codes/Cargo.toml", red.stdout)
            self.assertIn("清单里的数据库 driver", red.stdout)
            self.assertIn("BASELINE-STALE", red.stdout)
        finally:
            manifest.write_text(backup, encoding="utf-8")
        green = run("--check")
        self.assertEqual(green.returncode, 0, green.stdout)

    def test_unregistered_pure_crate_is_baseline_new(self) -> None:
        """新纯契约 crate 进了分层表但没登记基线 → BASELINE-NEW 红（不能悄悄扩面）。"""
        layers_path = ROOT / "docs" / "architecture-3.0" / "audit-f4" / "layers.json"
        new_crate = ROOT / "crates" / "zz-probe2-contract"
        layers_backup = layers_path.read_text(encoding="utf-8")
        try:
            (new_crate / "src").mkdir(parents=True)
            (new_crate / "Cargo.toml").write_text(
                '[package]\nname = "zz-probe2-contract"\nversion = "0.0.0"\nedition = "2021"\n',
                encoding="utf-8",
            )
            (new_crate / "src" / "lib.rs").write_text("pub struct Ok2;\n", encoding="utf-8")
            doc = json.loads(layers_backup)
            doc["crates"]["zz-probe2-contract"] = {"layer": 0, "owner": "contract", "role": "probe"}
            layers_path.write_text(json.dumps(doc, ensure_ascii=False, indent=2), encoding="utf-8")

            red = run("--check")
            self.assertEqual(red.returncode, 1, red.stdout)
            self.assertIn("BASELINE-NEW", red.stdout)
            self.assertIn("zz-probe2-contract", red.stdout)
        finally:
            layers_path.write_text(layers_backup, encoding="utf-8")
            shutil.rmtree(new_crate, ignore_errors=True)

    def test_malformed_manifest_reports_clearly(self) -> None:
        """清单写坏时给一句能读的错，不要甩 traceback。"""
        manifest = ROOT / "crates" / "error-codes" / "Cargo.toml"
        backup = manifest.read_text(encoding="utf-8")
        try:
            manifest.write_text(backup + '\n[dependencies]\nrusqlite = "0.41"\n', encoding="utf-8")
            result = run("--check")
            self.assertNotEqual(result.returncode, 0)
            self.assertNotIn("Traceback", result.stderr)
            self.assertIn("Cargo.toml", result.stderr + result.stdout)
        finally:
            manifest.write_text(backup, encoding="utf-8")


if __name__ == "__main__":
    unittest.main()
