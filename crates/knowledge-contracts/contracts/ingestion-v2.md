# Ingestion Engine v2（增量契约）

**契约版本**：2.0.0（与 legacy `Ingestion` v1 并行）

## 目标

把 `intel-db::ingestion` 已有的持久化作业协议暴露为类型化 L1 Port，而不是另造一套状态表。原始内容仍留在 Report / Document 来源权威处，作业表只存引用、请求摘要、状态和结果。

## API

源码：`knowledge_contracts::ingestion_v2`。

- `IngestionJobRequest`：必需 workspace、workspace 内幂等键、类型化来源引用、requester、可选 RunId / TraceId。
- `IngestionJobId`：校验 `ing-` 前缀。
- `IngestionJobState`：精确对应 `PENDING / PROCESSING / REVIEW_PENDING / COMPLETED / FAILED`。
- `IngestionJobSnapshot`：包含 attempt_count、result、failure 和时间戳；状态与结果/错误组合在 adapter 边界 fail-closed 校验。
- `IngestionEngineV2`：`submit/status/retry`；status/retry 都强制 workspace scope。

## 生命周期语义

- 相同 workspace + idempotency key + 相同请求返回同一 job；相同 key 不同请求内容是冲突。
- `attempt_count` 统计成功 claim 次数，不统计 submit/replay 次数。
- `PROCESSING` lease 过期后可被重新 claim；当前 PostgreSQL 存储策略为 30 分钟。
- retry 可 claim `PENDING` / `FAILED`，或 reclaim 过期 `PROCESSING`；未过期 PROCESSING 与已完成作业返回当前状态，不重复执行。
- `REVIEW_PENDING` 表示处理结束但候选进入人工审核；不等于知识卡已批准或发布。
- 本版本不暴露 cancel：持久化词表没有 CANCELLED 状态，且当前 worker 没有安全的取消/回滚协议；不能伪造取消语义。

## PostgreSQL Adapter

`knowledge-orchestrator::PostgresIngestionEngine` 实现该 trait，并委托给现有 `intel-db::ingestion::{submit_report,get_status,retry_ingestion}`；不复制 SQL、不另建表。它把 typed v2 请求映射到当前存储协议 `contract_version=1.0`，因此这是公开 API 的 additive v2，而不是数据库协议升级。

## 验收与限制

- 纯契约单测验证来源/ID/幂等键/状态词表。
- 外部消费者测试验证 workspace 隔离、幂等冲突、失败重试语义。
- Adapter 单测验证五种持久化状态、错误配对 fail-closed、source prefix 校验和请求映射。
- 真实隔离 PostgreSQL adapter conformance：`crates/knowledge-orchestrator/tests/ingestion_v2_pg.rs`，5 项通过，覆盖 submit/status、幂等 replay、同 key 不同请求 conflict、跨 workspace NotFound、并发相同请求只产生一个 job/claim、FAILED 记录与修复来源后 retry、30 分钟 PROCESSING lease reclaim、带候选的 REVIEW_PENDING 且 `published=false`。
- PG 测试在 CI `postgres` job 中使用 PostgreSQL 17.11 disposable service，并设置 `RP_REQUIRE_PG_TESTS=1`；缺失或不可达 DSN 会 fail-fast，不会把 skip 误报为通过。
- 真实数据库测试使用一次性 `rip_h2_ingestion_*` 数据库；不复用 H1 数据库，也不触碰长期业务库。
