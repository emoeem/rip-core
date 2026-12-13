#!/usr/bin/env python3
"""F2 盘点文档机器检查器（C1–C7）。

用法：
    python3 verify/f2_inventory_check.py              # 全部检查
    python3 verify/f2_inventory_check.py --only C6    # 单条
    python3 verify/f2_inventory_check.py --verbose    # 打印每条明细

设计原则：每条检查都必须能判红。做不到判红的检查不写进来。

C1 九类注册类型齐备（a1）
C2 结论值在封闭五值内（a2）
C3 盘点表结构完整：47 行 × 6 列 × L0–L3 分层（a2）
C4 「建议替换」四项在 03 里有 crate + file + 行（a3）
C5 「保留自研」27 项在 04 里有判据（a2）
C6 文档内所有 `crates/...rs:NNN` 引用真实存在且行号在文件内（全部）
C7 无伪引用：不含未在仓库出现的编号体系（如 F3-DEP-xx）
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DOC_DIR = HERE.parent
REPO = DOC_DIR.parent.parent.parent

KINDS = [
    "tool",
    "plugin",
    "skill",
    "workflow",
    "mcp_gateway",
    "connector",
    "parser",
    "model_provider",
    "evaluator",
]
VERDICTS = {"已有依赖", "保留自研", "建议替换", "建议参考设计", "缺失"}
LAYERS = ["L0", "L1", "L2", "L3"]
DOCS = ["00-index.md", "01-inventory.md", "02-registry-kinds.md", "03-replacements.md", "04-self-built-rationale.md"]

# 候选 crate 名 → 03-replacements.md 里必须出现的四项
REPLACEMENTS = {
    "F2-L2-yaml-frontmatter": "serde_yaml_ng",
    "F2-L1-graph-algo": "petgraph",
    "F2-L2-retry-backoff": "backon",
    "F2-L0-error-boilerplate": "thiserror",
}

results: list[tuple[str, bool, str]] = []


def read(name: str) -> str:
    p = DOC_DIR / name
    if not p.exists():
        return ""
    return p.read_text(encoding="utf-8")


def inventory_rows(text: str) -> list[list[str]]:
    """解析 `| F2-L... |` 表格行 → 单元格列表（去掉首尾空串）。"""
    out = []
    for line in text.splitlines():
        if not line.startswith("| F2-L"):
            continue
        # 按未转义的 | 切分
        cells = re.split(r"(?<!\\)\|", line)
        cells = [c.strip() for c in cells]
        if cells and cells[0] == "":
            cells = cells[1:]
        if cells and cells[-1] == "":
            cells = cells[:-1]
        out.append(cells)
    return out


def check(cid: str, ok: bool, detail: str) -> None:
    results.append((cid, ok, detail))


# ---------------------------------------------------------------- C1
def c1() -> None:
    text = read("02-registry-kinds.md")
    missing = [k for k in KINDS if f"`{k}`" not in text]
    check("C1", not missing, f"九类注册类型齐备；缺 {missing}" if missing else "9/9 类全部出现")


# ---------------------------------------------------------------- C2
def c2() -> None:
    rows = inventory_rows(read("01-inventory.md"))
    bad = []
    for r in rows:
        if len(r) < 5:
            bad.append(("列数不足", r[0] if r else "?"))
            continue
        v = r[4].strip("`")
        if v not in VERDICTS:
            bad.append((v, r[0]))
    check("C2", not bad, f"结论值全部在封闭五值内（{len(rows)} 行）；越界 {bad}" if bad else f"{len(rows)} 行结论值全部合法")


# ---------------------------------------------------------------- C3
def c3() -> None:
    text = read("01-inventory.md")
    rows = inventory_rows(text)
    problems = []
    if len(rows) != 47:
        problems.append(f"行数 {len(rows)} != 47")
    for r in rows:
        if len(r) != 6:
            problems.append(f"{r[0]} 列数 {len(r)} != 6")
            continue
        ident = r[0]
        m = re.match(r"F2-(L[0-3])-", ident)
        if not m:
            problems.append(f"{ident} 层级不合法")
        if not ident.replace("F2-", "").replace(f"{m.group(1) if m else ''}-", ""):
            problems.append(f"{ident} 缺少能力名")
    # 分层计数
    counts = {l: 0 for l in LAYERS}
    for r in rows:
        m = re.match(r"F2-(L[0-3])-", r[0])
        if m:
            counts[m.group(1)] += 1
    check("C3", not problems, "; ".join(problems) if problems else f"47 行 × 6 列；分层 {counts}")


# ---------------------------------------------------------------- C4
def c4() -> None:
    inv = read("01-inventory.md")
    rep = read("03-replacements.md")
    problems = []
    for ident, crate in REPLACEMENTS.items():
        if ident not in inv:
            problems.append(f"{ident} 不在 01 盘点表")
            continue
        # 03 里必须提到这个 crate 名
        if crate not in rep:
            problems.append(f"03 未提 {crate}")
        # 03 里必须有 §小节覆盖该 ID（用能力名关键字）
        key = ident.split("-", 2)[2]
        if key not in rep and ident not in rep:
            problems.append(f"03 无 {ident} 的章节")
    # 03 必须给出 file:line
    if not re.search(r"\.rs:\d+", rep):
        problems.append("03 未给出任何 file:line")
    check("C4", not problems, "; ".join(problems) if problems else f"4/4 项在 03 有 crate + file + 行")


# ---------------------------------------------------------------- C5
def c5() -> None:
    rows = inventory_rows(read("01-inventory.md"))
    keep = [r[0] for r in rows if len(r) >= 5 and r[4].strip("`") == "保留自研"]
    text = read("04-self-built-rationale.md")
    missing = [k for k in keep if k not in text]
    check("C5", not missing, f"04 缺 {missing}" if missing else f"{len(keep)}/{len(keep)} 项在 04 有判据")


# ---------------------------------------------------------------- C6
REF_RE = re.compile(r"(crates/[A-Za-z0-9_\-/]+\.rs):(\d+)(?:-(\d+))?")


def c6(verbose: bool = False) -> None:
    """文档里所有 `crates/....rs:NNN` 必须真实存在且行号在范围内。"""
    problems = []
    total = 0
    for name in DOCS:
        text = read(name)
        for m in REF_RE.finditer(text):
            total += 1
            rel, start, end = m.group(1), int(m.group(2)), m.group(3)
            p = REPO / rel
            if not p.exists():
                problems.append(f"{name}: 文件不存在 {rel}")
                continue
            n = sum(1 for _ in p.open("rb"))
            hi = int(end) if end else start
            if start < 1 or hi > n:
                problems.append(f"{name}: {rel}:{start}{'-'+end if end else ''} 越界（文件 {n} 行）")
            elif verbose:
                print(f"    ok {rel}:{start}{'-'+end if end else ''} / {n}")
    check("C6", not problems, "; ".join(problems[:8]) if problems else f"{total} 处 file:line 引用全部有效")


# ---------------------------------------------------------------- C7
FAKE_IDS = ["F3-DEP-", "F3-DEP0", "F2-DEP-"]


def c7() -> None:
    """伪引用检查：这些编号在仓库其它文档里不存在，属于编造。"""
    problems = []
    for name in DOCS:
        text = read(name)
        for fake in FAKE_IDS:
            if fake in text:
                # 允许出现在「更正」段落里（明示删除过）
                for line in text.splitlines():
                    if fake in line and "更正" not in line and "伪引用" not in line and "已从全部文档删除" not in line:
                        problems.append(f"{name}: 仍含 {fake}")
    check("C7", not problems, "; ".join(problems[:6]) if problems else "无伪编号引用")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", help="只跑某条，如 C6")
    ap.add_argument("--verbose", action="store_true")
    a = ap.parse_args()

    fns = {"C1": c1, "C2": c2, "C3": c3, "C4": c4, "C5": c5, "C7": c7}
    if a.only:
        if a.only == "C6":
            c6(a.verbose)
        elif a.only in fns:
            fns[a.only]()
        else:
            print(f"未知检查 {a.only}", file=sys.stderr)
            return 2
    else:
        for fn in fns.values():
            fn()
        c6(a.verbose)

    fail = 0
    for cid, ok, detail in results:
        mark = "PASS" if ok else "FAIL"
        if not ok:
            fail += 1
        print(f"[{mark}] {cid}  {detail}")
    print(f"\n{len(results) - fail}/{len(results)} passed")
    return 1 if fail else 0


if __name__ == "__main__":
    sys.exit(main())
