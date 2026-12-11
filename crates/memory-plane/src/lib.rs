//! 分层记忆平面 P1（docs/phase11/CONTEXT-AND-MEMORY-PLAN.md §3–§6）。
//!
//! 三种 [`MemorySource`] 各有归属：
//! - [`RuntimeMemory`]：常驻记忆，recall 按 importance 排序且受硬上限约束，
//!   超限截断并在 [`RecallOutcome::truncated`] 上报告；
//! - [`DocumentsSource`]：先检索后读，recall 只给标题摘要与引用，[`MemorySource::load`]
//!   才返回正文；
//! - [`SpaceSource`]：SQLite 支撑的长期记忆空间，写入按内容 sha256 幂等，
//!   revision 只追加。
//!
//! 三条纪律（与计划书一致）：
//! 1. workspace 从 schema 到 trait 一路带下去，任何读取路径都按 workspace 精确过滤，
//!    跨 workspace 不可见（fail-closed）；
//! 2. 写入幂等口径是 `(space_id, content_sha256)`；同 subject 不同内容保留为
//!    独立 entry，不自动合并、不自动裁决；
//! 3. `memory_revision` 只追加：本 crate 对该表只有 INSERT 与 SELECT。
//!
//! 本 crate 不复用 `context-broker` 的 `WorkspaceId`（那会形成跨 crate 循环），
//! 自带的 [`WorkspaceId`] 与其同名类型语义一致：去首尾空白后非空、不超过 128 字节。

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod documents;
mod error;
mod model;
mod runtime;
mod space;
mod workspace;

pub use documents::DocumentsSource;
pub use error::MemoryError;
pub use model::{
    estimate_tokens, Importance, MemoryBody, MemoryCandidate, MemoryHit, MemoryQuery, MemoryRef,
    MemoryRevision, MemorySource, MemoryTier, RecallOutcome, SpaceBinding, WriteReceipt,
};
pub use runtime::RuntimeMemory;
pub use space::SpaceSource;
pub use workspace::WorkspaceId;
