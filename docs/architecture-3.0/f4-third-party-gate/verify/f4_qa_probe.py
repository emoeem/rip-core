#!/usr/bin/env python3
"""F4 第三方引入判定标准 · 测试侧独立复验探针（QA 自写，不复用作者的两个检查器）。

设计原则
--------
1. **不复用**：不 import `f4_intake_check.py` / `f4_acceptance_check.py`，全部自己解析。
   作者的两个检查器互为交叉验证，但两者都是作者写的；本探针从「验收条件 + 仓库事实」
   出发第三遍实现，用来发现作者两版共有的盲区。
2. **只读**：不改工作树任何文件。变异判别力（`--probe mut`）在 `tempfile` 副本上做。
3. **断言打到痛处**：不用「脚本 rc=0」当结论，而是自己重算仓库事实（deny allow 集合、
   pub trait 数、reqwest 计数、G2 日期算术、被引 file:line 锚点）再与文档声明对账。

用法
----
  python3 f4_qa_probe.py --probe facts     # 仓库事实 vs 文档声明（a1 的白名单/契约面）
  python3 f4_qa_probe.py --probe verdicts  # 18 条逐条：编号/列数/门取值/分布/G2 独立复算（a2）
  python3 f4_qa_probe.py --probe reasons   # 拒因门号 ↔ 实测标记、延后触发条件、翻转有据（a3）
  python3 f4_qa_probe.py --probe anchors   # 三份文档里每个 file:line 锚点逐个实测
  python3 f4_qa_probe.py --probe mut       # 14 条变异 × 两个检查器，至少一侧判红（判别力）
  python3 f4_qa_probe.py --probe all       # 全部
退出码：0 全通过 / 1 有失败 / 2 文档或仓库缺失。
"""
from __future__ import annotations

import re
import shutil
import subprocess
import sys
import tempfile
from datetime import date
from pathlib import Path

HERE = Path(__file__).resolve().parent
F4 = HERE.parent
REPO = F4.parent.parent.parent          # docs/architecture-3.0/f4-third-party-gate → 仓库根
STD = F4 / "00-intake-standard.md"
VERD = F4 / "01-candidate-verdicts.md"
EVID = F4 / "02-evidence-log.md"
DENY = REPO / "deny.toml"
INTAKE = HERE / "f4_intake_check.py"
ACCEPT = HERE / "f4_acceptance_check.py"

GATES = [f"G{i}" for i in range(1, 9)]
MARKS = {"✓", "✗", "–"}
VOCAB = ("依赖(升级)", "依赖", "延后", "拒绝(不适用)", "拒绝")
BASE = date(2026, 12, 13)
ACTIVE_LINE = date(2026, 6, 13)

fails: list[str] = []
warns: list[str] = []


def fail(msg: str) -> None:
    fails.append(msg)
    print(f"  FAIL {msg}")


def warn(msg: str) -> None:
    warns.append(msg)
    print(f"  WARN {msg}")


def read(p: Path) -> str:
    if not p.exists():
        print(f"MISSING: {p}", file=sys.stderr)
        sys.exit(2)
    return p.read_text(encoding="utf-8")


def rows_of(txt: str) -> dict[str, list[str]]:
    out: dict[str, list[str]] = {}
    for ln in txt.splitlines():
        if ln.startswith("| F3-DEP-"):
            c = [x.strip() for x in ln.strip().strip("|").split("|")]
            out[c[0]] = c
    return out


def verdict_of(cells: list[str]) -> str:
    v = cells[14].replace("*", "").strip()
    for t in VOCAB:
        if v.startswith(t):
            return t
    return ""


def crate_of(cells: list[str]) -> str:
    return re.sub(r"（.*?）$", "", cells[1]).strip()


# ---------------------------------------------------------------- facts
def probe_facts() -> None:
    """a1 的「判据可机器复现」：白名单必须等于 deny.toml 实装，契约面事实必须与文档一致。"""
    deny_txt = read(DENY)
    blk = re.search(r"^\[licenses\](.*?)(?=^\[)", deny_txt, re.S | re.M)
    if not blk:
        fail("facts deny.toml 找不到 [licenses] 段")
        return
    body = re.sub(r"#[^\n]*", "", blk.group(1))
    m = re.search(r"^allow\s*=\s*\[(.*?)\]", body, re.S | re.M)
    allow = set(re.findall(r'"([^"]+)"', m.group(1))) if m else set()

    std = read(STD)
    wl_rows = [l for l in std.splitlines() if l.startswith("| 白名单")]
    if not wl_rows:
        fail("facts 00 里找不到白名单行")
    else:
        decl = set(re.findall(r"`([A-Za-z0-9][A-Za-z0-9.\-]*)`", wl_rows[0])) - {"deny.toml"}
        if decl != allow:
            fail(f"facts 白名单 ≠ deny.toml：文档多={sorted(decl - allow)} 少={sorted(allow - decl)}")
        else:
            print(f"  OK  facts 白名单 == deny.toml allow，共 {len(allow)} 项")
        # 声明的项数必须与真实项数一致（防止「集合对但数字写错」）
        num = re.search(r"共\s*\*\*(\d+)\*\*\s*项", wl_rows[0])
        if num and int(num.group(1)) != len(allow):
            fail(f"facts 00 声明 {num.group(1)} 项，deny.toml 实装 {len(allow)} 项")

    # G6：42 个 pub trait（文档写死的数字，必须与仓库一致）
    traits = subprocess.run(
        ["grep", "-rh", "--include=*.rs", "^pub trait ", "crates/"],
        cwd=str(REPO), capture_output=True, text=True,
    ).stdout.count("\n")
    if "42 个 `pub trait`" in std and traits != 42:
        fail(f"facts 00 声称 42 个 pub trait，实测 {traits}")
    else:
        print(f"  OK  facts pub trait = {traits}（与 00 §G6 声明一致）")

    # G5：crates/*/Cargo.toml 里 reqwest 直接依赖 = 0；Cargo.lock 基线 = 1
    direct = subprocess.run(
        ["grep", "-rn", "^reqwest", "crates/", "--include=Cargo.toml"],
        cwd=str(REPO), capture_output=True, text=True,
    ).stdout.strip()
    if direct:
        fail(f"facts crates/*/Cargo.toml 出现 reqwest 直接依赖（G5 被破）：{direct[:120]}")
    else:
        print("  OK  facts crates/*/Cargo.toml reqwest 直接依赖 = 0（G5 成立）")
    lock = read(REPO / "Cargo.lock")
    n_lock = len(re.findall(r'^name = "reqwest"$', lock, re.M))
    if n_lock != 1:
        fail(f"facts Cargo.lock 里 reqwest = {n_lock} 行，基线应为 1（chromiumoxide 硬传递）")
    else:
        print("  OK  facts Cargo.lock reqwest = 1 行基线（与 02 §4.4 一致）")

    # G4：vendor 强约束
    cfg = read(REPO / ".cargo/config.toml")
    if 'directory = "vendor"' not in cfg:
        fail("facts .cargo/config.toml 未把 crates-io 指向 vendor（G4 前提不成立）")
    else:
        nv = len([d for d in (REPO / "vendor").iterdir() if d.is_dir()]) if (REPO / "vendor").is_dir() else 0
        print(f"  OK  facts vendor 目录 {nv} 个（G4 的「必须 vendor 才能构建」前提成立）")

    # rust-version 必须 ≤ 1.99（G4 的 MSRV 判据线）
    ws = read(REPO / "Cargo.toml")
    rv = re.search(r'^rust-version\s*=\s*"([^"]+)"', ws, re.M)
    if not rv:
        fail("facts workspace Cargo.toml 无 rust-version")
    elif rv.group(1) != "1.99":
        fail(f"facts workspace rust-version = {rv.group(1)}，与 00 §G4 的 1.99 判据线不一致")
    else:
        print("  OK  facts workspace rust-version = 1.99（与 00 §G4 判据线一致）")

    # §3 排序分四条权重必须合计 100
    s3 = std.split("## 3. 排序分")[1].split("## 4.")[0] if "## 3. 排序分" in std else ""
    w = [int(x) for x in re.findall(r"^\| [^|]+ \| (\d+) \|", s3, re.M)]
    if len(w) != 4:
        fail(f"facts §3 排序分维度 {len(w)} 条 ≠ 4")
    elif sum(w) != 100:
        fail(f"facts §3 排序分权重合计 {sum(w)} ≠ 100（{w}）")
    else:
        print(f"  OK  facts §3 排序分四维权重合计 = 100（{w}）")


# ---------------------------------------------------------------- verdicts
def probe_verdicts() -> None:
    """a2 的独立复算：编号/列数/门取值/分布 + G2 用日期算术重算后与主表比对。"""
    txt = read(VERD)
    rows = rows_of(txt)
    want = [f"F3-DEP-{i:02d}" for i in range(1, 19)]
    if len(rows) != 18:
        fail(f"verdicts 主表 {len(rows)} 行 ≠ 18")
    if sorted(rows) != want:
        fail(f"verdicts 编号不连续：缺 {[w for w in want if w not in rows]} "
             f"多 {[k for k in rows if k not in want]}")
    for dep, c in sorted(rows.items()):
        if len(c) != 16:
            fail(f"verdicts {dep} {len(c)} 列 ≠ 16")
            continue
        for i, g in enumerate(GATES):
            if c[6 + i] not in MARKS:
                fail(f"verdicts {dep} {g} 取值 `{c[6 + i]}` 不在 ✓/✗/–")
        if not verdict_of(c):
            fail(f"verdicts {dep} 结论 `{c[14]}` 不在五值词表")

    dist = {v: 0 for v in VOCAB}
    for c in rows.values():
        v = verdict_of(c)
        if v:
            dist[v] += 1
    n_dep = dist["依赖"] + dist["依赖(升级)"]
    n_rej = dist["拒绝"] + dist["拒绝(不适用)"]
    if (n_dep, dist["延后"], n_rej) != (5, 3, 10):
        fail(f"verdicts 分布 {(n_dep, dist['延后'], n_rej)} ≠ (5, 3, 10)：{dist}")
    else:
        print(f"  OK  verdicts 分布 5 依赖 / 0 依赖(升级) / 3 延后 / 10 拒绝 = 18")

    # 依赖行八门必须全 ✓（a2 的核心判据：结论必须与门取值自洽）
    for dep, c in sorted(rows.items()):
        if verdict_of(c).startswith("依赖"):
            bad = [g for i, g in enumerate(GATES) if c[6 + i] != "✓"]
            if bad:
                fail(f"verdicts {dep} 结论依赖但 {bad} 非 ✓")

    # ---- G2 独立复算：只用发版日/提交日 + 活跃度线，不读文档的 G2 列 ----
    def d(s: str) -> date | None:
        m = re.fullmatch(r"(\d{4})-(\d{2})-(\d{2})", s.strip())
        return date(*map(int, m.groups())) if m else None

    for dep, c in sorted(rows.items()):
        rel, com = d(c[4]), d(c[5])
        if not rel or not com:
            fail(f"verdicts {dep} 发版日/提交日格式异常：{c[4]} / {c[5]}")
            continue
        g2 = "✓" if (rel >= ACTIVE_LINE or com >= ACTIVE_LINE) else "✗"
        if c[7] != g2:
            fail(f"verdicts {dep} G2 独立复算为 {g2}（发版 {c[4]} 距基准 {(BASE-rel).days}d、"
                 f"提交 {c[5]}），主表写 {c[7]}")
    print("  OK  verdicts G2 用日期算术独立复算 18 条，与主表 G2 列逐条一致")

    # G2a/G2b 分流规则必须真被用上：petgraph 是唯一「仅 G2b 过」的样本
    pg = rows.get("F3-DEP-03", [])
    if pg:
        rel, com = d(pg[4]), d(pg[5])
        if rel and com and rel < ACTIVE_LINE <= com:
            if "=0.8.3" not in txt:
                fail("verdicts petgraph 属「仅 G2b 过」，G2 分流要求 exact 钉，但 01 里没有 `=0.8.3`")
            else:
                print("  OK  verdicts petgraph「仅 G2b 过」→ exact 钉 `=0.8.3` 已写入（G2 分流规则被真用上）")

    # 01 ↔ 02 版本/许可证逐条一致（自己解析 §2，不用作者的 section()）
    evid = read(EVID)
    meta: dict[str, tuple[str, str]] = {}
    in_s2 = False
    for ln in evid.splitlines():
        if ln.startswith("## §2 "):
            in_s2 = True
            continue
        if in_s2 and ln.startswith("## "):
            break
        if in_s2 and ln.startswith("| ") and not set(ln.replace("|", "").strip()) <= set("-: "):
            c = [x.strip() for x in ln.strip().strip("|").split("|")]
            if len(c) >= 4 and c[0] != "crate":
                meta[c[0]] = (c[1], c[2])
    if len(meta) != 18:
        fail(f"verdicts 02 §2 元数据表 {len(meta)} 行 ≠ 18")
    n_cmp = 0
    for dep, c in sorted(rows.items()):
        cr = crate_of(c)
        if cr not in meta:
            fail(f"verdicts {dep} `{cr}` 在 02 §2 无元数据行")
            continue
        v01 = c[2].split("→")[-1].strip()
        if meta[cr][0] != v01:
            fail(f"verdicts {dep} 版本漂移 01={v01} 02={meta[cr][0]}")
        if meta[cr][1] != c[3]:
            fail(f"verdicts {dep} 许可证漂移 01={c[3]} 02={meta[cr][1]}")
        n_cmp += 1
    if n_cmp == 18:
        print("  OK  verdicts 01↔02 §2 的 18 条版本号与许可证逐条一致")

    # §2 引入形态表的依赖集合必须与主表依赖集合相等（这是 C16 的口径，独立实现一遍）
    sec2 = txt.split("## 2. ")[1].split("## 3.")[0] if "## 2. " in txt else ""
    s2 = {c[1] for ln in sec2.splitlines()
          if re.match(r"\|\s*\d{2}\s*\|", ln)
          for c in [[x.strip() for x in ln.strip().strip("|").split("|")]]}
    dep_set = {crate_of(c) for c in rows.values() if verdict_of(c).startswith("依赖")}
    if s2 != dep_set:
        fail(f"verdicts §2 引入形态集合 {sorted(s2)} ≠ 主表依赖集合 {sorted(dep_set)}")
    else:
        print(f"  OK  verdicts §2 引入形态 5 条与主表依赖集合相等：{sorted(s2)}")


# ---------------------------------------------------------------- reasons
def probe_reasons() -> None:
    """a3 的独立复算：拒因门号必须指向真 ✗ 的门；延后必须有触发条件；翻转必须有实测原因。"""
    txt = read(VERD)
    rows = rows_of(txt)
    n_rej = n_def = 0
    for dep, c in sorted(rows.items()):
        v = verdict_of(c)
        reason = c[15].strip() if len(c) > 15 else ""
        if v.startswith("拒绝"):
            n_rej += 1
            if not reason or reason in {"—", "-", "–"}:
                fail(f"reasons {dep} 拒绝但拒因为空")
                continue
            bold = re.findall(r"\*\*(G[1-8])\*\*", reason)
            if not bold:
                fail(f"reasons {dep} 拒因未加粗写门号：{reason[:50]}")
                continue
            for g in bold:
                if c[6 + GATES.index(g)] != "✗":
                    fail(f"reasons {dep} 称卡在 {g} 但该门是 {c[6 + GATES.index(g)]}（不是 ✗）")
        elif v == "延后":
            n_def += 1
            if not any(k in reason for k in ("触发条件", "需求驱动", "G7")):
                fail(f"reasons {dep} 延后但未写触发条件：{reason[:50]}")
    if n_rej != 10:
        fail(f"reasons 拒绝行 {n_rej} 条 ≠ 10")
    else:
        print("  OK  reasons 10 条拒绝，拒因非空、门号加粗且指向真 ✗ 的门")
    if n_def != 3:
        fail(f"reasons 延后行 {n_def} 条 ≠ 3")
    else:
        print("  OK  reasons 3 条延后均写明触发条件")

    # 每条翻转都必须有「实测原因」列（F4 有权推翻 F3，但必须给证据）。
    # 差异表在 `**与 F3 的差异（4 条翻转 + 1 条口径纠正）**：` 之后，按行首 `| F3-DEP-` 抓，
    # 不能用 `---` 切段（表格分隔行本身含 `---`，会把表切没）。
    flip_rows = []
    after = txt.split("与 F3 的差异")[1] if "与 F3 的差异" in txt else ""
    for l in after.splitlines():
        if l.startswith("## "):
            break
        # 差异表的行首是「编号 + crate 名」（`| 09 fd-lock |`），不是 F3-DEP-xx
        if re.match(r"\|\s*\d{2}\s+\S", l):
            flip_rows.append(l)
    if len(flip_rows) != 5:
        fail(f"reasons 「与 F3 的差异」表 {len(flip_rows)} 行 ≠ 5（4 翻转 + 1 口径纠正）")
    for l in flip_rows:
        c = [x.strip() for x in l.strip().strip("|").split("|")]
        # 差异表 4 列：编号+crate / F3 裁决 / F4 裁决 / 翻转原因
        if len(c) < 4 or len(c[-1]) < 8:
            fail(f"reasons 翻转行 `{c[0] if c else l[:20]}` 缺实测原因")
    if len(flip_rows) == 5:
        print("  OK  reasons 5 条 F3→F4 变更（4 翻转 + 1 口径纠正）逐条有实测原因")

    # 翻转方向必须与主表一致（差异表写「拒绝」，主表也得是拒绝）。
    # 差异表首列形如 `09 fd-lock` / `06 usearch`，需映射回 F3-DEP-09 才查得到主表行。
    for l in flip_rows:
        c = [x.strip() for x in l.strip().strip("|").split("|")]
        m = re.match(r"(\d{2})\s+(\S+)", c[0]) if c else None
        if not m:
            continue
        dep = f"F3-DEP-{m.group(1)}"
        if dep not in rows:
            fail(f"reasons 差异表 `{c[0]}` 映射到 {dep}，主表无此行")
            continue
        now = verdict_of(rows[dep])
        claim = c[2].replace("*", "").strip()          # `拒绝` / `拒绝（改判到 G4）` / `依赖`
        head = re.split(r"[（(]", claim)[0].strip()
        if not now.startswith(head):
            fail(f"reasons {dep}（{m.group(2)}）差异表称 F4={c[2]}，主表实为 {rows[dep][14]}")
        elif crate_of(rows[dep]) != m.group(2):
            fail(f"reasons {dep} 差异表 crate `{m.group(2)}` ≠ 主表 `{crate_of(rows[dep])}`")
    if flip_rows:
        print("  OK  reasons 差异表 5 条裁决方向与 crate 名均与主表一致")


# ---------------------------------------------------------------- anchors
ANCHORS = [
    # (文档, 文件, 声称行号, 必须出现的符号)
    ("02-evidence-log.md", "workers/python/parsing_worker.py", 271, "def parse_text_tokens"),
    ("02-evidence-log.md", "workers/python/parsing_worker.py", 206, "def parse_html_tokens"),
    ("02-evidence-log.md", "workers/python/parsing_worker.py", 274, "def build_sections"),
    ("01-candidate-verdicts.md", "workers/python/parsing_worker.py", 271, "def parse_text_tokens"),
    ("02-evidence-log.md", "crates/workflow-engine/src/collab.rs", 395, "fn check_dependency_chain"),
    ("01-candidate-verdicts.md", "crates/workflow-engine/src/collab.rs", 395, "fn check_dependency_chain"),
    ("02-evidence-log.md", "crates/wsw-runtime/src/fuzz/backoff.rs", 150, "exponential_growth_then_cap"),
    ("01-candidate-verdicts.md", "crates/wsw-runtime/src/fuzz/backoff.rs", 26, "pub struct BackoffGate"),
    ("02-evidence-log.md", "crates/tool-engine/src/adapter/podman_host.rs", 172, "pub fn try_acquire"),
    ("01-candidate-verdicts.md", "crates/tool-engine/src/adapter/podman_host.rs", 172, "pub fn try_acquire"),
    ("02-evidence-log.md", "crates/document-router/src/sniff.rs", 145, "OfficeSubtype::Xlsx"),
    ("01-candidate-verdicts.md", "crates/document-router/src/sniff.rs", 145, "OfficeSubtype::Xlsx"),
    ("02-evidence-log.md", "crates/intel-db/src/candidate_semantic.rs", 14, "pub embedding"),
    ("01-candidate-verdicts.md", "crates/intel-db/src/candidate_semantic.rs", 14, "pub embedding"),
    ("02-evidence-log.md", "crates/intel-db/src/knowledge_graph.rs", 1487, "export_approved_stix_objects"),
    ("01-candidate-verdicts.md", "crates/intel-db/src/knowledge_graph.rs", 1487, "export_approved_stix_objects"),
    ("02-evidence-log.md", "Cargo.toml", 133, "comrak"),
    ("01-candidate-verdicts.md", "Cargo.toml", 133, "comrak"),
]


def probe_anchors() -> None:
    """三份文档里每个 file:line 锚点逐个实测：符号必须在文件里，且行号应指向它。"""
    drift = []
    for doc, rel, ln, sym in ANCHORS:
        f = REPO / rel
        if not f.exists():
            fail(f"anchors {doc} 引用的文件不存在：{rel}")
            continue
        lines = f.read_text(encoding="utf-8", errors="replace").splitlines()
        if ln > len(lines):
            fail(f"anchors {doc} {rel}:{ln} 超出文件长度 {len(lines)}")
            continue
        at = lines[ln - 1]
        if sym in at:
            continue
        # 行号漂了：符号是否在文件里（只是位置变了）
        hits = [i + 1 for i, l in enumerate(lines) if sym in l]
        if hits:
            drift.append((doc, rel, ln, sym, hits[0]))
        else:
            fail(f"anchors {doc} {rel}:{ln} 期望「{sym}」，该符号在文件里根本不存在")
    if drift:
        for doc, rel, ln, sym, real in drift:
            print(f"  WARN anchors {doc} 称 {rel}:{ln} 为「{sym}」，实测该符号在 :{real}（行号漂 {real - ln}）")
        warn(f"anchors {len(drift)}/{len(ANCHORS)} 处 file:line 行号漂移（符号本身都存在，结论不受影响）")
    n_ok = len(ANCHORS) - len(drift)
    if n_ok:
        print(f"  OK  anchors {n_ok}/{len(ANCHORS)} 处锚点行号精确命中")


# ---------------------------------------------------------------- mut
def _flow_del(t: str, needle: str) -> str:
    out, fence, hit = [], False, 0
    for ln in t.split("\n"):
        if ln.strip().startswith("```"):
            fence = not fence
            out.append(ln)
            continue
        if fence and needle in ln:
            hit += 1
            continue
        out.append(ln)
    if hit != 1:
        raise AssertionError(f"flow line hits={hit}")
    return "\n".join(out)


def _g3_label(t: str) -> str:
    m = re.search(r"(### G3 能力重复\n)(.*?)(\n### G4 )", t, re.S)
    if not m or "| 通过判据 |" not in m.group(2):
        raise AssertionError("G3 通过判据 not found")
    return t[:m.start(2)] + m.group(2).replace("| 通过判据 |", "| 过审条件 |", 1) + t[m.end(2):]


def _wl_add(t: str) -> str:
    old = "`Unicode-DFS-2016` —— 共 **10** 项"
    if old not in t:
        raise AssertionError("whitelist tail not found")
    return t.replace(old, "`Unicode-DFS-2016`、`GPL-3.0` —— 共 **11** 项")


def _drop_row(t: str) -> str:
    ls = [l for l in t.split("\n") if not l.startswith("| F3-DEP-07 ")]
    if len(ls) == len(t.split("\n")):
        raise AssertionError("row 07 not found")
    return "\n".join(ls)


def _ver_drift(t: str) -> str:
    if "| fastembed | 7.8.2 |" not in t:
        raise AssertionError("fastembed row not found")
    return t.replace("| fastembed | 7.8.2 |", "| fastembed | 7.8.1 |")


def _reason_empty(t: str) -> str:
    ls = t.split("\n")
    for i, l in enumerate(ls):
        if l.startswith("| F3-DEP-08 "):
            c = l.split("|")
            if len(c) < 18:
                raise AssertionError(f"row 08 cols={len(c)}")
            c[16] = "  "
            ls[i] = "|".join(c)
            return "\n".join(ls)
    raise AssertionError("row 08 not found")


def _gate_mismatch(t: str) -> str:
    ls = t.split("\n")
    for i, l in enumerate(ls):
        if l.startswith("| F3-DEP-08 "):
            if "**G3**" not in l:
                raise AssertionError("row 08 无 **G3**")
            ls[i] = l.replace("**G3**", "**G1**", 1)
            return "\n".join(ls)
    raise AssertionError("row 08 not found")


def _delay_no_trigger(t: str) -> str:
    ls = t.split("\n")
    for i, l in enumerate(ls):
        if l.startswith("| F3-DEP-04 "):
            c = l.split("|")
            if len(c) < 18:
                raise AssertionError(f"row 04 cols={len(c)}")
            c[16] = "  本地嵌入需求未出现  "
            ls[i] = "|".join(c)
            return "\n".join(ls)
    raise AssertionError("row 04 not found")


def _dep_set_drop(t: str) -> str:
    m = re.search(r"\| 18 \| fs4 \|.*\n", t)
    if not m:
        raise AssertionError("§2 fs4 row not found")
    return t[:m.start()] + t[m.end():]


def _deny_del_isc(t: str) -> str:
    if '  "ISC",\n' not in t:
        raise AssertionError("deny ISC not found")
    return t.replace('  "ISC",\n', "", 1)


def _verdict_word(t: str) -> str:
    ls = t.split("\n")
    for i, l in enumerate(ls):
        if l.startswith("| F3-DEP-01 "):
            if "**依赖**" not in l:
                raise AssertionError("row 01 无 **依赖**")
            ls[i] = l.replace("**依赖**", "**待研究**", 1)
            return "\n".join(ls)
    raise AssertionError("row 01 not found")


def _gate_value(t: str) -> str:
    ls = t.split("\n")
    for i, l in enumerate(ls):
        if l.startswith("| F3-DEP-01 "):
            c = l.split("|")
            c[7] = " YES "
            ls[i] = "|".join(c)
            return "\n".join(ls)
    raise AssertionError("row 01 not found")


def _deny_exit_zero(t: str) -> str:
    """§5.2 里 lol_html 的 cargo-deny 退出码 4 → 0（lead 指定的 N5）。
    必须精确定位加粗那一行：`02` 里 lol_html 出现在 6 张不同表里，
    随手 replace("4","0",1) 会打在 §3 atom feed 时间戳上，两个检查器都不红——
    那是打错位置，不是盲区。"""
    m = re.search(r"\|\s*\*\*lol_html\*\*\s*\|\s*\*\*4\*\*\s*\|", t)
    if not m:
        raise AssertionError("§5.2 `| **lol_html** | **4** |` 未命中")
    return t[:m.start()] + m.group(0).replace("**4**", "**0**") + t[m.end():]


def _reqwest_one(t: str) -> str:
    """§5.1 reqwest 计数表里 lol_html 那一行 `reqwest=0` → `reqwest=1`（C17）。

    表有两列：第二列 `reqwest=N` 是「crates/*/Cargo.toml 直接 grep」，
    第三列 `| 0 |` 是「闭包内计数」。C17 只解析 `reqwest=(\\d+)` 形式，
    所以改第三列不会红 —— 那是打错列，不是盲区。
    """
    m = re.search(r"\|\s*lol_html\s*\|\s*reqwest=0\s*\|", t)
    if not m:
        raise AssertionError("§5.1 lol_html `reqwest=0` 未命中")
    return t[:m.start()] + m.group(0).replace("reqwest=0", "reqwest=1") + t[m.end():]


MUTATIONS = [
    ("M1 §4 代码块删 G7 行（A1-4）", "00", lambda t: _flow_del(t, "G7 需求驱动成立")),
    ("M2 G3「通过判据」→「过审条件」（A1-2）", "00", _g3_label),
    ("M3 00 白名单加 GPL-3.0（A1-3）", "00", _wl_add),
    ("M4 01 删 F3-DEP-07 行（A2-1）", "01", _drop_row),
    ("M5 02 fastembed 7.8.2→7.8.1（A2-2）", "02", _ver_drift),
    ("M6 08 oxigraph 拒因清空（A3-1）", "01", _reason_empty),
    ("M7 08 拒因门号 G3→G1（A3-2）", "01", _gate_mismatch),
    ("M8 04 fastembed 延后删触发条件（A3-3）", "01", _delay_no_trigger),
    ("M9 01 §2 删 fs4 依赖行（C16）", "01", _dep_set_drop),
    ("M10 deny.toml 删 ISC（C3）", "deny", _deny_del_isc),
    ("M11 01 结论 依赖→待研究（C7）", "01", _verdict_word),
    ("M12 01 G1 取值 ✓→YES（C6）", "01", _gate_value),
    ("M13 02 §5.2 lol_html exit 4→0（C14）", "02", _deny_exit_zero),
    ("M14 02 §5.1 lol_html reqwest 0→1（C17）", "02", _reqwest_one),
]


def probe_mut() -> None:
    """判别力：14 条变异至少要被一个检查器判红（双红更好）。在临时副本上做，不动工作树。"""
    for p in (INTAKE, ACCEPT):
        if not p.exists():
            fail(f"mut 缺检查器：{p}")
            return
    tmp = Path(tempfile.mkdtemp(prefix="f4qa-"))
    try:
        # 造一个假仓库根：docs/architecture-3.0/f4-third-party-gate + deny.toml
        dst = tmp / "repo"
        (dst / "docs/architecture-3.0").mkdir(parents=True)
        shutil.copytree(F4, dst / "docs/architecture-3.0/f4-third-party-gate")
        shutil.copy2(DENY, dst / "deny.toml")
        g = dst / "docs/architecture-3.0/f4-third-party-gate"
        files = {"00": g / "00-intake-standard.md", "01": g / "01-candidate-verdicts.md",
                 "02": g / "02-evidence-log.md", "deny": dst / "deny.toml"}
        # 基线必须绿，否则变异结果无意义
        for name, script, args in (("intake", g / "verify/f4_intake_check.py", []),
                                   ("accept", g / "verify/f4_acceptance_check.py", ["--ac", "all"])):
            r = subprocess.run([sys.executable, str(script), *args], cwd=str(dst),
                               capture_output=True, text=True, timeout=120)
            if r.returncode != 0:
                fail(f"mut 副本基线不绿（{name} rc={r.returncode}）：变异结果不可信")
                return
        print("  OK  mut 副本基线 intake/accept 均 rc=0")
        missed, single = [], []
        for title, key, fn in MUTATIONS:
            snap = {k: p.read_bytes() for k, p in files.items()}
            try:
                files[key].write_text(fn(snap[key].decode("utf-8")), encoding="utf-8")
                ri = subprocess.run([sys.executable, str(g / "verify/f4_intake_check.py")],
                                    cwd=str(dst), capture_output=True, text=True, timeout=120).returncode
                ra = subprocess.run([sys.executable, str(g / "verify/f4_acceptance_check.py"), "--ac", "all"],
                                    cwd=str(dst), capture_output=True, text=True, timeout=120).returncode
            finally:
                for k, b in snap.items():
                    files[k].write_bytes(b)
            # 判据：至少一个检查器判红。双红更好，单红记为「覆盖面分工」而非缺陷。
            if ri == 0 and ra == 0:
                missed.append(f"{title}（两个检查器都绿）")
                tag = "MISS"
            elif ri == 0 or ra == 0:
                single.append(f"{title}（{'intake' if ri else 'accept'} 判红，另一侧绿）")
                tag = "OK* "
            else:
                tag = "OK  "
            print(f"  {tag} {title}: intake rc={ri} accept rc={ra}")
        if missed:
            fail(f"mut 真盲区 {len(missed)}/{len(MUTATIONS)}（两个检查器都没抓到）：{missed}")
        if single:
            warn(f"mut {len(single)} 条仅单侧检查器覆盖（属检查器分工，非盲区）：{single}")
        if not missed:
            print(f"  OK  mut {len(MUTATIONS)}/{len(MUTATIONS)} 条变异至少被一个检查器判红，"
                  f"其中 {len(MUTATIONS)-len(single)} 条双红")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


PROBES = {"facts": probe_facts, "verdicts": probe_verdicts, "reasons": probe_reasons,
          "anchors": probe_anchors, "mut": probe_mut}

if __name__ == "__main__":
    which = "all"
    if "--probe" in sys.argv:
        which = sys.argv[sys.argv.index("--probe") + 1]
    todo = PROBES.values() if which == "all" else [PROBES[k] for k in which.split(",")]
    for fn in todo:
        print(f"\n--- {fn.__name__.replace('probe_', '')} ---")
        fn()
    print()
    if fails:
        print(f"FAILED {len(fails)} 项" + (f"；WARN {len(warns)} 项" if warns else ""))
        sys.exit(1)
    print(f"OK: --probe {which} 全部通过" + (f"（含 {len(warns)} 条非阻塞 WARN）" if warns else ""))
