#!/usr/bin/env python3
"""F5 清单的**非作者**独立复验探针（评审侧交付，不 import 作者检查器）。

为什么要有第二份：`verify/f5_backlog_check.py` 是作者写的，判据与被判物出自同一人之手，
它绿不能证明清单对，只能证明清单符合作者自己的读法。本探针按三条验收条件的**原句**
重新解析同一批 Markdown，与作者检查器互不复用任何代码 —— 两边同时绿才算过。

用法：
  python3 verify/f5_qa_probe.py              # 23 条独立判据
  python3 verify/f5_qa_probe.py --selftest   # 4 条变异负控（改坏输入，判据必须红）

退出码：0 全绿 / 1 有失败 / 2 输入缺失

v1..v4 修掉的都是**探针自身**的假红（记录在此，防止下次重犯）：
  ① 标题是 `### BL-NN` 不是 `**BL-NN`（v1 得 ids=[]，导致 a1-3..a1-8 全部真空绿）；
  ② 判据段前缀是 `- **验收判据**：` 不是 `- 判据：`（v2 误判 25 条全缺命令）；
  ③ 上游标识写作 `F3 §风险项①`，`§` 在中间（v2 把 BL-19..21 误判成孤立条目）；
  ④ 门禁表归属列带 markdown 强调与括注（`**新增**`、`现有（门禁 3）`），
     且组合值内部有空格（`现有 + 新增门禁位`）→ 需剥符号、去括注、**去内部空白**再比。
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[4]
BASE = ROOT / "docs" / "architecture-3.0" / "f5-optimization-backlog"

FILES = {
    "backlog": BASE / "01-backlog.md",
    "cover": BASE / "02-coverage-map.md",
    "gate": BASE / "03-gate-impact.md",
    "plan": BASE / "04-card-plan.md",
}

EXPECTED_BL = [f"BL-{i:02d}" for i in range(1, 26)]
# 归属列合法取值（与 03-gate-impact §二 的「归属列取值口径」一致）
LEGAL_OWNER = {"现有", "新增", "现有+新增门禁位", "现有探针+新增门禁位"}


def norm(s: str) -> str:
    """剥 markdown 强调/反引号、去括注、去空白。"""
    s = re.sub(r"[*`_]", "", s)
    s = re.sub(r"[（(][^）)]*[）)]", "", s)
    return re.sub(r"\s+", "", s)


def load() -> dict[str, str]:
    out: dict[str, str] = {}
    for key, path in FILES.items():
        if not path.is_file():
            raise FileNotFoundError(str(path))
        out[key] = path.read_text(encoding="utf-8")
    return out


# ------------------------------------------------------------------ 判据


def check(t: dict[str, str]) -> list[tuple[bool, str]]:
    backlog, cover, gate, plan = t["backlog"], t["cover"], t["gate"], t["plan"]
    res: list[tuple[bool, str]] = []

    def ck(name: str, cond: bool, extra: str = "") -> None:
        res.append((cond, name + (f"  {extra}" if extra else "")))

    # ---- a1 清单条目与上游一一对应，无孤立条目 ----
    ids = re.findall(r"^### (BL-\d{2})\s", backlog, re.M)
    ck("a1-1 条目数 25", len(ids) == 25, f"实得 {len(ids)}")
    ck("a1-2 编号连续无洞无重", ids == EXPECTED_BL)
    ck("a1-3 每条在覆盖映射出现", all(b in cover for b in ids),
       f"缺 {[b for b in ids if b not in cover]}")
    ck("a1-4 每条在开卡计划出现", all(b in plan for b in ids),
       f"缺 {[b for b in ids if b not in plan]}")
    ck("a1-5 F1 D-0..D-8 全落点", all(f"D-{i}" in backlog for i in range(9)),
       f"缺 {[f'D-{i}' for i in range(9) if f'D-{i}' not in backlog]}")
    miss = [f"F3-DEP-{i:02d}" for i in range(1, 19)
            if f"F3-DEP-{i:02d}" not in backlog and f"F3-DEP-{i:02d}" not in cover]
    ck("a1-6 F4 十八条全落点", not miss, f"缺 {miss}")

    blocks = re.split(r"^### (BL-\d{2})\s", backlog, flags=re.M)
    pairs = [(blocks[i], blocks[i + 1]) for i in range(1, len(blocks), 2)]
    ck("a1-7 切块数一致", len(pairs) == 25, f"实得 {len(pairs)}")
    orphan = [b for b, body in pairs
              if not re.search(r"D-\d|F2-L\d|F3-DEP-\d{2}|F4 形态|F[23] ?§", body)]
    ck("a1-8 无孤立条目", not orphan, f"孤立 {orphan}")

    # ---- a2 每条验收判据可被现有或新增探针验证 ----
    no_cmd = []
    for b, body in pairs:
        m = re.search(r"\*\*验收判据\*\*[：:]\s*(.*?)(?=\*\*优先级\*\*|\Z)", body, re.S)
        if not m or not re.search(r"`[^`]+`", m.group(1)):
            no_cmd.append(b)
    ck("a2-1 每条验收判据含反引号命令", not no_cmd, f"缺 {no_cmd}")

    rows = [ln for ln in gate.splitlines() if ln.startswith("| BL-")]
    gate_ids = set(re.findall(r"\| (BL-\d{2}) ", gate))
    ck("a2-2 门禁表行数 ≥25", len(rows) >= 25, f"{len(rows)} 行")
    ck("a2-3 门禁归属覆盖 25 条", gate_ids >= set(ids), f"缺 {sorted(set(ids) - gate_ids)}")

    vals = set()
    for ln in rows:
        cells = [norm(c) for c in re.split(r"(?<!\\)\|", ln)[1:-1]]
        if len(cells) >= 4:
            vals.add(cells[2])
    bad = {v for v in vals if v not in LEGAL_OWNER}
    ck("a2-4 归属取值∈合法四值", not bad, f"异常 {bad}")

    ck("a2-5 新增探针点名到文件名",
       all(n in gate for n in ("f5_backlog_check.py", "manifest_pin_check.py",
                               "registry_reconcile_check.py")))

    # ---- a3 明确标注新开需求 / 并入既有卡片 ----
    # 注意：证据串必须复用同一个 `plan_ids`，不要在 f-string 里重写正则 ——
    # v5 修的就是这里：内层写成 r'BL-\\d{2}'（双反斜杠）时 findall 恒为空，
    # 判据 PASS 而证据恒打印「缺 全部 25 条」，等于证据自相矛盾（见 --selftest 负控 5）。
    plan_ids = set(re.findall(r"BL-\d{2}", plan))
    ck("a3-1 开卡计划覆盖 25 条", plan_ids >= set(ids),
       f"缺 {sorted(set(ids) - plan_ids)}")
    ck("a3-2 每条至少一次归属", all(plan.count(b) >= 1 for b in ids),
       f"缺 {[b for b in ids if plan.count(b) < 1]}")
    ck("a3-3 点名并入目标卡 t-aebaad6e", "t-aebaad6e" in plan)
    ck("a3-4 REQ-NEW-A..E 全定义", all(f"REQ-NEW-{c}" in plan for c in "ABCDE"))
    ck("a3-5 归属合计 25", "25" in plan and "合计" in plan)
    for code, n in (("A", 3), ("B", 3), ("C", 7), ("D", 8), ("E", 1)):
        m = re.search(rf"REQ-NEW-{code}[^\n]*?\|\s*(\d+)\s*\|", plan)
        ck(f"a3-6 REQ-NEW-{code} 声明条目数 = {n}",
           bool(m) and int(m.group(1)) == n, f"实得 {m.group(1) if m else 'NA'}")

    # ---- 元判据：PASS 行的证据不得自相矛盾 ----
    # v5 加这条的直接原因：a3-1 曾 PASS 却打印「缺 全部 25 条」（证据串里正则在
    # f-string 内被写成 r'BL-\\d{2}'，findall 恒空）。判据绿、证据自打脸，
    # 读日志的人会以为清单坏了。此判据让这种「证据与结论矛盾」直接变红。
    lying = [msg for ok, msg in res if ok and re.search(r"缺 \[(?!\])", msg)]
    res.append((not lying,
                "meta-1 证据自洽：PASS 行不得携带非空「缺」清单"
                + (f"  违规 {lying}" if lying else "")))

    return res


# ------------------------------------------------------------------ 负控


def selftest(t: dict[str, str]) -> list[tuple[bool, str]]:
    """四条变异：每条都把输入改坏一处，对应判据必须变红。

    变异点被改到（`mutated`）也是判据的一部分 —— 正则没匹配上时，
    「红了」是因为别的原因，那种红不算数。
    """
    res: list[tuple[bool, str]] = []

    def mutate(fn) -> tuple[bool, str]:
        broken = dict(t)
        fn(broken)
        changed = any(broken[k] != t[k] for k in t)
        red = not all(ok for ok, _ in check(broken))
        return (changed and red, "")

    def drop_item(b: dict[str, str]) -> None:
        b["backlog"] = b["backlog"].replace("### BL-07 ", "### BL-XX ", 1)

    def drop_gate(b: dict[str, str]) -> None:
        b["gate"] = re.sub(r"^\|\s*BL-13\s*\|.*$", "", b["gate"], count=1, flags=re.MULTILINE)

    def drop_card(b: dict[str, str]) -> None:
        b["plan"] = re.sub(r"\bBL-24\b", "BL-XX", b["plan"])

    def bad_owner(b: dict[str, str]) -> None:
        b["gate"] = re.sub(r"^(\|\s*BL-02\s*\|[^|]*\|)\s*现有\s*\|",
                           r"\1 现有但完全不可验 |", b["gate"], count=1, flags=re.MULTILINE)

    for name, fn in (("抹掉一条主表条目 → a1 必须红", drop_item),
                     ("抹掉一条门禁归属 → a2 必须红", drop_gate),
                     ("抹掉一条开卡归属 → a3 必须红", drop_card),
                     ("归属写成「现有但完全不可验」→ a2 必须红", bad_owner)):
        ok, _ = mutate(fn)
        res.append((ok, f"负控：{name}（变异点须真被改到）"))

    # 负控 5：专盯「判据红了但证据胡说」。v5 之前 a3-1 的证据串恒打印「缺 全部 25 条」，
    # 于是抹掉 BL-24 时判据确实红、证据却指向错误的 25 条 —— 只验红不验证据会放过它。
    broken = dict(t)
    drop_card(broken)  # 把 BL-24 改成 BL-XX，a3-1 应红且只点名 BL-24
    a31 = next((msg for ok, msg in check(broken) if msg.startswith("a3-1 ")), "")
    named = "BL-24" in a31 and "BL-01" not in a31
    res.append((broken["plan"] != t["plan"] and named,
                "负控：抹掉 BL-24 → a3-1 必须红且证据只点名 BL-24（不得报缺全部 25 条）"
                f"  实得 {a31 or 'NA'}"))

    return res


def main() -> int:
    try:
        t = load()
    except FileNotFoundError as exc:
        print(f"MISSING {exc}", file=sys.stderr)
        return 2

    results = selftest(t) if "--selftest" in sys.argv[1:] else check(t)
    failed = [msg for ok, msg in results if not ok]
    for ok, msg in results:
        print(f"{'PASS' if ok else 'FAIL'}  {msg}")
    print(f"\n{len(results) - len(failed)}/{len(results)} passed")
    return 0 if not failed else 1


if __name__ == "__main__":
    sys.exit(main())
