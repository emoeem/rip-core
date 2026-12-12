# F2-a3 · L1 知识数据归属矩阵（唯一写入方）

Date: 2026-12-04
Git HEAD: `2ab9003c335c676cb95f0f4b68ba2e75c99cfa8c`（worktree 基线 main）
Last verified: 2026-12-10，当前工作树 HEAD `d91558927a45b808f1cc8844128b091247f9b2ac` + 未提交改动（F2 ownership / matrix 检查通过）
契约面：`knowledge-contracts` 1.0.0（`crates/knowledge-contracts/`）

> 本矩阵回答 F2 验收 a3「模块间共享数据有唯一归属方，同一份知识数据不出现两个写入方」。
> 判据：每一份知识数据（表/链表/台账）有且仅有一个 L1 模块是写入方；其它模块只能经该
> 模块的 trait 读取。违反「唯一写入方」即构成 F4 依赖方向违规。

## 1. 十模块数据归属总表（写 / 读 / 不拥有）

| L1 模块 | 唯一写入方（拥有的数据） | 只读引用（不拥有） | 不负责（交给谁） |
|---|---|---|---|
| Knowledge Store | 知识卡表（`kc-`） | — | 编排 / 候选边 / 实体关系 / 评分 / revision |
| Ingestion | 摄取作业状态 | 来源条目本体 | 知识卡落库（→ Knowledge Store）/ 检索 / 插件管理 |
| Entity & Relation | 实体引用表（`ker-`）+ 关系边表（`krel-`） | 事实正文 | 候选边审核 / STIX 导出 / 事实正文 |
| Evidence | 证据台账 + 内容哈希对账 | 证据/产物正文 | 正文存储 / 校验 / 语义评分 |
| Knowledge Graph | 候选边表 + 审核日志表 | 已批准实体/关系（→ Entity & Relation） | 实体登记 / 知识卡创建 / 自动合并 |
| Retrieval | **无**（只读） | 各存储方命中 | 索引构建 / 向量化 / 上下文装配 / 评分 |
| Context | 上下文清单（manifest） | 候选/内容（各源） | 候选打分 / 知识卡存储 / 工具目录 / 记忆 |
| Memory | 三类记忆台账（task/evidence/research） | 证据/产物正文 | 证据正文 / 规划执行 / 知识卡 / revision |
| Version | revision 链表 | 对象本体 | schema 迁移 / 知识卡内容 / 变更评审流程 |
| Evaluation | 评估结果 | 被评估对象 | 被评估对象存储 / 检索执行 / 校验 / 编排 |

**结论**：十个模块的「唯一写入方」互不重叠，每份数据有且仅有一个 L1 归属方。

## 2. 知识表 → 唯一写入方映射（机器实测，全量 26 张）

本表由 `scripts/f2_contract_check.py ownership` 从生产代码实测生成（排除 `crates/**/tests/**`
与 `#[cfg(test)]` 项）。⚠ 标记 = 该写入点在归属文件之外、已登记进 BASELINE 的既存违规，
收敛到归属模块的 trait 是 F4 整改项；**未登记的越界写入会被检查器判 FAIL**。

| 表 / 存储 | 核 | 唯一写入方（L1 模块 / 层次） | 实测写入点（file:line 函数） |
|---|---|---|---|
| `knowledge_card_vectors` | PG | Ingestion | `crates/intel-db/src/embed_worker.rs:506` embed_cards() |
| `knowledge_cards` | PG | Knowledge Store | `crates/intel-db/src/card_repo.rs:250` add_relation()；<br>`crates/intel-db/src/card_repo.rs:141` create_card_tx()；<br>`crates/intel-db/src/card_repo.rs:544` decide_tx()；<br>`crates/intel-db/src/card_repo.rs:661` score_card() |
| `knowledge_card_v2` | SQLite | Knowledge Store | `crates/knowledge-orchestrator/src/knowledge_store_v2_sqlite.rs:330` create()；<br>`crates/knowledge-orchestrator/src/knowledge_store_v2_sqlite.rs:433` update()；<br>`crates/knowledge-orchestrator/src/knowledge_store_v2_sqlite.rs:541` deprecate() |
| `knowledge_card_v2_review_log` | SQLite | Knowledge Store | `crates/knowledge-orchestrator/src/knowledge_store_v2_sqlite.rs:552` deprecate() |
| `knowledge_document_fetch` | SQLite | 非 L1 · L2 抓取面 | `crates/tool-engine/src/document_fetch.rs:851` record_fetch() |
| `knowledge_entity_refs` | PG | Entity & Relation | `crates/intel-db/src/knowledge_graph.rs:1279` project_stix_relationship_candidates()；<br>`crates/intel-db/src/knowledge_graph.rs:325` register_entity_ref_tx() |
| `knowledge_entity_source_assessments` | PG | Entity & Relation | `crates/intel-db/src/batch_review.rs:927` apply_batch() ⚠；<br>`crates/intel-db/src/batch_review.rs:647` undo() ⚠；<br>`crates/intel-db/src/knowledge_graph.rs:1301` project_stix_relationship_candidates()；<br>`crates/intel-db/src/knowledge_graph.rs:381` register_entity_ref_tx()；<br>`crates/intel-db/src/knowledge_graph.rs:758` review_entity_source() |
| `knowledge_entity_source_review_log` | PG | Knowledge Graph | `crates/intel-db/src/batch_review.rs:933` apply_batch()；<br>`crates/intel-db/src/batch_review.rs:653` undo()；<br>`crates/intel-db/src/knowledge_graph.rs:771` review_entity_source() ⚠ |
| `knowledge_entity_sources` | PG | Entity & Relation | `crates/intel-db/src/knowledge_graph.rs:1288` project_stix_relationship_candidates()；<br>`crates/intel-db/src/knowledge_graph.rs:343` register_entity_ref_tx() |
| `knowledge_evidence_provenance` | PG | Ingestion | `crates/intel-db/src/maintenance.rs:250` ingest_report() |
| `knowledge_feedback_candidates` | PG | Ingestion | `crates/intel-db/src/maintenance.rs:225` ingest_report()；<br>`crates/intel-db/src/maintenance.rs:338` promote_feedback_candidate()；<br>`crates/intel-db/src/maintenance.rs:491` reject_feedback_candidate()；<br>`crates/intel-db/src/maintenance.rs:547` reuse_duplicate_candidate() |
| `knowledge_ingest` | SQLite | 非 L1 · L2 来源层 | `crates/plugin-runtime/src/ingest.rs:54` SQL_INSERT_KNOWLEDGE_INGEST |
| `knowledge_ingestion_candidate_evidence` | PG | Ingestion | `crates/intel-db/src/ingestion.rs:1061` process_document_revision() |
| `knowledge_ingestion_candidate_similarity_suggestions` | PG | Ingestion | `crates/intel-db/src/candidate_semantic.rs:312` scan_candidates()；<br>`crates/intel-db/src/candidate_semantic.rs:318` scan_candidates() |
| `knowledge_ingestion_candidate_vectors` | PG | Ingestion | `crates/intel-db/src/candidate_semantic.rs:234` scan_candidates() |
| `knowledge_ingestion_candidates` | PG | Ingestion | `crates/intel-db/src/batch_review.rs:804` apply_batch() ⚠；<br>`crates/intel-db/src/batch_review.rs:586` undo() ⚠；<br>`crates/intel-db/src/ingestion.rs:1015` process_document_revision()；<br>`crates/intel-db/src/ingestion.rs:1137` process_document_revision() |
| `knowledge_ingestion_evidence` | PG | Ingestion | `crates/intel-db/src/ingestion.rs:905` process_document_revision() |
| `knowledge_ingestion_outputs` | PG | Ingestion | `crates/intel-db/src/ingestion.rs:1142` process_document_revision()；<br>`crates/intel-db/src/ingestion.rs:1165` process_document_revision()；<br>`crates/intel-db/src/ingestion.rs:1172` process_document_revision()；<br>`crates/intel-db/src/ingestion.rs:567` process_report()；<br>`crates/intel-db/src/ingestion.rs:574` process_report() |
| `knowledge_ingestion_revision_diffs` | PG | Ingestion | `crates/intel-db/src/ingestion.rs:860` process_document_revision() |
| `knowledge_ingestions` | PG | Ingestion | `crates/intel-db/src/ingestion.rs:511` claim()；<br>`crates/intel-db/src/ingestion.rs:1214` mark_failed()；<br>`crates/intel-db/src/ingestion.rs:1202` process_document_revision()；<br>`crates/intel-db/src/ingestion.rs:604` process_report()；<br>`crates/intel-db/src/ingestion.rs:233` submit_report() |
| `knowledge_relation_evidence` | PG | Entity & Relation | `crates/intel-db/src/knowledge_graph.rs:677` link_relation_evidence_tx()；<br>`crates/intel-db/src/knowledge_graph.rs:1379` project_stix_relationship_candidates() |
| `knowledge_relation_review_log` | PG | Knowledge Graph | `crates/intel-db/src/batch_review.rs:1050` apply_batch()；<br>`crates/intel-db/src/batch_review.rs:567` undo()；<br>`crates/intel-db/src/knowledge_graph.rs:894` decide_relation() ⚠；<br>`crates/intel-db/src/knowledge_graph.rs:816` review_entity_source() ⚠ |
| `knowledge_relations` | PG | Entity & Relation | `crates/intel-db/src/batch_review.rs:1039` apply_batch() ⚠；<br>`crates/intel-db/src/batch_review.rs:563` undo() ⚠；<br>`crates/intel-db/src/knowledge_graph.rs:590` add_relation_tx()；<br>`crates/intel-db/src/knowledge_graph.rs:890` decide_relation()；<br>`crates/intel-db/src/knowledge_graph.rs:1367` project_stix_relationship_candidates()；<br>`crates/intel-db/src/knowledge_graph.rs:812` review_entity_source() |
| `knowledge_review_log` | PG | Knowledge Store | `crates/intel-db/src/card_repo.rs:258` add_relation()；<br>`crates/intel-db/src/card_repo.rs:548` decide_tx() |
| `knowledge_source_entry` | SQLite | 非 L1 · L2 来源层 | `crates/plugin-runtime/src/ingest.rs:48` SQL_RECONCILE_NUCLEI_SOURCE_SNAPSHOT；<br>`crates/plugin-runtime/src/ingest.rs:59` SQL_INSERT_KNOWLEDGE_SOURCE_ENTRY；<br>`crates/plugin-runtime/src/knowledge_review.rs:85` set_review_status() |
| `knowledge_source_review_log` | SQLite | 非 L1 · L2 来源层 | `crates/plugin-runtime/src/knowledge_review.rs:91` set_review_status() |
| `knowledge_source_rights` | SQLite | 非 L1 · L2 来源层 | `crates/plugin-runtime/src/source_rights.rs:196` set_source_rights() |
| `knowledge_source_rights_review_log` | SQLite | 非 L1 · L2 来源层 | `crates/plugin-runtime/src/source_rights.rs:233` set_source_rights() |

**判据说明**：归属按 crate 级判，不按文件级。同一模块内的「内容面 + 状态面」两组写入
（例如 `knowledge_source_entry` 的抓取写入与 `review_status` 迁移）不算两个写入方；
跨 crate 写同一张表才算分裂。

> 上一版本节只列了 7 张表，其中 `knowledge_source_entry` 的 `file:line` 指向
> `crates/context-broker/src/sources/plugin.rs:390/579`，实测该两处位于该文件
> `#[cfg(test)] mod tests`（第 370 行起）的 fixture 辅助函数里，**不是生产写入方**。
> 生产写入方是 `crates/plugin-runtime/src/`（`ingest.rs` 与 `knowledge_review.rs`），已按实测更正。

## 3. SQLite / PG 双核口径（a3 唯一真问题，正面裁决）

### 3.1 事实（F1 前置事实包复算）

`knowledge`（SQLite 运营核，46 行）全仓 `INSERT INTO knowledge` 仅 3 处，均在
`crates/context-broker/src/sources/curated_knowledge.rs:392/394/396` 的 `#[cfg(test)]`
fixture 内，**零生产写入方**。46 行来自 `etl_run_log` 4 行全部 `etl_script=etl_m6.py` /
`etl_version=1.0.0`、target_db=`migrations/platform-dryrun.db`、2026-11-05 一次性灌入，
`source_system` 全部 `rtis-knowledge`。PG 侧 `knowledge_cards` 才是活的知识写入面。

### 3.2 裁定（架构裁定，待产品追认）

1. **L1 Knowledge Store 的唯一写入方 = PG 情报核 `knowledge_cards`**。
2. **SQLite `knowledge` 表降级为「只读投影/缓存」**，不纳入 L1 契约写入面；
   任何模块不得新增对 `knowledge` 表的生产写入。
3. 「唯一归属」按核分别成立：运营核（SQLite）只读、情报核（PG）读写；**同一份知识
   数据的写入方唯一（PG）**，不存在双写。

> 追认点：若产品决定「运营核也要可写」，则需把 SQLite `knowledge` 表声明为第二
> Knowledge Store 实现，并明确其写入方与 PG 侧的关系（投影同步方向），否则按本裁定执行。

## 4. 与 F1 违规的关系

- **V-01**（`intel-db` 存储层反向依赖 7 上层引擎）：本契约 crate 已证明「纯契约不依赖
  上层引擎」（`cargo tree -p knowledge-contracts` 只有 domain/serde/serde_json），
  Knowledge Store 的拆分目标 = F1 的 15.3% 纯仓储，本矩阵是其落点依据。
- **O-02**（`unified-search` / `plugin-orchestrator` 依赖 `intel-db`）：V-01 拆出
  `knowledge-store` 后，这两条边须重定向到 `knowledge-store`（纯仓储），本矩阵的第 1 列
  即重定向后的唯一写入方。
