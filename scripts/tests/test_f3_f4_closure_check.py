#!/usr/bin/env python3
"""`scripts/f3_f4_closure_check.py` 的回归测试（BUG-002）。

用**内联构造的文档**而不是真文档做断言：真文档在架构卡分支上，main 上没有，
让回归测试依赖分支存在，就会在干净 checkout 上 skip 或假红。真文档只做一条
「若在工作树可见则必须绿」的软断言。

重点覆盖 BUG-002 的原始形态：**行锚必须是 `| F3-DEP-NN |`，不是 `| NN |`**。
如果谁把行锚改回两位数字（旧用例的写法），第一条用例就会红。
"""

from __future__ import annotations

import contextlib
import importlib.util
import io
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "f3_f4_closure_check.py"
SPEC = importlib.util.spec_from_file_location("f3_f4_closure_check", SCRIPT)
assert SPEC and SPEC.loader
closure = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(closure)

CRATES = [
    "text-splitter", "calamine", "petgraph", "fastembed", "sqlite-vec", "usearch",
    "backon", "oxigraph", "fd-lock", "fs2", "lol_html", "camino", "pulldown-cmark",
    "comrak", "scraper", "tantivy", "stix", "fs4",
]
# F3 裁决；F4 把 09 / 11 翻成拒绝、18 翻成依赖，并在差异表声明。
F3_VERDICT = ["依赖", "依赖", "依赖", "延后", "拒绝", "拒绝", "依赖", "拒绝", "依赖",
              "拒绝", "依赖", "延后", "拒绝", "延后", "拒绝", "拒绝", "拒绝", "拒绝"]
FLIPS = {"09": ("依赖", "拒绝"), "11": ("依赖", "拒绝"), "18": ("拒绝", "依赖")}
VERSION = {c: f"1.{i}.0" for i, c in enumerate(CRATES)}


def f4_verdict(rid: str) -> str:
    return FLIPS.get(rid, (None, F3_VERDICT[int(rid) - 1]))[1]


def build_f4() -> str:
    head = (
        "# F4 · 18 条候选逐条裁定\n\n"
        "**与 F3 的差异（3 条翻转）**：\n\n"
        "| 编号 | F3 裁决 | F4 裁决 | 翻转原因 |\n"
        "|---|---|---|---|\n"
        + "".join(
            f"| {rid} {CRATES[int(rid) - 1]} | {old} | **{new}** | 人工构造 |\n"
            for rid, (old, new) in FLIPS.items()
        )
        + "\n---\n\n## 1. 主表（18 行 × 八门）\n\n"
        "| 编号 | crate | 版本 | 许可证 | 发版日 | 仓库提交 | G1 | G2 | G3 | G4 | G5 | G6 | G7 | G8 | 结论 | 拒因（卡在哪一门 + 证据） |\n"
        "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n"
    )
    body = "".join(
        f"| F3-DEP-{i:02d} | {c} | {VERSION[c]} | MIT | 2026-12-01 | 2026-12-01 "
        f"| ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | **{f4_verdict(f'{i:02d}')}** | — |\n"
        for i, c in enumerate(CRATES, start=1)
    )
    return head + body


def build_f3() -> str:
    head = (
        "# 06 · 生态基础库候选（18 条，F3-DEP-01..18）\n\n"
        "## 1. 候选总表\n\n"
        "| 编号 | crate | 版本 | 许可证 | 发布日 | 下载量 | 裁决 | 理由（一句话） |\n"
        "|---|---|---|---:|---|---:|---|---|\n"
    )
    body = "".join(
        f"| F3-DEP-{i:02d} | {c} | {VERSION[c]} | MIT | 2026-12-01 | 1000 "
        f"| **{F3_VERDICT[i - 1]}** | 构造 |\n"
        for i, c in enumerate(CRATES, start=1)
    )
    return head + body


def run_check(f4: str, f3: str) -> tuple[int, list[str], str]:
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        errors = closure.check(f4, f3)
    return (0 if not errors else 1), errors, out.getvalue()


class ClosureBaseline(unittest.TestCase):
    def test_fixture_baseline_is_green(self) -> None:
        code, errors, stdout = run_check(build_f4(), build_f3())
        self.assertEqual(code, 0, errors)
        self.assertIn("crate 名 0 漂移", stdout)
        self.assertIn("编号集合相等 True", stdout)

    def test_row_anchor_is_f3_dep_prefix_not_two_digits(self) -> None:
        """BUG-002 的原始形态：旧用例的 `^\\|\\s*(\\d{2})\\s*\\|` 只数出 5 行。"""
        f4 = build_f4()
        legacy = re.compile(r"^\|\s*(\d{2})\s*\|", re.MULTILINE)
        self.assertEqual(len(closure.ROW_ANCHOR.findall(f4)), 18)
        self.assertNotEqual(
            len(legacy.findall(f4)),
            18,
            "旧行锚若也能数出 18 行，这条用例就没有覆盖 BUG-002",
        )


class NegativeControls(unittest.TestCase):
    """每条都必须判红，否则判据没有判别力。"""

    def assert_red(self, f4: str, needle: str) -> None:
        code, errors, _ = run_check(f4, build_f3())
        self.assertEqual(code, 1)
        self.assertTrue(any(needle in e for e in errors), errors)

    def test_dropped_row(self) -> None:
        f4 = re.sub(r"^\| F3-DEP-18 .*\n", "", build_f4(), flags=re.MULTILINE)
        code, errors, _ = run_check(f4, build_f3())
        self.assertEqual(code, 1)
        self.assertTrue(any("主表 17 行 != 18" in e for e in errors), errors)

    def test_crate_rename(self) -> None:
        self.assert_red(build_f4().replace("| calamine |", "| calamine-renamed |", 1),
                        "crate 'calamine' → 'calamine-renamed'")

    def test_version_drift(self) -> None:
        self.assert_red(build_f4().replace("| petgraph | 1.2.0 |", "| petgraph | 9.9.9 |", 1),
                        "版本 '1.2.0' → '9.9.9'")

    def test_undeclared_flip(self) -> None:
        f4 = re.sub(r"^(\| F3-DEP-01 \|.*\|\s*)\*\*依赖\*\*(\s*\|)",
                    r"\1**拒绝**\2", build_f4(), count=1, flags=re.MULTILINE)
        self.assert_red(f4, "未在差异表声明")

    def test_diff_table_lie(self) -> None:
        f4 = re.sub(r"^(\| 09 fd-lock \|\s*)依赖(\s*\|)", r"\1拒绝\2",
                    build_f4(), count=1, flags=re.MULTILINE)
        self.assert_red(f4, "但主表实际 依赖→拒绝")

    def test_diff_table_ghost_id(self) -> None:
        f4 = build_f4().replace(
            "| 09 fd-lock |", "| 19 ghost | 依赖 | **拒绝** | 幽灵 |\n| 09 fd-lock |", 1)
        self.assert_red(f4, "幽灵编号")

    def test_declared_but_not_flipped(self) -> None:
        """差异表声明 05 由「依赖」翻为「拒绝」，但主表两版都是「拒绝」——声明是假的。"""
        f4 = build_f4().replace(
            "| 09 fd-lock |",
            "| 05 sqlite-vec | 依赖 | **拒绝** | 假声明 |\n| 09 fd-lock |",
            1,
        )
        self.assert_red(f4, "但主表两版裁决相同（未翻转）")

    def test_diff_table_fake_calibration(self) -> None:
        """声明为「口径纠正」（两版裁决相同），但拒因一字未改。"""
        f4 = build_f4()
        # 主表 05 的拒因改成与 F3 完全一致（F3 fixture 的理由列是「构造」）
        f4 = re.sub(
            r"^(\| F3-DEP-05 \|.*\|\s*)\S+(\s*\|)$",
            r"\1构造\2",
            f4,
            count=1,
            flags=re.MULTILINE,
        )
        f4 = f4.replace(
            "| 09 fd-lock |",
            "| 05 sqlite-vec | 拒绝 | **拒绝** | 假口径 |\n| 09 fd-lock |",
            1,
        )
        self.assert_red(f4, "但两版拒因完全相同")

    def test_bad_verdict_value(self) -> None:
        f4 = build_f4().replace("| **拒绝** | — |", "| **不通过** | — |", 1)
        self.assert_red(f4, "裁决取值异常")

    def test_missing_header(self) -> None:
        f4 = build_f4().replace("| 编号 | crate | 版本 |", "| id | name | ver |", 1)
        with self.assertRaises(SystemExit) as ctx:
            run_check(f4, build_f3())
        self.assertEqual(ctx.exception.code, 1)


class SelftestEntry(unittest.TestCase):
    def test_selftest_passes_on_fixture(self) -> None:
        """--selftest 的变异表要真的能命中真文档；用 fixture 直接验 6 条负控。"""
        f4, f3 = build_f4(), build_f3()
        self.assertEqual(closure.check(f4, f3), [])
        for name, mutate in closure.NEGATIVE_CONTROLS:
            mutated = mutate(f4)
            self.assertNotEqual(mutated, f4, f"{name} 变异未命中")
            self.assertTrue(closure.check(mutated, f3), f"{name} 未判红")


class RealDocsSoft(unittest.TestCase):
    def test_real_docs_green_when_visible(self) -> None:
        root = str(closure.repo_root())
        try:
            f4 = closure.load_doc(root, closure.F4_REL, None, "F4")
            f3 = closure.load_doc(root, closure.F3_REL, None, "F3")
        except SystemExit:
            self.skipTest("F3/F4 文档在本 checkout 不可见（main 未含架构卡产物）")
        self.assertEqual(closure.check(f4, f3), [])


if __name__ == "__main__":
    unittest.main(verbosity=2)
