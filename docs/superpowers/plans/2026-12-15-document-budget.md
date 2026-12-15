# Document Budget Implementation Plan

**Goal**　控制普通资料的传输量和模型调用支出，保留可复核的用量记录。

**Architecture**　文档列表在 PostgreSQL 内按时间与唯一 ID 翻页。模型计量面以序列化后的内容为准，费用面通过 SQLite 事务预留再结算。文档浏览与付费额度独立。

**Tech Stack**　现有 PostgreSQL、rusqlite、serde_json、HF tokenizers、React Query 与 Vitest。复用库内依赖及离线 vendor，不引入远端网关。

**Spec**　2026-12-15 知识库审查的 KB-02、03、04、05、06、10 首批要求，按 [ADR-004](../../adr/ADR-004-workspace-isolation-boundary.md) 隔离工作区。

## Global Constraints

仅使用合成普通文档、临时数据库和模拟账单。示例价格只作验算。保留既有工作树修改，线上数据和配置保持原样。

## Review Focus

- 同一时间戳的相邻文档翻页时，每个 ID 只出现一次。切换工作区后清空游标和详情。
- 同一摘要的来源保持可追溯，引用和标题计入序列化后的开销。
- 超长资料按预算降级或移除，保留合法的 JSON。
- 两个连接争抢同一笔余额，最多一笔成功。任务、日、月均检查。
- 计费结果未知时保留预留，补账重复提交结果一致，冲突账单报错。

## Steps

1. 在 `crates/intel-db/src/document_repo.rs` 提供 `list_documents_page`，由 `rp-doc list` 和 `GET /api/documents` 透传 `limit` 与 `cursor`。只在分页模式追加 `has_more` 和 `next_cursor`。测试从仓储公开入口到工作台的翻页、越界、旧响应与空页行为，使用隔离 PostgreSQL、Python unittest 和 `web/tests/documents-smoke.test.tsx`。
2. 在 `crates/context-broker` 经公开装配结果验证计量。使用合成资料重现短摘要、超长标题和重复引用，核对序列化结果、记录及知识预算。用 `cargo test --offline --locked -p context-broker` 的相关回归验证。
3. 为付费调用增加工作区、项目和任务维度的用量预留、结算及查询。固定测试费率下 6000 入、800 出应为 18400 微元。通过真实 SQLite 连接和模拟用量验证超额、并发、重启与幂等补账。
4. 核对变更和离线编译，记录费用单位、默认行为、运行参数及尚待真实账单确认的计量偏差。
