//! `KnowledgeStoreV2` 的 SQLite 实现（B3：补齐 conformance 缺失的第二存储）。
//!
//! 结构照 `knowledge_store_v2_adapter.rs`（PG 版）：同一套契约类型 → 存储词形
//! 转换、**合并后完整记录校验**、存储错误 → [`ContractError`] 折叠。差别只在
//! 方言与事务原语：这里用 [`database::Pool`]（rusqlite 连接池）而不是 `PgPool`。
//!
//! 表在 `migrations/045_knowledge_store_v2.sql`：`knowledge_card_v2` +
//! `knowledge_card_v2_review_log`，列名与 CHECK 词表和 PG `knowledge_cards`
//! 逐字对齐。**没有 deleted_at**：契约明示物理删除不在本面，删除语义 =
//! `deprecate`（review_status -> DEPRECATED + append-only 日志），`list` 默认
//! 过滤 DEPRECATED。
//!
//! 租户边界：所有读写 SQL 都带 `workspace_id = ?`。跨 workspace 的
//! get/update/deprecate 一律 [`ContractError::NotFound`]（不泄漏存在性），
//! 与 PG 版逐分支同口径。

use std::path::PathBuf;
use std::time::Duration;

use database::rusqlite::{self, OptionalExtension};
use database::{DbError, DbPath, Pool, PoolConfig};
use domain::kcard::{
    EvidenceLevel, KnowledgeCardId, KnowledgeType, ReviewStatus, RiskFlag, SourceTrust,
    VerificationStatus,
};
use knowledge_contracts::error::ContractError;
use knowledge_contracts::knowledge_store_v2::{
    Deprecation, KnowledgeCardDraft, KnowledgeCardFilter, KnowledgeCardPatch, KnowledgeCardRecord,
    KnowledgeStoreV2, Page, PageRequest, WorkspaceId,
};

const MODULE: &str = "knowledge-store-v2";

/// `knowledge_card_v2` 的完整列清单（get/update/list 共用一份投影）。
const COLUMNS: &str = "knowledge_id, workspace_id, knowledge_type, title, summary, content, \
                       structured_content, confidence, quality_score, verification_status, \
                       review_status, evidence_level, source_trust, ai_derived, \
                       quality_flags_json, created_at, updated_at";

/// SQLite 侧的 [`KnowledgeStoreV2`] 实现。
#[derive(Clone)]
pub struct SqliteKnowledgeStoreV2 {
    pool: Pool,
}

impl SqliteKnowledgeStoreV2 {
    /// 从已有连接池构造（迁移由调用方负责，或调用 [`Self::in_memory`]）。
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// 建一个已经跑完迁移链的进程内内存库。
    ///
    /// 内存库单连接（`DbPath::Memory` 在 `Pool` 里被强制成 1 连接），所以迁移
    /// 和后续读写落在同一个 SQLite 实例上，不会出现「迁移落在另一个空库」的
    /// 假绿。
    pub fn in_memory() -> Result<Self, DbError> {
        Self::in_memory_with_migrations(&Self::migrations_dir())
    }

    /// 同 [`Self::in_memory`]，但指定迁移目录。
    pub fn in_memory_with_migrations(dir: &std::path::Path) -> Result<Self, DbError> {
        let pool = Pool::open(PoolConfig {
            path: DbPath::Memory,
            readonly: false,
            max_connections: 1,
            busy_timeout: Duration::from_secs(5),
        })?;
        database::migrate(&pool, dir)?;
        Ok(Self::new(pool))
    }

    /// 仓库内 `migrations/` 目录（相对 crate 根）。
    fn migrations_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations")
    }

    /// 底层连接池（上层要跑别的 SQL 时用）。
    pub fn pool(&self) -> &Pool {
        &self.pool
    }

    /// 当前库的 `PRAGMA user_version`（建完表应为迁移链尾）。
    pub fn schema_version(&self) -> Result<i64, DbError> {
        self.pool
            .with_conn(|c| c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)))
    }

    /// 只读闭包：把 `ContractError` 从 `DbError` 通道里分离出来。
    ///
    /// `Pool::with_conn` 的错误位只吃 `DbError`（`Database: From<E>`），而本
    /// 实现要往外抛契约错误，所以闭包返回嵌套 `Result`：外层是存储故障，
    /// 内层是契约违反。
    fn read<T>(
        &self,
        f: impl FnOnce(&rusqlite::Connection) -> Result<T, ContractError>,
    ) -> Result<T, ContractError> {
        self.pool
            .with_conn(|conn| Ok::<_, DbError>(f(conn)))
            .map_err(io)?
    }

    /// 写闭包：`BEGIN IMMEDIATE` 事务，**内层 Err 回滚**（不是提交空事务）。
    ///
    /// 语义与 `Pool::with_tx` 一致（IMMEDIATE 抢 RESERVED，冲突走 busy_timeout），
    /// 但多了「契约错误也要回滚」这一层：被拒的 update 必须零副作用
    /// （conformance 的 `case_cross_workspace_update_is_rejected` 直接读回验证）。
    fn write<T>(
        &self,
        f: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<T, ContractError>,
    ) -> Result<T, ContractError> {
        let mut conn = self.pool.get().map_err(io)?;
        let tx = conn.transaction_immediate().map_err(io)?;
        match f(&tx) {
            Ok(value) => {
                tx.commit().map_err(io)?;
                Ok(value)
            }
            Err(err) => {
                // 显式回滚；失败也不吞原错误（Drop 时还会兜底回滚一次）。
                if let Err(re) = tx.rollback() {
                    eprintln!("knowledge_store_v2_sqlite: rollback failed: {re}");
                }
                Err(err)
            }
        }
    }
}

fn invalid(reason: impl Into<String>) -> ContractError {
    ContractError::Invalid {
        module: MODULE,
        reason: reason.into(),
    }
}

fn io(error: impl std::fmt::Display) -> ContractError {
    ContractError::Io {
        module: MODULE,
        reason: error.to_string(),
    }
}

fn not_found(id: &KnowledgeCardId) -> ContractError {
    ContractError::NotFound {
        module: MODULE,
        id: id.to_string(),
    }
}

/// 存储词形 → 契约词表；不认识的值说明库被写坏，报 Invalid 而不是静默降级。
fn vocabulary<T>(
    value: &str,
    parse: fn(&str) -> Result<T, domain::DomainError>,
) -> Result<T, ContractError>
where
    T: Copy,
{
    parse(value).map_err(|e| invalid(format!("unexpected storage vocabulary: {e}")))
}

/// 合并后记录校验：契约 trait 文档要求校验 merge 结果，而不只是 patch。
///
/// 关键案例：patch 只把 `source_trust` 改成 agent_derived、没带 `ai_derived`，
/// 合并后 `agent_derived && !ai_derived` 必须整笔拒绝——`KnowledgeCardPatch::validate`
/// 是看不出来的（它只看到 `source_trust=Some(..)`、`ai_derived=None`）。
fn validate_merged(
    title: &str,
    confidence: f32,
    source_trust: SourceTrust,
    ai_derived: bool,
) -> Result<(), ContractError> {
    if title.trim().is_empty() {
        return Err(invalid("merged title must not be empty"));
    }
    if !confidence.is_finite() || !(0.0..=1.0).contains(&confidence) {
        return Err(invalid("merged confidence must be finite and within [0,1]"));
    }
    if source_trust == SourceTrust::AgentDerived && !ai_derived {
        return Err(invalid("agent_derived source requires ai_derived=true"));
    }
    Ok(())
}

fn encode<T: serde::Serialize>(value: &T, label: &str) -> Result<String, ContractError> {
    serde_json::to_string(value).map_err(|e| invalid(format!("{label} is not serializable: {e}")))
}

/// 库内一行：字段保持**存储词形**，映射成契约记录时才解析。
#[derive(Debug, Clone)]
struct Row {
    knowledge_id: String,
    workspace_id: String,
    knowledge_type: String,
    title: String,
    summary: String,
    content: String,
    structured_content: Option<String>,
    confidence: f32,
    quality_score: Option<f32>,
    verification_status: String,
    review_status: String,
    evidence_level: Option<String>,
    source_trust: String,
    ai_derived: bool,
    quality_flags_json: String,
    created_at: String,
    updated_at: String,
}

impl Row {
    fn from_query(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            knowledge_id: row.get(0)?,
            workspace_id: row.get(1)?,
            knowledge_type: row.get(2)?,
            title: row.get(3)?,
            summary: row.get(4)?,
            content: row.get(5)?,
            structured_content: row.get(6)?,
            confidence: row.get(7)?,
            quality_score: row.get(8)?,
            verification_status: row.get(9)?,
            review_status: row.get(10)?,
            evidence_level: row.get(11)?,
            source_trust: row.get(12)?,
            ai_derived: row.get::<_, i64>(13)? != 0,
            quality_flags_json: row.get(14)?,
            created_at: row.get(15)?,
            updated_at: row.get(16)?,
        })
    }

    fn into_record(self) -> Result<KnowledgeCardRecord, ContractError> {
        let knowledge_type = vocabulary(&self.knowledge_type, KnowledgeType::parse)?;
        let review_status = vocabulary(&self.review_status, ReviewStatus::parse)?;
        let verification = vocabulary(&self.verification_status, VerificationStatus::parse)?;
        let source_trust = vocabulary(&self.source_trust, SourceTrust::parse)?;
        let evidence_level = self
            .evidence_level
            .as_deref()
            .map(|v| vocabulary(v, EvidenceLevel::parse))
            .transpose()?;
        let flag_words: Vec<String> =
            serde_json::from_str(&self.quality_flags_json).map_err(|e| {
                invalid(format!(
                    "stored quality_flags_json is not a string array: {e}"
                ))
            })?;
        let quality_flags = flag_words
            .iter()
            .map(|w| vocabulary(w.as_str(), RiskFlag::parse))
            .collect::<Result<Vec<_>, _>>()?;
        let structured_content = self
            .structured_content
            .as_deref()
            .map(serde_json::from_str::<serde_json::Value>)
            .transpose()
            .map_err(|e| invalid(format!("stored structured_content is not JSON: {e}")))?;
        let id = KnowledgeCardId::try_new(self.knowledge_id)
            .map_err(|e| invalid(format!("stored card id is invalid: {e}")))?;
        let workspace_id = WorkspaceId::try_new(self.workspace_id)?;
        Ok(KnowledgeCardRecord {
            id,
            workspace_id,
            knowledge_type,
            title: self.title,
            summary: self.summary,
            content: self.content,
            structured_content,
            confidence: self.confidence,
            quality_score: self.quality_score,
            verification,
            review_status,
            evidence_level,
            source_trust,
            ai_derived: self.ai_derived,
            quality_flags,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

/// 按 `(workspace_id, knowledge_id)` 取一行；跨租户与不存在同解（都是 None）。
fn fetch(
    conn: &rusqlite::Connection,
    workspace: &WorkspaceId,
    id: &KnowledgeCardId,
) -> Result<Option<Row>, ContractError> {
    let sql = format!(
        "SELECT {COLUMNS} FROM knowledge_card_v2 WHERE knowledge_id = ?1 AND workspace_id = ?2"
    );
    conn.query_row(
        &sql,
        rusqlite::params![id.as_str(), workspace.as_str()],
        Row::from_query,
    )
    .optional()
    .map_err(io)
}

impl KnowledgeStoreV2 for SqliteKnowledgeStoreV2 {
    fn create(
        &self,
        workspace: &WorkspaceId,
        draft: KnowledgeCardDraft,
    ) -> Result<KnowledgeCardRecord, ContractError> {
        draft.validate()?;
        let id = KnowledgeCardId::try_new(intel_db::new_entity_id("kc-"))
            .map_err(|e| invalid(format!("generated card id is invalid: {e}")))?;
        let now = domain::time::now_iso();
        let flags = encode(
            &draft
                .quality_flags
                .iter()
                .map(|f| f.as_str().to_string())
                .collect::<Vec<_>>(),
            "quality flags",
        )?;
        let structured = draft
            .structured_content
            .as_ref()
            .map(|payload| encode(payload, "structured_content"))
            .transpose()?;

        let created_at = now.clone();
        self.write(|conn| {
            conn.execute(
                "INSERT INTO knowledge_card_v2
                   (knowledge_id, workspace_id, knowledge_type, title, summary, content,
                    structured_content, confidence, quality_score, verification_status,
                    review_status, evidence_level, source_trust, ai_derived,
                    quality_flags_json, normalized_hash, created_at, updated_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,NULL,?9,?10,?11,?12,?13,?14,NULL,?15,?15)",
                rusqlite::params![
                    id.as_str(),
                    workspace.as_str(),
                    draft.knowledge_type.as_str(),
                    draft.title,
                    draft.summary,
                    draft.content,
                    structured,
                    draft.confidence,
                    draft.verification.as_str(),
                    ReviewStatus::Discovered.as_str(),
                    draft.evidence_level.map(|l| l.as_str().to_string()),
                    draft.source_trust.as_str(),
                    i64::from(draft.ai_derived),
                    flags,
                    created_at,
                ],
            )
            .map_err(io)?;
            Ok(())
        })?;

        let row = self
            .read(|conn| fetch(conn, workspace, &id))?
            .ok_or_else(|| not_found(&id))?;
        row.into_record()
    }

    fn get(
        &self,
        workspace: &WorkspaceId,
        id: &KnowledgeCardId,
    ) -> Result<KnowledgeCardRecord, ContractError> {
        self.read(|conn| fetch(conn, workspace, id))?
            .ok_or_else(|| not_found(id))?
            .into_record()
    }

    fn update(
        &self,
        workspace: &WorkspaceId,
        id: &KnowledgeCardId,
        patch: KnowledgeCardPatch,
    ) -> Result<KnowledgeCardRecord, ContractError> {
        patch.validate()?;
        let row = self.write(|conn| {
            let mut row = fetch(conn, workspace, id)?.ok_or_else(|| not_found(id))?;
            if let Some(title) = patch.title.clone() {
                row.title = title;
            }
            if let Some(summary) = patch.summary.clone() {
                row.summary = summary;
            }
            if let Some(content) = patch.content.clone() {
                row.content = content;
            }
            if let Some(payload) = patch.structured_content.clone() {
                row.structured_content = payload
                    .as_ref()
                    .map(|v| encode(v, "structured_content"))
                    .transpose()?;
            }
            if let Some(confidence) = patch.confidence {
                row.confidence = confidence;
            }
            if let Some(verification) = patch.verification {
                row.verification_status = verification.as_str().to_string();
            }
            if let Some(evidence_level) = patch.evidence_level {
                row.evidence_level = evidence_level.map(|l| l.as_str().to_string());
            }
            if let Some(source_trust) = patch.source_trust {
                row.source_trust = source_trust.as_str().to_string();
            }
            if let Some(ai_derived) = patch.ai_derived {
                row.ai_derived = ai_derived;
            }
            if let Some(flags) = patch.quality_flags.clone() {
                row.quality_flags_json = encode(
                    &flags
                        .iter()
                        .map(|f| f.as_str().to_string())
                        .collect::<Vec<_>>(),
                    "quality flags",
                )?;
            }

            // 合并后完整记录校验（见 validate_merged 文档）。
            validate_merged(
                &row.title,
                row.confidence,
                vocabulary(&row.source_trust, SourceTrust::parse)?,
                row.ai_derived,
            )?;

            row.updated_at = domain::time::now_iso();
            conn.execute(
                "UPDATE knowledge_card_v2
                    SET title = ?3, summary = ?4, content = ?5, structured_content = ?6,
                        confidence = ?7, verification_status = ?8, evidence_level = ?9,
                        source_trust = ?10, ai_derived = ?11, quality_flags_json = ?12,
                        updated_at = ?13
                  WHERE knowledge_id = ?1 AND workspace_id = ?2",
                rusqlite::params![
                    id.as_str(),
                    workspace.as_str(),
                    row.title,
                    row.summary,
                    row.content,
                    row.structured_content,
                    row.confidence,
                    row.verification_status,
                    row.evidence_level,
                    row.source_trust,
                    i64::from(row.ai_derived),
                    row.quality_flags_json,
                    row.updated_at,
                ],
            )
            .map_err(io)?;
            Ok(row)
        })?;
        row.into_record()
    }

    fn list(
        &self,
        workspace: &WorkspaceId,
        filter: &KnowledgeCardFilter,
        page: PageRequest,
    ) -> Result<Page<KnowledgeCardRecord>, ContractError> {
        // 显式要 DEPRECATED 才包含墓碑，其余情况按契约默认过滤。
        let include_deprecated = filter.review_status == Some(ReviewStatus::Deprecated);
        let offset = i64::try_from(page.offset)
            .map_err(|_| invalid("page offset exceeds portable signed database range"))?;
        // 多取一行判「还有没有下一页」，与 PG 版同法。
        let limit = i64::from(page.limit) + 1;
        let type_filter = filter.knowledge_type.map(|v| v.as_str().to_string());
        let status_filter = filter.review_status.map(|v| v.as_str().to_string());

        let rows = self.read(|conn| {
            let sql = format!(
                "SELECT {COLUMNS} FROM knowledge_card_v2
                  WHERE workspace_id = ?1
                    AND (?2 IS NULL OR knowledge_type = ?2)
                    AND (?3 IS NULL OR review_status = ?3)
                    AND (?4 = 0 OR verification_status = 'VERIFIED')
                    AND (?5 = 0 OR ai_derived = 1)
                    AND (?6 = 1 OR review_status <> 'DEPRECATED')
                  ORDER BY created_at, knowledge_id
                  LIMIT ?7 OFFSET ?8"
            );
            let mut stmt = conn.prepare(&sql).map_err(io)?;
            let iter = stmt
                .query_map(
                    rusqlite::params![
                        workspace.as_str(),
                        type_filter,
                        status_filter,
                        i64::from(filter.verified_only),
                        i64::from(filter.ai_derived_only),
                        i64::from(include_deprecated),
                        limit,
                        offset,
                    ],
                    Row::from_query,
                )
                .map_err(io)?;
            let mut out = Vec::new();
            for row in iter {
                out.push(row.map_err(io)?);
            }
            Ok(out)
        })?;

        let has_more = rows.len() as i64 > i64::from(page.limit);
        let items = rows
            .into_iter()
            .take(page.limit as usize)
            .map(Row::into_record)
            .collect::<Result<Vec<_>, _>>()?;
        let next_offset = if has_more {
            Some(page.offset + u64::from(page.limit))
        } else {
            None
        };
        Ok(Page { items, next_offset })
    }

    fn deprecate(
        &self,
        workspace: &WorkspaceId,
        id: &KnowledgeCardId,
        audit: &Deprecation,
    ) -> Result<KnowledgeCardRecord, ContractError> {
        audit.validate()?;
        let row = self.write(|conn| {
            let mut row = fetch(conn, workspace, id)?.ok_or_else(|| not_found(id))?;
            // 幂等：已废弃就原样返回，不推进 updated_at、不追加第二条日志。
            if row.review_status == ReviewStatus::Deprecated.as_str() {
                return Ok(row);
            }
            let from = row.review_status.clone();
            let now = domain::time::now_iso();
            conn.execute(
                "UPDATE knowledge_card_v2 SET review_status = ?3, updated_at = ?4
                  WHERE knowledge_id = ?1 AND workspace_id = ?2",
                rusqlite::params![
                    id.as_str(),
                    workspace.as_str(),
                    ReviewStatus::Deprecated.as_str(),
                    now,
                ],
            )
            .map_err(io)?;
            conn.execute(
                "INSERT INTO knowledge_card_v2_review_log
                   (knowledge_id, workspace_id, from_status, to_status, decision,
                    actor, reason, created_at)
                 VALUES (?1,?2,?3,?4,'deprecated',?5,?6,?7)",
                rusqlite::params![
                    id.as_str(),
                    workspace.as_str(),
                    from,
                    ReviewStatus::Deprecated.as_str(),
                    audit.actor,
                    audit.reason,
                    now,
                ],
            )
            .map_err(io)?;
            row.review_status = ReviewStatus::Deprecated.as_str().to_string();
            row.updated_at = now;
            Ok(row)
        })?;
        row.into_record()
    }
}
