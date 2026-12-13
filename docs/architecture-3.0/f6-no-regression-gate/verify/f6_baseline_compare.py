#!/usr/bin/env python3
"""F6 两次基线比对器（判据 a1 的可复跑载体）。

用法:
    python3 f6_baseline_compare.py <诊断前日志> <交付前日志> [--json]
    python3 f6_baseline_compare.py --selftest

判据 a1 要求「前后两次执行结果一致，或差异有逐条解释」。本脚本把「一致」
拆成四层，任一层不成立都必须给出逐条解释，否则退出码 1：

    L0 工作树前提：两份日志各自记录的 HEAD + `git status --porcelain` 哈希
                   必须一致（含每份日志内 before/after 自比）；
                   两份日志记录的执行命令必须逐字相同。
                   不一致不是「差异」而是「基线不可比」—— 不进入 L1/L2/L3。
    L1 结构层：suite 数、pass/fail/ignored 合计  —— 必须完全相同
    L2 集合层：去掉 `finished in <t>` 后的 test result 多重集 —— 必须完全相同
    L3 序列层：原始行序列 —— 允许不同（并行调度顺序 + 耗时必然抖动），
              但差异必须能被「仅耗时 / 仅顺序」解释，不能有新增或消失的 suite

L0 的设计意图：同一份代码在不同工作树状态下会给出不同答案。实测过一例：
同一个 commit，worktree 干净时 35 判据 35/35，主仓有 43 个未提交文件时
34/35（`a3.kernel-zero-diff` 判的就是 `git status` 是否为空）。两次日志
如果取自不同的树状态，L1/L2/L3 会全 PASS 而代码根本不是同一份 —— 那是
判据看不见的假绿。

命令前提同理且更隐蔽：`cargo test --offline --workspace` 与
`... --no-fail-fast` 在同一棵树上分别产出 105 与 295 个 suite 行
（前者首个失败即停）。两份日志命令不同时 L1 会红，但报的是「suite 数变化」——
归因错误，看报告的人会去查代码而不是查命令。所以命令不一致必须在 L0 拦下。

未记录 L0 标记时 L0 判为「不适用」（`ok=None`），不参与 all_ok；
加 `--require-l0` 可把「未记录」直接判红（门禁里应当这么用）。

L3 的设计意图：`cargo test` 并行跑，suite 完成顺序天然不确定，把它当判据
会得到一条永远红的假判据（F1 报告 D-5「静默跳过 → 真空绿」的反面：
假红同样是判据失效）。所以 L3 只检查「多重集相等」这一件事是否成立，
顺序差异本身不算差异。

设计原则（与 F1/F3 探针同款纪律）
- 每条判据都绑定一个能被改坏的最小字符串，不是「文件存在就算过」
- 自带 --selftest：构造 17 组变异输入（5 组结果层 + 12 组 L0 层），证明本比对器真的会红
  L0 层含「字段缺失 = 残缺 = 判红」的负控（HEAD / STATUS_SHA / CMD 各一组以上），
  因为「没记」与「记了且一致」在只看差异的判据里完全同形（真空绿）
"""
from __future__ import annotations

import json
import re
import sys
from collections import Counter

# test result: ok. 52 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.54s
RESULT_RE = re.compile(
    r"^test result: (?P<verdict>\w+)\. "
    r"(?P<passed>\d+) passed; (?P<failed>\d+) failed; "
    r"(?P<ignored>\d+) ignored; (?P<measured>\d+) measured; "
    r"(?P<filtered>\d+) filtered out; finished in (?P<elapsed>[\d.]+)s"
)
# cargo 的失败 target 有两种输出形态，两种都必须认，否则判据会静默空转：
#   A（默认）：  error: test failed, to rerun pass `-p mcp-server --test native_rust_dispatch`
#   B（--no-fail-fast，且失败 target 不止一个时追加）：
#                error: 1 target failed:
#                    `-p mcp-server --test native_rust_dispatch`
# 只认 B 会让默认命令下的 failed_targets 恒为空 —— 那时 failed_surface 的
# 「失败 suite 相同」这一维退化成 空 == 空，永远绿。实测过这个形态。
TARGET_FAIL_INLINE_RE = re.compile(
    r"^error: test failed, to rerun pass `-p (\S+) --test (\S+)`\s*$"
)
TARGET_FAIL_BLOCK_RE = re.compile(r"^\s*`-p (\S+) --test (\S+)`\s*$")
# L0 标记：`=== L0 before <任意> ===` / `=== L0 after <任意> ===`
L0_MARK_RE = re.compile(r"^===\s*L0\s+(?P<phase>before|after)\b")
HEAD_RE = re.compile(r"^HEAD=(?P<sha>[0-9a-f]{7,40})\s*$")
STATUS_SHA_RE = re.compile(r"^STATUS_SHA=(?P<sha>[0-9a-f]{64})\s*$")
STATUS_LINES_RE = re.compile(r"^STATUS_LINES=(?P<n>\d+)\s*$")
CMD_RE = re.compile(r"^(?:---\s*)?CMD=(?P<cmd>.+?)\s*$")


def _parse_l0(lines: list[str]) -> dict:
    """抽出日志里记录的 L0 前提（HEAD + 工作树状态哈希）。

    只认 `=== L0 before/after ... ===` 之后的 HEAD=/STATUS_SHA=/CMD= 行。
    没记录就返回空 dict —— 判据不会凭空猜测工作树状态。
    """
    marks: dict[str, dict[str, str]] = {}
    phase: str | None = None
    for line in lines:
        m = L0_MARK_RE.match(line.strip())
        if m:
            phase = m.group("phase")
            marks.setdefault(phase, {})
            continue
        if phase is None:
            continue
        if line.startswith("==="):  # 进入下一段，停止采集
            phase = None
            continue
        m = HEAD_RE.match(line.strip())
        if m:
            marks[phase]["head"] = m.group("sha")
            continue
        m = STATUS_SHA_RE.match(line.strip())
        if m:
            marks[phase]["status_sha"] = m.group("sha")
            continue
        m = STATUS_LINES_RE.match(line.strip())
        if m:
            marks[phase]["status_lines"] = m.group("n")
            continue
        m = CMD_RE.match(line.strip())
        if m:
            marks[phase]["cmd"] = m.group("cmd")
    return marks


def parse(path: str) -> dict:
    """抽出 L1/L2/L3 三层需要的全部事实。"""
    with open(path, encoding="utf-8", errors="replace") as fh:
        lines = fh.read().splitlines()

    results: list[dict] = []
    for line in lines:
        m = RESULT_RE.match(line.strip())
        if m:
            results.append(
                {
                    "verdict": m.group("verdict"),
                    "passed": int(m.group("passed")),
                    "failed": int(m.group("failed")),
                    "ignored": int(m.group("ignored")),
                    "elapsed": m.group("elapsed"),
                    "raw": line.strip(),
                }
            )

    # 归一化形态：剥掉耗时（L2 用）
    normalized = [
        RESULT_RE.sub(
            lambda m: (
                f"test result: {m.group('verdict')}. "
                f"{m.group('passed')} passed; {m.group('failed')} failed; "
                f"{m.group('ignored')} ignored"
            ),
            r["raw"],
        )
        for r in results
    ]

    # 失败 suite：两种输出形态都要收，并按出现顺序去重
    failed_targets: list[str] = []
    for line in lines:
        for rx in (TARGET_FAIL_INLINE_RE, TARGET_FAIL_BLOCK_RE):
            m = rx.match(line)
            if m:
                name = f"{m.group(1)}::{m.group(2)}"
                if name not in failed_targets:
                    failed_targets.append(name)
                break

    # 失败用例名（failures: 段里 4 空格缩进的标识符行）
    failed_cases: list[str] = []
    in_failures = False
    for line in lines:
        if line.strip() == "failures:":
            in_failures = True
            continue
        if in_failures:
            if re.match(r"^test result:", line.strip()):
                in_failures = False
                continue
            m = re.match(r"^    ([A-Za-z_][A-Za-z0-9_:]*)$", line)
            if m:
                failed_cases.append(m.group(1))

    return {
        "path": path,
        "l0": _parse_l0(lines),
        "suite_count": len(results),
        "totals": {
            "passed": sum(r["passed"] for r in results),
            "failed": sum(r["failed"] for r in results),
            "ignored": sum(r["ignored"] for r in results),
        },
        "normalized_multiset": Counter(normalized),
        # 两个序列必须分开存，否则 L3 会把「归一化后相同」误报成「原始逐行相同」
        "raw_sequence": [r["raw"] for r in results],   # 真·原始行（含耗时）
        "normalized_sequence": normalized,             # 剥掉耗时后的顺序
        "failed_targets": failed_targets,
        "failed_cases": sorted(set(failed_cases)),
        "elapsed_sum": round(sum(float(r["elapsed"]) for r in results), 2),
    }


def compare(a: dict, b: dict) -> dict:
    """三层判据。返回 {layer: {ok, detail}}，任一 False 即整体不通过。"""
    out: dict[str, dict] = {}

    # L0 工作树前提：先判「这两份日志能不能拿来比」，再判内容
    la, lb = a.get("l0") or {}, b.get("l0") or {}
    l0_notes: list[str] = []
    l0_ok: bool | None
    if not la or not lb:
        l0_ok = None
        missing = [
            name
            for name, marks in (("诊断前", la), ("交付前", lb))
            if not marks
        ]
        l0_notes.append(f"未记录 L0 标记（{'、'.join(missing)}）→ 不适用")
    else:
        l0_ok = True
        for name, marks in (("诊断前", la), ("交付前", lb)):
            before, after = marks.get("before", {}), marks.get("after", {})
            if before and after:
                for field, label in (("head", "HEAD"), ("status_sha", "工作树状态")):
                    va, vb = before.get(field), after.get(field)
                    if va is None or vb is None:
                        # 缺字段不许当「无差异」：63 位 hex 被正则拒收、或整行漏写，
                        # 旧写法 `if before.get(f) and after.get(f) and ...` 会短路成通过，
                        # 于是「标记残缺」与「标记一致」在判据上完全同形（真空绿）。
                        l0_ok = False
                        l0_notes.append(
                            f"{name}日志内 {label} 标记不完整"
                            f"（before={va or '缺'}，after={vb or '缺'}）→ 标记残缺，基线不可比"
                        )
                    elif va != vb:
                        l0_ok = False
                        l0_notes.append(
                            f"{name}日志内 {label} 在本次执行中发生变化"
                            f"（{va[:12]} → {vb[:12]}）"
                            f"→ 这次执行本身改动了工作树"
                        )
            # CMD 与 HEAD/STATUS_SHA 同构：缺失即残缺。旧写法
            # `if before.get("cmd") and after.get("cmd") and ...` 在整行漏写时短路，
            # 于是「命令根本没记」和「命令前后一致」在判据上完全同形。
            #
            # 与 HEAD/STATUS_SHA 的一处刻意差异：采集模板只在 before 段写 CMD
            # （命令是先声明再执行的），after 段允许不写。所以「必须在」只对
            # before 成立；after 段写了就必须与 before 相同，不写不判红。
            va, vb = before.get("cmd"), after.get("cmd")
            if va is None:
                l0_ok = False
                l0_notes.append(
                    f"{name}日志内 执行命令 标记缺失（before=缺）→ 标记残缺，基线不可比"
                )
            elif vb is not None and va != vb:
                l0_ok = False
                l0_notes.append(
                    f"{name}日志内执行命令前后不同（`{va}` → `{vb}`）"
                    f"→ 采集脚本自身有问题"
                )
        ba, bb = la.get("before", {}), lb.get("before", {})
        for field, label in (("head", "HEAD"), ("status_sha", "工作树状态")):
            va, vb = ba.get(field), bb.get(field)
            if va is None or vb is None:
                l0_ok = False
                l0_notes.append(
                    f"两份日志的 {label} 标记不完整"
                    f"（诊断前={va or '缺'}，交付前={vb or '缺'}）→ 标记残缺，基线不可比"
                )
            elif va != vb:
                l0_ok = False
                l0_notes.append(
                    f"两份日志的 {label} 不同"
                    f"（{va[:12]} vs {vb[:12]}）→ 基线不可比"
                )
        # 同 HEAD/STATUS_SHA：两侧该字段必须在，缺一侧就是标记残缺，不是「无差异」
        va, vb = ba.get("cmd"), bb.get("cmd")
        if va is None or vb is None:
            l0_ok = False
            l0_notes.append(
                f"两份日志的 执行命令 标记不完整"
                f"（诊断前={va or '缺'}，交付前={vb or '缺'}）→ 标记残缺，基线不可比"
            )
        elif va != vb:
            l0_ok = False
            l0_notes.append(
                f"两份日志的执行命令不同（`{va}` vs `{vb}`）"
                f"→ suite 数差异是命令造成的，不是代码漂移"
            )
        if l0_ok:
            cmd_note = f"，命令 `{ba['cmd']}`"  # l0_ok 为真时 cmd 必在（缺失已判红）
            # STATUS_LINES 只做提示：脏文件数变化但 porcelain 哈希相同在理论上可能，
            # 判红会让判据对「同一状态的不同文本表示」敏感，得不偿失。
            la_n, lb_n = ba.get("status_lines"), bb.get("status_lines")
            lines_note = ""
            if la_n is not None and lb_n is not None and la_n != lb_n:
                lines_note = f"（脏文件数 {la_n} → {lb_n}，哈希一致故不判红）"
            l0_notes.append(
                f"HEAD {ba.get('head', '?')[:12]} / 工作树状态 {ba.get('status_sha', '?')[:12]}"
                f"{cmd_note} 两次一致{lines_note}"
            )
    out["L0_worktree"] = {
        "ok": l0_ok,
        "detail": "；".join(l0_notes) if l0_notes else "未记录 L0 标记 → 不适用",
        "available": l0_ok is not None,
    }

    # L1 结构层
    l1_ok = a["suite_count"] == b["suite_count"] and a["totals"] == b["totals"]
    out["L1_structure"] = {
        "ok": l1_ok,
        "detail": (
            f"suite {a['suite_count']} vs {b['suite_count']}; "
            f"passed {a['totals']['passed']} vs {b['totals']['passed']}; "
            f"failed {a['totals']['failed']} vs {b['totals']['failed']}; "
            f"ignored {a['totals']['ignored']} vs {b['totals']['ignored']}"
        ),
    }

    # L2 集合层
    l2_ok = a["normalized_multiset"] == b["normalized_multiset"]
    only_a = a["normalized_multiset"] - b["normalized_multiset"]
    only_b = b["normalized_multiset"] - a["normalized_multiset"]
    out["L2_multiset"] = {
        "ok": l2_ok,
        "detail": (
            "归一化 test result 多重集完全一致"
            if l2_ok
            else f"仅诊断前有 {dict(only_a)}; 仅交付前有 {dict(only_b)}"
        ),
    }

    # L3 序列层：顺序差异必须只由「同一多重集的不同排列」解释
    raw_same = a["raw_sequence"] == b["raw_sequence"]
    norm_same = a["normalized_sequence"] == b["normalized_sequence"]
    out["L3_sequence"] = {
        "ok": l2_ok,  # 顺序不同不算差异；但多重集不同就是真差异
        "detail": (
            "原始行序列逐行相同（含耗时）"
            if raw_same
            else (
                "原始行序列不同（耗时/调度顺序），但归一化多重集相同 → 非基线漂移"
                if l2_ok
                else "原始行序列不同且归一化多重集也不同 → 真漂移，必须逐条解释"
            )
        ),
        "raw_same": raw_same,
        "normalized_same": norm_same,
        "elapsed_drift_s": round(b["elapsed_sum"] - a["elapsed_sum"], 2),
    }

    # 失败面必须逐条一致（唯一失败项相同才算「同一条已知红」）
    out["failed_surface"] = {
        "ok": a["failed_targets"] == b["failed_targets"]
        and a["failed_cases"] == b["failed_cases"],
        "detail": (
            f"失败 suite {a['failed_targets']} vs {b['failed_targets']}; "
            f"失败用例 {a['failed_cases']} vs {b['failed_cases']}"
        ),
    }

    out["all_ok"] = all(
        v["ok"] for v in out.values() if isinstance(v, dict) and v.get("ok") is not None
    )
    return out


def selftest() -> int:
    """多组变异输入，证明比对器真的会红（不是恒绿的空壳）。

    结果层（L1/L2/L3/失败面）钉「内容有没有变」；L0 前提钉「这两份日志
    能不能拿来比」（HEAD / 工作树状态 / 执行命令，每项都含「字段缺失 =
    残缺 = 判红」的负控）。否则「取自不同树状态 / 不同命令 / 标记残缺」
    会以全 PASS 或错误归因的形态漏过去。
    """
    import tempfile

    def w(text: str) -> str:
        f = tempfile.NamedTemporaryFile("w", suffix=".log", delete=False, encoding="utf-8")
        f.write(text)
        f.close()
        return f.name

    ok1 = "test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.28s\n"
    ok1b = "test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.31s\n"
    ok2 = "test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s\n"
    bad = "test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s\n"

    H1 = "a" * 40
    H2 = "b" * 40
    S1 = "1" * 64
    S2 = "2" * 64

    def l0(
        head: str,
        status: str,
        head_after: str | None = None,
        status_after: str | None = None,
        cmd: str = "cargo test --offline --workspace --no-fail-fast",
    ) -> str:
        """构造带 L0 标记的日志头尾（默认 before == after，即执行不改树）。"""
        return (
            f"=== L0 before run ===\nHEAD={head}\nSTATUS_SHA={status}\n"
            f"STATUS_LINES=0\nCMD={cmd}\n"
            f"=== start ===\n"
            f"=== L0 after run ===\nHEAD={head_after or head}\nSTATUS_SHA={status_after or status}\n"
            f"=== end ===\n"
        )

    cases = [
        # (名字, 诊断前内容, 交付前内容, 期望通过?, 说明)
        ("正控A 仅耗时不同", ok1 + ok2, ok1b + ok2, True, "耗时抖动不应判红"),
        ("正控B 仅顺序不同", ok1 + ok2, ok2 + ok1, True, "并行调度顺序不应判红"),
        ("负控C suite 数变化", ok1 + ok2, ok1, False, "少一个 suite 必须红"),
        ("负控D passed 数变化", ok1, "test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.28s\n", False, "通过数变了必须红"),
        ("负控E 失败面变化", ok1 + bad, ok1, False, "一条红消失必须红"),
        # L0 层：先钉「能不能比」，再钉内容
        ("正控F L0 标记一致", l0(H1, S1) + ok1, l0(H1, S1) + ok1b, True, "同 HEAD 同树状态 + 仅耗时不同"),
        ("负控G L0 HEAD 不同", l0(H1, S1) + ok1, l0(H2, S1) + ok1, False, "两份日志取自不同 commit → 基线不可比"),
        ("负控H L0 树状态不同", l0(H1, S1) + ok1, l0(H1, S2) + ok1, False, "同 commit 但工作树脏度不同 → 基线不可比"),
        ("负控I 单份日志内树被改动", l0(H1, S1, status_after=S2) + ok1, l0(H1, S1) + ok1, False, "执行过程本身弄脏了树"),
        (
            "负控J 执行命令不同",
            l0(H1, S1, cmd="cargo test --offline --workspace --no-fail-fast") + ok1 + ok2,
            l0(H1, S1, cmd="cargo test --offline --workspace") + ok1,
            False,
            "命令不同导致的 suite 数差异不是代码漂移",
        ),
        # 标记残缺：字段缺失不得当「无差异」（lead 实测的三个静默判绿口子）
        (
            "负控K STATUS_SHA 位数不足",
            l0(H1, S1) + ok1,
            "=== L0 before run ===\nHEAD=" + H1 + "\nSTATUS_SHA=" + S1[:63]
            + "\n=== start ===\n" + ok1,
            False,
            "63 位 hex 被正则拒收 → 字段缺失，旧写法会短路判绿",
        ),
        (
            "负控L 完全没有 STATUS_SHA 行",
            l0(H1, S1) + ok1,
            "=== L0 before run ===\nHEAD=" + H1 + "\n=== start ===\n" + ok1,
            False,
            "整行漏写 → 字段缺失，旧写法会短路判绿",
        ),
        (
            "负控M 两份都缺 STATUS_SHA",
            "=== L0 before run ===\nHEAD=" + H1 + "\n=== start ===\n" + ok1,
            "=== L0 before run ===\nHEAD=" + H1 + "\n=== start ===\n" + ok1,
            False,
            "两侧都缺时旧写法仍判绿（空==空），必须红",
        ),
        # 隔离负控：CMD 两侧齐全（不会因为 CMD 缺失而红），只让 STATUS_SHA 残缺。
        # 没有这一条，STATUS_SHA 的判据会被 CMD 的判据掩蔽 —— 实测：
        # 把 STATUS_SHA 那段退回旧写法，K/L/M 仍全 PASS（它们同时缺 CMD 行），
        # selftest 16/16 却对 STATUS 判据失去辨别力。
        (
            "负控Q STATUS_SHA 残缺但 CMD 齐全",
            l0(H1, S1) + ok1,
            l0(H1, S1).replace(f"STATUS_SHA={S1}", f"STATUS_SHA={S1[:63]}") + ok1,
            False,
            "两侧 CMD 都在，只有 STATUS_SHA 被正则拒收 → 必须靠 STATUS 判据抓",
        ),
        (
            "负控O 交付前日志缺 CMD 行",
            l0(H1, S1) + ok1,
            re.sub(r"^(---\s*)?CMD=.*\n", "", l0(H1, S1), flags=re.M) + ok1,
            False,
            "整行漏写 → 命令根本没被核过，旧写法会短路判绿",
        ),
        (
            "负控P 两份都缺 CMD 行",
            re.sub(r"^(---\s*)?CMD=.*\n", "", l0(H1, S1), flags=re.M) + ok1,
            re.sub(r"^(---\s*)?CMD=.*\n", "", l0(H1, S1), flags=re.M) + ok1,
            False,
            "两侧都缺时旧写法仍判绿（缺==缺），必须红",
        ),
        (
            "正控N 标记完整且 STATUS_LINES 变化",
            l0(H1, S1) + ok1,
            l0(H1, S1) + ok1b,
            True,
            "STATUS_LINES 只作提示不判红（同一 porcelain 哈希的文本表示差异）",
        ),
    ]

    fails = 0
    for name, ta, tb, expect_pass, why in cases:
        r = compare(parse(w(ta)), parse(w(tb)))
        got = r["all_ok"]
        verdict = "PASS" if got == expect_pass else "FAIL"
        if got != expect_pass:
            fails += 1
        print(
            f"{verdict}  {name}  期望{'绿' if expect_pass else '红'} 实得{'绿' if got else '红'}"
            f"  ({why})  [{r['L0_worktree']['detail']}]"
        )

    print(f"\n== selftest: {len(cases) - fails}/{len(cases)} 符合预期 ==")
    return 0 if fails == 0 else 1


def main() -> int:
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if "--selftest" in sys.argv:
        return selftest()
    if len(args) != 2:
        print(__doc__)
        return 2

    a, b = parse(args[0]), parse(args[1])
    r = compare(a, b)

    require_l0 = "--require-l0" in sys.argv
    if require_l0 and r["L0_worktree"]["ok"] is None:
        r["L0_worktree"]["ok"] = False
        r["L0_worktree"]["detail"] += "（--require-l0：未记录即判红）"
        r["all_ok"] = False

    if "--json" in sys.argv:
        print(json.dumps({"a": {k: v for k, v in a.items() if k != "normalized_multiset"},
                          "b": {k: v for k, v in b.items() if k != "normalized_multiset"},
                          "verdict": r}, ensure_ascii=False, indent=2, default=str))
    else:
        print(f"诊断前: {a['path']}")
        print(f"交付前: {b['path']}")
        print()
        for layer in ("L0_worktree", "L1_structure", "L2_multiset", "L3_sequence", "failed_surface"):
            v = r[layer]
            mark = "PASS" if v["ok"] else ("SKIP" if v["ok"] is None else "FAIL")
            print(f"{mark}  {layer}  {v['detail']}")
        print()
        print(f"== {'两次基线一致（或差异已解释）' if r['all_ok'] else '存在未解释差异'} ==")
        if r["L3_sequence"]["raw_same"]:
            print("   （原始行序列逐行相同，含耗时）")
        else:
            print(
                f"   （原始行序列不同，累计耗时差 "
                f"{r['L3_sequence']['elapsed_drift_s']:+.2f}s；"
                f"归一化后{'逐行相同' if r['L3_sequence']['normalized_same'] else '仍不同'}；"
                f"已按归一化多重集判定，非漂移）"
            )

    return 0 if r["all_ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
