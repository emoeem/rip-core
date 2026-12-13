#!/usr/bin/env python3
"""F5 优化与改造清单的机器判据。

三条验收条件各自可跑：
  a1  清单条目与上游一一对应，无孤立条目
  a2  每条验收判据可被现有或新增探针验证
  a3  明确标注哪些条目需要新开需求、哪些可并入既有卡片

用法：
  python3 verify/f5_backlog_check.py --all           # 25 条登记完整性 + 三条交叉一致性
  python3 verify/f5_backlog_check.py --item BL-01    # 单条登记完整性（a1/a2/a3 各一项）
  python3 verify/f5_backlog_check.py --probe         # 三条运行时判据（当前应为 RED，实施后转绿）
  python3 verify/f5_backlog_check.py --probe-selftest  # 运行时判据的 6 负控 + 2 正控
  python3 verify/f5_backlog_check.py --selftest      # 四条登记侧负控，必须全红

退出码：0 全绿 / 1 有失败 / 2 输入缺失
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

# verify/ → f5-optimization-backlog/ → architecture-3.0/ → docs/ → 仓库根
ROOT = Path(__file__).resolve().parents[4]
BASE = ROOT / "docs" / "architecture-3.0" / "f5-optimization-backlog"

BACKLOG = BASE / "01-backlog.md"
COVERAGE = BASE / "02-coverage-map.md"
GATE = BASE / "03-gate-impact.md"
CARDS = BASE / "04-card-plan.md"

BL_RE = re.compile(r"^### (BL-\d{2})\s+\S", re.MULTILINE)
BL_TOKEN = re.compile(r"BL-(\d{2})")
F1_DEFECT = re.compile(r"^\|\s*D-(\d)\s*\|", re.MULTILINE)
F4_CANDIDATE = re.compile(r"F3-DEP-(\d{2})")

EXPECTED_BL = [f"BL-{i:02d}" for i in range(1, 26)]
EXPECTED_F1 = [f"D-{i}" for i in range(0, 9)]
EXPECTED_F4 = [f"F3-DEP-{i:02d}" for i in range(1, 19)]


# ---------------------------------------------------------------- 读与解析


def read(path: Path) -> str:
    if not path.is_file():
        raise FileNotFoundError(str(path))
    return path.read_text(encoding="utf-8")


def parse_backlog_ids(text: str) -> list[str]:
    """01-backlog.md 里的 `### BL-NN 标题` 条目，按出现顺序。"""
    return BL_RE.findall(text)


def parse_criteria(text: str) -> dict[str, str]:
    """每条 BL 的「验收判据」段原文（到 `**优先级**` 为止）。"""
    out: dict[str, str] = {}
    blocks = re.split(r"^### (BL-\d{2})\s+", text, flags=re.MULTILINE)
    # blocks[0] 是首个标题前的正文；之后成对出现 (id, body)
    for i in range(1, len(blocks) - 1, 2):
        bl, body = blocks[i], blocks[i + 1]
        m = re.search(r"\*\*验收判据\*\*[：:]\s*(.*?)(?=\*\*优先级\*\*|\Z)", body, re.DOTALL)
        out[bl] = m.group(1).strip() if m else ""
    return out


def parse_coverage_backrefs(text: str) -> dict[str, str]:
    """02-coverage-map.md §五 的 `| BL-NN | 上游 | 类型 |` 表。"""
    out: dict[str, str] = {}
    for line in text.splitlines():
        m = re.match(r"^\|\s*(BL-\d{2})\s*\|\s*(.+?)\s*\|\s*(.+?)\s*\|\s*$", line)
        if m:
            out[m.group(1)] = f"{m.group(2)} / {m.group(3)}"
    return out


def parse_gate_rows(text: str) -> dict[str, str]:
    """03-gate-impact.md §二 的 `| BL-NN | 判据载体 | 归属 | 说明 |` 表。

    单元格里含转义竖线 `\\|`（命令里的管道），所以不能按裸 `|` 切。
    """
    out: dict[str, str] = {}
    cell = re.compile(r"(?<!\\)\|")
    for line in text.splitlines():
        m = re.match(r"^\|\s*(BL-\d{2})\s*\|(.+)$", line)
        if not m:
            continue
        cells = [c.strip() for c in cell.split(m.group(2))]
        if len(cells) >= 2:
            out[m.group(1)] = cells[1]  # 归属列
    return out


def bl_ids_in(text: str) -> set[str]:
    return {f"BL-{n}" for n in BL_TOKEN.findall(text)}


# 归属列只认这四个取值（归一化后精确相等）。以前用「含『现有』或『新增』子串」判，
# 于是「现有但完全不可验」这种自相矛盾的写法照样 PASS —— 判据失去辨别力（评审变异 M1 实测）。
OWNER_VALUES = ("现有", "新增", "现有+新增门禁位", "现有探针+新增门禁位")


def normalize_owner(cell: str) -> str:
    """剥 markdown 强调/反引号、去括注、去空白，得到可精确比对的归属取值。"""
    s = re.sub(r"[*`_]", "", cell)
    s = re.sub(r"[（(][^）)]*[）)]", "", s)
    return re.sub(r"\s+", "", s)


# ---------------------------------------------------------------- 三条判据


def check_a1(t: dict[str, str]) -> list[tuple[bool, str]]:
    """a1：清单条目与 F1 缺陷、F2 替换建议、F4 引入结论一一对应，无孤立条目。"""
    res: list[tuple[bool, str]] = []

    ids = parse_backlog_ids(t["backlog"])
    res.append((ids == EXPECTED_BL, f"a1 主表条目 BL-01..BL-25 齐全且有序（实得 {len(ids)} 条）"))

    backrefs = parse_coverage_backrefs(t["coverage"])
    missing = [b for b in ids if b not in backrefs]
    res.append((not missing, f"a1 每个条目在覆盖映射里有回指（缺 {missing or '无'}）"))

    orphan = [b for b in backrefs if b not in ids]
    res.append((not orphan, f"a1 覆盖映射无孤立条目（多出 {orphan or '无'}）"))

    f1 = set(F1_DEFECT.findall(t["coverage"]))
    f1_got = {f"D-{n}" for n in f1}
    res.append((f1_got == set(EXPECTED_F1), f"a1 F1 九条缺陷 D-0..D-8 全落点（缺 {sorted(set(EXPECTED_F1) - f1_got) or '无'}）"))

    f4 = {f"F3-DEP-{n}" for n in F4_CANDIDATE.findall(t["coverage"])}
    res.append((f4 == set(EXPECTED_F4), f"a1 F4 十八条候选全落点（缺 {sorted(set(EXPECTED_F4) - f4) or '无'}）"))

    f2_items = ["F2-L2-yaml-frontmatter", "F2-L1-graph-algo", "F2-L2-retry-backoff", "F2-L0-error-boilerplate"]
    f2_missing = [x for x in f2_items if x not in t["coverage"]]
    res.append((not f2_missing, f"a1 F2 四条替换建议全落点（缺 {f2_missing or '无'}）"))

    return res


def check_a2(t: dict[str, str]) -> list[tuple[bool, str]]:
    """a2：每条验收判据可被现有或新增探针验证。"""
    res: list[tuple[bool, str]] = []

    crit = parse_criteria(t["backlog"])
    no_cmd = [bl for bl in EXPECTED_BL if "`" not in crit.get(bl, "")]
    res.append((not no_cmd, f"a2 每条判据含可执行命令（缺 {no_cmd or '无'}）"))

    gate = parse_gate_rows(t["gate"])
    no_owner = [bl for bl in EXPECTED_BL if bl not in gate]
    res.append((not no_owner, f"a2 每条判据有门禁归属（缺 {no_owner or '无'}）"))

    bad_owner = [
        f"{bl}={gate[bl]}"
        for bl in EXPECTED_BL
        if bl in gate and normalize_owner(gate[bl]) not in OWNER_VALUES
    ]
    res.append((not bad_owner,
                f"a2 归属取值∈{{{','.join(OWNER_VALUES)}}}（异常 {bad_owner or '无'}）"))

    has_selftest = "--selftest" in t["gate"] or "--selftest" in t["backlog"]
    res.append((has_selftest, "a2 新增探针要求带 --selftest 负控（03-gate-impact §3.3）"))

    return res


def check_a3(t: dict[str, str]) -> list[tuple[bool, str]]:
    """a3：明确标注哪些条目需要新开需求、哪些可并入既有卡片。"""
    res: list[tuple[bool, str]] = []

    cards_text = t["cards"]
    in_cards = bl_ids_in(cards_text)
    missing = [b for b in EXPECTED_BL if b not in in_cards]
    res.append((not missing, f"a3 每条都有开卡归属（缺 {missing or '无'}）"))

    for req, n in (("REQ-NEW-A", 3), ("REQ-NEW-B", 3), ("REQ-NEW-C", 7),
                   ("REQ-NEW-D", 8), ("REQ-NEW-E", 1)):
        res.append((req in cards_text, f"a3 新需求 {req} 已定义"))
        res.append((re.search(rf"\| {re.escape(req)} \| {n} \|", cards_text) is not None,
                    f"a3 {req} 条目数 = {n}"))

    merged = re.search(r"\| 并入 F6 \| (\d+) \|", cards_text)
    res.append((merged is not None and merged.group(1) == "3", "a3 并入 F6 的条目数 = 3"))

    total = re.search(r"\| \*\*合计\*\* \| \*\*(\d+)\*\* \|", cards_text)
    res.append((total is not None and total.group(1) == "25", "a3 归属合计 = 25（覆盖全部条目）"))

    res.append(("REQ-2026-002-06" in cards_text and "t-aebaad6e" in cards_text,
                "a3 并入目标卡 t-aebaad6e 已点名"))

    return res


# ---------------------------------------------------------------- 运行时判据


def strip_comment(line: str, block_depth: int = 0) -> tuple[str, int]:
    """剔掉 Rust 注释，但**保留字符串字面量里的 `//`**。返回 (代码部分, 行末块注释深度)。

    不能直接 `line.split("//", 1)[0]` —— 那会把
    `let u = "sqlite://./migrations/platform.db";` 整行当注释丢掉，判据从此看不见
    用 URL 形式藏起来的同一条生产库路径（v3 实测：这行被判绿）。这里按 Rust 的
    字符串/字符字面量与转义走一遍，只有字面量**之外**的注释起点才切。

    两个方向都要管，缺一个就出错：
    - **太松**（切多了）：字面量里的 `//` 被当注释 → 漏判（负控 I 盯这条）
    - **太严**（切少了）：`/* … */` 块注释里的关键字被算代码 → 假红，实施者被迫
      删掉「为什么不用它」的解释，等于教下一个人把缺陷加回来（正控 K 盯这条）

    `block_depth` 是跨行块注释的深度（Rust 允许嵌套 `/* /* */ */`），由调用方
    透传。`'a` 生命周期不是字符字面量，`'\n'` / `'/'` 才是。
    """
    out: list[str] = []
    i, n = 0, len(line)
    in_str = in_char = False
    while i < n:
        c = line[i]
        if block_depth:                       # 块注释里：只找 `*/` 与嵌套 `/*`
            if c == "/" and i + 1 < n and line[i + 1] == "*":
                block_depth += 1
                i += 2
                continue
            if c == "*" and i + 1 < n and line[i + 1] == "/":
                block_depth -= 1
                i += 2
                continue
            i += 1
            continue
        if in_str:
            if c == "\\":
                out.append(line[i:i + 2])
                i += 2
                continue
            if c == '"':
                in_str = False
        elif in_char:
            if c == "\\":
                out.append(line[i:i + 2])
                i += 2
                continue
            if c == "'":
                in_char = False
        elif c == '"':
            in_str = True
        elif c == "'":
            # `'a` 生命周期不是字符字面量：只有 `'x'` / `'\n'` 这种才进 in_char
            if i + 2 < n and (line[i + 2] == "'" or (line[i + 1] == "\\" and i + 3 < n)):
                in_char = True
        elif c == "/" and i + 1 < n and line[i + 1] == "/":
            return "".join(out), block_depth      # 行注释：整行剩余都丢掉
        elif c == "/" and i + 1 < n and line[i + 1] == "*":
            block_depth = 1
            i += 2
            continue
        out.append(c)
        i += 1
    return "".join(out), block_depth


def code_lines(path: Path):
    """只出代码行：行注释、块注释与字符串之外的注释部分都剔掉。

    判据口径是「代码行」而不是「文本行」：解释性注释里提到 `writable_file` 或
    `migrations/platform.db` 不算残留 —— 否则判据会要求把「为什么不用它」的注释
    一起删掉，等于在教下一个人把缺陷加回来。

    注释识别走 `strip_comment()`：字符串字面量里的 `//`（如 `sqlite://…`）不算
    注释，块注释（含跨行、嵌套）里的关键字也不算代码。两个方向各有负控/正控。
    """
    depth = 0
    for i, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        body, depth = strip_comment(line, depth)
        if body.strip():
            yield i, body


def probe_bl01(root: Path = ROOT) -> tuple[bool, str]:
    """BL-01：生产库不被可写打开、测试不指向仓库内生产库。

    测试目录用 rglob 覆盖子目录 —— `tests/common/` 这类共享 fixture 是同一类
    风险的常见藏身处，旧的 glob("*.rs") 只扫顶层会漏掉它。
    """
    rp_mcp = root / "crates" / "mcp-server" / "src" / "bin" / "rp-mcp.rs"
    tests_dir = root / "crates" / "mcp-server" / "tests"
    bad: list[str] = []
    if rp_mcp.is_file():
        for i, body in code_lines(rp_mcp):
            if "writable_file" in body:
                bad.append(f"rp-mcp.rs:{i} writable_file")
    if tests_dir.is_dir():
        for p in sorted(tests_dir.rglob("*.rs")):
            for i, body in code_lines(p):
                if "migrations/platform.db" in body:
                    bad.append(f"{p.relative_to(tests_dir)}:{i} 指向仓库内生产库")
    return (not bad, f"BL-01 生产库写路径已消除（残留 {len(bad)} 处：{bad}）")


def probe_bl21(root: Path = ROOT) -> tuple[bool, str]:
    """BL-21：契约锁文件存在且哈希与契约文件匹配。"""
    contract = root / "schemas" / "connector-hub" / "connector-contract-v1.json"
    lock = root / "schemas" / "connector-hub" / "connector-contract-v1.lock.json"
    if not contract.is_file():
        return (False, "BL-21 契约文件缺失，无法判定")
    if not lock.is_file():
        return (False, "BL-21 契约锁文件不存在（哈希字段无处安放）")
    try:
        lock_data = json.loads(lock.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        return (False, f"BL-21 锁文件不是合法 JSON：{exc}")
    hashes = {k: v for k, v in lock_data.items() if isinstance(v, str) and re.fullmatch(r"[0-9a-f]{64}", v)}
    if not hashes:
        return (False, "BL-21 锁文件无 64 位 sha256 字段")
    actual = hashlib.sha256(contract.read_bytes()).hexdigest()
    if actual not in hashes.values():
        return (False, "BL-21 契约文件哈希与锁文件不匹配（契约已改、锁未更新）")
    return (True, f"BL-21 契约锁哈希匹配（{len(hashes)} 个字段）")


def probe_bl25(root: Path = ROOT) -> tuple[bool, str]:
    """BL-25：不再评估锚文件存在，条目数 = 16，每条的「理由」「上游出处」非空。

    只数行数是不够的：16 行齐备但「理由」「上游出处」两列全空的锚文件与填满的
    锚文件对判据完全一样，而文档三处都宣称「两列非空」。这里按列序
    `对象 | 结论 | 理由 | 上游出处` 逐行校验第 3、4 列。
    """
    anchor = root / "docs" / "architecture-3.0" / "no-reevaluation-anchors.md"
    if not anchor.is_file():
        return (False, "BL-25 锚文件不存在（16 条不再评估项未登记）")
    rows = [ln for ln in anchor.read_text(encoding="utf-8").splitlines()
            if re.match(r"^\|\s*(?!对象|---)\S", ln)]
    rows = [r for r in rows if r.count("|") >= 5]
    empty: list[str] = []
    for r in rows:
        cells = [c.strip() for c in r.strip().strip("|").split("|")]
        # 列序：对象 | 结论 | 理由 | 上游出处
        if len(cells) < 4 or cells[2] == "" or cells[3] == "":
            empty.append(cells[0] if cells else "?")
    if empty:
        return (False, f"BL-25 锚条目 {len(rows)} 条，其中 {len(empty)} 条「理由」或"
                       f"「上游出处」为空：{empty[:5]}")
    return (len(rows) == 16, f"BL-25 锚条目数 = {len(rows)}（应为 16），两列非空")


# ---------------------------------------------------------------- 负控


def selftest(t: dict[str, str]) -> list[tuple[bool, str]]:
    """四条负控：故意破坏输入，对应判据必须变红。"""
    res: list[tuple[bool, str]] = []

    broken = dict(t)
    broken["backlog"] = t["backlog"].replace("### BL-07 ", "### BL-XX ", 1)
    red = not all(ok for ok, _ in check_a1(broken))
    res.append((red, "负控 1：抹掉一条主表条目 → a1 必须红"))

    broken = dict(t)
    broken["gate"] = re.sub(r"^\|\s*BL-13\s*\|.*$", "", t["gate"], count=1, flags=re.MULTILINE)
    red = not all(ok for ok, _ in check_a2(broken))
    res.append((red, "负控 2：抹掉一条门禁归属 → a2 必须红"))

    broken = dict(t)
    broken["cards"] = re.sub(r"\bBL-24\b", "BL-XX", t["cards"])
    red = not all(ok for ok, _ in check_a3(broken))
    res.append((red, "负控 3：抹掉一条开卡归属 → a3 必须红"))

    # 负控 4：归属列写成自相矛盾的自由文本。宽松子串判据会放行，精确白名单必须红。
    broken = dict(t)
    broken["gate"] = re.sub(r"^(\|\s*BL-02\s*\|[^|]*\|)\s*现有\s*\|", r"\1 现有但完全不可验 |",
                            t["gate"], count=1, flags=re.MULTILINE)
    mutated = broken["gate"] != t["gate"]
    red = mutated and not all(ok for ok, _ in check_a2(broken))
    res.append((red, "负控 4：归属写成「现有但完全不可验」→ a2 必须红（变异点须真被改到）"))

    return res


# ---------------------------------------------------------------- 运行时判据的负控
#
# `--probe` 的两条判据（BL-01 代码行计数、BL-25 两列非空）都改过实现：
# BL-01 原来把注释也算残留、且 glob 漏子目录；BL-25 原来只数行数、不看列内容。
# 这两处都属于「判据看起来在判、其实判不到」的假绿，光靠读代码看不出来，
# 必须在真目录树上构造输入证明它能红也能绿。这里用临时目录树复跑，不留产物。


def _mk_bl01_tree(tmp: Path, rp_lines: list[str], test_files: dict[str, list[str]]) -> Path:
    """在 tmp 下造一棵只有 BL-01 判据关心的路径的最小树。"""
    (tmp / "crates/mcp-server/src/bin").mkdir(parents=True)
    (tmp / "crates/mcp-server/tests").mkdir(parents=True)
    (tmp / "crates/mcp-server/src/bin/rp-mcp.rs").write_text(
        "\n".join(rp_lines) + "\n", encoding="utf-8")
    for name, lines in test_files.items():
        p = tmp / "crates/mcp-server/tests" / name
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return tmp


def _mk_bl25_tree(tmp: Path, rows: list[str]) -> Path:
    d = tmp / "docs/architecture-3.0"
    d.mkdir(parents=True)
    header = ["| 对象 | 结论 | 理由 | 上游出处 |", "|---|---|---|---|"]
    (d / "no-reevaluation-anchors.md").write_text(
        "\n".join(header + rows) + "\n", encoding="utf-8")
    return tmp


def probe_selftest() -> list[tuple[bool, str]]:
    """六条运行时负控 + 两条正控：判据必须能红、也必须能绿。"""
    import tempfile

    res: list[tuple[bool, str]] = []

    def bl01(rp_lines, test_files):
        with tempfile.TemporaryDirectory() as d:
            return probe_bl01(_mk_bl01_tree(Path(d), rp_lines, test_files))[0]

    def bl25(rows):
        with tempfile.TemporaryDirectory() as d:
            return probe_bl25(_mk_bl25_tree(Path(d), rows))[0]

    clean_rp = ["let pool = Pool::open(read_only_conn(&path))?;"]
    comment_rp = clean_rp + [
        "// 只在主库已存在时对账：`Pool::open(writable_file)` 对不存在的路径会建库"]
    clean_tests = {"run_tool_e2e.rs": ["let p = copy_path();"],
                   "subtask_dispatch.rs": ["let p = copy_path();"]}
    commented_tests = {k: v + ["// 曾经指向 migrations/platform.db，现已改副本"]
                       for k, v in clean_tests.items()}

    # 正控 A：代码全改、只留解释性注释 → 必须绿（旧实现这里是红）
    res.append((bl01(comment_rp, commented_tests),
                "探针正控 A：代码残留清零、仅保留解释性注释 → BL-01 必须绿（注释不计残留）"))

    # 负控 B：子目录 tests/common/mod.rs 塞一行 → 必须红，且路径带子目录
    sub = dict(clean_tests)
    sub["common/mod.rs"] = ['pub const P: &str = "migrations/platform.db";']
    with tempfile.TemporaryDirectory() as d:
        ok, msg = probe_bl01(_mk_bl01_tree(Path(d), comment_rp, sub))
    res.append((not ok and "common/mod.rs" in msg,
                f"探针负控 B：子目录 common/mod.rs 塞残留 → BL-01 必须红且点名子目录  实得 {msg}"))

    # 负控 C：顶层塞同样一行 → 必须红（确认不是只有 rglob 才红）
    top = dict(clean_tests)
    top["zz_probe.rs"] = ['pub const P: &str = "migrations/platform.db";']
    res.append((not bl01(comment_rp, top),
                "探针负控 C：顶层 zz_probe.rs 塞残留 → BL-01 必须红"))

    # 正控 D：行内注释里提到路径（代码在前）→ 必须绿
    inline = dict(clean_tests)
    inline["zz_probe.rs"] = ['let p = copy_path(); // 不要用 migrations/platform.db']
    res.append((bl01(comment_rp, inline),
                "探针正控 D：行内注释提到路径 → BL-01 必须绿（`//` 之后不计）"))

    filled = [f"| obj-{i:02d} | 不替换 | 换它断校验链 | F2 §5 |" for i in range(1, 17)]

    # 负控 E：16 行齐备但两列全空 → 必须红（旧实现是绿）
    empty_cols = [f"| obj-{i:02d} | 不替换 |  |  |" for i in range(1, 17)]
    res.append((not bl25(empty_cols),
                "探针负控 E：16 行齐备但「理由」「上游出处」全空 → BL-25 必须红（旧实现假绿）"))

    # 正控 F：16 行两列填满 → 必须绿
    res.append((bl25(filled),
                "探针正控 F：16 行两列填满 → BL-25 必须绿"))

    # 负控 G：只有 15 行 → 必须红（条目数）
    res.append((not bl25(filled[:15]),
                "探针负控 G：只有 15 行 → BL-25 必须红（条目数不足）"))

    # 负控 H：只有一行缺「上游出处」→ 必须红（只缺一列也要抓）
    one_missing = ["| obj-01 | 不替换 | 有理由 |  |"] + filled[1:]
    res.append((not bl25(one_missing),
                "探针负控 H：仅一行缺「上游出处」→ BL-25 必须红（只缺一列也要抓）"))

    # 负控 I：同一条生产库路径藏在字符串字面量的 URL 里 → 必须红
    # （v3 的 split("//") 实现会把它整行当注释丢掉，实测判绿）
    url_form = dict(clean_tests)
    url_form["zz_probe.rs"] = ['let u = "sqlite://./migrations/platform.db";']
    res.append((not bl01(comment_rp, url_form),
                "探针负控 I：`sqlite://./migrations/platform.db` 写在字符串字面量里 → BL-01 必须红（`//` 在字面量内不算注释）"))

    # 正控 J：生命周期 `'a` 不是字符字面量，后面的 `//` 仍是注释 → 必须绿
    lifetime = dict(clean_tests)
    lifetime["zz_probe.rs"] = ["fn f<'a>(x: &'a str) -> &'a str { x } // migrations/platform.db"]
    res.append((bl01(comment_rp, lifetime),
                "探针正控 J：生命周期 `'a` 不误吞后续注释 → BL-01 必须绿（`//` 在字面量外仍是注释）"))

    # 正控 K：单行块注释里的路径 → 必须绿（否则实施者被迫删解释）
    block1 = dict(clean_tests)
    block1["zz_probe.rs"] = ["/* 这里曾用 migrations/platform.db，已弃 */ let x = 1;"]
    res.append((bl01(comment_rp, block1),
                "探针正控 K：单行 `/* … */` 块注释里的路径 → BL-01 必须绿（块注释不算代码）"))

    # 正控 L：跨行块注释（含嵌套）里的路径 → 必须绿
    block2 = dict(clean_tests)
    block2["zz_probe.rs"] = [
        "/* 外层",
        "   /* 内层 */ 仍然在注释里：migrations/platform.db",
        "*/",
        "let x = 1;",
    ]
    res.append((bl01(comment_rp, block2),
                "探针正控 L：跨行且嵌套的块注释里的路径 → BL-01 必须绿（块注释可嵌套）"))

    # 负控 M：块注释结束后同一行的真代码 → 必须红（不能把整行都当注释放过）
    block3 = dict(clean_tests)
    block3["zz_probe.rs"] = ["/* c */ repo_root().join(\"migrations/platform.db\")"]
    res.append((not bl01(comment_rp, block3),
                "探针负控 M：块注释之后的同行真代码 → BL-01 必须红（块注释只吃自己那一段）"))

    return res


def main() -> int:
    ap = argparse.ArgumentParser(description="F5 清单判据")
    g = ap.add_mutually_exclusive_group()
    g.add_argument("--all", action="store_true", help="全部登记完整性判据（默认）")
    g.add_argument("--item", metavar="BL-NN", help="单条登记完整性")
    g.add_argument("--probe", action="store_true", help="三条运行时判据（当前应 RED）")
    g.add_argument("--probe-selftest", action="store_true",
                   help="运行时判据的负控/正控（临时树构造，6 负控 + 2 正控）")
    g.add_argument("--selftest", action="store_true", help="四条登记侧负控，必须全红")
    ap.add_argument("--json", action="store_true", help="机器可读输出")
    args = ap.parse_args()

    try:
        t = {
            "backlog": read(BACKLOG),
            "coverage": read(COVERAGE),
            "gate": read(GATE),
            "cards": read(CARDS),
        }
    except FileNotFoundError as exc:
        print(f"MISSING {exc}", file=sys.stderr)
        return 2

    results: list[tuple[bool, str]] = []

    if args.selftest:
        results = selftest(t)
    elif args.probe_selftest:
        results = probe_selftest()
    elif args.probe:
        results = [probe_bl01(), probe_bl21(), probe_bl25()]
    elif args.item:
        bl = args.item.upper()
        if bl not in EXPECTED_BL:
            print(f"UNKNOWN ITEM {bl}", file=sys.stderr)
            return 2
        crit = parse_criteria(t["backlog"])
        gate = parse_gate_rows(t["gate"])
        cards = bl_ids_in(t["cards"])
        results = [
            (bl in parse_backlog_ids(t["backlog"]), f"{bl} 在主表里"),
            (bl in parse_coverage_backrefs(t["coverage"]), f"{bl} 有上游回指"),
            ("`" in crit.get(bl, ""), f"{bl} 判据含可执行命令"),
            (bl in gate, f"{bl} 有门禁归属"),
            (bl in cards, f"{bl} 有开卡归属"),
        ]
    else:
        results = check_a1(t) + check_a2(t) + check_a3(t)

    failed = [msg for ok, msg in results if not ok]
    if args.json:
        print(json.dumps({
            "ok": not failed,
            "total": len(results),
            "passed": len(results) - len(failed),
            "checks": [{"ok": ok, "msg": msg} for ok, msg in results],
        }, ensure_ascii=False, indent=2))
    else:
        for ok, msg in results:
            print(f"{'PASS' if ok else 'FAIL'}  {msg}")
        print(f"\n{len(results) - len(failed)}/{len(results)} passed")

    return 0 if not failed else 1


if __name__ == "__main__":
    sys.exit(main())
