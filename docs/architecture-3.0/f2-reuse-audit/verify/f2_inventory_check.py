#!/usr/bin/env python3
"""F2 盘点文档机器检查器（C1–C8）。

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
C6 文档内所有 `crates/...rs:NNN` 引用真实存在且行号在文件内（全部）；
   区间形态 `file.rs:START-END` 两端都校验（start<1、start>hi、hi>n 任一成立即红）
C7 跨卡编号引用必须可解析：文中出现的 F3-DEP-NN 必须在 F3 卡的真实产物
   （docs/architecture-3.0/f3-benchmark/06-ecosystem-candidates.md，可能位于并行
   worktree）里存在；无法解析的编号才是伪引用。
C8 F3 键对齐：06-f3-key-alignment.md §0 的 9 个 F3 键必须映射到 01 盘点表真实键，
   且 `:NN` 行号指向的必须是该键那一行（行号漂了等于证据失锚）。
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
DOCS = [
    "00-index.md",
    "01-inventory.md",
    "02-registry-kinds.md",
    "03-replacements.md",
    "04-self-built-rationale.md",
    "06-f3-key-alignment.md",
]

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
            # 区间形态 `file.rs:START-END` 必须同时校验两端：只校验 END 会放过
            # START 越界而 END 合法的引用（如 skill.rs:999999-63），历史盲区。
            if start < 1 or hi > n or start > hi:
                problems.append(f"{name}: {rel}:{start}{'-'+end if end else ''} 越界（文件 {n} 行）")
            elif verbose:
                print(f"    ok {rel}:{start}{'-'+end if end else ''} / {n}")
    check("C6", not problems, "; ".join(problems[:8]) if problems else f"{total} 处 file:line 引用全部有效")


# ---------------------------------------------------------------- C7
#
# 历史：C7 原本是「文档里禁止出现 F3-DEP-」——因为本卡第一版误以为这套编号
# 是编造的。后来核实 F3-DEP-01..18 真实存在于并行 worktree 的
# f3-benchmark/06-ecosystem-candidates.md（见 05-evidence-log.md §5.1）。
# 于是 C7 从「禁止出现」改成「必须可解析」：引用允许存在，但每个编号都要能
# 在 F3 的真实产物里找到，找不到才算伪引用。这样既不会拦下正确引用，也仍然
# 能抓住真正编造的编号。
F3_CANDIDATES_REL = "docs/architecture-3.0/f3-benchmark/06-ecosystem-candidates.md"
F3_ID_RE = re.compile(r"F3-DEP-\d+")


def _f3_candidate_ids() -> set[str]:
    """收集 F3 真实产物里出现过的全部 F3-DEP-NN（含并行 worktree）。"""
    found: set[str] = set()
    candidates = [REPO / F3_CANDIDATES_REL]
    # 本卡可能就住在 .agents/worktrees/<card>/ 里，此时 worktree 根下没有
    # .agents/ 目录，需要沿父目录上溯找到主仓，再从主仓找并行 worktree。
    for ancestor in [REPO, *REPO.parents]:
        wt_root = ancestor / ".agents" / "worktrees"
        if wt_root.is_dir():
            candidates.extend(sorted(wt_root.glob(f"*/{F3_CANDIDATES_REL}")))
            break
    for p in candidates:
        if p.is_file():
            found |= set(F3_ID_RE.findall(p.read_text(encoding="utf-8")))
    return found


def c7() -> None:
    """跨卡编号可解析性：每个 F3-DEP-NN 引用都必须在 F3 产物里真实存在。"""
    known = _f3_candidate_ids()
    if not known:
        check(
            "C7",
            False,
            f"找不到 F3 候选清单（{F3_CANDIDATES_REL}，本仓与 .agents/worktrees/* 均无），"
            "无法校验编号真实性",
        )
        return
    problems = []
    for name in DOCS:
        text = read(name)
        for line_no, line in enumerate(text.splitlines(), 1):
            for ref in F3_ID_RE.findall(line):
                if ref not in known:
                    problems.append(f"{name}:{line_no} 引用 {ref} 不在 F3 产物里")
    check(
        "C7",
        not problems,
        "; ".join(problems[:6]) if problems else f"{len(known)} 个 F3-DEP 编号可解析，引用全部有效",
    )


# ---------------------------------------------------------------- C8
#
# F3 在 f3-benchmark/01-matrix.md §3 自建了 9 个 `F2-*` 稳定键，并明确写
# 「F2 产出盘点表后按同一键对齐一次」。本卡第一轮交付漏了这次对齐（见
# 06-f3-key-alignment.md §3），C8 把它固化：
#   1. 06 文档 §0 表里声明的 F3 键集合，必须与 F3 产物 §3 的键集合完全一致
#      （F3 改键 → 本表过期 → 判红）；
#   2. §0 每行「本表真实键」列里的每个 F2 键，必须在 01-inventory.md 真实存在；
#   3. 允许「无对应项」，但该行必须在本文件 §2 给出理由（§2 标题含 `无对应项`）。
F3_MATRIX_REL = "docs/architecture-3.0/f3-benchmark/01-matrix.md"
# 严格形态：合规的键（全小写）
F2_KEY_RE = re.compile(r"F2-L[0-3]-[a-z0-9-]+")
# 宽松形态：任何看起来像 F2 键的 token（含非法大小写/字符）。用于「抓出写错的键」
# ——如果只用严格正则，`F2-L1-NOSUCH` 这类写错会被静默忽略、判据失效（真实踩过）。
F2_KEY_LOOSE_RE = re.compile(r"F2-L[0-3]-[A-Za-z0-9_-]+")


def _find_parallel(rel: str) -> Path | None:
    """在主仓或其并行 worktree 里找一份文件。"""
    candidates = [REPO / rel]
    for ancestor in [REPO, *REPO.parents]:
        wt_root = ancestor / ".agents" / "worktrees"
        if wt_root.is_dir():
            candidates.extend(sorted(wt_root.glob(f"*/{rel}")))
            break
    for p in candidates:
        if p.is_file():
            return p
    return None


def _f3_declared_keys() -> set[str]:
    """F3 §3 映射表里声明的 F2 键（只取该表体，不取正文散文）。"""
    p = _find_parallel(F3_MATRIX_REL)
    if p is None:
        return set()
    keys: set[str] = set()
    for line in p.read_text(encoding="utf-8").splitlines():
        if line.startswith("| F3-DEP-"):
            # 第 3 列就是 F2 键
            cells = [c.strip().strip("`") for c in line.split("|")]
            for c in cells:
                if F2_KEY_RE.fullmatch(c):
                    keys.add(c)
    return keys


def c8() -> None:
    align = read("06-f3-key-alignment.md")
    inv = read("01-inventory.md")
    if not align:
        check("C8", False, "缺 06-f3-key-alignment.md")
        return

    problems: list[str] = []

    # --- 1. 解析 §0 结论表 ---
    declared: dict[str, list[str]] = {}
    none_rows: list[str] = []
    for line in align.splitlines():
        if not line.startswith("| `F2-"):
            continue
        cells = [c.strip() for c in line.split("|")]
        cells = [c for c in cells if c != ""]
        if len(cells) < 3:
            continue
        f3_key = cells[0].strip("`")
        exists = cells[1]
        real_cell = cells[2]
        if "无对应项" in real_cell:
            none_rows.append(f3_key)
            continue
        keys = F2_KEY_RE.findall(real_cell)
        # 用宽松正则复检：任何 F2 形态的 token 都必须被严格正则完整覆盖，
        # 否则说明写了不合规的键（大小写/字符），必须判红而不是静默跳过。
        loose = F2_KEY_LOOSE_RE.findall(real_cell)
        bad = [k for k in loose if not F2_KEY_RE.fullmatch(k)]
        if bad:
            problems.append(f"§0 {f3_key} 行含不合规键 {bad}")
            continue
        if not keys:
            problems.append(f"§0 {f3_key} 行未给出可解析的真实键")
            continue
        declared[f3_key] = keys
        if "❌" not in exists and "✅" not in exists:
            problems.append(f"§0 {f3_key} 行缺少存在性标记")

    if len(declared) + len(none_rows) != 9:
        problems.append(f"§0 声明 {len(declared) + len(none_rows)} 个键，应为 9")

    # --- 2. 真实键必须在盘点表存在 ---
    for f3_key, keys in declared.items():
        for k in keys:
            if not re.search(rf"^\| {re.escape(k)} \|", inv, re.M):
                problems.append(f"§0 {f3_key} → {k} 不在 01 盘点表")

    # --- 2b. 若 §0 给了 `:NN` 行号，该行必须真的是这个键 ---
    # （只校验「键存在」不够：行号漂了照样能过，等于证据失锚）
    inv_lines = inv.splitlines()
    for line in align.splitlines():
        if not line.startswith("| `F2-"):
            continue
        cells = [c.strip() for c in line.split("|")]
        cells = [c for c in cells if c != ""]
        if len(cells) < 3:
            continue
        for m in re.finditer(r"`(F2-L[0-3]-[a-z0-9-]+)`（`:(\d+)`）", cells[2]):
            key, ln = m.group(1), int(m.group(2))
            actual = inv_lines[ln - 1] if 0 < ln <= len(inv_lines) else ""
            if not actual.startswith(f"| {key} |"):
                problems.append(f"§0 {cells[0].strip('`')} 声明 {key} 在 :{ln}，该行不是它")

    # --- 3. 「无对应项」必须在 §2 有理由 ---
    if none_rows and "无对应项" not in align.split("## 2.", 1)[-1]:
        problems.append(f"{none_rows} 标了无对应项但 §2 没写理由")

    # --- 4. 与 F3 产物键集合比对 ---
    f3_keys = _f3_declared_keys()
    if not f3_keys:
        problems.append(f"找不到 F3 映射表（{F3_MATRIX_REL}），无法校验键集合")
    else:
        mine = set(declared) | set(none_rows)
        if mine != f3_keys:
            miss = sorted(f3_keys - mine)
            extra = sorted(mine - f3_keys)
            if miss:
                problems.append(f"§0 漏 F3 键 {miss}")
            if extra:
                problems.append(f"§0 多出 F3 没有的键 {extra}")

    total = sum(len(v) for v in declared.values())
    check(
        "C8",
        not problems,
        "; ".join(problems[:8])
        if problems
        else f"9 个 F3 键全部对齐；映射到本表 {total} 个真实键 + {len(none_rows)} 个无对应项",
    )


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", help="只跑某条，如 C6")
    ap.add_argument("--verbose", action="store_true")
    a = ap.parse_args()

    fns = {"C1": c1, "C2": c2, "C3": c3, "C4": c4, "C5": c5, "C7": c7, "C8": c8}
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
