# Knowledge Store 模块契约

**契约版本**：1.0.0（legacy compatibility surface）

> 本 v1 接口保留兼容，不建议新实现采用。其 workspace scope 缺失、JSON filter 未定型且 delete 语义由实现方决定。新消费者应采用并行的 [Knowledge Store v2](knowledge-store-v2.md) 类型化契约。

## 职责声明

Knowledge Store 是 L1 Knowledge Plane 的**最上游**模块，也是**所有知识卡数据的唯一写入方**。它持有知识卡（`kc-` 前缀）的创建、读取、更新、列表、删除五个原语，把「知识数据的物理落库」与「业务编排」彻底分开：任何 L2+ 模块要写知识卡，只能经过本模块的 `KnowledgeStore` trait，不得直写底层表。

## 对外接口契约

```rust
pub trait KnowledgeStore: Send + Sync {
    fn create(&self, card: &Value) -> Result<String, ContractError>;
    fn get(&self, id: &str) -> Result<Value, ContractError>;
    fn update(&self, id: &str, patch: &Value) -> Result<Value, ContractError>;
    fn list(&self, filter: &Value) -> Result<Vec<Value>, ContractError>;
    fn delete(&self, id: &str) -> Result<(), ContractError>;
}
```

方法清单：`create`、`get`、`update`、`list`、`delete`。

## 输入 / 输出

| 方法 | 输入 | 输出 |
|---|---|---|
| `create` | 知识卡载荷（JSON） | 知识卡 id（`kc-` 前缀） |
| `get` | 知识卡 id | 知识卡载荷（JSON）或 `NotFound` |
| `update` | id + 部分字段 patch（JSON） | 合并后的完整知识卡载荷 |
| `list` | 过滤谓词（JSON，含排序/分页） | 知识卡载荷列表 |
| `delete` | 知识卡 id | 空或 `NotFound` |

## 状态与数据归属

- **唯一写入方**：本模块（知识卡表）。
- **读方**：Retrieval、Context、Evaluation、Knowledge Graph（均为只读引用）。
- **当前落点**：知识卡写入逻辑现状在 `intel-db/src/card_repo.rs`（PG 情报核），本契约是其拆分后的纯仓储目标面。

## 不负责什么

- 不负责**编排**（解析派发、向量化、治理 worker 编排）——那是 `knowledge-orchestrator` 的职责。
- 不负责**候选边 / 审核**——那是 Knowledge Graph 的职责。
- 不负责**实体与关系登记**——那是 Entity & Relation 的职责。
- 不负责**评分 / 质量等级**——那是 Evaluation 的职责。
- 不负责**revision / rollback**——那是 Version 的职责。
