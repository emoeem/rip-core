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
