# RIP Core 消费者接入指南

## 1. 当前交付形态

RIP Core 当前仍采用 Monorepo + Cargo Workspace 维护，不要求把 32 个 Workspace package 立即拆成多个 Git 仓库。

消费者可先通过 path dependency 接入已验证的 crate。当前六个 Workspace crate 与四个独立 package（`retrieval-fusion`、`tool-state-machine`、`report-contract`、`runner-contracts`）的外部消费者烟测见 [RIP-CORE-EXTERNAL-CONSUMER-PROOF.md](RIP-CORE-EXTERNAL-CONSUMER-PROOF.md)。

## 2. 本地多项目开发：path dependency

消费者项目的 `Cargo.toml`：

```toml
[dependencies]
knowledge-contracts = { path = "/path/to/rip-core/crates/knowledge-contracts" }
plugin-registry = { path = "/path/to/rip-core/crates/plugin-registry" }
tool-registry = { path = "/path/to/rip-core/crates/tool-registry" }
audit-engine = { path = "/path/to/rip-core/crates/audit-engine" }
runtime-gateway = { path = "/path/to/rip-core/crates/runtime-gateway" }
retrieval-fusion = { path = "/path/to/rip-core/crates/retrieval-fusion" }
tool-state-machine = { path = "/path/to/rip-core/crates/tool-state-machine" }
report-contract = { path = "/path/to/rip-core/crates/report-contract" }
runner-contracts = { path = "/path/to/rip-core/crates/runner-contracts" }
```

注意：

- 只添加应用实际使用的 crate，不要依赖整个 Workspace。
- crate 内部的 `workspace = true` 依赖由 RIP Core 自己的根 Workspace 解析。
- 当前仓库的离线构建使用 `vendor/`；外部项目若要离线构建，需要按其供给策略提供同等依赖源。
- 路径依赖适合本地联调，不应把开发机绝对路径写入发布产物或共享模板。

## 3. 跨仓库开发：Git dependency

在确认目标仓库地址、版本标签和发布策略后，可以使用 Git dependency。以下是模板，需把 URL 与 revision 替换为实际已发布的 RIP Core 仓库坐标：

```toml
[dependencies]
knowledge-contracts = { git = "[RIP_CORE_GIT_URL]", rev = "[IMMUTABLE_COMMIT]" }
plugin-registry = { git = "[RIP_CORE_GIT_URL]", rev = "[IMMUTABLE_COMMIT]" }
```

建议固定不可变 commit 或 release tag，不使用浮动 branch 作为生产依赖。

## 4. 依赖选择原则

| 目标能力 | 建议入口 | 注意事项 |
|---|---|---|
| 知识领域接口契约 | `knowledge-contracts` | 当前最轻的知识契约入口；不提供存储实现 |
| 插件知识源摄取（实验性） | `plugin-runtime::KnowledgeSourceStore` | 可注入自定义目标存储；仍依赖 plugin-runtime 的解析 DTO/错误类型，尚非稳定 SDK |
| 通用 RRF / MMR 排名融合 | `retrieval-fusion` | 零第三方依赖的独立 package；MMR 默认使用词面 Jaccard，不是向量语义相似度 |
| 工具执行状态机 | `tool-state-machine` | 零第三方依赖的独立状态/跃迁契约；不包含持久化和 Runner 派发 |
| 报告数据模型与校验 | `report-contract` | 独立 Report IR v1 + fail-closed JSON Schema 校验；不包含渲染、数据库或报告存储 |
| 上下文装配契约 | `knowledge_contracts::context::Context` | `Broker<M>` 已实现 assemble / expand / budget_report；v1 使用 JSON Value，DTO 仍依赖 context-broker/domain |
| Plugin Knowledge Parser | `plugin_runtime::KnowledgeSourceParser` | 可注入现有白名单内容类型的解析器；权限/来源快照/存储仍由 Orchestrator 管理 |
| Tool Runner（执行面） | `runner-contracts::RunnerV2` | 独立 package，只有 serde_json 依赖；不含 Engine/DB。Python Worker RunnerV2、Engine-backed cancel 与 Artifact metadata bridge 已接入；通用 orchestrator、Container/Native adapter 和 artifact materialization 尚未完成 |
| Tool Runner（兼容生命周期面） | `tool_engine::RunDriver` | 旧接口仍接收 `&Engine`，只作为兼容 facade；新 runtime adapter 应优先实现 `RunnerV2` |
| Knowledge Store v2 | `knowledge_contracts::knowledge_store_v2::KnowledgeStoreV2` | workspace-scoped typed API；`knowledge-orchestrator::PostgresKnowledgeStoreV2` 已通过 6 项真实隔离 PG conformance |
| Ingestion Engine v2 | `knowledge_contracts::ingestion_v2::IngestionEngineV2` | typed durable job API；`PostgresIngestionEngine` 已通过 5 项真实隔离 PG conformance，CI PostgreSQL job 已接入 |
| 上下文清单存储 | `context-broker::ContextManifestStore` | 可注入自定义 Manifest 存储；Broker 的领域 DTO 仍依赖 context-broker/domain |
| 工具 Manifest 注册与校验 | `tool-registry` | 依赖 `database`、`domain`，需理解当前存储适配面 |
| 插件 Manifest 与静态生命周期 | `plugin-registry` | 编译期依赖仓库根 `schemas/` 资产；接入时必须验证资产打包 |
| 审计事件流 | `audit-engine` | 依赖 `database` 与 `domain` |
| Runner 健康探测与调度网关 | `runtime-gateway` | 依赖 `tool-engine`、`database` 与 `domain` |

## 5. 升级与兼容

Workspace package 版本当前为 `0.2.0`，独立 `runner-contracts` 当前为 `0.1.0`；尚未建立面向外部消费者的稳定 SemVer 承诺。正式承诺前：

1. 不要把 crate 版本号等同于 API 稳定保证。
2. 消费者固定 Git revision，并在自身仓库锁定 Cargo.lock。
3. 升级前运行 `scripts/core_external_consumer_smoke.sh` 及消费者自己的集成测试。
4. 对公开类型、trait、错误枚举和序列化字段的破坏性变更，必须单独记录 ADR。
5. 数据库迁移与业务 schema 需由应用层明确管理，不能假设 crate 会自动创建完整业务数据库。

## 6. 当前限制

本指南提供的是可运行的开发期接入方式，不是正式发行承诺。当前六个 Workspace crate 与四个独立 package（含 `runner-contracts`）的消费者 smoke 已通过；Plugin Knowledge Source Store Port 另有 crate integration-test consumer 验证。Git dependency 网络解析、独立发行包、完整 SemVer 兼容矩阵及其余候选模块仍未完成验收。
