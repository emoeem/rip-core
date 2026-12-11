# ADR-002：SemVer、契约面版本与公共 API 兼容策略

- 状态：已采纳（2026-12-11）
- 决策者：项目 owner（执行计划 E8 批次）
- 取代：无（此前无成文版本策略；`0.2.0` / `publish=false` 没有任何兼容承诺）

## 背景

E8 要把「独立发布的包」和「仓库内实验 crate」区分开，但在本 ADR 之前：

- workspace 内 crate 共用根 `[workspace.package]` 的 `0.2.0`，`publish = false`；四个独立 package（`report-contract` / `retrieval-fusion` / `runner-contracts` / `tool-state-machine`）被根 `Cargo.toml` 的 `exclude` 排除在 workspace 之外，自带版本（`runner-contracts` 仍是 `0.1.0`）。两者都没有 SemVer 承诺，也没有「实验性」的明示；
- `knowledge-contracts` 有独立的 `CONTRACT_PLANE_VERSION = "1.0.0"`，与 cargo 包版本 `0.2.0` 之间没有任何书面关系，改一个 trait 方法不知道该动哪个版本号；
- 没有 public API 基线，破坏性修改只能靠评审者的记忆；
- 机器上没有 `cargo-public-api`（`error: no such command: public-api`），所以「CI 检查破坏性变更」必须给出等价手段，而不是写一条跑不起来的门。

## 决策

### 1. 版本语义

| 阶段 | 判据 | SemVer 承诺 |
| --- | --- | --- |
| experimental | `publish = false` 且未在 E8.5 中被 ADR 指定发布 | 无兼容承诺；破坏性修改只需在 PR 说明 |
| pre-release | `0.y.z` 且 `publish` 为真或已进入独立发布清单 | `0.y` 内向后兼容；`0.y → 0.(y+1)` 允许破坏性变更，须写迁移说明 |
| stable | `>= 1.0.0` 且已发布 | 严格 SemVer：major 才能破坏公共 API；minor 只增；patch 只修 |

当前所有 crate 都是 **experimental**。`rp-api inventory` 的 `stability` 列逐 crate 记录这个判定，不得把 `0.2.0` / `publish=false` 描述为稳定 API。

### 2. 契约面版本 vs 包版本

`CONTRACT_PLANE_VERSION`（`crates/knowledge-contracts/src/lib.rs:66`）表示 **L1 十个契约模块整体**的线格式与语义版本，cargo 包版本表示 **Rust 代码发布物**的版本。两条版本线独立推进：

- 修改 trait 方法签名、错误枚举变体、serde 线格式 → 升 `CONTRACT_PLANE_VERSION`；
- 仅新增 additive 模块 / 新增可选方法（有默认实现）→ 升 `CONTRACT_PLANE_VERSION` 的 minor，不要求包 major；
- 纯重构、文档、内部实现 → 只动包 patch，不动契约面版本。

`crates/knowledge-contracts/src/bin/check_contracts.rs` 已强制「文档版本 == 代码版本 == 必需章节齐全」，本 ADR 不重复该检查，只固定「两条版本线何时联动」。

### 3. 公共 API 基线（等价工具）

机器上没有 `cargo-public-api`，因此用仓库内脚本承担同一职责：

- `rp-api inventory`（E8.1，`crates/api-inventory`，C3 起 Rust 原生）：逐 crate 记录 public items / features / MSRV / license / publish / stability / 运行时依赖，输出 `docs/api/API-INVENTORY.md` 与 `docs/api/api-inventory.json`；
- `rp-api snapshot`（E8.2）：把每个 `pub` 项声明折成一行（跨行签名、`where` 子句、数组字面量、字符串内的括号都已处理），生成 `docs/api/public-api-baseline.txt`；`--check` 比对基线，**删除或改签名 = BREAKING（exit 1）**，新增 = ADDITIVE（同样 exit 1，需显式更新基线）；
- 基线范围默认是 E8.5 的四个独立发布包：`report-contract`、`retrieval-fusion`、`runner-contracts`、`tool-state-machine`；`--all` 可扩到全部 crate；
- CI 步骤 `公共 API 基线检查（独立发布包，破坏性变更即红）` 已接入 `.github/workflows/ci.yml`，同批跑 `cargo test -p api-inventory`（10 例单测 + 6 例 check 契约 + parity/契约依赖回归）：折叠、去重、workspace 继承、契约 crate 不得依赖 database、确定性、BREAKING/ADDITIVE/缺失基线。
- C3（2026-12-11）把两个 Python 脚本整体 Rust 化到 `crates/api-inventory`（bin `rp-api`），Python 版退役；迁移时用 parity 测试逐字节比对过 `inventory` 的 JSON（完全一致）与 `snapshot` 基线（除生成器声明行外一致）。

**已知限制**（写在 `crates/api-inventory/src/lib.rs` 与本 ADR，避免过度信任）：词法快照看不见宏展开、类型别名解析与 `#[doc(hidden)]` 语义；它是「有人动了已发布包的公共面」的绊线，不是 rustdoc JSON 的替代。升级路径：装上 `cargo-public-api` 后用同一基线路径替换实现，ADR 不需重写。

**一个必须记住的坑（2026-12-11 实测）**：`serde_json` 的 `preserve_order` 是 cargo **feature unification 的全局开关**——任何 crate 打开它，整个 workspace 的 `serde_json::Map` 都会从 `BTreeMap` 变成 `IndexMap`，canonical JSON 的键序随之改变。代价是 `crates/registry-plane` 的 `contract::tests::sample_model_provider_passes_and_hash_recomputes` 直接失败（`content_hash 不可复算：manifest 写 0db5f5c6…，实算 5b69f667…`），而单独跑该 crate 是绿的——只有 `cargo test --workspace`（含新加入的 crate）才复现。`crates/api-inventory` 因此**不启用**该 feature，嵌套映射一律 `BTreeMap` 保确定性排序。

### 4. 弃用周期

- stable 之后：先标记 `#[deprecated]` 并至少保留一个 minor 版本，再在下一个 major 删除；
- pre-release：可直接删除，但必须在 PR 与 CHANGELOG 写明；
- experimental：不做弃用流程，但被下游 crate 引用的项删除前必须 `cargo check --workspace --all-targets` 证明无残留引用。

### 5. Feature policy 与 MSRV

- 新 feature 必须是 additive 且默认关闭；`default` 只允许包含「无额外系统依赖」的项；
- MSRV 记录在 `docs/api/API-INVENTORY.md` 的 `MSRV` 列（当前 workspace 统一 `1.99`，`rip-core-hash` 为 `1.97`；四个独立 package 不在 workspace 内，MSRV 由各自 `Cargo.toml` 的 `rust-version` 单独声明）；升 MSRV 视为 minor 级变更，须在 PR 说明；
- 平台条件（`cfg(target_os)`）必须在 inventory 的 crate 详情里可查；新增平台绑定不得依赖 monorepo 根目录相对路径。

### 6. 错误模型

- 契约 crate 继续用 `ContractError { module, reason }` 这类纯 std 错误，不向上暴露 `rusqlite::Error` / `postgres::Error`（`crates/knowledge-contracts/src/error.rs` 既有约定）；
- 引擎层用各自 `EngineError`，跨组件边界只透传 `code` + 分类，不透传 driver 类型（E7 目标）。

## 后果

- 新增/修改公共 API 的人必须跑 `cargo run -p api-inventory --bin rp-api -- snapshot --check docs/api/public-api-baseline.txt`，破坏性变更要同时改基线并在 PR 写迁移说明；
- `docs/api/API-INVENTORY.md` 是「这个 crate 现在暴露什么」的唯一权威清单，评审用它判断 `publish=false` 是否仍然成立；
- 未完成项：E8.3（远程 Git consumer）、E8.4（27 个编译期资源逐项权属）、E8.5（逐包发布 ADR）仍按执行计划推进，本 ADR 只锁定版本与 API 兼容口径。
