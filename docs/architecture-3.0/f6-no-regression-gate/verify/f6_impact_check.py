#!/usr/bin/env python3
"""F6 a2 影响标注的机器判据（判据载体，不是文档里的口头承诺）。

用法:
    python3 f6_impact_check.py            # 跑全部判据（默认）
    python3 f6_impact_check.py --json     # 机器可读
    python3 f6_impact_check.py --selftest # 6 组变异负控，证明判据会红

判什么（对应验收条件 a2「所有涉及依赖变更、接口变更的建议均带『对 F7 门禁 /
35 判据的影响』标注」）：

    C1 覆盖完整   ：25 条 BL（BL-01..BL-25）在 02-impact-annotations.md 里
                    各有且只有一行标注行
    C2 两面齐全   ：每行同时给出 F7 面与 35 判据面（两列都非空且不是占位符）
    C3 判据名合法 ：文中引用的 aX.xxx / c-history.xxx 必须逐字属于 35 条全名单
    C4 门禁号合法 ：正文出现的「门禁 N」必须落在 verify_gates.py 的 choices 内
                    （从源码读，不写死 —— 门禁扩展后本判据自动跟随）
    C5 依赖面可核 ：凡 02 里声称有依赖变更（Cargo.toml / vendor）的 BL，
                    该 BL 的「依赖变更」列必须点名具体 crate 名或 Cargo.lock
    C6 kernel 命中可核：凡声称踩 a3.kernel-zero-diff 的 BL，该 BL 的
                    「35 判据影响」列必须点名 7 个 kernel src 目录之一

设计原则（与 F1/F3/F5 探针同款纪律）
- 每条判据绑定一个能被改坏的最小字符串，不是「文件存在就算过」
- 名单从真实来源读：35 条判据名从 f3_acceptance_probe.py 的 check() 调用抽，
  门禁号从 verify_gates.py 的 choices 抽 —— 上游变了本判据自动跟随，不会静默过期
- 自带 --selftest：6 组变异输入（4 负控 + 2 正控），证明判据真的有辨别力
"""
from __future__ import annotations

import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DOC = HERE.parent / "02-impact-annotations.md"
REPO = HERE.parent.parent.parent.parent
F3_PROBE = REPO / "docs" / "architecture-3.0" / "audit-f3" / "verify" / "f3_acceptance_probe.py"
VERIFY_GATES = REPO / "scripts" / "verify_gates.py"

KERNEL_SRC = [
    "crates/agent-engine/src",
    "crates/tool-engine/src",
    "crates/tool-registry/src",
    "crates/mcp-server/src",
    "crates/document-router/src",
    "crates/intel-db/src",
    "crates/research-engine/src",
]

# 表格行形态：| **BL-01** 生产库可写打开 | 无 | ... |
# 注意 `**BL-01**` 之后是标题文字，不能要求紧跟 `|` —— 否则一行都抽不到，
# 而下游「两面齐全」会因 rows 为空而真空绿（空 == 空）。实测踩过。
BL_ROW_RE = re.compile(r"^\|\s*\*\*(BL-\d{2})\*\*[^|]*\|(?P<rest>.*)$")
# 收 `a\d+.` 而不是 `a[1-5].`：判据名写错时最典型的形态是写成 a6.x / a7.x / a9.x 这种
# 域外编号。若只收 a1–a5，这类串根本进不了 cited 集合，`bad = cited - valid` 恒空，
# C3 就恒绿 —— 实测负控B（把 a3.kernel-zero-diff 改成 a9.nonexistent-criterion）
# 曾因此判「期望红 实得绿」。放宽到 a\d+ 后能抽出 a9.x，bad 非空，C3 正确判红；
# 而 valid 名单仍由 criterion_names() 从 f3_acceptance_probe.py 抽真名，不会误红。
CRITERION_RE = re.compile(r"\b(a\d+\.[a-z][a-z0-9-]*|c-history\.[a-z-]+)\b")
GATE_RE = re.compile(r"门禁\s*(\d+)")
# 正文与负控段的分界：负控段故意写非法值当反例，核之前必须切掉
NEG_SECTION_RE = re.compile(r"^##\s*六、", re.M)


def load_criterion_names() -> set[str]:
    """从 f3_acceptance_probe.py 的 check("<name>", ...) 调用抽 35 条真名。"""
    src = F3_PROBE.read_text(encoding="utf-8")
    return set(re.findall(r'check\(\s*(?:f?"(a[1-5]\.[a-z][a-z0-9-]*)"|f?"(c-history\.[a-z-]+)")', src) and [])
    # 上面的写法对 f-string 不适用，改用下面的统一抽取


def criterion_names() -> set[str]:
    src = F3_PROBE.read_text(encoding="utf-8")
    names: set[str] = set()
    for m in re.finditer(r'check\(\s*(["\'])(?P<lit>.*?)\1', src):
        lit = m.group("lit")
        if re.fullmatch(r"a[1-5]\.[a-z][a-z0-9-]*", lit) or re.fullmatch(r"c-history\.[a-z-]+", lit):
            names.add(lit)
    for m in re.finditer(r'check\(\s*f"a2\.\{kind\}"', src):
        # a2 段是 f-string 动态生成，逐 kind 展开
        for kind in ("nine-kinds-expressible",):
            names.add(f"a2.{kind}")
    for m in re.finditer(r'check\(\s*f"a5\.\{name\}-(contract-exists|serializable|impl-agnostic)"', src):
        for name in ("gateway", "connector"):
            names.add(f"a5.{name}-{m.group(1)}")
    return names


def gate_numbers() -> set[int]:
    """从 verify_gates.py 的 choices=[...] 读合法门禁号（不写死）。"""
    src = VERIFY_GATES.read_text(encoding="utf-8")
    m = re.search(r"choices=\[([0-9,\s]+)\]", src)
    if not m:
        raise SystemExit("verify_gates.py 里找不到 choices=[...] —— 判据无法确定合法门禁号")
    return {int(x) for x in m.group(1).replace(" ", "").split(",") if x}


def body_before_negatives(text: str) -> str:
    """切掉负控段：负控段故意写非法判据名/门禁号当反例。"""
    m = NEG_SECTION_RE.search(text)
    return text[: m.start()] if m else text


def parse_rows(text: str) -> dict[str, list[str]]:
    """抽 BL 标注行 → {BL-NN: [列1, 列2, ...]}（按 | 切，去首尾空）。"""
    rows: dict[str, list[str]] = {}
    for line in text.splitlines():
        m = BL_ROW_RE.match(line)
        if not m:
            continue
        bl = m.group(1)
        # 列位置必须保留：过滤空串会让「某列为空」变成「列数不足」，
        # 两种缺陷混成一种，且 cells[-2]/cells[-1] 会取错列。
        cells = [c.strip() for c in ("|" + m.group("rest")).split("|")]
        while cells and cells[-1] == "":
            cells.pop()          # 只去掉行尾管道产生的空尾
        rows.setdefault(bl, []).append(cells)
    return rows


def run_checks(text: str) -> list[dict]:
    """跑 C1..C6，返回 [{id, ok, detail}]。"""
    out: list[dict] = []
    body = body_before_negatives(text)
    rows = parse_rows(text)

    # C1 覆盖完整
    expected = {f"BL-{i:02d}" for i in range(1, 26)}
    got = set(rows)
    dup = {bl: len(v) for bl, v in rows.items() if len(v) > 1}
    out.append({
        "id": "C1_coverage",
        "ok": got == expected and not dup,
        "detail": (
            f"{len(got)}/25 条"
            + (f"；缺 {sorted(expected - got)}" if expected - got else "")
            + (f"；多 {sorted(got - expected)}" if got - expected else "")
            + (f"；重复 {dup}" if dup else "")
        ),
    })

    # C2 两面齐全（每行 5 列：BL / 依赖变更 / 接口变更 / F7 / 35判据）
    if not rows:
        out.append({
            "id": "C2_both_faces",
            "ok": False,
            "detail": "一条 BL 标注行都没抽到 —— 判据无从判断（不是通过）",
        })
        thin = None
    else:
        thin = []
    if thin is not None:
        for bl, variants in rows.items():
            for cells in variants:
                if len(cells) < 5:
                    thin.append(f"{bl} 列数 {len(cells)}<5")
                    continue
                f7, c35 = cells[-2], cells[-1]
                if not f7 or f7 in {"—", "-", "无"}:
                    thin.append(f"{bl} F7 面为空")
                if not c35 or c35 in {"—", "-", "无"}:
                    thin.append(f"{bl} 35判据面为空")
        out.append({
            "id": "C2_both_faces",
            "ok": not thin,
            "detail": f"{len(rows)} 行均给出 F7 面与 35 判据面" if not thin else "；".join(thin[:8]),
        })

    # C3 判据名合法
    valid = criterion_names()
    cited = set(CRITERION_RE.findall(body))
    bad = sorted(cited - valid)
    out.append({
        "id": "C3_criterion_names",
        "ok": not bad and len(cited) >= 8,
        "detail": (
            f"引用 {len(cited)} 个判据名，全部合法（名单 {len(valid)} 条）"
            if not bad
            else f"非法判据名 {bad}"
        ),
    })

    # C4 门禁号合法
    legal = gate_numbers()
    cited_gates = {int(g) for g in GATE_RE.findall(body)}
    bad_gates = sorted(cited_gates - legal)
    out.append({
        "id": "C4_gate_numbers",
        "ok": not bad_gates,
        "detail": (
            f"引用门禁号 {sorted(cited_gates)}，合法域 {sorted(legal)}"
            if not bad_gates
            else f"非法门禁号 {bad_gates}（合法域 {sorted(legal)}）"
        ),
    })

    # C5 依赖面可核：声称有依赖变更的，必须点名具体 crate / Cargo.lock / vendor
    dep_hollow: list[str] = []
    for bl, variants in rows.items():
        for cells in variants:
            if len(cells) < 5:
                continue
            dep = cells[1]
            if "有" not in dep:
                continue
            if not re.search(r"crate|Cargo\.lock|vendor|serde_|petgraph|backon|thiserror|"
                             r"text-splitter|calamine|fs4|`[a-z0-9_-]+`", dep):
                dep_hollow.append(f"{bl}：{dep[:40]}")
    out.append({
        "id": "C5_dep_concrete",
        "ok": not dep_hollow,
        "detail": "声称依赖变更的条目均点名具体依赖" if not dep_hollow else "；".join(dep_hollow[:6]),
    })

    # C6 kernel 命中可核：声称踩 kernel-zero-diff 的，必须点名 7 个目录之一
    kernel_hollow: list[str] = []
    for bl, variants in rows.items():
        for cells in variants:
            if len(cells) < 5:
                continue
            c35 = cells[-1]
            if "kernel-zero-diff" not in c35:
                continue
            if not any(d in c35 for d in KERNEL_SRC):
                # 允许写「在 7 内」并配合 §四 的汇总表；此处要求行内可定位
                kernel_hollow.append(f"{bl} 未点名 kernel 目录")
    out.append({
        "id": "C6_kernel_locatable",
        "ok": not kernel_hollow,
        "detail": "踩 kernel-zero-diff 的条目均点名具体目录" if not kernel_hollow else "；".join(kernel_hollow[:8]),
    })

    return out


def selftest() -> int:
    """6 组变异：4 负控 + 2 正控。证明判据会红、且正确输入会绿。"""
    base_text = DOC.read_text(encoding="utf-8")

    def mutate(fn) -> str:
        t = base_text
        return fn(t)

    def drop_row(t: str) -> str:
        return re.sub(r"^\|\s*\*\*BL-13\*\*.*\n", "", t, count=1, flags=re.M)

    def bad_name(t: str) -> str:
        return t.replace("`a3.kernel-zero-diff`", "`a9.nonexistent-criterion`", 1)

    def bad_gate(t: str) -> str:
        return t.replace("**门禁 6（error_catalog）直接受威胁**", "**门禁 99 直接受威胁**", 1)

    def hollow_f7(t: str) -> str:
        # 把 BL-02 的 F7 面清空（列变空）
        return re.sub(r"(\|\s*\*\*BL-02\*\*.*?)\|[^|]*\|([^|]*)\|\s*$",
                      r"\1|  |\2|", t, count=1, flags=re.M)

    def hollow_dep(t: str) -> str:
        # BL-10 依赖变更列改成「有」但不点名任何依赖。
        # 不要在前面锚 `| **BL-10** |` —— 真实行是 `| **BL-10** YAML front-matter → ... |`，
        # `**BL-10**` 后面还有标题文字，锚定竖线会让正则匹配 0 次、变异从未发生，
        # 负控E 因此「期望红 实得绿」（实测 matches=0）。直接从被变异的片段起匹配。
        return re.sub(r"新增 `serde_yaml_ng[^|]*", "新增依赖 ", t, count=1)

    cases = [
        ("负控A 删一条 BL 标注行", drop_row, False, "C1 必须红（24/25）"),
        ("负控B 判据名写成 a9.x", bad_name, False, "C3 必须红（非法判据名）"),
        ("负控C 门禁号写成 99", bad_gate, False, "C4 必须红（超出 choices）"),
        ("负控D F7 面清空", hollow_f7, False, "C2 必须红（F7 面为空）"),
        ("负控E 依赖变更不点名", hollow_dep, False, "C5 必须红（依赖不具体）"),
        ("正控F 原文未改", lambda t: t, True, "六条全绿"),
    ]

    fails = 0
    for name, fn, expect_pass, why in cases:
        try:
            results = run_checks(mutate(fn))
            got = all(r["ok"] for r in results)
        except Exception as exc:  # 变异把文档结构弄坏时，视为判红
            got = False
            results = [{"id": "exception", "ok": False, "detail": repr(exc)}]
        ok = got == expect_pass
        if not ok:
            fails += 1
        reds = [r["id"] for r in results if not r["ok"]]
        print(
            f"{'PASS' if ok else 'FAIL'}  {name}  期望{'绿' if expect_pass else '红'}"
            f" 实得{'绿' if got else '红'}  ({why})  红项={reds or '无'}"
        )

    print(f"\n== selftest: {len(cases) - fails}/{len(cases)} 符合预期 ==")
    return 0 if fails == 0 else 1


def main() -> int:
    if "--selftest" in sys.argv:
        return selftest()

    if not DOC.exists():
        print(f"缺 {DOC} —— a2 标注文档尚未交付")
        return 1
    text = DOC.read_text(encoding="utf-8")
    results = run_checks(text)

    if "--json" in sys.argv:
        print(json.dumps({"ok": all(r["ok"] for r in results), "checks": results},
                         ensure_ascii=False, indent=2))
    else:
        for r in results:
            print(f"{'PASS' if r['ok'] else 'FAIL'}  {r['id']}  {r['detail']}")
        n_ok = sum(1 for r in results if r["ok"])
        print(f"\n== {n_ok}/{len(results)} 判据通过 ==")

    return 0 if all(r["ok"] for r in results) else 1


if __name__ == "__main__":
    sys.exit(main())
