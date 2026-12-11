# Retrieval Engine 模块契约

**契约版本**：1.0.0

## 职责声明

Retrieval Engine 提供 BM25 / 向量 / 混合（RRF）检索原语，以及 MMR 去冗余。它是**只读**模块，不拥有任何写入面；检索结果由各存储方提供，本模块只做命中归并、融合与排序。现状分散在 `search-engine` / `rtis-search` / `unified-search` / `context-broker/src/score.rs` 四处，本契约是统一端口面。

## 对外接口契约

```rust
pub trait Retrieval: Send + Sync {
    fn search(&self, query: &Value) -> Result<Vec<Value>, ContractError>;
    fn fuse(&self, channels: &Value) -> Result<Vec<Value>, ContractError>;
    fn diversify(&self, hits: &Value, lambda: f32) -> Result<Vec<Value>, ContractError>;
}
```

方法清单：`search`、`fuse`、`diversify`。

## 输入 / 输出

| 方法 | 输入 | 输出 |
|---|---|---|
| `search` | 后端适配器定义的 JSON 查询形状；必须文档化过滤与分页字段 | 命中列表（按相关度排序） |
| `fuse` | `{channels: [[Hit]], limit?, k?}` | 融合排序列表；同一稳定 ID 跨通道归并 |
| `diversify` | `{hits: [Hit], limit?}` + `lambda` 参数 | 去冗余后的列表；相关分应归一到 [0,1] |

当前有两个具体 Adapter：`search-engine::SearchEngine` 的 search 接受序列化 SearchQuery（keywords / filters / limit / offset），映射到 SQLite FTS5/BM25；`knowledge-orchestrator::retrieval_adapter::PostgresRetrieval` 接受 query / workspace_id / knowledge_type / approved_only / json_contains / limit，映射到 PostgreSQL BM25 + pgvector hybrid search。两个 Adapter 的 fuse/diversify 都复用独立 `retrieval-fusion` package。

注意：v1 trait 仍使用 `serde_json::Value`，请求 schema 尚未统一；后续 v2 应引入 typed `RetrievalRequest` 与 hit envelope。

## 状态与数据归属

- **唯一写入方**：无（只读模块）。
- **数据来源**：各存储方（Knowledge Store / Entity & Relation / 来源插件）。
- **当前落点**：分散四处，本契约统一。

## 不负责什么

- 不负责**索引构建**——那是各存储实现方的职责。
- 不负责**向量化**——那是 Ingestion / embedding worker 的职责。
- 不负责**上下文装配**——那是 Context Engine 的职责。
- 不负责**检索质量评分**——那是 Evaluation 的职责。
