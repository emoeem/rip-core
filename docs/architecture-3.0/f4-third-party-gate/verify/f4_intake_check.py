#!/usr/bin/env python3
"""F4 第三方引入判定标准 · 文档机器检查（只读，无副作用）。

用法:
    python3 docs/architecture-3.0/f4-third-party-gate/verify/f4_intake_check.py [-v]
    python3 .../f4_intake_check.py --require C2,C5,C8     # 只要求这几项通过（验收用例用）
    python3 .../f4_intake_check.py --list                 # 列出全部检查号

校验项（任一失败即退出码 1）:
  C1  三份文档齐全：00-intake-standard / 01-candidate-verdicts / 02-evidence-log
  C2  00 声明八道硬门 G1..G8，每门都有「通过判据」与「不通过判据」
  C3  00 的许可证白名单与仓库 deny.toml 的 allow **集合完全相等**（不许少、不许多）
  C4  00 的活跃度基准日与线一致（2026-12-13 / 2026-06-13），且三份文档口径相同
  C5  01 主表恰好 18 行，编号 F3-DEP-01..18 连续无重复
  C6  01 主表每行 16 列，G1..G8 八门取值只允许 ✓ / ✗ / –
  C7  01 结论列取值封闭在五值词表内；全文不得出现禁用词（待研究/TBD/…）
  C8  01 结论分布与 §0 声称一致（5 依赖 / 0 依赖(升级) / 3 延后 / 10 拒绝 / 合计 18）
  C9  结论为「依赖 / 依赖(升级)」的行，G1..G8 必须全 ✓
  C10 结论为「拒绝*」的行，拒因非空且加粗写明卡在哪一门（**Gn**）
  C11 拒因加粗的门号，对应列必须真是 ✗（不许把通过的门当拒因）
  C12 结论为「延后」的行，必须有触发条件表述（触发条件 / 需求驱动 / G7）
  C13 01 与 02 的 18 条版本号、许可证逐条一致
  C14 01 中 G1=✗ 的候选，02 §5 的 cargo-deny licenses 表里退出码必须非 0
  C15 01 中 G4=✗ 的候选，02 §4.3 的 C/C++ 依赖计数必须 > 0
  C16 01 §2 的「依赖」crate 集合 == 主表中结论为「依赖」的集合
  C17 02 的 18 条 crates.io 元数据行数 == 18，且 reqwest 计数全为 0（G5 判据）
  C18 00 的判定流程图覆盖 G1..G8 全部门（不许有门没进流程）

退出码: 0 = 全通过; 1 = 有失败项; 2 = 文件缺失
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DOC = HERE.parent                      # docs/architecture-3.0/f4-third-party-gate
ARCH = DOC.parent                      # docs/architecture-3.0
REPO = ARCH.parent.parent              # repo root

STD = DOC / "00-intake-standard.md"
VERD = DOC / "01-candidate-verdicts.md"
EVID = DOC / "02-evidence-log.md"
DENY = REPO / "deny.toml"

BASE_DAY = "2026-12-13"
ACTIVE_LINE = "2026-06-13"

GATES = [f"G{i}" for i in range(1, 9)]

VERDICT_TOKENS = ("依赖(升级)", "依赖", "延后", "拒绝(不适用)", "拒绝")
BANNED = ("待研究", "TBD", "TODO", "todo", "视情况", "后续评估", "暂定", "待定", "待确认", "尚未确定")

GATE_MARKS = ("✓", "✗", "–")
DEP_RE = re.compile(r"F3-DEP-(\d{2})")

failures: list[str] = []
checks: list[str] = []
verbose = "-v" in sys.argv or "--verbose" in sys.argv
REQUIRE: list[str] = []
for i, a in enumerate(sys.argv):
    if a == "--require" and i + 1 < len(sys.argv):
        REQUIRE = [x.strip().upper() for x in sys.argv[i + 1].split(",") if x.strip()]
    elif a.startswith("--require="):
        REQUIRE = [x.strip().upper() for x in a.split("=", 1)[1].split(",") if x.strip()]

ALL_CHECKS = ["C1", "C2", "C3", "C4", "C5", "C6", "C7", "C8", "C9", "C10",
              "C11", "C12", "C13", "C14", "C15", "C16", "C17", "C18"]


def ok(msg: str) -> None:
    checks.append(f"  OK  {msg}")


def bad(msg: str) -> None:
    checks.append(f"  !!  {msg}")
    failures.append(msg)


def read(p: Path) -> str:
    return p.read_text(encoding="utf-8")


def deny_allow() -> set[str]:
    """解析 deny.toml 的 [licenses].allow 列表（支持多行数组与行内注释）。"""
    txt = read(DENY)
    m = re.search(r"^\[licenses\](.*?)(?=^\[)", txt, re.S | re.M)
    if not m:
        return set()
    block = m.group(1)
    a = re.search(r"^allow\s*=\s*\[(.*?)\]", block, re.S | re.M)
    if not a:
        return set()
    body = a.group(1)
    body = re.sub(r"#[^\n]*", "", body)          # 去行内注释
    return {s.strip() for s in re.findall(r'"([^"]+)"', body)}


def main() -> int:
    if "--list" in sys.argv:
        print("\n".join(ALL_CHECKS))
        return 0
    for p in (STD, VERD, EVID):
        if not p.exists():
            print(f"MISSING: {p}", file=sys.stderr)
            return 2

    std, verd, evid = read(STD), read(VERD), read(EVID)

    # ---------- C1 ----------
    ok("C1 三份文档齐全（00 判据 / 01 裁定 / 02 取证）")

    # ---------- C2 八门 + 每门通过/不通过判据 ----------
    c2_bad = 0
    for g in GATES:
        m = re.search(rf"^###\s+{g}\b.*?(?=^### |^## )", std, re.S | re.M)
        if not m:
            bad(f"C2 00 缺少硬门小节 `### {g}`")
            c2_bad += 1
            continue
        blk = m.group(0)
        # 逐门判，而不是在全文里判一次：全文只要有一处「通过判据」，
        # 某一道门的标签被改名也照样绿（A1-2 实测，修前 C2 就是绿的）。
        # 通过侧用负向后顾排除「不通过判据」里的那一段。
        if not re.search(r"(?<!不)通过判据", blk):
            bad(f"C2 {g} 缺「通过判据」标签")
            c2_bad += 1
        if not re.search(r"不通过判据|一票否决", blk):
            bad(f"C2 {g} 缺「不通过判据」标签")
            c2_bad += 1
    if not c2_bad:
        ok(f"C2 00 声明 {len(GATES)} 道硬门，每门含通过/不通过判据")

    # ---------- C3 白名单集合 == deny.toml ----------
    real = deny_allow()
    m = re.search(r"白名单[^\n]*\n", std)
    declared: set[str] = set()
    for line in std.splitlines():
        if "白名单" in line and "`deny.toml`" in line:
            declared = {t for t in re.findall(r"`([A-Za-z0-9][A-Za-z0-9.\-]*)`", line) if t != "deny.toml"}
            break
    if not declared:
        bad("C3 00 找不到白名单声明行（需含 `deny.toml` 且列出全部 allow 项）")
    elif declared != real:
        bad(f"C3 白名单不一致：00 声明 {len(declared)} 项，deny.toml 实装 {len(real)} 项；"
            f"多={sorted(declared - real)} 少={sorted(real - declared)}")
    else:
        ok(f"C3 白名单与 deny.toml allow 集合完全相等（{len(real)} 项）")

    # ---------- C4 基准日口径 ----------
    c4_bad = 0
    for name, txt in (("00", std), ("01", verd), ("02", evid)):
        if BASE_DAY not in txt:
            bad(f"C4 {name} 未写基准日 {BASE_DAY}")
            c4_bad += 1
    if ACTIVE_LINE not in std:
        bad(f"C4 00 未写活跃度线 {ACTIVE_LINE}")
        c4_bad += 1
    if not c4_bad:
        ok(f"C4 基准日 {BASE_DAY} / 活跃度线 {ACTIVE_LINE} 三份文档口径一致")

    # ---------- 解析 01 主表 ----------
    rows: dict[str, list[str]] = {}
    for line in verd.splitlines():
        if not line.startswith("| F3-DEP-"):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) < 16:
            bad(f"C6 01 表格列数不足（{len(cells)} < 16）：{cells[0] if cells else '?'}")
            continue
        m2 = DEP_RE.match(cells[0])
        if not m2:
            bad(f"C6 01 编号不合规：{cells[0]}")
            continue
        rows[m2.group(1)] = cells

    # ---------- C5 18 行 / 编号连续 ----------
    expect = [f"{i:02d}" for i in range(1, 19)]
    if sorted(rows) != expect:
        missing = [i for i in expect if i not in rows]
        extra = [i for i in rows if i not in expect]
        bad(f"C5 01 主表编号异常：缺 {missing} 多 {extra}（实得 {len(rows)} 行）")
    else:
        ok("C5 01 主表 18 行，编号 F3-DEP-01..18 连续无重复")

    # ---------- C6 列数 + 八门取值 ----------
    c6_bad = 0
    for dep, cells in sorted(rows.items()):
        if len(cells) != 16:
            bad(f"C6 {dep} 列数 {len(cells)} ≠ 16")
            c6_bad += 1
            continue
        for i, g in enumerate(GATES):
            v = cells[6 + i]
            if v not in GATE_MARKS:
                bad(f"C6 {dep} {g} 取值 `{v}` 不在 ✓/✗/– 内")
                c6_bad += 1
    if not c6_bad:
        ok("C6 01 每行 16 列，G1..G8 取值合法")

    # ---------- C7 词表封闭 ----------
    def verdict_of(cells: list[str]) -> str:
        v = cells[14].replace("*", "").strip()
        for t in VERDICT_TOKENS:
            if v.startswith(t):
                return t
        return ""

    c7_bad = 0
    for dep, cells in sorted(rows.items()):
        v = verdict_of(cells)
        if not v:
            bad(f"C7 {dep} 结论 `{cells[14]}` 不在五值词表内")
            c7_bad += 1
    for name, txt in (("00", std), ("01", verd), ("02", evid)):
        for w in BANNED:
            # 00 的禁用词清单本身要引用这些词，靠反引号/「」剥离即可；不再整行跳过
            hits = []
            for ln in txt.splitlines():
                # 反引号 / 「」 内是元讨论（引用禁用词本身），不算违规
                stripped = re.sub(r"`[^`]*`", "", ln)
                stripped = re.sub(r"「[^」]*」", "", stripped)
                if w in stripped:
                    hits.append(ln)
            if hits:
                bad(f"C7 {name} 出现禁用词 `{w}`：{hits[0][:80]}")
                c7_bad += 1
    if not c7_bad:
        ok("C7 结论词表封闭，三份文档无禁用词")

    # ---------- C8 分布 ----------
    dist = {"依赖": 0, "依赖(升级)": 0, "延后": 0, "拒绝": 0, "拒绝(不适用)": 0}
    unknown = 0
    for cells in rows.values():
        k = verdict_of(cells)
        if not k:
            # 结论值非法：C7 已逐条报过门，这里只跳过计数，保证不抛 KeyError 崩栈
            unknown += 1
            continue
        dist[k] += 1
    n_dep = dist["依赖"] + dist["依赖(升级)"]
    n_rej = dist["拒绝"] + dist["拒绝(不适用)"]
    claim = {"依赖": 5, "依赖(升级)": 0, "延后": 3, "拒绝": 10}
    if unknown:
        bad(f"C8 {unknown} 行结论不在五值词表内，分布只统计了 {sum(dist.values())} 行（详见 C7）")
    elif dist["依赖"] != claim["依赖"] or dist["延后"] != claim["延后"] or n_rej != claim["拒绝"]:
        bad(f"C8 分布 {dist} ≠ 声称的 5 依赖 / 0 依赖(升级) / 3 延后 / 10 拒绝")
    else:
        ok("C8 分布 5 依赖 / 0 依赖(升级) / 3 延后 / 10 拒绝 / 合计 18")

    # ---------- C9 依赖行八门全 ✓ ----------
    c9_bad = 0
    for dep, cells in sorted(rows.items()):
        if not verdict_of(cells).startswith("依赖"):
            continue
        marks = [cells[6 + i] for i in range(8)]
        if any(m != "✓" for m in marks):
            bad(f"C9 {dep} 结论为依赖但八门非全 ✓：{dict(zip(GATES, marks))}")
            c9_bad += 1
    if not c9_bad:
        ok(f"C9 {n_dep} 条依赖行八门全 ✓")

    # ---------- C10 / C11 拒因 ----------
    c10_bad = c11_bad = 0
    for dep, cells in sorted(rows.items()):
        v = verdict_of(cells)
        if not v.startswith("拒绝"):
            continue
        reason = cells[15] if len(cells) > 15 else ""
        if not reason or reason in ("—", "-"):
            bad(f"C10 {dep} 结论为拒绝但拒因为空")
            c10_bad += 1
            continue
        g = re.search(r"\*\*(G\d)\*\*", reason)
        if not g:
            bad(f"C10 {dep} 拒因未加粗写明卡在哪一门：{reason[:60]}")
            c10_bad += 1
            continue
        gate = g.group(1)
        idx = GATES.index(gate)
        if cells[6 + idx] != "✗":
            bad(f"C11 {dep} 拒因称卡在 {gate}，但该门标记为 `{cells[6 + idx]}`（不是 ✗）")
            c11_bad += 1
    if not c10_bad:
        ok(f"C10 {n_rej} 条拒绝行拒因非空且加粗标明门号")
    if not c11_bad:
        ok("C11 每条拒因的门号与八门实测标记一致")

    # ---------- C12 延后必须有触发条件 ----------
    c12_bad = 0
    for dep, cells in sorted(rows.items()):
        if verdict_of(cells) != "延后":
            continue
        reason = cells[15] if len(cells) > 15 else ""
        if not any(k in reason for k in ("触发条件", "需求驱动", "G7")):
            bad(f"C12 {dep} 延后但未写触发条件/需求驱动：{reason[:60]}")
            c12_bad += 1
    if not c12_bad:
        ok("C12 每条延后都写了触发条件（G7 需求驱动）")

    # ---------- C13 01 vs 02 版本/许可证一致 ----------
    meta: dict[str, tuple[str, str]] = {}
    m_sec2 = re.search(r"^## §2 .*?(?=^## )", evid, re.S | re.M)
    sec2_block = m_sec2.group(0) if m_sec2 else ""
    for line in sec2_block.splitlines():
        if not line.startswith("| "):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) < 3:
            continue
        crate = cells[0]
        if not re.fullmatch(r"[a-z0-9_\-]+", crate):
            continue
        ver, lic = cells[1], cells[2]
        if not re.match(r"^\d", ver):
            continue
        meta[crate] = (ver, lic)
    c13_bad = 0
    for dep, cells in sorted(rows.items()):
        crate = re.sub(r"（.*?）$", "", cells[1]).strip()
        ver01 = cells[2].split("→")[-1].strip()
        lic01 = cells[3].strip()
        if crate not in meta:
            bad(f"C13 {dep} `{crate}` 在 02 §2 元数据表里找不到")
            c13_bad += 1
            continue
        ver02, lic02 = meta[crate]
        if ver01 != ver02:
            bad(f"C13 {dep} `{crate}` 版本不一致：01={ver01} 02={ver02}")
            c13_bad += 1
        if lic01.replace(" ", "") != lic02.replace(" ", ""):
            bad(f"C13 {dep} `{crate}` 许可证不一致：01={lic01} 02={lic02}")
            c13_bad += 1
    if not c13_bad:
        ok("C13 01 与 02 的 18 条版本号、许可证逐条一致")

    # ---------- C14 G1=✗ → cargo-deny 非 0 ----------
    deny_exit: dict[str, str] = {}
    for line in evid.splitlines():
        m3 = re.match(r"\|\s*\*{0,2}([a-z0-9_\-]+)\*{0,2}\s*\|\s*\*{0,2}(\d+)\*{0,2}\s*\|", line)
        if m3:
            deny_exit[m3.group(1)] = m3.group(2)
    c14_bad = 0
    for dep, cells in sorted(rows.items()):
        if cells[6] != "✗":
            continue
        crate = cells[1]
        ex = deny_exit.get(crate)
        if ex is None:
            bad(f"C14 {dep} `{crate}` G1=✗ 但 02 §5.2 无 cargo-deny 结果")
            c14_bad += 1
        elif ex == "0":
            bad(f"C14 {dep} `{crate}` G1=✗ 但 02 记录 exit=0")
            c14_bad += 1
    if not c14_bad:
        n = sum(1 for c in rows.values() if c[6] == "✗")
        ok(f"C14 {n} 条 G1=✗ 的候选在 02 中均有非 0 退出码")

    # ---------- C15 G4=✗ → C/C++ 计数 > 0 ----------
    cish: dict[str, int] = {}
    for m4 in re.finditer(r"(m-[0-9a-z_\-]+):\s*(\d+)", evid):
        cish[m4.group(1)] = int(m4.group(2))
    c15_bad = 0
    for dep, cells in sorted(rows.items()):
        if cells[9] != "✗":            # G4 是第 4 门 → index 6+3 = 9
            continue
        crate = cells[1]
        key = None
        for k in cish:
            if re.search(rf"(^|-){re.escape(crate)}$", k):
                key = k
                break
        if key is None:
            bad(f"C15 {dep} `{crate}` G4=✗ 但 02 §4.3 无计数")
            c15_bad += 1
        elif cish[key] <= 0:
            bad(f"C15 {dep} `{crate}` G4=✗ 但 02 §4.3 计数为 0")
            c15_bad += 1
    if not c15_bad:
        n = sum(1 for c in rows.values() if c[9] == "✗")
        ok(f"C15 {n} 条 G4=✗ 的候选在 02 中均有 C/C++ 依赖命中")

    # ---------- C16 §2 依赖集合 == 主表依赖集合 ----------
    sec2: set[str] = set()
    in_sec2 = False
    for line in verd.splitlines():
        if line.startswith("## 2."):
            in_sec2 = True
            continue
        if in_sec2 and line.startswith("## "):
            break
        if in_sec2 and line.startswith("| "):
            cells = [c.strip() for c in line.strip().strip("|").split("|")]
            if len(cells) >= 2 and re.fullmatch(r"[a-z0-9_\-]+", cells[1]) and cells[1] != "crate":
                sec2.add(cells[1])
    main_dep = {c[1] for c in rows.values() if verdict_of(c).startswith("依赖")}
    if sec2 != main_dep:
        bad(f"C16 01 §2 依赖集合 {sorted(sec2)} ≠ 主表依赖集合 {sorted(main_dep)}")
    else:
        ok(f"C16 01 §2 的 {len(sec2)} 条依赖与主表一致")

    # ---------- C17 02 元数据 18 行 + reqwest 全 0 ----------
    if len(meta) != 18:
        bad(f"C17 02 §2 元数据表 {len(meta)} 行 ≠ 18")
    else:
        ok("C17 02 §2 元数据表 18 行")
    req = re.findall(r"reqwest=(\d+)", evid)
    if not req:
        bad("C17 02 缺少 reqwest 计数（G5 判据）")
    elif any(int(x) != 0 for x in req):
        bad(f"C17 02 reqwest 计数存在非 0 项：{sorted(set(req))}")
    else:
        ok(f"C17 G5 判据：{len(req)} 条候选 reqwest 计数全为 0")

    # ---------- C18 流程图覆盖八门 ----------
    m5 = re.search(r"## 4\. 判定流程.*?```(.*?)```", std, re.S)
    if not m5:
        bad("C18 00 缺少 §4 判定流程图（``` 代码块）")
    else:
        flow = m5.group(1)
        missing = [g for g in GATES if g not in flow]
        if missing:
            bad(f"C18 流程图未覆盖：{missing}")
        else:
            ok("C18 判定流程图覆盖 G1..G8 全部门")

    # ---------- 汇总 ----------
    if REQUIRE:
        bad_unknown = [c for c in REQUIRE if c not in ALL_CHECKS]
        if bad_unknown:
            print(f"未知检查号: {bad_unknown}")
            return 1
        picked = []
        for line in checks:
            m6 = re.search(r"\b(C\d+)\b", line)
            if m6 and m6.group(1) in REQUIRE:
                picked.append(line)
        print("\n".join(picked))
        miss = [c for c in REQUIRE if not any(c in ln and ln.strip().startswith("OK") for ln in picked)]
        if miss:
            print(f"\nFAIL: 以下检查项未通过或未执行 {miss}")
            return 1
        print(f"\nOK: --require {','.join(REQUIRE)} 全部通过")
        return 0

    print("\n".join(checks))
    if failures:
        print("\nFAIL:")
        for f in failures:
            print(f"  - {f}")
        return 1
    print(f"\nOK: 18 candidates, {n_dep} 依赖 / {dist['延后']} 延后 / {n_rej} 拒绝, "
          f"{len(GATES)} gates, allow={len(real)} licenses, 0 pending")
    return 0


if __name__ == "__main__":
    sys.exit(main())
