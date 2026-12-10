#!/usr/bin/env python3
"""RIP 文档结构规范（IA 十四条）判据脚本。

来源：`docs/RIP-DOC-IA-SPEC.md` 第四节的十四条判据 + 6.2 节参考实现。
本文件是那份内联脚本的落库版本，判据编号（C1..C14）与规范第四节逐条对应，
改判据必须同时改规范第四节与本文件，两处编号不一致视为规范缺陷（§6.4）。

两种调用面，语义不同，不能混用：

1. 人读面（与 6.2 节原脚本完全一致）：
       python3 scripts/rip_doc_ia_check.py docs/RIP-DOC-IA-SPEC.md
   逐条打印 PASS/FAIL，退出码 = 不通过条数。

2. 机器面（`scripts/verify_gates.py` 门禁⑤ 使用）：
       python3 scripts/rip_doc_ia_check.py --json --file <绝对路径> [--file ...]
   输出 {"results": [{"file", "criteria": [{"id", "pass", "evidence"}]}]}，
   退出码同样是不通过条数。

只读：不改被检文档，不写任何文件。
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

VAGUE = ["大约", "若干", "可能有", "差不多", "应该是", "数十"]
TERMS = [
    "ERI", "RTIS", "ToolRun", "Evidence", "Artifact", "Trace",
    "Context Broker", "门禁", "收口", "对账", "落盘", "回填", "PB-", "WSW",
]
BATCH = re.compile(r"\b(?:WSW|DI|RT|MA|PHASE|PB|P)-?\d+(?:[/-]\d+)?\b")

FENCE = chr(96) * 3

# 判据编号顺序即规范第四节顺序，供 --json 面稳定输出。
CRITERIA_ORDER = [
    "C1 first triple", "C2 H1=1", "C3 depth<=3", "C4 cell<=120", "C5 cols<=6",
    "C6 terms explained", "C7 no vague", "C8 batch codes", "C9 no dash",
    "C10 line<=200", "C11 path:line>=bare", "C12 gap section",
    "C13 no placeholder", "C14 meta in head",
]

# 人读标签。verify_gates.py 门禁⑤ 从 JSON 里取 criterion/name 两个键做定位文案，
# 键名与它对齐，缺一个就会打成 None。
CRITERIA_NAME = {
    "C1 first triple": "首屏三要素",
    "C2 H1=1": "唯一 H1",
    "C3 depth<=3": "标题层级上限",
    "C4 cell<=120": "表格单元格长度",
    "C5 cols<=6": "表格列数",
    "C6 terms explained": "术语首次出现须解释",
    "C7 no vague": "无模糊词",
    "C8 batch codes": "批次代号须说明",
    "C9 no dash": "无破折号",
    "C10 line<=200": "行长度上限",
    "C11 path:line>=bare": "引用须带行号",
    "C12 gap section": "须有缺口章节",
    "C13 no placeholder": "无占位符",
    "C14 meta in head": "元信息表在首屏",
}


def strip_code(text: str) -> str:
    """去掉围栏代码块，行内代码替换成 CODE，避免把示例当正文判。"""
    out, fence = [], False
    for ln in text.splitlines():
        s = ln.lstrip()
        if s.startswith(FENCE) or s.startswith("~~~"):
            fence = not fence
            continue
        if fence:
            continue
        out.append(re.sub(chr(96) + "[^" + chr(96) + "]*" + chr(96), "CODE", ln))
    return "\n".join(out)


def check(path: str) -> tuple[dict[str, bool], list[str], dict[str, list[str]]]:
    """返回 (判据结果, 未解释术语, 每条判据的证据行)。"""
    raw = open(path, encoding="utf-8").read()
    text = strip_code(raw)
    lines = text.splitlines()
    r: dict[str, bool] = {}
    ev: dict[str, list[str]] = {}

    heads = [(len(m.group(1)), ln) for ln in lines
             for m in [re.match(r"^(#{1,6}) ", ln)] if m]
    h1 = [ln for d, ln in heads if d == 1]
    r["C2 H1=1"] = len(h1) == 1
    ev["C2 H1=1"] = [f"H1 数量={len(h1)}"] + [f"  {h}" for h in h1[:3]]

    max_depth = max([d for d, _ in heads] or [0])
    r["C3 depth<=3"] = max_depth <= 3
    ev["C3 depth<=3"] = [f"最大标题层级={max_depth}（上限 3）"]

    rows = [ln for ln in lines if ln.startswith("|")]
    cells = [c.strip() for ln in rows for c in ln.strip().strip("|").split("|")]
    cells = [c for c in cells if c and not set(c) <= set("-: ")]
    widest = max([len(c) for c in cells] or [0])
    r["C4 cell<=120"] = widest <= 120
    ev["C4 cell<=120"] = [f"最长单元格={widest} 字符"]
    if widest > 120:
        ev["C4 cell<=120"].append(
            "  超限示例：" + next(c[:60] + "…" for c in cells if len(c) == widest))

    cols = max([ln.strip().strip("|").count("|") + 1 for ln in rows] or [0])
    r["C5 cols<=6"] = cols <= 6
    ev["C5 cols<=6"] = [f"表格最多列数={cols}（上限 6）"]

    # 禁词清单本身会把词写出来，逐行判定时跳过「检索 + 词表」的定义行
    prose = "\n".join(l for l in lines if "检索" not in l)
    hits = [w for w in VAGUE if w in prose]
    r["C7 no vague"] = not hits
    ev["C7 no vague"] = [f"模糊词命中={hits or '无'}"]

    m = BATCH.search(text)
    r["C8 batch codes"] = (m is None) or ("批次代号" in text)
    ev["C8 batch codes"] = [f"首个批次代号样式={m.group(0) if m else '无'}",
                            "（出现批次代号时正文须有「批次代号」说明行）"]

    dash = re.search(r"[\u2013\u2014]", text)
    r["C9 no dash"] = dash is None
    ev["C9 no dash"] = ["命中破折号" if dash else "无破折号"]

    longest = max([len(x) for x in lines] or [0])
    r["C10 line<=200"] = longest <= 200
    ev["C10 line<=200"] = [f"最长行={longest} 字符（上限 200）"]

    refs = re.findall(r"[\w./-]+\.(?:rs|py|ts|tsx|md):\d+", raw)
    bare = re.findall(r"(?<![:/\w-])[\w-]+\.(?:rs|py|ts|tsx)\b", text)
    r["C11 path:line>=bare"] = bool(refs) and len(refs) >= len(bare)
    ev["C11 path:line>=bare"] = [f"带行号引用={len(refs)}，裸文件名={len(bare)}"]

    gap = re.search(r"^#{2,3} .*(已知缺口|已知限制|未完成|待核实)", text, re.M)
    r["C12 gap section"] = bool(gap)
    ev["C12 gap section"] = [gap.group(0).strip() if gap else "缺「已知缺口/待核实」章节"]

    ph = re.search(r"TODO|TBD|待补充", text)
    r["C13 no placeholder"] = ph is None
    ev["C13 no placeholder"] = [f"占位符命中={ph.group(0) if ph else '无'}"]

    meta = re.search(r"^\|\s*(状态|日期|适用版本|相关)\s*\|",
                     "\n".join(lines[:45]), re.M)
    r["C14 meta in head"] = bool(meta)
    ev["C14 meta in head"] = [meta.group(0).strip() if meta else "前 45 行内无元信息表"]

    head = text[:2000]
    r["C1 first triple"] = ("这是什么" in head) and ("不做什么" in head)
    ev["C1 first triple"] = [
        f"首屏有「这是什么」={'这是什么' in head}",
        f"首屏有「不做什么」={'不做什么' in head}",
    ]

    miss = [t for t in TERMS if t in text
            and not re.search(re.escape(t) + r"[^|\n]{0,40}[（(]", text)]
    r["C6 terms explained"] = not miss
    ev["C6 terms explained"] = [f"首次出现未加括号解释={miss or '无'}"]

    return r, miss, ev


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="RIP 文档结构规范（IA 十四条）判据")
    ap.add_argument("paths", nargs="*", help="人读面：待检文件（可多个）")
    ap.add_argument("--file", "-f", action="append", default=[],
                    help="机器面：待检文件（可重复；-f 为同义短选项）")
    ap.add_argument("--json", action="store_true", help="机器面：输出 JSON")
    ap.add_argument("--quiet", "-q", action="store_true",
                    help="只打印不通过的判据（退出码语义不变）")
    args = ap.parse_args(argv)

    targets = list(args.file or args.paths)
    if not targets:
        print("用法：rip_doc_ia_check.py <文件...> | --json --file <文件> [--file ...]",
              file=sys.stderr)
        return 2

    bad = 0
    results = []
    for p in targets:
        if not Path(p).exists():
            print(f"{p}: 文件不存在", file=sys.stderr)
            return 2
        res, miss, ev = check(p)
        failed = [k for k, ok in res.items() if not ok]
        bad += len(failed)
        results.append({
            "file": p,
            "criteria": [
                {
                    "id": k,
                    "criterion": k,
                    "name": CRITERIA_NAME.get(k, ""),
                    "pass": res[k],
                    "evidence": ev.get(k, []),
                }
                for k in CRITERIA_ORDER if k in res
            ],
        })
        if not args.json:
            for k in CRITERIA_ORDER:
                if k in res and not (args.quiet and res[k]):
                    print("%s  %-22s %s" % (p, k, "PASS" if res[k] else "FAIL"))
            if miss:
                print("%s  未解释术语: %s" % (p, ",".join(miss)))
            if failed:
                for k in failed:
                    for line in ev.get(k, []):
                        print("%s    %s: %s" % (p, k, line))

    if args.json:
        print(json.dumps({"results": results}, ensure_ascii=False, indent=2))
    return bad


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
