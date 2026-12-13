#!/usr/bin/env python3
"""F3↔F4 候选集封闭性检查（REQ-2026-002-04 · BUG-002 修复）。

判据（与需求 handoff.assumptions 第③条同构）：

  1. F3 与 F4 的主表各 **18 行**；
  2. 两版**编号集合相等**（不扩不缩）；
  3. **crate 名与版本 0 漂移**（同编号必须同 crate、同版本）；
  4. 裁决差异只能来自 F4 的「与 F3 的差异」表：实际差异 ⊆ 声明差异；
  5. 声明差异表自身不许说谎：每行的「F3 裁决 → F4 裁决」必须与主表实际取值一致；
     声明为「口径纠正」（两版裁决相同）的行，必须真的在**拒因**列上改了口径；
     声明的编号必须真实存在于主表（不许出现幽灵编号）。

为什么要有 4 和 5：只做 1–3 时，把某条候选从「依赖」翻成「拒绝」而忘记写进差异表
仍然会绿；只做 4 时，差异表可以随便多写几行把真实差异洗白。两侧同时钉死，
差异表才真的是「改动清单」而不是事后补的注脚。

## 用法

    python3 scripts/f3_f4_closure_check.py                # 用默认路径，缺失时回落 git 分支
    python3 scripts/f3_f4_closure_check.py --f4 P --f3 Q  # 显式指定两份文档
    python3 scripts/f3_f4_closure_check.py --selftest     # 5 条负控，必须全红

退出码：0 = 通过；1 = 不通过（逐条打印原因）；2 = 找不到文档（环境问题，非判据失败）。

## 默认路径回落

F4 文档在 `task/REQ-2026-002-04-*` 分支、F3 文档在 `task/REQ-2026-002-03-*` 分支，
而本仓库的 main 上两者都没有（文档随架构卡分支交付）。原用例把 F3 的 worktree
绝对路径写死，worktree 一被清理就 `F3 文档不可读`。这里改成：工作树里没有就从
git 里按「最新包含该路径的 ref」取，不依赖任何 worktree 是否存活。
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from typing import NoReturn

EXPECTED_ROWS = 18

F4_REL = "docs/architecture-3.0/f4-third-party-gate/01-candidate-verdicts.md"
F3_REL = "docs/architecture-3.0/f3-benchmark/06-ecosystem-candidates.md"

# 主表行锚：两版的行首都是 `| F3-DEP-NN |`，不是 `| 01 |`。
# 旧用例用的是 ^\|\s*(\d{2})\s*\|，只会命中 §2 的「引入形态表」，于是 F4 数出 5 行、
# F3 数出 6 行 —— 这正是 BUG-002 的假红来源。
ROW_ANCHOR = re.compile(r"^\|\s*F3-DEP-(\d{2})\s*\|", re.MULTILINE)

VERDICT_WORDS = ("依赖", "延后", "拒绝")


def die(msg: str, code: int) -> NoReturn:
    print(msg, file=sys.stderr)
    raise SystemExit(code)


def repo_root() -> str:
    try:
        out = subprocess.check_output(
            ["git", "rev-parse", "--show-toplevel"], text=True, stderr=subprocess.DEVNULL
        ).strip()
        if out:
            return out
    except (OSError, subprocess.CalledProcessError):
        pass
    return os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def _git(args: list[str], root: str) -> str | None:
    try:
        return subprocess.check_output(
            ["git", "-C", root, *args], text=True, stderr=subprocess.DEVNULL
        )
    except (OSError, subprocess.CalledProcessError):
        return None


def newest_ref_with(root: str, relpath: str) -> str | None:
    """返回最新包含 relpath 的 ref（提交时间最晚的那个）。"""
    refs = _git(["for-each-ref", "--format=%(refname)", "refs/heads", "refs/remotes"], root)
    if not refs:
        return None
    best: tuple[int, str] | None = None
    for ref in refs.split():
        if _git(["cat-file", "-e", f"{ref}:{relpath}"], root) is None:
            continue
        ts = _git(["log", "-1", "--format=%ct", ref, "--", relpath], root)
        try:
            stamp = int((ts or "0").strip() or 0)
        except ValueError:
            stamp = 0
        if best is None or stamp > best[0]:
            best = (stamp, ref)
    return best[1] if best else None


def load_doc(root: str, relpath: str, explicit: str | None, label: str) -> str:
    if explicit:
        try:
            with open(explicit, encoding="utf-8") as fh:
                return fh.read()
        except OSError as exc:
            die(f"[env] 读不到 {label} 显式路径 {explicit}：{exc}", 2)
    local = os.path.join(root, relpath)
    if os.path.isfile(local):
        with open(local, encoding="utf-8") as fh:
            return fh.read()
    ref = newest_ref_with(root, relpath)
    if ref:
        blob = _git(["show", f"{ref}:{relpath}"], root)
        if blob is not None:
            print(f"[info] {label} 不在工作树，已从 {ref} 读取", file=sys.stderr)
            return blob
    die(
        f"[env] 找不到 {label}：{relpath}\n"
        f"      工作树无此文件，且没有任何 ref 包含它。请用 --f3/--f4 显式指定。",
        2,
    )


def strip_md(cell: str) -> str:
    """去 ** 加粗、去 （…） 附注，留下纯取值。"""
    cell = cell.replace("**", "").strip()
    cell = re.sub(r"[（(][^）)]*[）)]", "", cell).strip()
    return cell


def split_row(line: str) -> list[str]:
    return [c.strip() for c in line.strip().strip("|").split("|")]


def parse_main_table(text: str, label: str) -> tuple[dict[str, list[str]], list[str]]:
    """按 F3-DEP-NN 行锚取主表；同时返回表头（用于按列名定位，不按固定下标）。"""
    header: list[str] = []
    rows: dict[str, list[str]] = {}
    seen_header = False
    for line in text.splitlines():
        if not line.lstrip().startswith("|"):
            continue
        if not seen_header and "编号" in line and "crate" in line:
            header = split_row(line)
            seen_header = True
            continue
        m = ROW_ANCHOR.match(line)
        if not m:
            continue
        rows[m.group(1)] = split_row(line)
    if not header:
        die(f"[fail] {label} 找不到主表表头（含「编号」「crate」的那一行）", 1)
    return rows, header


def column(header: list[str], *names: str) -> int:
    for name in names:
        for idx, cell in enumerate(header):
            if strip_md(cell) == name:
                return idx
    die(f"[fail] 表头缺列 {names}：{header}", 1)


def column_prefix(header: list[str], *prefixes: str) -> int:
    """按列名前缀定位（「拒因（卡在哪一门 + 证据）」这类带说明的列名）。"""
    for prefix in prefixes:
        for idx, cell in enumerate(header):
            if strip_md(cell).startswith(prefix):
                return idx
    die(f"[fail] 表头缺列（前缀）{prefixes}：{header}", 1)


def parse_diff_table(text: str) -> list[tuple[str, str, str]]:
    """取「与 F3 的差异」表：[(编号, F3 裁决, F4 裁决)]。"""
    if "与 F3 的差异" not in text:
        return []
    seg = text.split("与 F3 的差异", 1)[1]
    seg = seg.split("\n---", 1)[0]
    out: list[tuple[str, str, str]] = []
    for line in seg.splitlines():
        if not line.lstrip().startswith("|"):
            continue
        cells = split_row(line)
        if len(cells) < 3:
            continue
        m = re.match(r"^(\d{2})\b", cells[0])
        if not m:
            continue
        out.append((m.group(1), strip_md(cells[1]), strip_md(cells[2])))
    return out


def check(f4_text: str, f3_text: str) -> list[str]:
    errors: list[str] = []
    f4_rows, f4_hdr = parse_main_table(f4_text, "F4")
    f3_rows, f3_hdr = parse_main_table(f3_text, "F3")

    if len(f4_rows) != EXPECTED_ROWS:
        errors.append(f"F4 主表 {len(f4_rows)} 行 != {EXPECTED_ROWS}")
    if len(f3_rows) != EXPECTED_ROWS:
        errors.append(f"F3 主表 {len(f3_rows)} 行 != {EXPECTED_ROWS}")

    if set(f4_rows) != set(f3_rows):
        only_f4 = sorted(set(f4_rows) - set(f3_rows))
        only_f3 = sorted(set(f3_rows) - set(f4_rows))
        errors.append(f"编号集合不等：仅 F4 {only_f4} / 仅 F3 {only_f3}")

    f4_crate = column(f4_hdr, "crate")
    f4_ver = column(f4_hdr, "版本")
    f4_verdict = column(f4_hdr, "结论", "裁决")
    f4_reason = column_prefix(f4_hdr, "拒因", "理由")
    f3_crate = column(f3_hdr, "crate")
    f3_ver = column(f3_hdr, "版本")
    f3_verdict = column(f3_hdr, "裁决", "结论")
    f3_reason = column_prefix(f3_hdr, "理由", "拒因")

    drift: list[str] = []
    actual_diff: dict[str, tuple[str, str]] = {}
    for rid in sorted(set(f4_rows) & set(f3_rows)):
        a, b = f4_rows[rid], f3_rows[rid]
        try:
            ca, cb = strip_md(a[f4_crate]), strip_md(b[f3_crate])
            va, vb = strip_md(a[f4_ver]), strip_md(b[f3_ver])
            ja, jb = strip_md(a[f4_verdict]), strip_md(b[f3_verdict])
        except IndexError:
            errors.append(f"F3-DEP-{rid} 列数不足（F4 {len(a)} 列 / F3 {len(b)} 列）")
            continue
        if ca != cb:
            drift.append(f"F3-DEP-{rid} crate {cb!r} → {ca!r}")
        if va != vb:
            drift.append(f"F3-DEP-{rid} 版本 {vb!r} → {va!r}")
        if ja != jb:
            actual_diff[rid] = (jb, ja)
        for side, val in (("F4", ja), ("F3", jb)):
            if val not in VERDICT_WORDS:
                errors.append(f"F3-DEP-{rid} {side} 裁决取值异常 {val!r}（应为 {VERDICT_WORDS}）")
    if drift:
        errors.extend(f"crate/版本漂移：{d}" for d in drift)

    declared = parse_diff_table(f4_text)
    declared_ids = [d[0] for d in declared]
    if not declared:
        errors.append("F4 找不到「与 F3 的差异」表")

    for rid, f3_v, f4_v in declared:
        if rid not in f4_rows:
            errors.append(f"差异表声明了主表不存在的编号 {rid}（幽灵编号）")
            continue
        real = actual_diff.get(rid)
        if f3_v == f4_v:
            # 声明为「口径纠正」：裁决不动，但拒因必须真的改了
            if real is not None:
                errors.append(
                    f"差异表把 {rid} 写成 {f3_v}→{f4_v}（未翻转），"
                    f"但主表实际 {real[0]}→{real[1]}"
                )
                continue
            a, b = f4_rows[rid], f3_rows[rid]
            try:
                r_new, r_old = strip_md(a[f4_reason]), strip_md(b[f3_reason])
            except IndexError:
                errors.append(f"F3-DEP-{rid} 缺拒因列，无法核「口径纠正」")
                continue
            if r_new == r_old:
                errors.append(
                    f"差异表把 {rid} 声明为口径纠正（{f3_v}→{f4_v}），"
                    f"但两版拒因完全相同：{r_new!r}"
                )
            continue
        if real is None:
            errors.append(
                f"差异表声明 {rid} 由 {f3_v} 翻为 {f4_v}，但主表两版裁决相同（未翻转）"
            )
            continue
        if (f3_v, f4_v) != real:
            errors.append(
                f"差异表 {rid} 写成 {f3_v}→{f4_v}，主表实际 {real[0]}→{real[1]}"
            )

    for rid in sorted(actual_diff):
        if rid not in declared_ids:
            errors.append(
                f"F3-DEP-{rid} 裁决 {actual_diff[rid][0]}→{actual_diff[rid][1]} 未在差异表声明"
            )

    print(
        f"F4 {len(f4_rows)} 行 / F3 {len(f3_rows)} 行 / 编号集合相等 "
        f"{set(f4_rows) == set(f3_rows)} / crate 名与版本漂移 {len(drift)} 条 / "
        f"裁决差异 {len(actual_diff)} 条 / 差异表声明 {len(declared)} 条"
    )
    if not errors:
        print(
            f"OK F3↔F4 封闭性成立：两版各 {EXPECTED_ROWS} 行、编号集合相等、"
            f"crate 名 0 漂移、裁决差异 {len(actual_diff)} 条全部由差异表声明"
        )
    return errors


# ---------------------------------------------------------------- selftest

def _mut_drop_last_row(t: str) -> str:
    """删掉主表最后一行 → 行数缩水 + 编号缺失。"""
    lines = t.splitlines(keepends=True)
    for idx in range(len(lines) - 1, -1, -1):
        if ROW_ANCHOR.match(lines[idx]):
            return "".join(lines[:idx] + lines[idx + 1 :])
    return t


def _mut_crate(t: str) -> str:
    """把主表第 02 行的 crate 名改掉（不依赖具体 crate 名）。"""
    return re.sub(
        r"^(\|\s*F3-DEP-02\s*\|\s*)([^|]+?)(\s*\|)",
        r"\1\2-renamed\3",
        t,
        count=1,
        flags=re.MULTILINE,
    )


def _mut_version(t: str) -> str:
    """把主表第 03 行的版本改掉（不依赖具体版本号）。"""
    return re.sub(
        r"^(\|\s*F3-DEP-03\s*\|\s*[^|]+\|\s*)([^|]*?)(\s*\|)",
        lambda m: f"{m.group(1)}9.9.9{m.group(3)}",
        t,
        count=1,
        flags=re.MULTILINE,
    )


def _mut_unflipped(t: str) -> str:
    """把 01 的裁决从依赖改成拒绝，且不写进差异表。"""
    return re.sub(
        r"^(\|\s*F3-DEP-01\s*\|.*\|\s*)\*\*依赖\*\*(\s*\|)",
        r"\1**拒绝**\2",
        t,
        count=1,
        flags=re.MULTILINE,
    )


def _mut_diff_lie(t: str) -> str:
    """差异表把 09 的 F3 裁决改成「拒绝」，与主表实际（依赖）矛盾。"""
    return re.sub(
        r"^(\|\s*09 fd-lock\s*\|\s*)依赖(\s*\|)",
        r"\1拒绝\2",
        t,
        count=1,
        flags=re.MULTILINE,
    )


def _mut_diff_ghost(t: str) -> str:
    """差异表声明一个主表里不存在的编号。"""
    return t.replace(
        "| 09 fd-lock |", "| 19 ghost-crate | 依赖 | **拒绝** | 幽灵 |\n| 09 fd-lock |", 1
    )


NEGATIVE_CONTROLS = (
    ("行数缩水", _mut_drop_last_row),
    ("crate 名漂移", _mut_crate),
    ("版本漂移", _mut_version),
    ("未声明翻转", _mut_unflipped),
    ("差异表说谎", _mut_diff_lie),
    ("差异表幽灵编号", _mut_diff_ghost),
)


def selftest(root: str) -> int:
    f4 = load_doc(root, F4_REL, None, "F4")
    f3 = load_doc(root, F3_REL, None, "F3")
    base = check(f4, f3)
    if base:
        print("[selftest] 基线本身不绿，先修文档：", base)
        return 1
    print("[selftest] 基线绿 ✓（判据有判别力前先确认它不会对真文档报红）")
    bad = 0
    for name, mutate in NEGATIVE_CONTROLS:
        mutated = mutate(f4)
        if mutated == f4:
            print(f"[selftest] {name}: 变异未命中（文档结构变了，需更新 selftest）→ FAIL")
            bad += 1
            continue
        errs = check(mutated, f3)
        if errs:
            print(f"[selftest] {name}: 判红 ✓ — {errs[0]}")
        else:
            print(f"[selftest] {name}: 仍绿 ✗ 判据无判别力")
            bad += 1
    if bad:
        print(f"[selftest] {bad} 条负控未红")
        return 1
    print(f"[selftest] {len(NEGATIVE_CONTROLS)} 条负控全红 ✓")
    return 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="F3↔F4 候选集封闭性检查")
    ap.add_argument("--f4", help=f"F4 文档路径（默认 {F4_REL}）")
    ap.add_argument("--f3", help=f"F3 文档路径（默认 {F3_REL}）")
    ap.add_argument("--selftest", action="store_true", help="跑 5 条负控，必须全红")
    args = ap.parse_args(argv)

    root = repo_root()
    if args.selftest:
        return selftest(root)

    f4_text = load_doc(root, F4_REL, args.f4, "F4")
    f3_text = load_doc(root, F3_REL, args.f3, "F3")
    errors = check(f4_text, f3_text)
    if errors:
        print("FAIL F3↔F4 封闭性被破坏：")
        for err in errors:
            print(f"  - {err}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
