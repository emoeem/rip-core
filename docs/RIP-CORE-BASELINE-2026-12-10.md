# RIP Core 本轮接手基线（2026-12-10）

对象：`docs/HANDOVER-RIP-CORE-COMPLETION.md` 规定的 H0「接手检查 + 建立本轮基线」。

本文件只记录**本轮实测**，不复用历史快照。历史数字（249 测试组 / 1816 passed）
是上一轮工作树状态，不能直接当作本轮通过证据；下表是本轮亲跑结果。

## 1. 工作区保护

| 项 | 状态 |
|---|---|
| 分支 | `main` |
| 交接文档记录基线 commit | `d91558927a45b808f1cc8844128b091247f9b2ac` |
| `git status --porcelain` 条目 | 92 modified + 41 untracked（接手时） |
| 禁止动作 | commit / push / reset / clean / stash / checkout / rebase（本轮未执行任一） |
| 受保护文件 | `Cargo.toml`、`docs/RIP-CORE-EXTRACTION.md`、`docs/RIP-CITATION-AUDIT-R5.md`（本轮未改动） |

## 2. 环境事实

| 项 | 值 |
|---|---|
| OS | CachyOS（Arch 系） |
| rustc / cargo | 1.99.1 |
| CPU | 16 核 |
| 容器 | 不可用（podman rootless 失败：`newuidmap: Could not set caps`） |
| root/sudo | 无（`sudo` 被 `no new privileges` 拦） |
| PostgreSQL | 宿主无 server 包；本轮自建无 root 便携实例（见 §3） |

## 3. 隔离 PostgreSQL 18 测试环境（本轮新建）

CI 的 postgres job 用 `containerfiles/rip-pg17/Dockerfile` 起容器；本机无容器能力，
因此按「同一扩展集合、同一迁移路径、同一 fail-closed 口径」自建等价物：

- 位置：`/media/emo/code/pensting/.rp-h0`（仓库外，不入 `rip-core`，不影响 git 状态）
- PostgreSQL 18.7 + pgvector 1.0.0 + ParadeDB pg_search 0.28.0 + pg_jieba（仓库内源码编译）
- 端口 55433，`127.0.0.1` only，`unix_socket_directories` 指向工作区
- 每次运行前 `DROP DATABASE rip_test` 重建，等价于 CI 的 fresh 容器；装载
  `vector` / `pg_search` / `pg_jieba` 三扩展并断言 `public` 表数为 0 才继续
- 驱动脚本：`.rp-h0/pg-job.sh`（单进程内起停，沙箱下后台进程无法跨调用存活）

中文分词已实测可用：

```
SELECT to_tsvector('jiebaqry','文件上传绕过getshell');
-- 'getshell':4 '上传':2 '文件':3 '绕过':3
```

## 4. 质量门实测

| 门 | 命令 | 结果 |
|---|---|---|
| 格式 | `cargo fmt --all -- --check` | PASS（exit 0） |
| 全量测试 | `cargo test --offline --workspace --no-fail-fast` | **1816 passed / 0 failed / 6 ignored**，218 个 test binary |
| 静态检查 | `cargo clippy --offline --workspace --all-targets -- -D warnings` | PASS（exit 0） |
| 三分架构 | `python3 scripts/arch_three_way_check.py` | **RESULT: PASS, violations=0** |
| 分层依赖 | `python3 scripts/arch_dep_check.py` | rule-violations=0 new=0 stale-baseline=0 stale-contract=0；same-layer=26 contract=29 |
| 领域耦合 | `python3 scripts/arch_domain_coupling_check.py` | violations=0 data_errors=0 |
| 编译期资源 | `python3 scripts/core_compile_asset_audit.py` | **CORE_COMPILE_ASSETS=PASS**，missing=0 outside-workspace=0 |
| 文档门禁 | `python3 scripts/verify_gates.py --gate 5` | PASS |
| 空白字符 | `git diff --check` | 干净 |

独立包（workspace `exclude`，各自 manifest）：

| 包 | fmt | test |
|---|---|---|
| `retrieval-fusion` | PASS | 4 passed / 0 failed |
| `tool-state-machine` | PASS | 3 passed / 0 failed |
| `report-contract` | PASS | 4 passed / 0 failed |

合计 11 passed，与交接文档历史值一致。

### 4.1 与历史记录的差异（必须记住）

| 项 | 历史 | 本轮实测 | 说明 |
|---|---|---|---|
| `arch_dep_check.py` crate 边数 | 114 | **122** | 工作树在历史快照后有新增依赖边；规则违规仍为 0 |
| 测试组数 | 249 | 218 个 binary | 统计口径不同（历史按 test result 行，本轮按 `Running` 行） |

## 5. 隔离 PostgreSQL 上的真实集成结果

全部使用 `RP_TEST_PG_DSN` + `RP_REQUIRE_PG_TESTS=1`（不是 skip 后的假绿）。

| 包 | 结果 | 覆盖要点 |
|---|---|---|
| `intel-db`（全包） | **67 passed / 0 failed / 0 skipped** | `phase7_maintenance` 8、`knowledge_governance` 5、`reports_pg` 4、`skill_entity_mapping` 2、`unified_knowledge_relations` 3 等 |
| `knowledge-orchestrator`（全包） | **64 passed / 0 failed** | `run_manifest` 12、`search_hybrid` 3 —— `unified_search_bm25_vector_hybrid_with_prefilters` 证明确实跑在 pg_search BM25 + pgvector 上 |
| `plugin-orchestrator`（全包） | 5 passed / 1 failed | 见 §5.1 |
| `phase7_maintenance`（CI 同名单测） | **8 passed** | 与 CI 命令逐字一致 |

### 5.1 `plugin-orchestrator` 唯一失败的定性

测试：`pinned_attack_bundle_projects_real_relationships_to_isolated_postgres_candidates`
（`crates/plugin-orchestrator/tests/stix_toolrun.rs:460`）

```
assert_eq!(relation_count as u64, first_relation_total);
  left: 21664   right: 21663
```

定性证据：

1. 单跑该测试 → **通过**。
2. 整包串行跑 → 多 1 行。
3. 库内实际分布（同一 fresh 库，整包跑完）：
   - `stix2.1:knowledge.attack-stix:0.1.2` = 21663 行
     （USES 18419 / MITIGATED_BY 1477 / DETECTS 707 / USES_TOOL 556 /
     SUBTECHNIQUE_OF 479 / REFERENCES 26）
   - `stix2.1:knowledge.candidate-only:0.1.2` = 1 行（DETECTS）
4. 该断言用 `WHERE relation_source='stix2.1:knowledge.attack-stix:0.1.2'` **精确等值**，
   `candidate-only` 那条不匹配。多出来的 1 行来自 `stix_export.rs` 的
   `seed_approved_edge` 种入的同源 candidate 边 `krel-export-1`——两个 test binary
   共用同一个 `rip_test` 库，谁先跑谁污染后跑的计数。
5. CI 的 postgres job 只跑 4 个目标
   （`phase7_maintenance`、`run_manifest`、`report_generation_e2e`、`reports_pg`），
   **不含 `plugin-orchestrator`**；rust job 无 `RP_TEST_PG_DSN`，该用例 SKIP。

结论：**执行顺序敏感的测试隔离缺陷，非产品缺陷**。修复属 H2/H1 测试基建批次
（给 STIX 投影测试加独立 schema/workspace 隔离），不改变产品行为。本轮如实记录，
不掩盖为「全绿」。

## 6. 基线结论

- 三条架构门禁、资源审计、格式、clippy、文档门禁全部通过，说明本轮工作树在
  **结构与规范层面干净**。
- 全量 1816 用例零失败，说明 Kernel 现有行为面稳定。
- PostgreSQL 侧 `intel-db` / `knowledge-orchestrator` 两组真实集成全绿，
  说明「自建无容器 PG」这条路可以支撑后续 H1/H2 的 live 集成证据。
- 唯一红灯是测试隔离缺陷，已定性并列入 H2 修复项。

下一阶段从 **H1 KnowledgeStore v2 PostgreSQL Adapter** 开始。
