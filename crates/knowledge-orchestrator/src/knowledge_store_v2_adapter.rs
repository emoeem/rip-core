//! Adapter from the typed workspace-scoped L1 Knowledge Store v2 port to the
//! durable PostgreSQL `knowledge_cards` / `knowledge_review_log`面。
//!
//! 分工：SQL 与事务原语在 `intel-db::card_repo`（F2 唯一写入方矩阵要求写入
//! 只出现在那张文件）；本模块只做三件事——契约类型 ↔ 存储词形转换、
//! **合并后完整记录的校验**（契约 trait 文档明确要求 validate merged
//! record，不只是 patch）、以及 `IntelError` → `ContractError` 的映射。

use domain::kcard::{
    EvidenceLevel, KnowledgeCardId, KnowledgeType, ReviewStatus, RiskFlag, SourceTrust,
    VerificationStatus,
};
use intel_db::card_repo::{self, CardV2Filter, CardV2Row};
use intel_db::{IntelError, PgPool};
use knowledge_contracts::error::ContractError;
use knowledge_contracts::knowledge_store_v2::{
    Deprecation, KnowledgeCardDraft, KnowledgeCardFilter, KnowledgeCardPatch, KnowledgeCardRecord,
    KnowledgeStoreV2, Page, PageRequest, WorkspaceId,
};

const MODULE: &str = "knowledge-store-v2";

/// PostgreSQL-backed implementation of the typed v2 Knowledge Store port.
#[derive(Clone)]
pub struct PostgresKnowledgeStoreV2 {
    pool: PgPool,
}

impl PostgresKnowledgeStoreV2 {
    /// Construct from the shared Intel DB pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn invalid(reason: impl Into<String>) -> ContractError {
    ContractError::Invalid {
        module: MODULE,
        reason: reason.into(),
    }
}

fn map_error(error: IntelError) -> ContractError {
    match error {
        IntelError::Domain(domain::DomainError::InvalidReviewStatus(value)) => {
            invalid(format!("unknown review status in storage: {value}"))
        }
        IntelError::Invalid(reason) => invalid(reason),
        other => ContractError::Io {
            module: MODULE,
            reason: other.to_string(),
        },
    }
}

fn vocabulary<T>(
    value: &str,
    parse: fn(&str) -> Result<T, domain::DomainError>,
) -> Result<T, ContractError>
where
    T: Copy,
{
    parse(value).map_err(|e| invalid(format!("unexpected storage vocabulary: {e}")))
}

fn to_record(row: CardV2Row) -> Result<KnowledgeCardRecord, ContractError> {
    let knowledge_type = vocabulary(&row.knowledge_type, KnowledgeType::parse)?;
    let review_status = vocabulary(&row.review_status, ReviewStatus::parse)?;
    let verification = vocabulary(&row.verification_status, VerificationStatus::parse)?;
    let source_trust = vocabulary(&row.source_trust, SourceTrust::parse)?;
    let evidence_level = row
        .evidence_level
        .as_deref()
        .map(|value| vocabulary(value, EvidenceLevel::parse))
        .transpose()?;
    let quality_flags = row
        .quality_flags
        .iter()
        .map(|value| vocabulary(value.as_str(), RiskFlag::parse))
        .collect::<Result<Vec<_>, _>>()?;
    let id = KnowledgeCardId::try_new(row.knowledge_id)
        .map_err(|e| invalid(format!("stored card id is invalid: {e}")))?;
    let workspace_id = WorkspaceId::try_new(row.workspace_id)?;
    Ok(KnowledgeCardRecord {
        id,
        workspace_id,
        knowledge_type,
        title: row.title,
        summary: row.summary,
        content: row.content,
        structured_content: row.structured_content,
        confidence: row.confidence,
        quality_score: row.quality_score,
        verification,
        review_status,
        evidence_level,
        source_trust,
        ai_derived: row.ai_derived,
        quality_flags,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

fn not_found(id: &KnowledgeCardId) -> ContractError {
    ContractError::NotFound {
        module: MODULE,
        id: id.to_string(),
    }
}

/// 合并后记录校验：契约 trait 文档要求实现方校验 merge 结果，而不只是 patch
/// （例：把 source_trust 改成 agent_derived 必须让最终 ai_derived 为真，即使
/// 本次 patch 没碰 ai_derived 字段）。
fn validate_merged(row: &CardV2Row) -> Result<(), ContractError> {
    if row.title.trim().is_empty() {
        return Err(invalid("merged title must not be empty"));
    }
    if !row.confidence.is_finite() || !(0.0..=1.0).contains(&row.confidence) {
        return Err(invalid("merged confidence must be finite and within [0,1]"));
    }
    if row.source_trust == SourceTrust::AgentDerived.as_str() && !row.ai_derived {
        return Err(invalid("agent_derived source requires ai_derived=true"));
    }
    Ok(())
}

impl KnowledgeStoreV2 for PostgresKnowledgeStoreV2 {
    fn create(
        &self,
        workspace: &WorkspaceId,
        draft: KnowledgeCardDraft,
    ) -> Result<KnowledgeCardRecord, ContractError> {
        draft.validate()?;
        let id = card_repo::create_card(
            &self.pool,
            &card_repo::CardInput {
                knowledge_type: draft.knowledge_type,
                title: draft.title,
                summary: draft.summary,
                content: draft.content,
                structured_content: draft.structured_content,
                confidence: draft.confidence,
                verification: draft.verification,
                evidence_level: draft.evidence_level,
                source_trust: draft.source_trust,
                ai_derived: draft.ai_derived,
                quality_flags: draft.quality_flags,
                workspace_id: workspace.as_str().to_string(),
                donor_caller_id: None,
                donor_channel: None,
            },
        )
        .map_err(map_error)?;
        let row = card_repo::get_card_v2(&self.pool, workspace.as_str(), &id)
            .map_err(map_error)?
            .ok_or_else(|| not_found(&id))?;
        to_record(row)
    }

    fn get(
        &self,
        workspace: &WorkspaceId,
        id: &KnowledgeCardId,
    ) -> Result<KnowledgeCardRecord, ContractError> {
        let row = card_repo::get_card_v2(&self.pool, workspace.as_str(), id)
            .map_err(map_error)?
            .ok_or_else(|| not_found(id))?;
        to_record(row)
    }

    fn update(
        &self,
        workspace: &WorkspaceId,
        id: &KnowledgeCardId,
        patch: KnowledgeCardPatch,
    ) -> Result<KnowledgeCardRecord, ContractError> {
        patch.validate()?;
        let mut conn = self.pool.get().map_err(|e| ContractError::Io {
            module: MODULE,
            reason: IntelError::from(e).to_string(),
        })?;
        let mut tx = conn
            .transaction()
            .map_err(|e| map_error(IntelError::from(e)))?;
        let mut row = card_repo::lock_card_v2_tx(&mut tx, workspace.as_str(), id)
            .map_err(map_error)?
            .ok_or_else(|| not_found(id))?;

        if let Some(title) = patch.title {
            row.title = title;
        }
        if let Some(summary) = patch.summary {
            row.summary = summary;
        }
        if let Some(content) = patch.content {
            row.content = content;
        }
        if let Some(payload) = patch.structured_content {
            row.structured_content = payload;
        }
        if let Some(confidence) = patch.confidence {
            row.confidence = confidence;
        }
        if let Some(verification) = patch.verification {
            row.verification_status = verification.as_str().to_string();
        }
        if let Some(evidence_level) = patch.evidence_level {
            row.evidence_level = evidence_level.map(|level| level.as_str().to_string());
        }
        if let Some(source_trust) = patch.source_trust {
            row.source_trust = source_trust.as_str().to_string();
        }
        if let Some(ai_derived) = patch.ai_derived {
            row.ai_derived = ai_derived;
        }
        if let Some(quality_flags) = patch.quality_flags {
            row.quality_flags = quality_flags
                .iter()
                .map(|f| f.as_str().to_string())
                .collect();
        }

        validate_merged(&row)?;
        row.updated_at = card_repo::save_card_v2_tx(&mut tx, &row).map_err(map_error)?;
        tx.commit().map_err(|e| map_error(IntelError::from(e)))?;
        to_record(row)
    }

    fn list(
        &self,
        workspace: &WorkspaceId,
        filter: &KnowledgeCardFilter,
        page: PageRequest,
    ) -> Result<Page<KnowledgeCardRecord>, ContractError> {
        let storage_filter = CardV2Filter {
            knowledge_type: filter.knowledge_type.map(|v| v.as_str().to_string()),
            review_status: filter.review_status.map(|v| v.as_str().to_string()),
            verified_only: filter.verified_only,
            ai_derived_only: filter.ai_derived_only,
        };
        let offset = i64::try_from(page.offset)
            .map_err(|_| invalid("page offset exceeds portable signed database range"))?;
        let (rows, has_more) = card_repo::list_cards_v2(
            &self.pool,
            workspace.as_str(),
            &storage_filter,
            offset,
            i64::from(page.limit),
        )
        .map_err(map_error)?;
        let items = rows
            .into_iter()
            .map(to_record)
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
        let mut conn = self.pool.get().map_err(|e| ContractError::Io {
            module: MODULE,
            reason: IntelError::from(e).to_string(),
        })?;
        let mut tx = conn
            .transaction()
            .map_err(|e| map_error(IntelError::from(e)))?;
        let row = card_repo::deprecate_card_v2_tx(
            &mut tx,
            workspace.as_str(),
            id,
            &audit.actor,
            &audit.reason,
        )
        .map_err(map_error)?
        .ok_or_else(|| not_found(id))?;
        tx.commit().map_err(|e| map_error(IntelError::from(e)))?;
        to_record(row)
    }
}
