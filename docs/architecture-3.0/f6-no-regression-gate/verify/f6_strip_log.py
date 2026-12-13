#!/usr/bin/env python3
"""把 `cargo test` 原始日志剥离成可入库的证据文件。

    python3 f6_strip_log.py <原始日志> <输出证据> [--label E]

## 为什么要剥离

`cargo test --offline --workspace` 一次跑 1373 行 / 189 KB，其中 1254 行是逐用例
的 `test <name> ... ok`。这些行判据一个字都不读（判据只读 `test result:` 汇总、
`failures:` 段、失败 target 两种形态、以及 L0 标记段）。整份入库会让 diff 变得
无法评审。

## 剥离必须可复跑，且不能改变判定

这是本脚本存在的唯一理由。剥离器自己写错时最危险的形态是「证据看着绿、其实判据
读不到东西」，所以：

1. 剥离后必须用 `f6_baseline_compare.py` 复跑一遍，五层结论逐层相同。
2. 脚本自带 `--verify` 模式：对同一份原始日志同时跑「原始」与「剥离后」两条判定
   路径，逐层比对，不同即 exit 1。

## 踩过的坑（缩进敏感）

`failures:` 段里的失败用例名是 4 空格缩进的：

```
failures:
    native_rust_tool_outside_channel_table_dispatched_directly
```

如果先把行 `strip()` 再匹配 `^    (\\S+)$`，这条规则**永远不命中**，失败用例集合
被静默清空 —— 而 `failed_surface` 仍然 PASS（因为两边都空）。判据看起来是绿的，
证据却是假的。所以缩进敏感的规则必须用**原行**匹配（`KEEP_RAW`），其余才用
`strip()` 后匹配（`KEEP_STRIPPED`）。
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
COMPARE = HERE / "f6_baseline_compare.py"

# ── 缩进敏感：必须用原行匹配 ────────────────────────────────────────────────
KEEP_RAW = [
    # failures: 段里 4 空格缩进的失败用例名
    re.compile(r"^ {4}\S+$"),
]

# ── 其余：strip() 后匹配 ────────────────────────────────────────────────────
KEEP_STRIPPED = [
    # L0 标记段与三个字段
    re.compile(r"^===\s*L0\s+(?:before|after)\b.*===$"),
    re.compile(r"^HEAD=[0-9a-f]{7,40}$"),
    re.compile(r"^STATUS_SHA=[0-9a-f]{64}$"),
    re.compile(r"^STATUS_LINES=\d+$"),
    re.compile(r"^CMD=.+$"),
    # 判据读的汇总行（成功与失败两种）
    re.compile(r"^test result: (?:ok|FAILED)\."),
    # 失败 target 的两种形态
    re.compile(r"^error: test failed, to rerun pass `-p \S+ --test \S+`$"),
    re.compile(r"^`-p \S+ --test \S+`$"),
    # failures: 段头（判据按段头切分，缺了段头缩进行会被忽略）
    re.compile(r"^failures:$"),
    # 执行结论
    re.compile(r"^CARGO_EXIT=\d+$"),
    re.compile(r"^CARGO_RC=\d+$"),
]

HEADER = """\
# F6 基线证据 · run{label}（剥离版：仅保留判据读取的行）
# 源 {src}：{src_lines} 行 → 保留 {kept_lines} 行，丢弃 {dropped} 行逐用例 ok 输出
# 保留白名单：L0 标记段 / HEAD / STATUS_SHA / STATUS_LINES / CMD / test result 汇总 /
#             cargo 失败 target 两种形态 / failures 段（含 4 空格缩进的用例名）/ CARGO_EXIT
# 复跑：python3 docs/architecture-3.0/f6-no-regression-gate/verify/f6_baseline_compare.py <两个证据文件>
# 本文件由 verify/f6_strip_log.py 生成，勿手改。
"""


def keep(line: str) -> bool:
    if any(p.match(line) for p in KEEP_RAW):
        return True
    stripped = line.strip()
    return any(p.match(stripped) for p in KEEP_STRIPPED)


def strip(src: Path, label: str) -> tuple[str, int, int]:
    lines = src.read_text(encoding="utf-8", errors="replace").splitlines()
    kept = [ln for ln in lines if keep(ln)]
    header = HEADER.format(
        label=label,
        src=src,
        src_lines=len(lines),
        kept_lines=len(kept),
        dropped=len(lines) - len(kept),
    )
    return header + "\n".join(kept) + "\n", len(lines), len(kept)


def verdict(a: Path, b: Path) -> dict[str, tuple[bool | None, str]]:
    """跑一次 compare，抽出五层的 (ok, detail)。

    **detail 必须一起取**：只比 ok 布尔会漏掉一类静默失真 —— 剥离器把两边
    的同一份证据都丢掉时，两侧 `failed_cases` 都变空，`failed_surface` 两边
    都 PASS，只比布尔就报 OK。实测过：统一 `strip()` 后 `失败用例 [] vs []`，
    布尔全绿而证据已空。detail 里带着具体的用例名，能当场看出来。
    """
    proc = subprocess.run(
        [sys.executable, str(COMPARE), str(a), str(b)],
        capture_output=True,
        text=True,
    )
    out: dict[str, tuple[bool | None, str]] = {}
    for line in proc.stdout.splitlines():
        m = re.match(r"^(PASS|FAIL|SKIP)\s+(\S+)\s{2,}(.*)$", line)
        if m:
            mark, layer, detail = m.group(1), m.group(2), m.group(3)
            ok = True if mark == "PASS" else (None if mark == "SKIP" else False)
            out[layer] = (ok, detail.strip())
    return out


def verify_pair(a: Path, b: Path) -> int:
    """剥离前后判定必须逐层相同 —— 否则剥离器在丢证据。"""
    import tempfile

    with tempfile.TemporaryDirectory() as td:
        sa, sb = Path(td) / "a.log", Path(td) / "b.log"
        ta, _, ka = strip(a, "A")
        tb, _, kb = strip(b, "B")
        sa.write_text(ta, encoding="utf-8")
        sb.write_text(tb, encoding="utf-8")

        raw = verdict(a, b)
        cut = verdict(sa, sb)

    layers = ["L0_worktree", "L1_structure", "L2_multiset", "L3_sequence", "failed_surface"]
    bad = 0
    print(f"原始  {a.name} / {b.name}")
    print(f"剥离  保留 {ka} / {kb} 行\n")

    def fmt(v: bool | None) -> str:
        return "SKIP" if v is None else ("PASS" if v else "FAIL")

    for layer in layers:
        r, c = raw.get(layer), cut.get(layer)
        if r is None or c is None:
            print(f"DIFF  {layer:16s} 缺失（原始={r}，剥离后={c}）")
            bad += 1
            continue
        ok_same = r[0] == c[0]
        # detail 逐字相同：判据在两层读到的证据必须一模一样。
        # 只比布尔会放过「两边都丢同一份证据」的静默失真。
        detail_same = r[1] == c[1]
        if not (ok_same and detail_same):
            bad += 1
            print(f"DIFF  {layer:16s} 原始={fmt(r[0])}  剥离后={fmt(c[0])}")
            if not detail_same:
                print(f"        原始 detail: {r[1]}")
                print(f"        剥离 detail: {c[1]}")
        else:
            print(f"OK    {layer:16s} 原始={fmt(r[0])}  剥离后={fmt(c[0])}（detail 逐字相同）")
    print()
    if bad:
        print(f"== 剥离改变了 {bad} 层的判定或证据 → 剥离器在丢证据，必须修 ==")
        return 1
    print("== 剥离前后五层判定与证据逐层相同 ==")
    return 0


def main() -> int:
    argv = [a for a in sys.argv[1:] if not a.startswith("--")]
    label = "X"
    do_verify = "--verify" in sys.argv
    for a in sys.argv[1:]:
        if a.startswith("--label="):
            label = a.split("=", 1)[1]

    if do_verify and len(argv) == 2:
        return verify_pair(Path(argv[0]), Path(argv[1]))

    if len(argv) == 2:
        src, dst = Path(argv[0]), Path(argv[1])
        text, n_src, n_kept = strip(src, label)
        dst.parent.mkdir(parents=True, exist_ok=True)
        dst.write_text(text, encoding="utf-8")
        print(f"{src} → {dst}")
        print(f"  {n_src} 行 → {n_kept} 行（丢弃 {n_src - n_kept}）")
        return 0

    print(__doc__)
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
