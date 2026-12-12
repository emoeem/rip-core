#!/usr/bin/env python3
"""F2（L1 Knowledge Plane 契约）的可执行验收检查。

两个子命令，分别对应 F2 的验收项，零人工比对：

  fields     a1 —— 十份模块契约文档齐全且字段不缺。
  ownership  a3 —— 知识数据写入方归属（唯一写入方矩阵）。

运行：

    python3 scripts/f2_contract_check.py fields
    python3 scripts/f2_contract_check.py ownership

退出码：0 = 通过；1 = 不通过（逐条打印原因）。

ownership 的判据与 F4 的违规基线同构：
  1. 每张 `knowledge*` 表都必须有一个**已声明**的归属模块（新增表而未声明 = FAIL，
     不允许悄悄长出一片无人负责的写入面）；
  2. 生产代码（排除 `tests/` 与 `#[cfg(test)]` 项）中对某表的写入（INSERT / UPDATE /
     DELETE）默认只能出现在该归属模块的允许文件里；
  3. 允许文件之外的写入是**违规**，必须逐条登记在下方 BASELINE 里（按 表 + 文件 +
     函数 计，不用行号，避免无关改动就让基线失效）。基线里出现新违规 = FAIL；
     基线项已消失（被修好）只 WARN，提示同步删掉基线行。

为什么要有 3：F2 只交付契约层，实现仍在 intel-db / plugin-runtime 里。契约声明
「唯一写入方」与现状代码是两件事，把差异显式登记成基线，才不会用「文档写了就算」
糊过去，也不会让后来者以为现状已经干净。
"""

from __future__ import annotations

import collections
import glob
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CONTRACTS_DIR = os.path.join(ROOT, "crates", "knowledge-contracts", "contracts")

# 十模块契约文档（a1 判据：一份都不能少）
MODULES = [
    "knowledge-store",
    "ingestion",
    "entity-relation",
    "evidence",
    "knowledge-graph",
    "retrieval",
    "context",
    "memory",
    "version",
    "evaluation",
]

# a1 的五段字段（标题文字与 check_contracts 的 REQUIRED_SECTIONS 保持一致）
SECTIONS = [
    "## 职责声明",
    "## 对外接口契约",
    "## 输入 / 输出",
    "## 状态与数据归属",
    "## 不负责什么",
]

# ---------------------------------------------------------------------------
# a3：表 -> 归属模块 + 允许写入文件
# ---------------------------------------------------------------------------
# 归属模块名取契约面十模块的名字；L2/L3 能力面标注「非 L1」并写清是哪一层。
OWNERS = {
    # Knowledge Store（L1）
    "knowledge_cards": ("Knowledge Store", {"crates/intel-db/src/card_repo.rs"}),
    "knowledge_review_log": ("Knowledge Store", {"crates/intel-db/src/card_repo.rs"}),
    # Knowledge Store 的第二个实现（knowledge-store-v2.md 声明）：SQLite 侧
    # knowledge_card_v2 / _review_log。与 PG 的 knowledge_cards 是同一逻辑实体
    # 的两种落地（列名与 CHECK 词表逐字对齐），归属同一个 L1 模块，不算分裂。
    "knowledge_card_v2": (
        "Knowledge Store",
        {"crates/knowledge-orchestrator/src/knowledge_store_v2_sqlite.rs"},
    ),
    "knowledge_card_v2_review_log": (
        "Knowledge Store",
        {"crates/knowledge-orchestrator/src/knowledge_store_v2_sqlite.rs"},
    ),
    # Ingestion（L1）
    "knowledge_card_vectors": ("Ingestion", {"crates/intel-db/src/embed_worker.rs"}),
    "knowledge_ingestions": ("Ingestion", {"crates/intel-db/src/ingestion.rs"}),
    "knowledge_ingestion_outputs": ("Ingestion", {"crates/intel-db/src/ingestion.rs"}),
    "knowledge_ingestion_evidence": ("Ingestion", {"crates/intel-db/src/ingestion.rs"}),
    "knowledge_ingestion_candidate_evidence": ("Ingestion", {"crates/intel-db/src/ingestion.rs"}),
    "knowledge_ingestion_revision_diffs": ("Ingestion", {"crates/intel-db/src/ingestion.rs"}),
    "knowledge_ingestion_candidates": ("Ingestion", {"crates/intel-db/src/ingestion.rs"}),
    "knowledge_ingestion_candidate_vectors": ("Ingestion", {"crates/intel-db/src/candidate_semantic.rs"}),
    "knowledge_ingestion_candidate_similarity_suggestions": (
        "Ingestion",
        {"crates/intel-db/src/candidate_semantic.rs"},
    ),
    "knowledge_feedback_candidates": ("Ingestion", {"crates/intel-db/src/maintenance.rs"}),
    "knowledge_evidence_provenance": ("Ingestion", {"crates/intel-db/src/maintenance.rs"}),
    # Entity & Relation（L1）
    "knowledge_entity_refs": ("Entity & Relation", {"crates/intel-db/src/knowledge_graph.rs"}),
    "knowledge_entity_sources": ("Entity & Relation", {"crates/intel-db/src/knowledge_graph.rs"}),
    "knowledge_entity_source_assessments": (
        "Entity & Relation",
        {"crates/intel-db/src/knowledge_graph.rs"},
    ),
    "knowledge_relations": ("Entity & Relation", {"crates/intel-db/src/knowledge_graph.rs"}),
    "knowledge_relation_evidence": ("Entity & Relation", {"crates/intel-db/src/knowledge_graph.rs"}),
    # Knowledge Graph（L1）：审核台账的唯一归属方
    "knowledge_relation_review_log": ("Knowledge Graph", {"crates/intel-db/src/batch_review.rs"}),
    "knowledge_entity_source_review_log": (
        "Knowledge Graph",
        {"crates/intel-db/src/batch_review.rs"},
    ),
    # 非 L1：L2 来源层 / 抓取面（保留在矩阵里是为了「新增表必须声明」，不是 L1 契约面）
    # 一张表两个写入面 = 一个归属：内容面（ingest.rs：抓取快照写入与 upstream_missing 对账）
    # 与状态面（knowledge_review.rs：review_status 迁移 + 审核台账），同在 plugin-runtime
    # 这个来源注册模块内。「两个写入方」按 crate 级判，跨 crate 才算分裂。
    "knowledge_source_entry": (
        "非 L1 · L2 来源层",
        {
            "crates/plugin-runtime/src/ingest.rs",
            "crates/plugin-runtime/src/knowledge_review.rs",
        },
    ),
    "knowledge_ingest": ("非 L1 · L2 来源层", {"crates/plugin-runtime/src/ingest.rs"}),
    "knowledge_source_review_log": ("非 L1 · L2 来源层", {"crates/plugin-runtime/src/knowledge_review.rs"}),
    "knowledge_source_rights": ("非 L1 · L2 来源层", {"crates/plugin-runtime/src/source_rights.rs"}),
    "knowledge_source_rights_review_log": (
        "非 L1 · L2 来源层",
        {"crates/plugin-runtime/src/source_rights.rs"},
    ),
    "knowledge_document_fetch": ("非 L1 · L2 抓取面", {"crates/tool-engine/src/document_fetch.rs"}),
    # 零生产写入方（F2 矩阵 §3 的裁定：SQLite `knowledge` 降级只读投影）
    "knowledge": ("零生产写入方（只读投影）", set()),
}

# 已登记的违规：表 -> {文件: {函数, ...}}
# 现状 = 契约声明「唯一写入方」之前的代码事实，收敛到归属方 trait 是 F4 的整改项。
BASELINE = {
    "knowledge_relation_review_log": {
        "crates/intel-db/src/knowledge_graph.rs": {"review_entity_source", "decide_relation"},
    },
    "knowledge_entity_source_review_log": {
        "crates/intel-db/src/knowledge_graph.rs": {"review_entity_source"},
    },
    "knowledge_relations": {
        "crates/intel-db/src/batch_review.rs": {"undo", "apply_batch"},
    },
    "knowledge_entity_source_assessments": {
        "crates/intel-db/src/batch_review.rs": {"undo", "apply_batch"},
    },
    "knowledge_ingestion_candidates": {
        "crates/intel-db/src/batch_review.rs": {"undo", "apply_batch"},
    },
}

FN_RE = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(?P<name>\w+)")
WRITE_RE = re.compile(
    r"\b(?P<kind>INSERT\s+(?:OR\s+\w+\s+)?INTO|UPDATE|DELETE\s+FROM)\s+(?P<table>\w+)",
    re.IGNORECASE,
)


def cfg_test_ranges(lines: list[str]) -> list[tuple[int, int]]:
    """`#[cfg(test)]` 项覆盖的行区间（1-based，闭区间）。"""
    ranges: list[tuple[int, int]] = []
    index = 0
    total = len(lines)
    while index < total:
        if "#[cfg(test)]" not in lines[index]:
            index += 1
            continue
        body = None
        probe = index
        while probe < total and probe < index + 8:
            code = re.sub(r"//.*", "", lines[probe])
            if "{" in code:
                body = probe
                break
            if ";" in code:  # `#[cfg(test)] use ...;` 这类单行项
                break
            probe += 1
        if body is None:
            index += 1
            continue
        depth = 0
        end = body
        while end < total:
            code = re.sub(r"//.*", "", lines[end])
            depth += code.count("{") - code.count("}")
            if depth <= 0:
                break
            end += 1
        ranges.append((index + 1, end + 1))
        index = end + 1
    return ranges


def production_write_sites() -> list[tuple[str, str, str, int, str]]:
    """扫描生产代码里的写入点：(表, 文件, 函数, 行号, 动作)。"""
    sites: list[tuple[str, str, str, int, str]] = []
    pattern = os.path.join(ROOT, "crates", "**", "*.rs")
    for path in sorted(glob.glob(pattern, recursive=True)):
        rel = os.path.relpath(path, ROOT)
        if "/tests/" in f"/{rel}" or rel.endswith("_test.rs"):
            continue
        with open(path, encoding="utf-8", errors="replace") as handle:
            lines = handle.read().splitlines()
        skip = cfg_test_ranges(lines)
        for lineno, line in enumerate(lines, 1):
            if any(start <= lineno <= end for start, end in skip):
                continue
            code = re.sub(r"//.*", "", line)
            for match in WRITE_RE.finditer(code):
                table = match.group("table")
                if "knowledge" not in table:
                    continue
                fn = "<none>"
                for back in range(lineno - 1, -1, -1):
                    hit = FN_RE.match(lines[back])
                    if hit:
                        fn = hit.group("name")
                        break
                action = match.group("kind").split()[0].upper()
                sites.append((table, rel, fn, lineno, action))
    return sites


def check_fields() -> int:
    failures: list[str] = []
    for module in MODULES:
        path = os.path.join(CONTRACTS_DIR, f"{module}.md")
        if not os.path.exists(path):
            failures.append(f"[{module}] 契约文档缺失：{os.path.relpath(path, ROOT)}")
            continue
        with open(path, encoding="utf-8") as handle:
            text = handle.read()
        missing = [section for section in SECTIONS if section not in text]
        if missing:
            failures.append(f"[{module}] 缺字段章节：{'、'.join(missing)}")
        # 章节标题在、正文空 = 字段缺：取章节标题到下一个 `## ` 之间的内容判非空。
        for section in SECTIONS:
            if section not in text:
                continue
            start = text.index(section) + len(section)
            rest = text[start:]
            nxt = rest.find("\n## ")
            body = (rest if nxt < 0 else rest[:nxt]).strip()
            if body == "":
                failures.append(f"[{module}] 章节 `{section}` 只有标题没有内容")
        if "**契约版本**：" not in text:
            failures.append(f"[{module}] 缺 `**契约版本**：` 标记")
        if not re.search(r"^方法清单：", text, re.MULTILINE):
            failures.append(f"[{module}] 缺 `方法清单：` 行")
    if failures:
        print(f"f2_contract_check fields: FAIL —— {len(failures)} 处问题")
        for item in failures:
            print(f"  - {item}")
        return 1
    print(f"f2_contract_check fields: OK —— {len(MODULES)}/10 份契约文档齐全，五段字段非空，版本与方法清单就位")
    return 0


def check_ownership() -> int:
    sites = production_write_sites()
    by_table: dict[str, list[tuple[str, str, int, str]]] = collections.defaultdict(list)
    for table, rel, fn, lineno, action in sites:
        by_table[table].append((rel, fn, lineno, action))

    failures: list[str] = []
    warnings: list[str] = []

    # 判据 1：写入过的表都要有归属声明。
    for table in sorted(by_table):
        if table not in OWNERS:
            writers = sorted({rel for rel, _, _, _ in by_table[table]})
            failures.append(f"表 `{table}` 有生产写入方但未声明归属（写入方：{'、'.join(writers)}）")

    # 判据 3 的辅助：实际违规 vs 基线。
    seen_baseline: set[tuple[str, str, str]] = set()
    print("f2_contract_check ownership: 表 → 写入方（生产代码，已排除 tests/ 与 cfg(test)）")
    for table in sorted(by_table):
        owner, allowed = OWNERS.get(table, ("<未声明>", set()))
        modules = set()
        print(f"  {table}  →  归属：{owner}")
        for rel, fn, lineno, action in sorted(by_table[table]):
            modules.add(owner)
            allowed_hit = rel in allowed
            baseline_hit = fn in BASELINE.get(table, {}).get(rel, set())
            tag = "归属文件" if allowed_hit else ("基线违规" if baseline_hit else "违规")
            print(f"      {action:6s} {rel}:{lineno} in {fn}()  [{tag}]")
            if allowed_hit:
                continue
            if baseline_hit:
                seen_baseline.add((table, rel, fn))
                continue
            failures.append(
                f"违规写入：表 `{table}` 的唯一写入方是「{owner}」"
                f"（允许文件：{'、'.join(sorted(allowed)) or '无'}），"
                f"但 {rel}:{lineno} 的 {fn}() 也在写它，且未登记在 BASELINE"
            )

    # 无生产写入方的表：显式确认「零写入方」而不是没人扫。
    for table in sorted(OWNERS):
        if table in by_table:
            continue
        owner, allowed = OWNERS[table]
        if allowed:
            warnings.append(f"表 `{table}` 声明归属「{owner}」，但当前没有任何生产写入点（可能尚未接线）")
        else:
            print(f"  {table}  →  归属：{owner}（0 个生产写入点，与裁定一致）")

    # 基线里已经修好的条目：只提示，判通过（避免「改好了反而红」）。
    for table, per_file in BASELINE.items():
        for rel, fns in per_file.items():
            for fn in sorted(fns):
                if (table, rel, fn) not in seen_baseline:
                    warnings.append(
                        f"基线项已失效：表 `{table}` 在 {rel} 的 {fn}() 不再写它，请删掉 BASELINE 对应行"
                    )

    for warning in warnings:
        print(f"  WARN {warning}")

    if failures:
        print(f"f2_contract_check ownership: FAIL —— {len(failures)} 处问题")
        for item in failures:
            print(f"  - {item}")
        return 1
    declared = sum(1 for table in by_table if table in OWNERS)
    print(
        f"f2_contract_check ownership: OK —— {len(by_table)} 张有写入方的知识表全部声明归属，"
        f"{len(seen_baseline)} 处已登记违规未扩散（声明覆盖 {declared}/{len(by_table)}）"
    )
    return 0


def check_matrix() -> int:
    """a3 的文档一致性：矩阵文档必须与实测写入面一致（不是人工比对）。"""
    doc = os.path.join(ROOT, "docs", "architecture-3.0", "13-l1-data-ownership-matrix.md")
    if not os.path.exists(doc):
        print("f2_contract_check matrix: FAIL —— 矩阵文档缺失")
        return 1
    with open(doc, encoding="utf-8") as handle:
        text = handle.read()

    sites = production_write_sites()
    tables: dict[str, set[str]] = collections.defaultdict(set)
    for table, rel, _fn, _lineno, _action in sites:
        tables[table].add(rel)

    failures: list[str] = []
    for table in sorted(tables):
        owner, _allowed = OWNERS.get(table, ("<未声明>", set()))
        row = next((line for line in text.splitlines() if f"`{table}` |" in line), None)
        if row is None:
            failures.append(f"表 `{table}` 有生产写入方，但矩阵文档没有它的行")
            continue
        if owner not in row:
            failures.append(f"表 `{table}` 的矩阵行没写归属方「{owner}」，文档与 OWNERS 不一致")
        for rel in sorted(tables[table]):
            if rel not in row:
                failures.append(f"表 `{table}` 的矩阵行漏了实测写入方 {rel}")

    # 反向：文档里写了、代码里已经没有写入方的表（例如被删表）。
    for line in text.splitlines():
        if not line.startswith("| `knowledge"):
            continue
        table = line.split("`")[1]
        if table not in tables and OWNERS.get(table, ("", set()))[1]:
            failures.append(f"矩阵文档列了 `{table}`，但生产代码里已无写入点（需同步删除或改判）")

    if failures:
        print(f"f2_contract_check matrix: FAIL —— {len(failures)} 处文档/代码不一致")
        for item in failures:
            print(f"  - {item}")
        return 1
    print(f"f2_contract_check matrix: OK —— 矩阵文档的 {len(tables)} 张表与实测写入方一致（归属方与文件逐条对上）")
    return 0


COMMANDS = {
    "fields": check_fields,
    "ownership": check_ownership,
    "matrix": check_matrix,
}


def main(argv: list[str]) -> int:
    if len(argv) != 2 or argv[1] not in COMMANDS:
        print(
            "用法：python3 scripts/f2_contract_check.py {fields|ownership|matrix}",
            file=sys.stderr,
        )
        return 2
    return COMMANDS[argv[1]]()


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
