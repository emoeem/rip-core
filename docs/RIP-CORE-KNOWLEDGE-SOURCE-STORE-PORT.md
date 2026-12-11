# Plugin Knowledge Source Store Port

| 项 | 值 |
|---|---|
| 状态 | 第一阶段完成；接口仍属实验性，不承诺 SemVer 稳定 |
| 日期 | 2026-12-10 |
| 实现 | `crates/plugin-runtime/src/ingest.rs` + `ingest/sqlite_store.rs` |
| 外部调用测试 | `crates/plugin-runtime/tests/knowledge_source_store_port.rs` |

## 1. 为什么要拆

`plugin-runtime::ingest` 原先同时承担来源解析、Manifest 权限与来源权益校验、批次编排、SQLite 写入、事务和 dry-run 回滚。这样其他应用即使只想复用摄取流程，也会被具体 SQLite Pool 和目标表结构绑住。

本批先抽出**目标存储端口**，不改变现有解析器、表结构或业务规则。旧入口 `ingest_knowledge_source[_with_opts](&Pool, ...)` 保留，内部改为调用 SQLite Adapter。

## 2. 新接口

```rust
pub trait KnowledgeSourceStore: Send + Sync {
    fn validate_source_rights(&self, manifest: &serde_json::Value)
        -> Result<(), RuntimeError>;
    fn persist(
        &self,
        batch: IngestBatch,
        dry_run: bool,
    ) -> Result<IngestWriteReport, RuntimeError>;
}
```

新的编排入口：

```rust
pub fn ingest_knowledge_source_with_store(
    store: &dyn KnowledgeSourceStore,
    manifest: &serde_json::Value,
    package_dir: &std::path::Path,
    opts: &IngestOptions,
) -> Result<IngestReport, RuntimeError>;
```

`IngestBatch` 是完成解析后的写入批次，保留来源插件身份、语料 ID、RTIS 兼容条目、扩展条目、Nuclei 完整快照标记和统一时间戳。`IngestWriteReport` 返回新增、跳过、变更及正文字节统计。

## 3. 职责边界

| 部分 | 负责内容 | 当前实现 |
|---|---|---|
| Ingestion Orchestrator | Manifest 权限词表、内容类型/Parser 匹配、解析顺序、过滤统计、组装批次 | `ingest.rs` |
| Source Parser / Collector | 读取插件包、解析 Markdown/JSON/STIX/Nuclei、RTIS 旧语料收集 | `ingest/markdown.rs`、`ingest/parsers/`、`ingest/source_collection.rs`、`ingest/nuclei.rs` |
| Store Port | 权益校验、原子持久化、dry-run 不落盘 | `KnowledgeSourceStore` |
| SQLite Adapter | SAVEPOINT / transaction、幂等写入、Nuclei 快照对账执行 | `ingest/sqlite_store.rs` |
| SQL ownership | 两张来源表的真实 SQL statement 常量（由 Adapter 执行） | `ingest.rs`，对齐既有 F2 唯一写入方矩阵 |

SQLite Adapter 仍执行原有两张来源表的写入 SQL、唯一键、`INSERT OR IGNORE`、changed 统计和 Nuclei `upstream_missing` 对账。为了与既有 F2 归属检查保持一致，真实 SQL 语句以 `ingest.rs` 中的常量作为唯一声明，`ingest/sqlite_store.rs` 负责在事务/SAVEPOINT 内执行这些常量；不是重复 SQL，也不是扫描器豁免。dry-run 仍在同一连接中使用 SAVEPOINT，成功或失败均回滚。

## 4. Adapter 实现要求

任何自定义 Adapter 都必须满足：

1. `validate_source_rights` 在解析与持久化前执行；不满足来源权益时 fail closed。
2. `persist` 对一个批次提供原子语义，不得只写入其中一部分后返回成功。
3. `dry_run = true` 时，返回与真实写入同构的计数，但不得留下持久化变更。
4. 保留 `plugin_id + plugin_version + corpus_id` 溯源关系，并按 `IngestBatch` 中的来源快照信息处理。
5. 对 Nuclei 只有在 `nuclei_snapshot_complete = true` 时才允许执行缺失项对账；不完整/截断快照不得把未出现的行标记为缺失。

Trait 文档是实现约束，不是编译器可证明的事务保证；每个 Adapter 必须有自己的行为测试。

## 5. 验收

- 旧 SQLite 入口继续通过原有 `plugin-runtime` 全量测试：40 passed、3 ignored；集成测试 1 个新 Store Port consumer test 通过。
- 新增 3 个 integration tests 以外部 crate 视角实现/调用 `KnowledgeSourceStore`：真实解析 Markdown fixture 后接收批次、来源权益拒绝时禁止持久化、Manifest 权限闸在任何 Adapter 调用前拒绝。
- `cargo clippy --offline -p plugin-runtime --all-targets -- -D warnings` 通过。
- `cargo fmt --all -- --check` 与 `git diff --check` 通过。

## 6. 尚未完成的解耦

本批只是第一道存储适配边界，不能宣称 Plugin Knowledge Ingestion 已成为独立、无 RIP 依赖的库：

- Parser / Collector 仍在 `plugin-runtime`，并且 RTIS、Nuclei 来源读取仍有 SQLite `knowledge.db` 结构依赖。
- `CorpusItem`、`ExtendedItem` 和 `RuntimeError` 仍是 `plugin-runtime` 的公开类型，当前接口还不是轻量独立契约 crate。
- Trait 的 `dry_run`、原子性与来源权益语义需继续形成 conformance suite。
- `plugin-runtime` 仍为 `publish = false`，本接口不构成 SemVer 或 crates.io 发布承诺。

特别说明：`knowledge_contracts::ingestion::Ingestion` 是 L1 持久化作业（报告/文档 revision 提交、状态查询）的契约；这里的 `KnowledgeSourceStore` 是 L2 插件来源摄取的目标存储端口。两者的数据归属、生命周期和输入模型不同，不应合并。

## 7. 下一批

1. 为 Store Port 增加可复用 conformance tests：权益拒绝、原子失败、dry-run 零写、重复键、变更统计、完整/不完整快照。
2. 把 `RuntimeError` 与摄取 DTO 从 `plugin-runtime` 依赖面中进一步中性化，再评估是否落到独立 contract crate。
3. 将来源读取适配与纯解析分开，明确哪些 parser 可脱离 RTIS/Nuclei 私有格式复用。
4. 完成外部临时 Cargo workspace 对自定义 Adapter 的编译与行为验收。
