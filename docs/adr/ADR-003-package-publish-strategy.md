# ADR-003：独立发布包的发布策略（四选一）

- 状态：已采纳（2026-12-11）
- 决策者：项目 owner（执行计划 E8.5）
- 取代：无（此前四个 crate 都是 `publish = false` 的**独立** package，没有任何发布策略）

## 背景

E8 把以下四个 crate 定为「可独立发布」的候选（`docs/api/API-INVENTORY.md` 的 `Stability` 列全为 `experimental`）。它们已经被根 `Cargo.toml` 的 `exclude` 排除在 workspace 之外（第 14 行：`exclude = ["crates/retrieval-fusion", "crates/tool-state-machine", "crates/report-contract", "crates/runner-contracts"]`），各自带独立 `Cargo.lock` 与 `target/`，用 `cd crates/<name> && cargo build --offline` 单独构建：

| crate | 版本 | 运行时依赖 | 仓库内反向引用 | 公共面 |
| --- | --- | --- | --- | --- |
| `report-contract` | 0.2.0 | serde / serde_json / jsonschema | 2 | 24 items |
| `retrieval-fusion` | 0.2.0 | **无** | 3 | 5 items |
| `runner-contracts` | 0.1.0 | serde_json | 2 | 18 items |
| `tool-state-machine` | 0.2.0 | **无** | 2 | 5 items |

四条可选路径：A 保持仓库内独立 package（不发布）；B 迁出为独立仓库；C 发布到 crates.io；D 继续留在 workspace 但去掉 `publish = false` 作为「准发布」状态。需要一份成文判据，否则下一次有人想「顺手发一下」时没有依据。

## 决策

**采用 A：保持仓库内独立 package，`publish = false` 不动。**

理由按证据排序：

1. **没有外部消费者。** 四个 crate 的引用者全部在本仓库内（2–3 个 workspace 成员）。`cargo tree` 里没有任何外部来源的反向依赖，也没有第三方 issue/PR 要求。发布换不来用户，只会换来「必须保证 0.y 语义兼容」的长期成本。
2. **公共面还在动。** `runner-contracts` 刚在 E1 批次新增 `RunnerEnvironment` 字段（`TerminalParts.environment` 打通），`report-contract` 的 `publish=false` 与 `0.2.0` 说明它仍在版本 0 的自由期。按 ADR-002，experimental 阶段不做兼容承诺；一旦发布就要承诺。
3. **发布不是「git 上有」，而是一串运维责任：** crates.io token 轮换、yank 流程、`cargo publish --dry-run` 的干净环境验证、MSRV 公告、RustSec 公告响应、下游破坏性变更的 deprecation 周期。这套责任目前没有 owner。
4. **拆仓库（B）的收益全是组织收益，成本全是工程成本。** 独立仓库意味着跨仓库 CI、版本对齐、跨仓库 refactor 的原子性丢失；本项目当前是单人/小团队推进架构 3.0，原子性比「每个包一个仓库」重要。

## 各路径的切换触发条件

| 路径 | 何时切换到它 | 前置条件（缺一律不做） |
| --- | --- | --- |
| C 发布 crates.io | 出现**仓库外**的真实消费者，且对方明确要求用 crates.io 依赖（而非 git 依赖） | ①该 crate 进入 `>= 0.y` 且连续 2 个 minor 无破坏性变更；②有 owner 承接 token 与 yank；③`cargo publish --dry-run` 在无 `CARGO_HOME` 缓存的干净环境通过；④README/LICENSE 齐备 |
| D 准发布（去掉 publish=false） | 需要一个「可被 git 依赖、但语义上被当成 API」的稳定面给兄弟团队 | ①ADR-002 的 pre-release 承诺生效；②`rp-api snapshot --all` 基线覆盖该 crate；③CI 里有 `cargo package --list` 校验打包内容 |
| B 独立仓库 | 该 crate 的发布节奏与主仓库明确分叉（例如它要支持完全不同的 MSRV 或平台矩阵） | ①跨仓库版本对齐方案与 CI 触发方案成文；②至少一个外部 consumer 已在用；③迁移 ADR 记录首批下游同步方式 |
| A 保持现状 | 以上都不成立时 | 无 |

默认答案是 A。任何一次切换都要新开 ADR，不要在 PR 里顺手改 `publish` 字段。

## 与 E8 其它项的关系

- `docs/api/API-INVENTORY.md` 的 `Stability` 列是判据来源：某 crate 仍标 `experimental` 时，本 ADR 的 A 路径自动成立，不需要每次重新论证。
- `rp-api snapshot` 的默认范围（`crates/api-inventory/src/snapshot.rs` 的 `DEFAULT_CRATES`，四个 crate）与本文的四个候选严格一致；新增候选必须同时改该常量与本 ADR。
- E8.3（远程 Git consumer）验证的是「别的机器能用 git 依赖构建这个包」，这正是 A 路径成立时唯一需要保证的消费方式：固定 URL + 固定 SHA + 空缓存构建。所以 E8.5 选 A 不削弱 E8.3 的价值，反而把 E8.3 变成 A 路径的验收手段。

## 后果

- 四个 crate 继续 `publish = false`；`cargo publish --dry-run` 不在 CI 里跑（跑也没意义，因为不会发布）。
- 一旦有人把 `publish` 改成 true，必须引用本 ADR 的 C 路径前置条件并在 PR 里逐条说明；评审据此拒绝「顺手发布」。
- 未做：E8.3 的远程消费者实测需要联网与一次性临时 `CARGO_HOME`，本轮未执行。
- **许可证缺口（实测）**：仓库根没有 `LICENSE` 文件，四个独立 package 目录内也没有（`report-contract/`、`retrieval-fusion/`、`runner-contracts/`、`tool-state-machine/` 只有 `Cargo.toml`、`src`、`tests`、`Cargo.lock`、`target`）。C 路径上线前必须补齐 LICENSE 并在 `Cargo.toml` 加 `license = "..."`，否则 crates.io 直接拒绝打包。
