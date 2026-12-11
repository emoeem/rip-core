# CHANGELOG

格式遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，
版本语义遵循 [SemVer](https://semver.org/lang/zh-CN/)（`0.y.z` 阶段：`y` 自增
视为可能破坏兼容）。公共 API 的破坏性变更必须同时更新
`docs/api/public-api-baseline.txt`（`scripts/public_api_snapshot.py --check` 会拦）。

## [Unreleased]

### Added

- **P11 上下文与记忆层**（方案：`docs/phase11/CONTEXT-AND-MEMORY-PLAN.md`）
  - `context-broker`：`WorkspaceId` + `assemble_in / manifest_in / items_in /
    expanded_tokens_in / ref_events_in`，读面 SQL 下推到 `workspace_id`；
    迁移 `038_context_workspace_scope.sql`。
  - 新 crate `memory-plane`：Runtime / Documents / Space 三源同一 `MemorySource`
    trait，写入按 `content_sha256` 幂等、revision 只追加；迁移 `039_memory_plane.sql`。
  - `context-broker::strategy`：`StrategyKind::{Relevance, CheapestFirst}` +
    `Broker::assemble_with_strategy`（默认入口等价 `Relevance`，历史行为不变）。
  - `context-broker::fold`：折叠账本 `compress / decompress / search_context / status`，
    `FoldSummary.facts[]` 保真清单是硬门；迁移 `040_context_fold.sql`。
  - `rp-context-econ`（`crates/context-broker/src/bin/rp-context-econ.rs`）：折叠经济学
    只读报表，Rust 实现（取代先前的 Python 版），`--self-test` 用内存库 + 真实迁移自证算术。
- `docs/phase10/SUPPORT-AND-UNSUPPORTED.md`：已验证平台、明确不支持的项、版本承诺。
- CI `python-workers` job 新增「架构检查器实跑」与「折叠经济学自证」两步。

- **B3 可替换解析层（2026-12-11）**
  - `plugin-runtime`：新增 `ParserRegistry`（`ingest/parser_port.rs`）。按
    **(content_kind, parser 键) 配对**注册覆盖，粒度精确到 `KIND_PARSER` 的那一对；
    未注册回落 `BuiltinKnowledgeSourceParser`，默认行为不变。注册表只换
    「怎么从包目录解析出条目」——manifest 权限、parser 键白名单、license 策略、
    `max_entries` 截断、kind 一致性校验、持久化仍由编排面执行，
    所以未在白名单里的配对即使注册也报 `ingest_kind_parser_mismatch`。
  - `crates/plugin-runtime/tests/parser_registry_port.rs`：4 例钉住默认零变化、
    覆盖只影响自身配对、白名单不可绕过、跨 kind 输出被拒。

- **B4 检索质量门与跨后端口径（2026-12-11）**
  - `retrieval-fusion::metrics`（新增模块，零依赖）：`QueryMetrics` /
    `AggregateMetrics` / `QualityThresholds` / `GateVerdict`，把 Recall@K、
    Precision@K、MRR、NDCG@K 与判据下沉到 DB-agnostic 层；SQLite（FTS5）与
    PostgreSQL（pg_search bm25）共用同一份实现，避免两个后端各算各的。
  - `knowledge-orchestrator::bench` 的四个指标函数改为委托给该模块（同名薄封装，
    数值语义不变，原钉值单测保持绿）。
  - 新增固定语料质量门两侧用例：`crates/search-engine/tests/quality_gate_fixed_corpus.rs`
    （SQLite，3 例）与 `crates/knowledge-orchestrator/tests/retrieval_quality_gate_pg.rs`
    （PG，3 例，无 DSN 时跳过）；PG 侧已挂进 CI 的 PostgreSQL job。
  - 公共 API 基线追加 12 行（新增 11 项 + `metrics` 模块声明），`verdict: ADDITIVE`，
    按 `docs/api/API-COMPATIBILITY-POLICY.md` §3.1 走的是纯新增路径。

- **E10 收口批次（2026-12-11）**
  - `api-inventory`（bin `rp-api`）：公共 API 面工具 Rust 化，Python 两脚本退役；
    `snapshot --check` 进 CI，破坏性变更即红。
  - `observability`（bin `rp-metrics`）：把 perf 账本 / `PERF-PERCENTILES.md` /
    `SOAK-EVIDENCE.md` 渲染成 Prometheus textfile（14 条样本 + `rip_perf_regression`
    判据），写文件走 `.tmp`+rename；`METRICS-AND-ALERTS.md` §5 给 cron 与 4 条规则。
  - R6 服务侧 SLI：`crates/observability/src/slo.rs` + `rp-slo`（错误率/QPS/积压/p95，
    口径 9 条单测守着）+ `rp-slo.{service,timer}` + `docs/operations/SLO.md`。
  - C2 真解包实测：`scripts/check_crate_standalone.sh`（包+锁+vendor，4/4 PASS；
    负控抽掉包内 schema 会红），已接 CI。
  - R8 分相位 profile + 热点修复：新增 `crates/context-broker/src/profile.rs` 与
    `rp-context load --profile`；定位 `plugin:knowledge.cve-v5` 单源 3244ms（144k 条
    APPROVED）；SQL `instr` 预筛后 c=1 p50 3391→509ms（6.7×），吞吐 0.29→1.93 req/s。
  - D3 定时备份制品：`containerfiles/systemd/rp-backup.{service,timer}`（15 分钟节拍、
    Persistent 补跑、备份后自校验、保留策略串在同一条 ExecStart），
    `check_systemd_unit.sh` 扩到 40 PASS。
  - D3 RPO/RTO 实测：`docs/operations/RPO-RTO.md`（3.75MB 库 backup 85ms / restore 14ms，
    恢复全程≈100ms；RPO 取决于备份频率，timer 未做故不作承诺）。
  - D2 容量模型：`docs/phase10/CAPACITY-MODEL.md`（两点线性、0.73 KiB/次、
    安全水位 2.2k dispatch/s），soak 载具以 20k 一档进 CI 防腐坏。
  - R5 报表：`rp-admin key-usage`（按 caller 汇总 active/grace/expired/revoked 与
    未吊销侧/已吊销侧最后使用时刻）+ `database::key_usage` 模块（4 单测）+
    `scripts/tests/test_key_usage_report.py` 5 条判据，进 CI。
  - E2 当前 revision 生产就绪报告：`docs/phase10/PRODUCTION-READINESS-REPORT-2026-12-11.md`
    （矩阵计数 4/6/20/3、十件变化、23 项按「卡在哪」分类、复现脚本）。
  - A3 契约面：根 `[workspace.package] license = "UNLICENSED"` + `LICENSE` 正文，
    `rp-api inventory` 支持缺省继承 + `--require-license` 门禁（缺一个就红），
    `API-INVENTORY.md`/`api-inventory.json` 入库，新增 `docs/api/CONTRACT-MATRIX.md`。
  - `rp-admin migrate`：迁移执行入口（`--dir` 指目录、`--check` 只报待执行），
    `scripts/upgrade_rollback_drill.sh` 用真迁移文件把 v41→v42→恢复走一遍，
    11/11 PASS；`docs/operations/UPGRADE-ROLLBACK-DRILL.md`。
  - `rollout`（bin `rp-rollout`）：灰度/回滚判据——`decide(old,new)` 四态决策表
    （promote/rollback/advance/abort，`abort` 必须人工）+ 零依赖 TCP 探活，
    退出码 0/3/4 供编排直取；`scripts/rollout_drill.sh` 真起两个实例跑五个局面
    6/6 PASS，CI `rust` job 直跑。
  - `containerfiles/systemd/rp-server.service` + `scripts/check_systemd_unit.sh`：
    服务单元与最小权限矩阵，28/28 断言（真 `systemd-analyze verify` +
    `security --offline` 打分 1.5 OK），`docs/operations/SYSTEMD-DEPLOY.md` 给
    权限表与部署/回滚步骤。
  - 两个基准（`assemble_bench` / `multi_runner_failover`）支持 `BENCH_ITERS` 与
    `PERCENTILE` 行；`scripts/perf_percentiles.sh` 落 `PERF-PERCENTILES.md`。
  - `soak_dispatch_latency` + `scripts/soak_dispatch.sh`：10 万次派发零报错、
    窗 p95 无台阶、RSS +71 MiB 判据，落 `SOAK-EVIDENCE.md`。
  - `docs/adr/ADR-004-workspace-isolation-boundary.md`：租户数据面 vs 平台目录面。
  - `scripts/core_remote_git_consumer_smoke.sh`：远程 git revision 消费者冒烟（空
    `CARGO_HOME`，断言 3 处 git 源且无 path 源），进 CI 新 job。
  - `rp-admin drill-backup`：主库被毁后只用归档恢复的演练；
    `scripts/tests/test_api_key_expiry.py` 与 `policy_resolver_matrix` 补密钥轮换/权限矩阵判据。

### Fixed

- `report-contract`：`IR_V1_SCHEMA` 的 `include_str!` 从仓库根
  （`../../../schemas/...`）改为 crate 内副本（`../schemas/...`），解包/发布后自足；
  新增用例 `vendored_schema_matches_repo_authority` 守「副本与仓库根权威文件逐字节一致」。
  公共 API 基线随之更新一行——**类型未变**，变的是该 const 的源码字面量路径。

### Changed

- 迁移链尾 `LATEST_MIGRATION_VERSION` 37 → **40**；`crates/database/tests/
  migrations_*.rs` 的链尾断言改为绑定该常量（常量与清单不同步会红）。
- `docs/architecture-3.0/audit-f4/layers.json` 与 `scripts/three_way_baseline.json`
  登记新包 `memory-plane`（`L2` / `core` / `kernel` 档）。

## [0.2.0]

当前 workspace 统一的版本号（根 `Cargo.toml` 的 `[workspace.package] version`）。
本文件从现在开始记录变更；此前历史见 `docs/SESSION-HANDOFF.md`。
