//! knowledge-orchestrator：RIP3 情报核编排层（ADR-0003 裁决 2/3/4 的编排面）。
//!
//! 职责：把上层引擎（tool-engine / tool-registry / runtime-gateway /
//! document-router / research-engine / verification-engine / report-engine）
//! 与仓储/领域面（intel-db 的 card_repo / ingestion / ir / run_pins /
//! search_cache 等）**串成一条可派发的编排链**：解析（parser）、向量化
//! （embed_worker）、治理（gov_worker）、检索（search）、可复现封存
//! （run_manifest）、语义候选（candidate_semantic）、性能基准（bench）。
//!
//! 依赖方向单向：knowledge-orchestrator → intel-db → database/domain。
//! 本 crate 不承载存储 schema，不承载领域模型，只承载「如何用上层引擎驱动
//! 下层仓储」的编排逻辑（item1 V-01 拆分的编排半片）。

pub mod bench;
pub mod candidate_semantic;
pub mod embed_worker;
pub mod gov_worker;
pub mod ingestion_adapter;
pub mod knowledge_store_v2_adapter;
pub mod knowledge_store_v2_sqlite;
pub mod parser;
pub mod retrieval_adapter;
pub mod run_manifest;
pub mod search;

pub use ingestion_adapter::PostgresIngestionEngine;
pub use knowledge_store_v2_adapter::PostgresKnowledgeStoreV2;
pub use knowledge_store_v2_sqlite::SqliteKnowledgeStoreV2;
