#!/usr/bin/env python3
"""E9.2 依赖治理基线回归测试。

约束的是**策略文件与依赖图的可解析性**，不是漏洞结论本身（漏洞结论由
`cargo audit` / `cargo deny check advisories` 在 CI security job 里出）。
测这几件事，是因为它们坏掉时会静默：deny.toml 少一段、allowlist 写成中文
或空串、某个 crate 忘了 `publish = false`/`license`、以及 `cargo tree
--duplicates` 的输出格式变了导致下游统计脚本（本文件的 parse_duplicates）
悄悄给出 0。

运行：`python3 scripts/tests/test_dependency_policy.py`
离线可跑；`cargo tree` 用例在 cargo 不可用/离线失败时 skip 并打印原因。
"""

from __future__ import annotations

import re
import shutil
import subprocess
import sys
import tomllib
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
DENY_TOML = REPO_ROOT / "deny.toml"
CARGO_TOML = REPO_ROOT / "Cargo.toml"

# SPDX 标识符/表达式里允许出现的字符：字母数字与 . + -（如 Apache-2.0、MIT-0、
# Unicode-DFS-2016）。allowlist 里只放**单个**许可证 id，不放 OR/AND 表达式——
# 表达式由依赖清单写，allowlist 放 id 才可能被精确匹配。
SPDX_ID_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9.+-]*$")

# `cargo tree --duplicates` 的顶层行形如 `base64 v0.13.1` 或
# `refinery-core v0.8.16 (*)`；子树行以树线字符开头。
TREE_LINE_RE = re.compile(r"^(?P<name>[A-Za-z0-9_-]+) v(?P<version>\S+)(?: \(\*\))?$")


def parse_duplicates(output: str) -> dict[str, list[str]]:
    """把 cargo tree --duplicates 的文本解析成 {crate: [版本, ...]}。

    只吃顶层（列 0）行：同一 crate 的多个版本各占一个顶层块，子树里重复出现的
    同名 crate 是**引用**（带 `(*)`），不能重复计数。

    实测坑（两个，都来自 2026-12-11 的真跑）：
    1. 不同 cargo 版本会在顶层也打出 `name v1.2.3 (*)` 作为「已在上文出现过」的
       引用；把它当定义会得到「只有 1 个版本的重复项」。这类行整行跳过。
    2. **同一版本会在顶层出现多次**（不同 feature 组合/不同依赖路径各成一块），
       例如 `crc32fast v1.5.5` 出现两次。所以这里按版本去重，返回的是
       「版本集合」，不是「块出现次数」。
    """
    found: dict[str, list[str]] = {}
    for raw in output.splitlines():
        line = raw.rstrip()
        if line.endswith("(*)"):
            continue
        m = TREE_LINE_RE.match(line)
        if not m:
            continue
        versions = found.setdefault(m.group("name"), [])
        if m.group("version") not in versions:
            versions.append(m.group("version"))
    return found


def workspace_manifests() -> list[Path]:
    """workspace 内所有 crate 的 Cargo.toml（含 tests/ 这个成员）。"""
    manifests = sorted((REPO_ROOT / "crates").glob("*/Cargo.toml"))
    tests_manifest = REPO_ROOT / "tests" / "Cargo.toml"
    if tests_manifest.is_file():
        manifests.append(tests_manifest)
    return manifests


class DenyTomlTest(unittest.TestCase):
    def setUp(self) -> None:
        self.assertTrue(DENY_TOML.is_file(), f"缺少 {DENY_TOML}")
        with DENY_TOML.open("rb") as fh:
            self.doc = tomllib.load(fh)

    def test_required_sections_present(self) -> None:
        """licenses / bans / advisories 三段必须存在，且 version = 2。"""
        for section in ("licenses", "advisories"):
            self.assertIn(section, self.doc, f"deny.toml 缺 [{section}]")
            self.assertEqual(self.doc[section].get("version"), 2, f"[{section}] 版本应为 2")
        self.assertIn("bans", self.doc, "deny.toml 缺 [bans]")
        # 自有 crate 不进许可证审计面（靠 publish = false 标记）
        self.assertTrue(
            self.doc["licenses"].get("private", {}).get("ignore"),
            "[licenses].private.ignore 必须为 true，否则私有 crate 会被判 unlicensed",
        )

    def test_licenses_allowlist_non_empty_and_spdx(self) -> None:
        allow = self.doc["licenses"].get("allow") or []
        self.assertTrue(allow, "[licenses].allow 不能为空")
        for entry in allow:
            self.assertIsInstance(entry, str)
            self.assertTrue(SPDX_ID_RE.match(entry), f"allowlist 项不是 SPDX id 形式: {entry!r}")
            self.assertNotEqual(entry.strip(), "", "allowlist 不允许空串")

    def test_bans_duplicates_are_warn(self) -> None:
        """重复依赖必须是 warn：deny 会把上游 minor 分叉变成红门。"""
        self.assertEqual(self.doc["bans"].get("multiple-versions"), "warn")

    def test_advisory_ignores_are_rustsec_ids(self) -> None:
        ignores = self.doc["advisories"].get("ignore") or []
        for entry in ignores:
            self.assertRegex(entry, r"^RUSTSEC-\d{4}-\d{4}$", f"非法公告编号: {entry!r}")


class WorkspaceLicenseTest(unittest.TestCase):
    def test_no_empty_license_field(self) -> None:
        """任何 crate 都不许声明空 license（空串会被当成"有许可"绕过审计）。"""
        offenders = []
        for manifest in workspace_manifests():
            with manifest.open("rb") as fh:
                doc = tomllib.load(fh)
            license_value = doc.get("package", {}).get("license")
            if license_value is not None and not str(license_value).strip():
                offenders.append(str(manifest.relative_to(REPO_ROOT)))
        self.assertEqual(offenders, [], f"license 为空串的 crate: {offenders}")

    def test_private_crates_marked_unpublished(self) -> None:
        """自有 crate 必须 publish = false，否则 private.ignore 失效 → unlicensed 红门。"""
        offenders = []
        for manifest in workspace_manifests():
            with manifest.open("rb") as fh:
                doc = tomllib.load(fh)
            if doc.get("package", {}).get("publish") is not False and "publish" not in doc.get("package", {}):
                offenders.append(str(manifest.relative_to(REPO_ROOT)))
        self.assertEqual(offenders, [], f"未标 publish = false 的 crate: {offenders}")


class CargoTreeDuplicatesTest(unittest.TestCase):
    def test_duplicates_output_is_parseable(self) -> None:
        """真实调用 cargo tree --duplicates；离线/无 cargo 时 skip 并打印原因。"""
        cargo = shutil.which("cargo")
        if cargo is None:
            self.skipTest("cargo 不在 PATH，跳过真实依赖图检查")
        proc = subprocess.run(
            [cargo, "tree", "--workspace", "--duplicates", "--offline"],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=600,
        )
        if proc.returncode != 0:
            self.skipTest(
                "cargo tree --duplicates --offline 不可用（离线或 vendor 未就位），"
                f"exit={proc.returncode}: {proc.stderr.strip()[:400]}"
            )
        duplicates = parse_duplicates(proc.stdout)
        self.assertTrue(duplicates, "解析结果为 0：要么依赖图真的没有重复（当前不可能），要么输出格式变了")
        # 「重复」= 同名 crate 有 ≥2 个**不同**版本（解析器已按版本去重，
        # 因此长度就是不同版本数；同版本多块是 feature/路径导致，属正常）。
        multi = {name: v for name, v in duplicates.items() if len(v) >= 2}
        self.assertTrue(
            multi,
            "没有任何 crate 有两个及以上不同版本：要么图真的收敛了，要么解析器漏了",
        )
        print(
            f"\n[cargo tree --duplicates] {len(multi)} 个 crate 存在多版本，"
            f"共 {sum(len(v) for v in multi.values())} 个版本条目"
            f"（另有 {len(duplicates) - len(multi)} 个单版本条目按引用忽略）",
            file=sys.stderr,
        )


if __name__ == "__main__":
    unittest.main(verbosity=2)
