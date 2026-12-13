#!/usr/bin/env python3
"""F4 三条验收条件的独立判据（a1 / a2 / a3）。

与 `f4_intake_check.py` 的关系：**故意不复用它**。
`f4_intake_check.py` 是 C1..C18 的文档自洽检查器（细粒度、给作者自查用）；
本脚本按**验收条件原句**重新实现一遍解析，只判 a1/a2/a3 三条，给测试与产品用。
两者独立实现，任何一方的解析 bug 都不会同时污染两边（互为交叉验证）。

用法：
  python3 f4_acceptance_check.py --ac a1     # 标准是可逐条打分的清单
  python3 f4_acceptance_check.py --ac a2     # 18 条候选逐条有结论
  python3 f4_acceptance_check.py --ac a3     # 被拒候选写明卡在哪一条
  python3 f4_acceptance_check.py --ac all    # 三条一起跑
退出码：0 全通过 / 1 有失败 / 2 文档缺失。
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

D = Path(__file__).resolve().parent.parent
STD, VERD, EVID = D / "00-intake-standard.md", D / "01-candidate-verdicts.md", D / "02-evidence-log.md"
DENY = D.parent.parent.parent / "deny.toml"

GATES = [f"G{i}" for i in range(1, 9)]
MARKS = {"✓", "✗", "–"}
VOCAB = ("依赖(升级)", "依赖", "延后", "拒绝(不适用)", "拒绝")

fails: list[str] = []


def fail(msg: str) -> None:
    fails.append(msg)
    print(f"  FAIL {msg}")


def read(p: Path) -> str:
    if not p.exists():
        print(f"MISSING: {p}", file=sys.stderr)
        sys.exit(2)
    return p.read_text(encoding="utf-8")


def section(txt: str, head: str) -> str:
    """取 `## <head>` 到下一个同级标题之间的正文。

    head 可写成 `§4 判定流程` 或 `4. 判定流程`；两种标题写法都接受
    （00 用 `## 4. 判定流程`，02 用 `## §2 crates.io 元数据`）。
    """
    num, _, name = head.lstrip("§").partition(" ")
    # 标题可能写在 ## 或 ### 层级；正文截到下一个同级或更高级标题
    pat = rf"^(##+)\s*(?:§)?{re.escape(num)}[.、]?\s*{re.escape(name)}.*?(?=^##+\s)"
    m = re.search(pat, txt, re.S | re.M)
    return m.group(0) if m else ""


def allow_list() -> set[str]:
    t = read(DENY)
    blk = re.search(r"^\[licenses\](.*?)(?=^\[)", t, re.S | re.M)
    if not blk:
        return set()
    body = re.sub(r"#[^\n]*", "", re.search(r"^allow\s*=\s*\[(.*?)\]", blk.group(1), re.S | re.M).group(1))
    return set(re.findall(r'"([^"]+)"', body))


def main_rows(txt: str) -> dict[str, list[str]]:
    """01 主表：只认 `| F3-DEP-` 开头的行，按 16 列切。"""
    out: dict[str, list[str]] = {}
    for ln in txt.splitlines():
        if not ln.startswith("| F3-DEP-"):
            continue
        cells = [c.strip() for c in ln.strip().strip("|").split("|")]
        out[cells[0]] = cells
    return out


def verdict(cells: list[str]) -> str:
    v = cells[14].replace("*", "").strip()
    for t in VOCAB:
        if v.startswith(t):
            return t
    return ""


# ---------------- a1 ----------------
def ac_a1() -> None:
    std = read(STD)
    found = re.findall(r"^### (G[1-8])\b", std, re.M)
    if found != GATES:
        fail(f"a1 硬门小节不齐：期望 G1..G8，实得 {found}")
        return
    for g in GATES:
        blk = re.search(rf"^### {g}\b.*?(?=^### |^## )", std, re.S | re.M).group(0)
        # 通过侧标签：`通过判据`，但**排除** `不通过判据` 里的那一段。
        # 只做子串判断会漏 —— G3 的「通过判据」标签被改名后，
        # 「不通过判据」里的「通过判据」仍会让子串判断为真（A1-2 假绿）。
        if not re.search(r"(?<!不)通过判据", blk):
            fail(f"a1 {g} 缺「通过判据」标签")
        # 不通过侧：`不通过判据` 或 `一票否决` 均可（G2 用后者表述两条都不通过）
        if not re.search(r"不通过判据|一票否决", blk):
            fail(f"a1 {g} 缺「不通过判据」标签")
    # 白名单：取含「白名单」的表格行，反引号内的许可证集合必须与 deny.toml allow 完全相等
    rows = [l for l in std.splitlines() if l.startswith("| 白名单")]
    if not rows:
        fail("a1 00 里找不到白名单行")
    else:
        decl = set(re.findall(r"`([A-Za-z0-9][A-Za-z0-9.\-]*)`", rows[0])) - {"deny.toml"}
        allow = allow_list()
        if decl != allow:
            fail(f"a1 白名单 ≠ deny.toml：多={sorted(decl - allow)} 少={sorted(allow - decl)}")
    # 排序分只能用于同槽位二选一，不许当硬门用
    s3 = section(std, "§3 排序分")
    if s3 and "同槽位" not in s3:
        fail("a1 §3 排序分未声明「仅用于同槽位二选一」")
    # 判定流程图必须覆盖全部门。
    # 只看 §4 里第一个 ``` 代码块：代码块下方还有散文，散文里出现 `G7②` 之类的引用
    # 会让「整节含 G7」为真，从而漏掉「图里那行被删了」的情况（A1-4 盲区）。
    s4 = section(std, "§4 判定流程")
    flow = ""
    m = re.search(r"```[a-zA-Z]*\n(.*?)```", s4, re.S)
    if m:
        flow = m.group(1)
    miss = [g for g in GATES if g not in flow]
    if not s4:
        fail("a1 缺 §4 判定流程图")
    elif not flow:
        fail("a1 §4 里找不到 ``` 流程图代码块")
    elif miss:
        fail(f"a1 §4 流程图未覆盖 {miss}")
    if not fails:
        print(f"  OK  a1 八门齐备（通过/不通过判据齐）、白名单 == deny.toml({len(allow_list())} 项)、流程图覆盖全门")


# ---------------- a2 ----------------
def ac_a2() -> None:
    rows = main_rows(read(VERD))
    if len(rows) != 18:
        fail(f"a2 主表 {len(rows)} 行 ≠ 18")
    want = [f"F3-DEP-{i:02d}" for i in range(1, 19)]
    if sorted(rows) != want:
        miss = [w for w in want if w not in rows]
        extra = [k for k in rows if k not in want]
        fail(f"a2 编号不连续：缺 {miss} 多 {extra}")
    for dep, cells in sorted(rows.items()):
        if len(cells) != 16:
            fail(f"a2 {dep} {len(cells)} 列 ≠ 16")
            continue
        for i, g in enumerate(GATES):
            if cells[6 + i] not in MARKS:
                fail(f"a2 {dep} {g} 取值 `{cells[6 + i]}` 不在 ✓/✗/–")
        if not verdict(cells):
            fail(f"a2 {dep} 结论 `{cells[14]}` 不在词表 {VOCAB}")
        elif verdict(cells).startswith("依赖") and any(cells[6 + i] != "✓" for i in range(8)):
            fail(f"a2 {dep} 结论为依赖但八门非全 ✓")
    # 分布与 01 §0 声称一致
    dist = {v: 0 for v in VOCAB}
    for cells in rows.values():
        if verdict(cells):
            dist[verdict(cells)] += 1
    n_dep = dist["依赖"] + dist["依赖(升级)"]
    n_rej = dist["拒绝"] + dist["拒绝(不适用)"]
    if (n_dep, dist["延后"], n_rej) != (5, 3, 10):
        fail(f"a2 分布 {dist} ≠ 5 依赖 / 3 延后 / 10 拒绝")
    # 跨文档：01 与 02 §2 的版本号、许可证逐条一致（不调另一个脚本，独立解析）
    evid = read(EVID)
    s2 = section(evid, "§2 crates.io 元数据")
    meta: dict[str, tuple[str, str]] = {}
    for ln in s2.splitlines():
        if not ln.startswith("| "):
            continue
        c = [x.strip() for x in ln.strip().strip("|").split("|")]
        if len(c) >= 4 and c[0] not in {"crate", "---"} and not set(c[0]) <= set("-:"):
            meta[c[0]] = (c[1], c[2])
    for dep, cells in sorted(rows.items()):
        crate = re.sub(r"（.*?）$", "", cells[1]).strip()
        if crate not in meta:
            fail(f"a2 {dep} crate `{crate}` 在 02 §2 无元数据行")
            continue
        v01 = cells[2].split("→")[-1].strip()
        if meta[crate][0] != v01:
            fail(f"a2 {dep} 版本漂移：01={v01} 02={meta[crate][0]}")
        if meta[crate][1] != cells[3]:
            fail(f"a2 {dep} 许可证漂移：01={cells[3]} 02={meta[crate][1]}")
    if not fails:
        print(f"  OK  a2 18 行 × 16 列、编号连续、门取值合法、分布 5/3/10、01↔02 版本许可证一致")


# ---------------- a3 ----------------
def ac_a3() -> None:
    rows = main_rows(read(VERD))
    evid = read(EVID)
    n_rej = n_def = 0
    for dep, cells in sorted(rows.items()):
        v = verdict(cells)
        reason = cells[15].strip() if len(cells) > 15 else ""
        if v.startswith("拒绝"):
            n_rej += 1
            if not reason or reason in {"—", "-"}:
                fail(f"a3 {dep} 拒绝但拒因为空")
                continue
            bold = re.findall(r"\*\*(G[1-8])\*\*", reason)
            if not bold:
                fail(f"a3 {dep} 拒因未加粗写明门号：{reason[:60]}")
                continue
            for g in bold:
                idx = GATES.index(g)
                if cells[6 + idx] != "✗":
                    fail(f"a3 {dep} 称卡在 {g} 但该门标记为 {cells[6 + idx]}（不是 ✗）")
        elif v == "延后":
            n_def += 1
            if not any(k in reason for k in ("触发条件", "需求驱动", "G7")):
                fail(f"a3 {dep} 延后但未写触发条件")
        # G1=✗ 的候选：02 里必须记到非 0 的 cargo-deny 退出码
        if cells[6] == "✗":
            crate = re.sub(r"（.*?）$", "", cells[1]).strip()
            s52 = section(evid, "§5.2 licenses")
            m = re.search(rf"^\|\s*\**{re.escape(crate)}\**\s*\|\s*\**([0-9]+)\**", s52, re.M)
            if not m:
                fail(f"a3 {dep} G1=✗ 但 02 §5.2 找不到 `{crate}` 的 cargo-deny 退出码")
            elif m.group(1) == "0":
                fail(f"a3 {dep} G1=✗ 却记 exit=0")
        # G4=✗ 的候选：02 里必须记到 C/C++ 依赖命中
        if cells[9] == "✗":
            if not re.search(r"(cxx|cc|cmake|bindgen|C\+\+)", evid):
                fail(f"a3 {dep} G4=✗ 但 02 中无 C/C++ 依赖证据")
    if n_rej != 10:
        fail(f"a3 拒绝行 {n_rej} 条 ≠ 10")
    if n_def != 3:
        fail(f"a3 延后行 {n_def} 条 ≠ 3")
    if not fails:
        print(f"  OK  a3 {n_rej} 条拒绝拒因非空且门号与实测标记一致；{n_def} 条延后写明触发条件")


if __name__ == "__main__":
    which = "all"
    if "--ac" in sys.argv:
        which = sys.argv[sys.argv.index("--ac") + 1]
    todo = {"a1": [ac_a1], "a2": [ac_a2], "a3": [ac_a3]}.get(which, [ac_a1, ac_a2, ac_a3])
    for fn in todo:
        fn()
    if fails:
        print(f"\nFAILED {len(fails)} 项")
        sys.exit(1)
    print(f"\nOK: --ac {which} 全部通过")
