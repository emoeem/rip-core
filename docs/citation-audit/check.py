#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""四份交付文档 path:line 引用的存在性核验器。

只做弱判定：目标文件是否存在、行号是否越界、被引行是否为空行。
不核语义是否对得上（那是人工复核的事，见报告「口径与边界」一节）。

用法：
    python3 docs/citation-audit/check.py                  # 全量，人读输出
    python3 docs/citation-audit/check.py --json           # 机器读输出
    python3 docs/citation-audit/check.py --only OVERVIEW  # 只扫一份
    python3 docs/citation-audit/check.py --quiet          # 只打统计表
    python3 docs/citation-audit/check.py --verbose-bind   # 额外打印短引用的绑定距离

退出码：0 = 全部命中；1 = 存在失效项（可直接当 CI 判据）；2 = 用法错误。
"""

import argparse
import hashlib
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

TARGETS = [
    "docs/RIP-OVERVIEW.md",
    "docs/RIP-STATUS-LEDGER.md",
    "docs/RIP-CORE-EXTRACTION.md",
    "docs/RIP-MODULARIZATION.md",
]

EXT = r"(?:md|rs|toml|json|py|sh|sql|ya?ml|tsx?|js)"

# 显式引用：路径 + 冒号 + 行号（可带区间）。
# 冒号两侧允许出现反引号/单双引号——原文里存在 `docs/x.md`:19` 这种把反引号写到冒号前的写法。
CITE_RE = re.compile(
    r"(?P<path>[A-Za-z0-9_][A-Za-z0-9_./-]*\." + EXT + r")"
    r"[\"'`]?\s*:\s*(?P<l1>[0-9]+)(?:\s*[-\u2013]\s*(?P<l2>[0-9]+))?"
)

# 只给路径不给行号：用于给后续 `:NNN` 提供指代锚点（如 `ingest.rs` 后面跟 `:71`）。
BARE_RE = re.compile(r"(?P<path>[A-Za-z0-9_][A-Za-z0-9_./-]*\." + EXT + r")")

# 省略文件名的相邻引用：`:133` / `:15-26`。
SHORT_RE = re.compile(r"(?<![A-Za-z0-9_./-]):(?P<l1>[0-9]+)(?:\s*[-\u2013]\s*(?P<l2>[0-9]+))?(?![0-9])")

FENCE_RE = re.compile(r"^\s*(```|~~~)")

# 函数符号索引：`名字`（`:NNN`）这种写法里，名字本身往往就是答案。
# 只扫 crates/ 下的 .rs，取 fn 定义行；全仓唯一才算数，避免同名函数误导。
SYMBOL_FN_RE = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)")
# 短引用前面紧邻的反引号标识符，形如 `vector_search`（`:160`）或 `foo`（:160）
SYMBOL_BEFORE_RE = re.compile(r"`([A-Za-z_][A-Za-z0-9_]*)`\s*[（(]\s*`?\s*$")


def build_symbol_index():
    idx = {}
    for root, dirs, fs in os.walk(os.path.join(ROOT, "crates")):
        dirs[:] = [d for d in dirs if d not in ("target", ".git")]
        for f in fs:
            if not f.endswith(".rs"):
                continue
            p = os.path.join(root, f)
            try:
                ls = read_lines(p)
            except OSError:
                continue
            for i, ln in enumerate(ls, 1):
                m = SYMBOL_FN_RE.match(ln)
                if m:
                    idx.setdefault(m.group(1), []).append(
                        (os.path.relpath(p, ROOT).replace(os.sep, "/"), i))
    return idx


SYMBOLS = None


# 人工消歧表：省略目录的 basename 在全仓有多个同名文件时，工具无法唯一确定。
# 这 3 条是逐条打开候选文件、按被引行内容与上下文对上的，不是猜的——
# 每条都记录了「为什么是它」。键为 (源文档, 源行号, 原文写法)，值为 (真实路径, 依据)。
MANUAL_RESOLUTIONS = {
    ("docs/RIP-STATUS-LEDGER.md", 112, "evaluator.rs"): (
        "crates/research-engine/src/capabilities/evaluator.rs",
        "该行 401 是 `unassessed.push(UnassessedDimension::Reproducibility);`，与原文所称"
        "「缺 claim 级 ground truth」的评估维度缺口一致；另一候选 verification-engine/src/evaluator.rs"
        " 仅 379 行，第 401 行不存在，可直接排除",
    ),
    ("docs/RIP-CORE-EXTRACTION.md", 226, "policy.rs"): (
        "crates/context-broker/src/policy.rs",
        "该行 105 是 `pub fn default_shares() -> Self`，与原文「`default_shares` 给的通用配比」逐字对上；"
        "全仓 7 个 policy.rs 中只有它含该函数",
    ),
    ("docs/RIP-CORE-EXTRACTION.md", 265, "lib.rs"): (
        "crates/plugin-runtime/src/lib.rs",
        "该行 248 是 `pub fn transition_allowed(action: LifecycleAction, from: PluginState) -> Option<PluginState>`，"
        "与原文「`transition_allowed(action, from)` 纯函数跃迁表」逐字对上",
    ),
}


# 小节标题：短引用的指代不跨小节。否则上一小节点名的文件会污染下一小节的 `:NNN`。
HEADING_RE = re.compile(r"^\s{0,3}#{1,6}\s")
LISTITEM_RE = re.compile(r"^\s*(?:[-*+]|\d+\.)\s")

# 短引用回看窗口（行）。表格里的 `:15` 距离表头较远，给宽一点，同时记录绑定距离供审计。
LOOKBACK = 80


class Files(object):
    """路径解析 + 行缓存。整个仓库只走一次 os.walk。"""

    SKIP = (".git", "target", "node_modules", ".venv", "__pycache__")

    def __init__(self, root):
        self.root = root
        self.by_base = {}
        self._walk()

    def _walk(self):
        for dirpath, dirnames, filenames in os.walk(self.root):
            dirnames[:] = [d for d in dirnames if d not in self.SKIP]
            for fn in filenames:
                rel = os.path.relpath(os.path.join(dirpath, fn), self.root)
                self.by_base.setdefault(fn, []).append(rel)

    def resolve(self, raw, hint_dir=None):
        """返回 (相对路径 或 None, 解析方式)。hint_dir 用于消解同名歧义。"""
        p = raw.strip().lstrip("./")
        if os.path.isfile(os.path.join(self.root, p)):
            return p, "exact"

        base = os.path.basename(p)
        hits = self.by_base.get(base, [])
        # basename 唯一只在"文档本来就没写目录"时才可信；写了目录却不匹配，
        # 说明那个目录下的文件已经不在，不能拿别处的同名文件顶上。
        if len(hits) == 1 and ("/" not in p or hits[0].endswith(p)):
            return hits[0], "basename-unique"
        if not hits:
            return None, "not-found"

        # 后缀唯一：文档常省略 `crates/` 前缀（如 `search-engine/src/neutral.rs`）。
        suffix = [h for h in hits if h.endswith(p)]
        if len(suffix) == 1:
            return suffix[0], "suffix-unique"

        # 带目录的路径走到这里还没后缀命中，就是真的不存在：绝不能拿别的 crate 里的
        # 同名文件顶上。（真实踩过：`crates/intel-db/src/embed_worker.rs` 目录已不存在，
        # 若按 basename 回退会"命中" knowledge-orchestrator 里的同名文件，把真失效洗成假命中。）
        if "/" in p:
            others = [h for h in hits if not h.startswith("vendor/") and base in h]
            return None, ("dir-gone(%d: %s)" % (len(others), ", ".join(others[:3]))
                          if others else "not-found")

        # 消歧一：同一小节里上一处已解析出的目录（同节内通常都在同一 crate）。
        if hint_dir:
            same = [h for h in hits if os.path.dirname(h) == hint_dir]
            if len(same) == 1:
                return same[0], "hint-dir"
        # 消歧二：排除 vendor/ —— 交付文档引用的是本项目代码，不是第三方依赖源码。
        nonvendor = [h for h in hits if not h.startswith("vendor/")]
        if len(nonvendor) == 1:
            return nonvendor[0], "non-vendor"
        return None, "ambiguous(%d)" % len(hits)


def read_lines(path):
    with open(path, "r", encoding="utf-8", errors="replace") as fh:
        return fh.read().split("\n")


def sha8(path):
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 16), b""):
            h.update(chunk)
    return h.hexdigest()[:8]


def count_lines(lines):
    n = len(lines)
    if n and lines[-1] == "":
        n -= 1
    return n


def scan_doc(doc_rel, files, line_cache, verbose_bind=False):
    lines = read_lines(os.path.join(ROOT, doc_rel))

    in_fence = [False] * len(lines)
    fenced = False
    for i, ln in enumerate(lines):
        if FENCE_RE.match(ln):
            in_fence[i] = True
            fenced = not fenced
        else:
            in_fence[i] = fenced

    records, excluded = [], []

    # 短引用的锚点候选集：同一小节内、本人之前出现过的所有路径，最近的排在前面。
    # 只认最近一处会误判——同一节里常先点名 A 文件，几行后换成 B 文件再给 `:NNN`。
    candidates = []   # [(line, raw_path, hint_dir)]

    for i, ln in enumerate(lines, 1):
        if in_fence[i - 1]:
            if CITE_RE.search(ln) or SHORT_RE.search(ln):
                excluded.append({"src": doc_rel, "srcLine": i, "reason": "code-fence",
                                 "snippet": ln.strip()[:90]})
            continue

        # 跨小节清空候选集：上一节点名的文件不该污染下一节的 `:NNN`。
        # 同一小节里的表格（表头点名文件、若干行后才给 `:15`）仍能绑定。
        if HEADING_RE.match(ln):
            candidates = []

        # 掩掉已消费的显式引用，避免短引用正则重复命中同一段
        consumed = []

        for m in CITE_RE.finditer(ln):
            raw = m.group("path")
            l1 = int(m.group("l1"))
            l2 = int(m.group("l2")) if m.group("l2") else None
            rec = judge(doc_rel, i, raw, l1, l2, files, line_cache, "explicit",
                        hint=candidates[-1][2] if candidates else None, bind_dist=0)
            records.append(rec)
            consumed.append((m.start(), m.end()))
            r, how = files.resolve(raw, candidates[-1][2] if candidates else None)
            hint_dir = os.path.dirname(r) if r and how in ("exact", "suffix-unique") else None
            candidates.append((i, raw, hint_dir))

        masked = list(ln)
        for s_, e_ in consumed:
            for k in range(s_, e_):
                masked[k] = " "
        masked = "".join(masked)

        # 只给路径不给行号的行（如 `ingest.rs` 后面跟 `:71`）：也要把它加进候选集。
        for m in BARE_RE.finditer(masked):
            raw = m.group("path")
            if any(c[1] == raw and c[0] == i for c in candidates):
                continue
            r, how = files.resolve(raw, candidates[-1][2] if candidates else None)
            hint_dir = os.path.dirname(r) if r and how in ("exact", "suffix-unique") else None
            candidates.append((i, raw, hint_dir))

        for m in SHORT_RE.finditer(masked):
            l1 = int(m.group("l1"))
            l2 = int(m.group("l2")) if m.group("l2") else None
            if not candidates:
                excluded.append({"src": doc_rel, "srcLine": i, "reason": "unbound-shorthand",
                                 "snippet": ln.strip()[:90]})
                continue
            # 从最近往前试，取第一个能让行号成立的候选；都不成立就按最近的那个报告失效。
            chosen, probe = None, None
            for cline, craw, chint in reversed(candidates):
                cand = judge(doc_rel, i, craw, l1, l2, files, line_cache, "shorthand",
                             hint=chint, bind_dist=i - cline)
                cand["triedAnchors"] = cand.get("triedAnchors", 0) + 1
                if cand["verdict"] == "hit":
                    chosen = cand
                    break
                if probe is None:
                    probe = cand
            # 符号线索优先：`vector_search`（`:160`）这种写法里，符号名就是答案，
            # 比"同小节里上一个被点名的文件"可靠得多。
            sym_hit = None
            mm = SYMBOL_BEFORE_RE.search(masked[:m.start()])
            if mm and SYMBOLS:
                defs = SYMBOLS.get(mm.group(1)) or []
                if len(defs) == 1 and defs[0][1] == l1:
                    cand = judge(doc_rel, i, defs[0][0], l1, l2, files, line_cache,
                                 "shorthand", bind_dist=i - (candidates[-1][0] if candidates else i))
                    if cand["verdict"] == "hit":
                        cand["symbolBasis"] = "%s 唯一定义在第 %d 行" % (mm.group(1), l1)
                        sym_hit = cand
            rec = sym_hit or chosen or probe
            # 绑定置信度按「距离」判，而不是按「本节提到过几个文件」判：
            # 同一行或相邻行的 `:NNN` 几乎必然指刚才那个文件（高）；
            # 隔了十几行还在同一小节里，就要人工确认（中）；
            # 若最近的锚点判失败、只有更远的能命中，说明很可能取错了对象（低）。
            skipped = chosen is not None and rec["bindDist"] > (probe["bindDist"] if probe else 1e9)
            if sym_hit is not None:
                skipped = False
            near = min((c[0] for c in candidates), key=lambda c: abs(i - c))
            # 「本节只点过一个文件」——不管隔多远，` :NNN` 只可能指它，不存在选错对象的可能。
            distinct = set()
            for _cl, _cr, _ch in candidates:
                _r, _ = files.resolve(_cr, _ch)
                if _r:
                    distinct.add(_r)
            if rec.get("symbolBasis"):
                rec["confidence"] = "high"
                rec["confWhy"] = "符号名唯一定位"
            elif skipped:
                rec["confidence"] = "low"
                rec["confWhy"] = "最近锚点判失败，取了更远的"
            elif len(distinct) == 1:
                rec["confidence"] = "high"
                rec["confWhy"] = "本节仅以一个文件为锚"
            elif i - near <= 2:
                rec["confidence"] = "high"
                rec["confWhy"] = "与锚点同行或相邻行"
            else:
                rec["confidence"] = "medium"
                rec["confWhy"] = "同节多个文件、隔了数行"
            # 靠符号线索定下来的文件，要并入锚点集：同一句后面紧跟的 `:NNN`
            # 基本都还在讲同一个文件的同一段（实测：`:160` 定到 search.rs 后，
            # 同句「缓存键那段的注释（`:340` 附近）」指的也是 search.rs:334-340）。
            if rec.get("symbolBasis") and rec.get("resolved"):
                candidates.append((i, rec["resolved"], os.path.dirname(rec["resolved"])))
            rec["anchorCandidates"] = len(candidates)
            records.append(rec)

    return records, excluded


def judge(src_doc, src_line, raw_path, l1, l2, files, line_cache, kind, hint=None, bind_dist=0):
    resolved, how = files.resolve(raw_path, hint)
    manual = MANUAL_RESOLUTIONS.get((src_doc, src_line, raw_path))
    if manual and resolved is None:
        resolved, how = manual[0], "manual"
    rec = {
        "src": src_doc,
        "srcLine": src_line,
        "ref": "%s:%d%s" % (raw_path, l1, "-%d" % l2 if l2 else ""),
        "kind": kind,
        "resolved": resolved,
        "resolveHow": how,
        "resolveBasis": manual[1] if (manual and how == "manual") else "",
        "bindDist": bind_dist,
        "verdict": None,
        "detail": "",
        "excerpt": "",
    }

    if resolved is None:
        rec["verdict"] = "missing-file"
        rec["detail"] = ("解析歧义：同名文件 %s，无法唯一确定" % how) if how.startswith("ambiguous") \
            else "目标文件不存在"
        rec["ambiguous"] = how.startswith("ambiguous")
        return rec

    rec["ambiguous"] = False
    if resolved not in line_cache:
        line_cache[resolved] = read_lines(os.path.join(ROOT, resolved))
    target = line_cache[resolved]
    total = count_lines(target)

    hi = l2 if l2 else l1
    if l1 < 1 or hi > total:
        rec["verdict"] = "out-of-range"
        rec["detail"] = "行号越界：请求 %d%s，文件共 %d 行" % (
            l1, "-%d" % l2 if l2 else "", total)
        return rec

    span = target[l1 - 1:hi]
    if all(s.strip() == "" for s in span):
        rec["verdict"] = "blank-line"
        rec["detail"] = "被引行（区间）全为空行"
        return rec

    rec["verdict"] = "hit"
    rec["excerpt"] = span[0].strip()[:130]
    return rec


def find_alt_anchor(doc_rel, src_line, l1, l2, files, line_cache):
    """短引用判定失败时，看同一段（±40 行）里有没有别的路径能让这个行号命中。

    用途是把「文档确实写错」与「指代不明」分开：如果附近另有文件能命中，
    那更可能是原文省略了文件名而不是数字错了。只做标注，不改计数。
    """
    lines = read_lines(os.path.join(ROOT, doc_rel))
    lo = max(1, src_line - 40)
    hi = min(len(lines), src_line + 40)
    seen, out = set(), []
    for i in range(lo, hi + 1):
        for m in CITE_RE.finditer(lines[i - 1]):
            raw = m.group("path")
            r, _how = files.resolve(raw)
            if not r or r in seen:
                continue
            probe = judge(doc_rel, i, raw, l1, l2, files, line_cache, "explicit")
            if probe["verdict"] == "hit":
                seen.add(r)
                out.append({"resolved": r, "ref": probe["ref"], "srcLine": i})
                if len(out) >= 2:
                    return out
    return out


def main():
    ap = argparse.ArgumentParser(description="path:line 引用存在性核验")
    ap.add_argument("--json", action="store_true", help="输出 JSON")
    ap.add_argument("--quiet", action="store_true", help="只打统计表")
    ap.add_argument("--only", default=None, help="只扫某一份（文件名片段）")
    ap.add_argument("--verbose-bind", action="store_true", help="打印短引用绑定距离")
    ap.add_argument("--explain", type=int, default=None,
                    help="打印某源行上下 40 行内被点名的文件与候选判定")
    args = ap.parse_args()

    global SYMBOLS
    SYMBOLS = build_symbol_index()

    targets = TARGETS
    if args.only:
        targets = [t for t in TARGETS if args.only in t]
        if not targets:
            sys.stderr.write("没有匹配 --only %r 的目标\n" % args.only)
            return 2

    files = Files(ROOT)
    line_cache = {}

    if args.explain:
        for doc in targets:
            recs, _ = scan_doc(doc, files, line_cache)
            near = [r for r in recs if abs(r["srcLine"] - args.explain) <= 40]
            if not near:
                continue
            print("%s 第 %d 行附近的引用判定：" % (doc, args.explain))
            for r in near:
                print("  源行 %4d  %-46s %-13s %s" % (
                    r["srcLine"], r["ref"], r["verdict"], r.get("confidence", "")))
        return 0 if True else 1
    per_doc, all_records, all_excluded = [], [], []

    for doc in targets:
        if not os.path.isfile(os.path.join(ROOT, doc)):
            per_doc.append({"doc": doc, "sha8": None, "lines": 0, "citations": 0,
                            "hit": 0, "missingFile": 0, "outOfRange": 0,
                            "blankLine": 0, "excluded": 0, "ambiguous": 0, "unstable": False})
            continue
        # 扫描前后各取一次指纹：文件可能正被别的卡改写，漂移要显式标出来，
        # 否则报告里的统计数与指纹会指向两个不同版本。
        before = sha8(os.path.join(ROOT, doc))
        recs, excl = scan_doc(doc, files, line_cache, args.verbose_bind)
        after_sha = sha8(os.path.join(ROOT, doc))
        nlines = count_lines(read_lines(os.path.join(ROOT, doc)))
        all_records.extend(recs)
        all_excluded.extend(excl)
        per_doc.append({
            "doc": doc,
            "sha8": after_sha,
            "unstable": before != after_sha,
            "lines": nlines,
            "citations": len(recs),
            "hit": sum(1 for r in recs if r["verdict"] == "hit"),
            "missingFile": sum(1 for r in recs if r["verdict"] == "missing-file"),
            "outOfRange": sum(1 for r in recs if r["verdict"] == "out-of-range"),
            "blankLine": sum(1 for r in recs if r["verdict"] == "blank-line"),
            "excluded": len(excl),
            "ambiguous": sum(1 for r in recs if r.get("ambiguous")),
        })

    failures = [r for r in all_records if r["verdict"] != "hit"]
    ambiguous = [r for r in failures if r.get("ambiguous")]

    # 给每条短引用失效项标注「附近有没有别的路径能判命中」，用来区分
    # 「文档确实写错」与「指代不明/绑定口径所致」。只做标注，不影响计数。
    for r in failures:
        if r["kind"] == "shorthand":
            r["altAnchor"] = find_alt_anchor(r["src"], r["srcLine"],
                                              int(r["ref"].rsplit(":", 1)[1].split("-")[0]),
                                              (int(r["ref"].rsplit(":", 1)[1].split("-")[1])
                                               if "-" in r["ref"].rsplit(":", 1)[1] else None),
                                              files, line_cache)

    if args.json:
        print(json.dumps({
            "root": ROOT,
            "perDoc": per_doc,
            "totals": {
                "citations": len(all_records),
                "hit": len(all_records) - len(failures),
                "missingFile": sum(1 for r in failures if r["verdict"] == "missing-file"),
                "outOfRange": sum(1 for r in failures if r["verdict"] == "out-of-range"),
                "blankLine": sum(1 for r in failures if r["verdict"] == "blank-line"),
                "excluded": len(all_excluded),
                "ambiguous": len(ambiguous),
            },
            "failures": failures,
            "excluded": all_excluded,
        }, ensure_ascii=False, indent=2))
    else:
        print("path:line 引用存在性核验")
        print("仓库根：%s" % ROOT)
        print("")
        print("被扫描文档指纹：")
        for d in per_doc:
            if d["sha8"]:
                mark = "  ⚠ 扫描期间该文件发生了改写，统计以结束时的版本为准" if d.get("unstable") else ""
                print("  %-34s sha256:%s…  %4d 行%s" % (d["doc"], d["sha8"], d["lines"], mark))
            else:
                print("  %-34s <缺失，未扫描>" % d["doc"])
        print("")

        if not args.quiet and failures:
            for r in failures:
                tail = " | 绑定距离 %d 行" % r["bindDist"] if r["kind"] == "shorthand" else ""
                print("%s:%d -> %s | %s | %s%s" % (
                    r["src"], r["srcLine"], r["ref"], r["verdict"], r["detail"], tail))
                for alt in (r.get("altAnchor") or []):
                    print("        另注：同段 %s 处引用 %s 可命中该行号（%s），本条更可能是指代不明" % (
                        alt["srcLine"], alt["ref"], alt["resolved"]))
            print("")

        hdr = "%-26s %8s %6s %8s %8s %6s %8s %8s" % (
            "文档", "引用数", "命中", "文件缺失", "行号越界", "空行", "已排除", "其中歧义")
        print(hdr)
        print("-" * len(hdr))
        for d in per_doc:
            print("%-26s %8d %6d %8d %8d %6d %8d %8d" % (
                os.path.basename(d["doc"]), d["citations"], d["hit"], d["missingFile"],
                d["outOfRange"], d["blankLine"], d["excluded"], d["ambiguous"]))
        lowconf = [r for r in all_records
                   if r["kind"] == "shorthand" and r.get("confidence") == "low"]
        if not args.quiet:
            _sh = [r for r in all_records if r["kind"] == "shorthand"]
            _why = {}
            for r in _sh:
                _why[r.get("confWhy", "未分类")] = _why.get(r.get("confWhy", "未分类"), 0) + 1
            print("短引用绑定置信度（共 %d 条省略文件名的 `:NNN`）：高 %d / 中 %d / 低 %d" % (
                len(_sh),
                sum(1 for r in _sh if r.get("confidence") == "high"),
                sum(1 for r in _sh if r.get("confidence") == "medium"),
                sum(1 for r in _sh if r.get("confidence") == "low")))
            for k in sorted(_why, key=lambda x: -_why[x]):
                print("  %-24s %4d 条" % (k, _why[k]))
            print("")

        t = {k: sum(d[k] for d in per_doc) for k in
             ("citations", "hit", "missingFile", "outOfRange", "blankLine", "excluded", "ambiguous")}
        print("-" * len(hdr))
        print("%-26s %8d %6d %8d %8d %6d %8d %8d" % (
            "合计", t["citations"], t["hit"], t["missingFile"],
            t["outOfRange"], t["blankLine"], t["excluded"], t["ambiguous"]))
        print("")
        s = t["hit"] + t["missingFile"] + t["outOfRange"] + t["blankLine"]
        print("自洽校验：命中 %d + 缺失 %d + 越界 %d + 空行 %d = %d，引用数 %d → %s" % (
            t["hit"], t["missingFile"], t["outOfRange"], t["blankLine"], s, t["citations"],
            "一致" if s == t["citations"] else "不一致"))
        if t["ambiguous"]:
            print("注意：文件缺失中有 %d 条是解析歧义（同名文件多个），不等同于文档写错。" % t["ambiguous"])

    return 0 if not failures else 1


if __name__ == "__main__":
    sys.exit(main())
