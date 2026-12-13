#!/usr/bin/env python3
"""F3 对标矩阵机器检查（只读，无副作用）。

用法:
    python3 docs/architecture-3.0/f3-benchmark/verify/f3_matrix_check.py [-v]

校验项（任一失败即退出码 1）:
  C1  01-matrix.md 主矩阵恰好 20 个维度行，编号 1..20 连续无重复
  C2  每行 8 列且每列非空
  C3  分界结论列以五值词表之一开头；出现第六值（待研究/TBD/视情况/后续评估…）即失败
  C4  矩阵内引用的每个 F3-DEP-NN 都存在于 06 候选表；06 编号 01..18 连续
  C5  06 中裁决为「拒绝」的条目必须给出非空理由
  C6  06 中裁决为「依赖」的每条，在 01-matrix.md §3 映射表里都能找到同名编号
  C7  四个点名项目各有一节（02-cognee/03-onyx/04-dify/05-ragflow），且正文含项目名
  C8  01-matrix.md §4 与 10-reuse-candidate-matrix.md 逐行对账：10 号文档的每个结论词都在对账表里出现
  C9  08-evidence-log.md §4 的 `pub trait` 清单与 `crates/` 真实声明逐条对账（条数、路径、行号、trait 名）
  C10 各文档里「N 个 `pub trait`」「N 行结论表」这类数字断言必须与 C9/10 号文档实测一致
      （标题含「修正」的章节与含「原写」的行是修正记录，引用旧值，不参与校验）
  C11 01-matrix.md §2 统计表与 §1 逐行「首个裁决 token」实测一致（计数 + 行号集合），
      且主裁决三类之和 = 合计（C1-C10 只查结构，查不出统计表算错）
  C12 许可证白名单口径跨文件一致：06 声明集合 == 07 G1 集合，且不得出现
      「白名单含 X 却又有拒因称 X 不在白名单」的自相矛盾
  C13 06 §2 标题里的中文数字（五条/六条…）必须等于表体行数（C10 只认阿拉伯数字）
  C14 06 裁决分布必须等于正文声称的 6 依赖 / 3 延后 / 9 拒绝

退出码: 0 = 全通过; 1 = 有失败项; 2 = 文件缺失
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DOC = HERE.parent                      # docs/architecture-3.0/f3-benchmark
ARCH = DOC.parent                      # docs/architecture-3.0
REPO = ARCH.parent.parent              # repo root

MATRIX = DOC / "01-matrix.md"
CANDS = DOC / "06-ecosystem-candidates.md"
RULES = DOC / "07-boundary-rules.md"
EVID = DOC / "08-evidence-log.md"
BASE10 = ARCH / "10-reuse-candidate-matrix.md"

PROJECT_DOCS = {
    "Cognee": DOC / "02-cognee.md",
    "Onyx": DOC / "03-onyx.md",
    "Dify": DOC / "04-dify.md",
    "RAGFlow": DOC / "05-ragflow.md",
}

INDEX = DOC / "00-index.md"
CRATES = REPO / "crates"

VERDICTS = ("已有", "借鉴", "依赖:", "拒绝:", "拒绝(不适用)")
BANNED = ("待研究", "TBD", "todo", "TODO", "视情况", "后续评估", "暂定", "待定", "待确认")

DEP_RE = re.compile(r"F3-DEP-(\d{2})")

failures: list[str] = []
checks: list[str] = []


def ok(msg: str) -> None:
    checks.append(f"  PASS  {msg}")


def bad(msg: str) -> None:
    failures.append(msg)


def cells(line: str) -> list[str]:
    """把 markdown 表格行切成单元格（去掉首尾空段）。"""
    parts = line.strip().split("|")
    if parts and parts[0].strip() == "":
        parts = parts[1:]
    if parts and parts[-1].strip() == "":
        parts = parts[:-1]
    return [p.strip() for p in parts]


def strip_md(s: str) -> str:
    """去掉行内 markdown 标记（反引号/加粗/斜体），用于判定词表首位。"""
    return s.replace("`", "").replace("**", "").replace("__", "").strip()


def read(path: Path) -> str:
    if not path.exists():
        print(f"FATAL: 缺少文件 {path}", file=sys.stderr)
        sys.exit(2)
    return path.read_text(encoding="utf-8")


def section(text: str, heading_prefix: str) -> str:
    """取某个 `## ` 开头的章节正文（到下一个同级标题为止）。"""
    lines = text.splitlines()
    out: list[str] = []
    inside = False
    for ln in lines:
        if ln.startswith("## "):
            inside = ln[3:].strip().startswith(heading_prefix)
            continue
        if inside:
            out.append(ln)
    return "\n".join(out)


TRAIT_DECL_RE = re.compile(r"^\s*pub trait\s+(\w+)")
TRAIT_LIST_ROW_RE = re.compile(r"^\s*(\S+?\.rs)(?::(\d+))?\s+(\w+)")


def scan_pub_traits() -> set[tuple[str, str, int | None]]:
    """扫描 crates/ 下真实的 `pub trait` 声明（跳过 tests/ 里的断言字面量）。"""
    found: set[tuple[str, str, int | None]] = set()
    for path in CRATES.rglob("*.rs"):
        rel = path.relative_to(CRATES).as_posix()
        if "/tests/" in f"/{rel}" or rel.startswith("tests/"):
            continue
        for i, ln in enumerate(path.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
            m = TRAIT_DECL_RE.match(ln)
            if m:
                found.add((rel, m.group(1), i))
    return found


def parse_trait_list(evid: str) -> set[tuple[str, str, int | None]] | None:
    """解析 08-evidence-log.md §4 代码块里的 `<path>.rs[:line]  Trait` 行。"""
    body = section(evid, "4.")
    rows: set[tuple[str, str, int | None]] = set()
    in_fence = False
    for ln in body.splitlines():
        if ln.strip().startswith("```"):
            in_fence = not in_fence
            continue
        if not in_fence or not ln.strip():
            continue
        m = TRAIT_LIST_ROW_RE.match(ln)
        if not m:
            continue
        path, line, name = m.group(1), m.group(2), m.group(3)
        rows.add((path, name, int(line) if line else None))
    return rows or None


def count_base10_rows() -> int:
    """10 号文档结论表的真实行数（表头与分隔行除外）。"""
    if not BASE10.exists():
        return 0
    n = 0
    for ln in BASE10.read_text(encoding="utf-8").splitlines():
        if not ln.strip().startswith("|"):
            continue
        c = cells(ln)
        if len(c) >= 3 and not set(c[0]) <= {"-", " "} and c[0] not in (
            "Capability", "#", "能力维度"
        ):
            n += 1
    return n


def main() -> int:
    matrix = read(MATRIX)
    cands = read(CANDS)
    read(RULES)
    read(EVID)

    # ---------- C1 / C2 / C3: 主矩阵 ----------
    main_sec = section(matrix, "1.")
    if not main_sec:
        bad("C1 01-matrix.md 找不到 `## 1.` 主矩阵章节")
    rows: list[list[str]] = []
    for ln in main_sec.splitlines():
        if not ln.strip().startswith("|"):
            continue
        c = cells(ln)
        if len(c) >= 1 and c[0].isdigit():
            rows.append(c)

    if len(rows) != 20:
        bad(f"C1 主矩阵应有 20 个维度行，实际 {len(rows)}")
    else:
        ok("C1 主矩阵 20 个维度行")

    nums = [int(r[0]) for r in rows]
    if nums != list(range(1, 21)):
        bad(f"C1 维度编号非 1..20 连续：{nums}")
    else:
        ok("C1 维度编号 1..20 连续无重复")

    for r in rows:
        n = r[0]
        if len(r) != 8:
            bad(f"C2 第 {n} 行应有 8 列，实际 {len(r)}：{r}")
            continue
        empty = [i for i, v in enumerate(r) if not v]
        if empty:
            bad(f"C2 第 {n} 行第 {empty} 列为空")
    if not any(f.startswith("C2") for f in failures):
        ok("C2 全部 20 行均为 8 列且无空单元格")

    for r in rows:
        if len(r) != 8:
            continue
        verdict = strip_md(r[7])
        if not any(verdict.startswith(v) for v in VERDICTS):
            bad(f"C3 第 {r[0]} 行分界结论不在五值词表内：{verdict[:60]!r}")
    if not any(f.startswith("C3 第") for f in failures):
        ok("C3 分界结论全部落在五值词表")

    # 禁用第六值：只查「作为结论被使用」的形态，不误伤「本检查器禁止这些值」的说明文字
    for w in BANNED:
        if w in ("todo", "TODO", "TBD"):
            pat = re.compile(rf"\b{re.escape(w)}\b")
        else:
            # 仅当该词出现在表格行的「分界结论」列，或独立成句时才判失败
            pat = re.compile(rf"(?<![`『「（(]){re.escape(w)}(?![`』」）)])")
        hits = [ln for ln in matrix.splitlines() if ln.strip().startswith("|") and pat.search(ln)]
        if hits:
            bad(f"C3 矩阵表格行出现禁用第六值 {w!r}：{hits[0][:80]}")
    if not any(f.startswith("C3 矩阵表格行") for f in failures):
        ok("C3 无『待研究/TBD/视情况/后续评估』等空结论")

    # ---------- C4: 编号闭合 ----------
    cand_nums = {int(m.group(1)) for m in DEP_RE.finditer(cands)}
    if cand_nums != set(range(1, 19)):
        missing = sorted(set(range(1, 19)) - cand_nums)
        extra = sorted(cand_nums - set(range(1, 19)))
        bad(f"C4 06 候选编号应为 01..18 连续；缺 {missing} 多 {extra}")
    else:
        ok("C4 06 候选编号 01..18 连续无空洞")

    matrix_nums = {int(m.group(1)) for m in DEP_RE.finditer(matrix)}
    unknown = sorted(matrix_nums - cand_nums)
    if unknown:
        bad(f"C4 矩阵引用了 06 中不存在的编号：F3-DEP-{unknown}")
    else:
        ok(f"C4 矩阵引用的 {len(matrix_nums)} 个编号全部在 06 中登记")

    # ---------- C5 / C6: 06 表格 ----------
    dep_rows: dict[int, list[str]] = {}
    for ln in cands.splitlines():
        if not ln.strip().startswith("|"):
            continue
        c = cells(ln)
        if len(c) >= 8 and DEP_RE.fullmatch(c[0]):
            dep_rows[int(DEP_RE.fullmatch(c[0]).group(1))] = c

    if len(dep_rows) < 18:
        bad(f"C5 06 候选表只解析到 {len(dep_rows)} 行（期望 18）")

    for num, c in sorted(dep_rows.items()):
        crate, _ver, _lic, _date, _dl, verdict, reason = (
            c[1], c[2], c[3], c[4], c[5], c[6], c[7]
        )
        if "拒绝" in verdict and len(reason) < 6:
            bad(f"C5 F3-DEP-{num:02d}（{crate}）判拒绝但理由过短：{reason!r}")
    if not any(f.startswith("C5") for f in failures):
        ok("C5 全部拒绝项均给出理由")

    deps_in_cands = {
        n for n, c in dep_rows.items() if c[6].startswith("依赖") or "**依赖**" in c[6]
    }
    map_sec = section(matrix, "3.")
    deps_in_map = {int(m.group(1)) for m in DEP_RE.finditer(map_sec)}
    unmapped = sorted(deps_in_cands - deps_in_map)
    if unmapped:
        bad(f"C6 06 判『依赖』但 01-matrix.md §3 无映射：F3-DEP-{unmapped}")
    else:
        ok(f"C6 {len(deps_in_cands)} 条依赖项全部在 §3 映射到 F2 键")

    # ---------- C7: 四项目分节 ----------
    for name, path in PROJECT_DOCS.items():
        if not path.exists():
            bad(f"C7 缺少项目分节文件 {path.name}")
            continue
        body = path.read_text(encoding="utf-8")
        if name.lower() not in body.lower():
            bad(f"C7 {path.name} 正文未出现项目名 {name}")
        if "## " not in body:
            bad(f"C7 {path.name} 没有二级标题，分节不成立")
    if not any(f.startswith("C7") for f in failures):
        ok("C7 四个点名项目各有分节且正文自述项目名")

    # ---------- C8: 与 10 号文档对账 ----------
    if not BASE10.exists():
        bad(f"C8 基线文档不存在：{BASE10}")
    else:
        base = BASE10.read_text(encoding="utf-8")
        base_terms = set()
        for ln in base.splitlines():
            if not ln.strip().startswith("|"):
                continue
            c = cells(ln)
            if len(c) >= 3 and not set(c[0]) <= {"-", " "} and c[0] not in (
                "Capability", "#", "能力维度"
            ):
                base_terms.add(c[0])
        recon = section(matrix, "4.")
        missing = sorted(t for t in base_terms if t and t not in recon)
        if missing:
            bad(f"C8 10 号文档的这些能力未在对账表出现：{missing}")
        else:
            ok(f"C8 10 号文档 {len(base_terms)} 条结论全部逐行对账")

    # ---------- C9: pub trait 清单与真实声明对账 ----------
    evid = read(EVID)
    declared = scan_pub_traits()
    listed = parse_trait_list(evid)
    if listed is None:
        bad("C9 08-evidence-log.md 找不到 §4 的 `pub trait` 清单代码块")
    else:
        if len(listed) != len(declared):
            bad(
                f"C9 清单条数 {len(listed)} 与 crates/ 真实声明 {len(declared)} 不一致"
            )
        miss = sorted(set(declared) - set(listed))
        extra = sorted(set(listed) - set(declared))
        if miss:
            bad(f"C9 清单漏登 {len(miss)} 条：{miss[:5]}")
        if extra:
            bad(f"C9 清单多登 {len(extra)} 条（真实声明里不存在）：{extra[:5]}")
        if not miss and not extra and len(listed) == len(declared):
            ok(f"C9 {len(listed)} 条 `pub trait` 清单与 crates/ 真实声明逐条一致")

    # ---------- C10: 文档里的数字断言 ----------
    base_rows = count_base10_rows()
    for name, path in sorted(
        [(p.name, p) for p in DOC.glob("*.md")]
    ):
        body = path.read_text(encoding="utf-8")
        # 标题含「修正」的章节整节是在引用旧值（含负控记录），不是活断言；
        # 含「原写」的行同理。活断言只在规范正文里。
        keep: list[str] = []
        skipping = False
        for ln in body.splitlines():
            if ln.startswith("## "):
                skipping = "修正" in ln
            if skipping or "原写" in ln:
                continue
            keep.append(ln)
        body = "\n".join(keep)
        for m in re.finditer(r"(\d+)\s*个\s*`?pub trait`?", body):
            n = int(m.group(1))
            if n != len(declared):
                bad(f"C10 {name} 写「{n} 个 pub trait」，实测 {len(declared)}")
        for m in re.finditer(r"(\d+)\s*行结论表", body):
            n = int(m.group(1))
            if base_rows and n != base_rows:
                bad(f"C10 {name} 写「{n} 行结论表」，10 号文档实测 {base_rows} 行")
    if not any(f.startswith("C10") for f in failures):
        ok(
            f"C10 文档数字断言与实测一致（{len(declared)} 个 pub trait / "
            f"{base_rows} 行结论表）"
        )

    # ---------- C11: §2 统计表与逐行实测一致 ----------
    # 统计表分两列口径：首 token 行数（按行，五类相加 == 矩阵行数）
    #                  token 出现次数（按次数，含非首位附注）
    TOKEN_RE = re.compile(r"`(已有|借鉴|依赖[:：]F3-DEP-\d+|拒绝[:：]F3-DEP-\d+|拒绝\(不适用\))")
    CN_NUM = {"一": 1, "二": 2, "三": 3, "四": 4, "五": 5, "六": 6,
              "七": 7, "八": 8, "九": 9, "十": 10, "十一": 11, "十二": 12}
    CLASSES = ["已有", "借鉴", "依赖:F3-DEP-NN", "拒绝:F3-DEP-NN", "拒绝(不适用)"]

    def _cls(tok: str) -> str:
        if tok.startswith("已有"):
            return "已有"
        if tok.startswith("借鉴"):
            return "借鉴"
        if tok.startswith("依赖"):
            return "依赖:F3-DEP-NN"
        if tok.startswith("拒绝(不适用)"):
            return "拒绝(不适用)"
        return "拒绝:F3-DEP-NN"

    first_cls: dict[int, str] = {}
    tok_count: dict[str, int] = {k: 0 for k in CLASSES}
    tok_rows: dict[str, set[int]] = {k: set() for k in CLASSES}
    tok_nonfirst: dict[str, set[int]] = {k: set() for k in CLASSES}
    for r in rows:
        if len(r) < 8:
            continue
        n = int(r[0])
        found = [_cls(t) for t in TOKEN_RE.findall(r[7])]
        if not found:
            first_cls[n] = "?"
            continue
        first_cls[n] = found[0]
        for idx, k in enumerate(found):
            tok_count[k] += 1
            tok_rows[k].add(n)
            if idx > 0:
                tok_nonfirst[k].add(n)

    first_rows: dict[str, set[int]] = {k: set() for k in CLASSES}
    for n, k in first_cls.items():
        if k in first_rows:
            first_rows[k].add(n)

    def _stat_rows2(sec_text: str) -> dict[str, list[str]]:
        out: dict[str, list[str]] = {}
        for ln in sec_text.splitlines():
            if not ln.strip().startswith("|"):
                continue
            c = cells(ln)
            if len(c) < 5:
                continue
            key = strip_md(c[0]).split("（")[0].strip()
            if key.startswith("合计"):
                continue
            out[key] = c
        return out

    def _row_nums(spec: str) -> set[int]:
        """从「3、4、5」这类列里取行号；「—」「（无…）」返回空集。"""
        body = spec.split("；另")[0]
        if "—" in body or "无任何行" in body:
            return set()
        out: set[int] = set()
        for part in re.split(r"[、；]", body):
            m = re.match(r"\s*(\d+)", part)
            if m:
                out.add(int(m.group(1)))
        return out

    stat = _stat_rows2(section(matrix, "2."))
    total_m = re.search(r"\*\*合计\*\*\s*\|\s*\*\*(\d+)\*\*", section(matrix, "2."))
    c11_bad = 0
    for key in CLASSES:
        if key not in stat:
            bad(f"C11 §2 统计表缺 `{key}` 行")
            c11_bad += 1
            continue
        c = stat[key]
        m_cnt = re.search(r"(\d+)", c[1])
        claimed_rows = _row_nums(c[2])
        m_tok = re.search(r"(\d+)", c[3])
        claimed_tok = int(m_tok.group(1)) if m_tok else None
        claimed_nonfirst = _row_nums(c[4]) if len(c) > 4 else set()

        if m_cnt is None:
            bad(f"C11 §2 `{key}` 首 token 行数缺失")
            c11_bad += 1
        elif int(m_cnt.group(1)) != len(first_rows[key]):
            bad(f"C11 §2 `{key}` 首 token 行数 {m_cnt.group(1)} ≠ 实测 {len(first_rows[key])}")
            c11_bad += 1
        if claimed_rows != first_rows[key]:
            miss = sorted(first_rows[key] - claimed_rows)
            extra = sorted(claimed_rows - first_rows[key])
            bad(
                f"C11 §2 `{key}` 首 token 行号与实测不符：声称 {sorted(claimed_rows)}，"
                f"实测 {sorted(first_rows[key])}"
                + (f"；漏 {miss}" if miss else "")
                + (f"；多 {extra}" if extra else "")
            )
            c11_bad += 1
        if claimed_tok is not None and claimed_tok != tok_count[key]:
            bad(f"C11 §2 `{key}` token 出现次数 {claimed_tok} ≠ 实测 {tok_count[key]}")
            c11_bad += 1
        if claimed_nonfirst != tok_nonfirst[key]:
            miss = sorted(tok_nonfirst[key] - claimed_nonfirst)
            extra = sorted(claimed_nonfirst - tok_nonfirst[key])
            bad(
                f"C11 §2 `{key}` 非首位出现行与实测不符：声称 {sorted(claimed_nonfirst)}，"
                f"实测 {sorted(tok_nonfirst[key])}"
                + (f"；漏 {miss}" if miss else "")
                + (f"；多 {extra}" if extra else "")
            )
            c11_bad += 1

    if total_m:
        t = int(total_m.group(1))
        got = sum(len(first_rows[k]) for k in CLASSES)
        if got != t:
            bad(f"C11 §2 五类首 token 行数之和 {got} ≠ 合计 {t}（统计表自相矛盾）")
            c11_bad += 1
        if t != len(rows):
            bad(f"C11 §2 合计 {t} ≠ 矩阵实际数据行数 {len(rows)}")
            c11_bad += 1
    else:
        bad("C11 §2 找不到「**合计**」行")
        c11_bad += 1
    if not c11_bad:
        ok("C11 §2 统计表与逐行实测一致（首 token 行数/行号 + token 次数/非首位 + 合计闭合）")

    # ---------- C12: 许可证白名单口径跨文件一致 ----------
    rules = read(RULES)
    wl_lines = [ln for ln in cands.splitlines() if "许可证白名单" in ln]
    g1_lines = [ln for ln in rules.splitlines() if ln.strip().startswith("| G1")]
    c12_bad = 0
    if not wl_lines:
        bad("C12 06 找不到「许可证白名单」声明")
        c12_bad += 1
    if not g1_lines:
        bad("C12 07 找不到 G1 许可证门")
        c12_bad += 1
    if wl_lines and g1_lines:
        seg = wl_lines[0].split("：")[-1]
        seg = re.split(r"之外", seg)[0]
        wl_has_isc = bool(re.search(r"\bISC\b", seg))
        g1_has_isc = "ISC" in g1_lines[0]
        if wl_has_isc != g1_has_isc:
            bad(
                f"C12 白名单口径跨文件不一致：06 含 ISC={wl_has_isc}，"
                f"07 G1 含 ISC={g1_has_isc}"
            )
            c12_bad += 1
        contradicts = [
            ln for ln in (matrix + cands).splitlines()
            if "ISC" in ln and "不在白名单" in ln and "许可证白名单" not in ln
        ]
        if wl_has_isc and contradicts:
            bad(
                f"C12 白名单含 ISC，却有 {len(contradicts)} 处拒因称「ISC 不在白名单」"
                f"（如 {contradicts[0].strip()[:70]}）"
            )
            c12_bad += 1
    if not c12_bad:
        ok("C12 许可证白名单口径跨文件一致且无自相矛盾")

    # ---------- C13: 06 §2 标题中文数字 == 表体行数 ----------
    c13_bad = 0
    m_cn = re.search(r"^##\s*2\.\s*([一二三四五六七八九十]+)\s*条", cands, re.M)
    if not m_cn:
        bad("C13 06 §2 标题找不到「<中文数字>条」形态")
        c13_bad += 1
    else:
        claimed_n = CN_NUM.get(m_cn.group(1))
        sec2 = section(cands, "2.")
        n_body = sum(1 for ln in sec2.splitlines() if re.match(r"^\|\s*\d{2}\s*\|", ln))
        if claimed_n is None:
            bad(f"C13 06 §2 标题中文数字无法解析：{m_cn.group(1)}")
            c13_bad += 1
        elif claimed_n != n_body:
            bad(f"C13 06 §2 标题写「{m_cn.group(1)}条」（{claimed_n}），表体实际 {n_body} 行")
            c13_bad += 1
    if not c13_bad:
        ok("C13 06 §2 标题中文数字与表体行数一致")

    # ---------- C14: 06 裁决分布 == 正文声称 ----------
    dist = {"依赖": 0, "延后": 0, "拒绝": 0}
    for c in dep_rows.values():
        v = c[6]
        if "依赖" in v:
            dist["依赖"] += 1
        elif "延后" in v:
            dist["延后"] += 1
        elif "拒绝" in v:
            dist["拒绝"] += 1
    if dist != {"依赖": 6, "延后": 3, "拒绝": 9}:
        bad(f"C14 06 裁决分布 {dist} ≠ 声称的 6 依赖 / 3 延后 / 9 拒绝")
    else:
        ok("C14 06 裁决分布 6 依赖 / 3 延后 / 9 拒绝")

    # ---------- 汇总 ----------
    print("\n".join(checks))
    if failures:
        print("\nFAIL:")
        for f in failures:
            print(f"  - {f}")
        return 1

    n_dep = sum(1 for c in dep_rows.values() if "**依赖**" in c[6])
    n_rej = sum(1 for c in dep_rows.values() if "拒绝" in c[6])
    n_def = sum(1 for c in dep_rows.values() if "延后" in c[6])
    print(
        f"\nOK: {len(rows)} dimensions, {len(dep_rows)} deps "
        f"({n_dep} 依赖 / {n_def} 延后 / {n_rej} 拒绝), 0 pending"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
