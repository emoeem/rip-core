//! Typed, workspace-scoped Knowledge Store contract.
//!
//! This additive v2 contract deliberately does not replace the legacy JSON v1
//! trait. It makes tenant scope, pagination and deprecation semantics explicit.

use serde_json::Value;

use domain::kcard::{
    EvidenceLevel, KnowledgeCardId, KnowledgeType, ReviewStatus, RiskFlag, SourceTrust,
    VerificationStatus,
};

use crate::error::ContractError;

/// Maximum workspace identifier length accepted by the v2 contract.
pub const WORKSPACE_ID_MAX_LEN: usize = 200;
/// Maximum page size; implementations must reject larger values.
pub const MAX_PAGE_SIZE: u32 = 1_000;

/// Validated workspace scope. Every read and write in v2 requires this value.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WorkspaceId(String);

impl WorkspaceId {
    /// Validate and construct a workspace identifier.
    pub fn try_new(value: impl Into<String>) -> Result<Self, ContractError> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err(ContractError::Invalid {
                module: "knowledge-store-v2",
                reason: "workspace_id must not be empty".to_string(),
            });
        }
        if value.len() > WORKSPACE_ID_MAX_LEN {
            return Err(ContractError::Invalid {
                module: "knowledge-store-v2",
                reason: format!("workspace_id exceeds {WORKSPACE_ID_MAX_LEN} bytes"),
            });
        }
        Ok(Self(value))
    }

    /// Borrow the validated identifier.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Typed input for creating one knowledge card.
#[derive(Debug, Clone)]
pub struct KnowledgeCardDraft {
    /// Knowledge-card vocabulary value.
    pub knowledge_type: KnowledgeType,
    /// Human-readable title.
    pub title: String,
    /// Short summary.
    pub summary: String,
    /// Full card body.
    pub content: String,
    /// Optional type-specific payload.
    pub structured_content: Option<Value>,
    /// Extraction confidence in the inclusive range [0, 1].
    pub confidence: f32,
    /// Verification state.
    pub verification: VerificationStatus,
    /// Optional evidence level.
    pub evidence_level: Option<EvidenceLevel>,
    /// Trust class of the source channel.
    pub source_trust: SourceTrust,
    /// Must be true for AI-derived content.
    pub ai_derived: bool,
    /// Explicit risk flags.
    pub quality_flags: Vec<RiskFlag>,
}

impl KnowledgeCardDraft {
    /// Validate fields shared by every storage implementation.
    pub fn validate(&self) -> Result<(), ContractError> {
        if self.title.trim().is_empty() {
            return Err(ContractError::Invalid {
                module: "knowledge-store-v2",
                reason: "title must not be empty".to_string(),
            });
        }
        if !self.confidence.is_finite() || !(0.0..=1.0).contains(&self.confidence) {
            return Err(ContractError::Invalid {
                module: "knowledge-store-v2",
                reason: "confidence must be finite and within [0,1]".to_string(),
            });
        }
        if self.source_trust == SourceTrust::AgentDerived && !self.ai_derived {
            return Err(ContractError::Invalid {
                module: "knowledge-store-v2",
                reason: "agent_derived source requires ai_derived=true".to_string(),
            });
        }
        Ok(())
    }
}

/// Typed partial update. `None` means unchanged; `Some(None)` clears nullable fields.
#[derive(Debug, Clone, Default)]
pub struct KnowledgeCardPatch {
    /// Replace title when present.
    pub title: Option<String>,
    /// Replace summary when present.
    pub summary: Option<String>,
    /// Replace body when present.
    pub content: Option<String>,
    /// Replace payload; `Some(None)` clears it.
    pub structured_content: Option<Option<Value>>,
    /// Replace confidence when present.
    pub confidence: Option<f32>,
    /// Replace verification state.
    pub verification: Option<VerificationStatus>,
    /// Replace evidence level; `Some(None)` clears it.
    pub evidence_level: Option<Option<EvidenceLevel>>,
    /// Replace source trust.
    pub source_trust: Option<SourceTrust>,
    /// Replace AI-derived marker.
    pub ai_derived: Option<bool>,
    /// Replace all risk flags.
    pub quality_flags: Option<Vec<RiskFlag>>,
}

impl KnowledgeCardPatch {
    /// Validate values present in this patch.
    pub fn validate(&self) -> Result<(), ContractError> {
        if self
            .title
            .as_ref()
            .is_some_and(|title| title.trim().is_empty())
        {
            return Err(ContractError::Invalid {
                module: "knowledge-store-v2",
                reason: "patched title must not be empty".to_string(),
            });
        }
        if self
            .confidence
            .is_some_and(|value| !value.is_finite() || !(0.0..=1.0).contains(&value))
        {
            return Err(ContractError::Invalid {
                module: "knowledge-store-v2",
                reason: "patched confidence must be finite and within [0,1]".to_string(),
            });
        }
        if self.source_trust == Some(SourceTrust::AgentDerived) && self.ai_derived == Some(false) {
            return Err(ContractError::Invalid {
                module: "knowledge-store-v2",
                reason: "agent_derived source requires ai_derived=true".to_string(),
            });
        }
        Ok(())
    }
}

/// Typed list filter. `review_status=None` excludes DEPRECATED records by default.
#[derive(Debug, Clone, Default)]
pub struct KnowledgeCardFilter {
    /// Optional exact knowledge type.
    pub knowledge_type: Option<KnowledgeType>,
    /// Optional exact review status; explicitly set Deprecated to include tombstones.
    pub review_status: Option<ReviewStatus>,
    /// Optional verified-only filter.
    pub verified_only: bool,
    /// Optional AI-derived-only filter.
    pub ai_derived_only: bool,
}

/// Stable offset pagination request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageRequest {
    /// Zero-based offset.
    pub offset: u64,
    /// Requested page size in `1..=MAX_PAGE_SIZE`.
    pub limit: u32,
}

impl PageRequest {
    /// Validate a page request.
    pub fn try_new(offset: u64, limit: u32) -> Result<Self, ContractError> {
        if !(1..=MAX_PAGE_SIZE).contains(&limit) {
            return Err(ContractError::Invalid {
                module: "knowledge-store-v2",
                reason: format!("page limit must be within 1..={MAX_PAGE_SIZE}"),
            });
        }
        offset
            .checked_add(u64::from(limit))
            .filter(|end| *end <= i64::MAX as u64)
            .ok_or_else(|| ContractError::Invalid {
                module: "knowledge-store-v2",
                reason: "page offset exceeds portable signed database range".to_string(),
            })?;
        Ok(Self { offset, limit })
    }
}

/// One typed page. Implementations order records by `(created_at, knowledge_id)`.
#[derive(Debug, Clone)]
pub struct Page<T> {
    /// Records in deterministic order.
    pub items: Vec<T>,
    /// Next offset, absent when the result set is exhausted.
    pub next_offset: Option<u64>,
}

/// Typed knowledge-card view returned by v2 operations.
#[derive(Debug, Clone)]
pub struct KnowledgeCardRecord {
    /// Stable card identifier.
    pub id: KnowledgeCardId,
    /// Owning workspace.
    pub workspace_id: WorkspaceId,
    /// Knowledge type.
    pub knowledge_type: KnowledgeType,
    /// Title.
    pub title: String,
    /// Summary.
    pub summary: String,
    /// Full body.
    pub content: String,
    /// Optional type-specific payload.
    pub structured_content: Option<Value>,
    /// Extraction confidence.
    pub confidence: f32,
    /// Optional quality score.
    pub quality_score: Option<f32>,
    /// Verification state.
    pub verification: VerificationStatus,
    /// Review lifecycle state.
    pub review_status: ReviewStatus,
    /// Optional evidence level.
    pub evidence_level: Option<EvidenceLevel>,
    /// Source trust.
    pub source_trust: SourceTrust,
    /// AI-derived marker.
    pub ai_derived: bool,
    /// Explicit risk flags.
    pub quality_flags: Vec<RiskFlag>,
    /// Creation timestamp in RFC 3339 form.
    pub created_at: String,
    /// Last update timestamp in RFC 3339 form.
    pub updated_at: String,
}

/// Audit identity for a deprecation operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deprecation {
    /// Non-empty actor identifier.
    pub actor: String,
    /// Human-readable reason retained in the append-only review log.
    pub reason: String,
}

impl Deprecation {
    /// Validate audit metadata.
    pub fn validate(&self) -> Result<(), ContractError> {
        if self.actor.trim().is_empty() || self.reason.trim().is_empty() {
            return Err(ContractError::Invalid {
                module: "knowledge-store-v2",
                reason: "deprecation actor and reason must not be empty".to_string(),
            });
        }
        Ok(())
    }
}

/// Workspace-scoped Knowledge Store v2 port.
///
/// Every method includes workspace scope, including lookup by globally unique ID.
/// `deprecate` is a logical lifecycle transition to DEPRECATED plus an append-only
/// review-log entry; physical deletion is intentionally not part of this contract.
pub trait KnowledgeStoreV2: Send + Sync {
    /// Create a card in the specified workspace.
    fn create(
        &self,
        workspace: &WorkspaceId,
        draft: KnowledgeCardDraft,
    ) -> Result<KnowledgeCardRecord, ContractError>;

    /// Read a card only when both ID and workspace match.
    fn get(
        &self,
        workspace: &WorkspaceId,
        id: &KnowledgeCardId,
    ) -> Result<KnowledgeCardRecord, ContractError>;

    /// Apply a typed patch only within the specified workspace.
    /// Implementations must validate the merged record, not only the patch:
    /// for example, changing source_trust to AgentDerived requires the resulting
    /// ai_derived marker to be true even when that marker was not in this patch.
    fn update(
        &self,
        workspace: &WorkspaceId,
        id: &KnowledgeCardId,
        patch: KnowledgeCardPatch,
    ) -> Result<KnowledgeCardRecord, ContractError>;

    /// List a workspace with typed filters and deterministic bounded pagination.
    fn list(
        &self,
        workspace: &WorkspaceId,
        filter: &KnowledgeCardFilter,
        page: PageRequest,
    ) -> Result<Page<KnowledgeCardRecord>, ContractError>;

    /// Transition a card to DEPRECATED and append a review-log entry.
    /// Repeating the same deprecation is idempotent and must not append duplicates.
    fn deprecate(
        &self,
        workspace: &WorkspaceId,
        id: &KnowledgeCardId,
        audit: &Deprecation,
    ) -> Result<KnowledgeCardRecord, ContractError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> KnowledgeCardDraft {
        KnowledgeCardDraft {
            knowledge_type: KnowledgeType::ResearchCase,
            title: "A case".to_string(),
            summary: String::new(),
            content: "body".to_string(),
            structured_content: None,
            confidence: 0.8,
            verification: VerificationStatus::Unverified,
            evidence_level: Some(EvidenceLevel::K1),
            source_trust: SourceTrust::Manual,
            ai_derived: false,
            quality_flags: Vec::new(),
        }
    }

    #[test]
    fn workspace_and_page_bounds_are_fail_closed() {
        assert!(WorkspaceId::try_new("  ").is_err());
        assert!(WorkspaceId::try_new("w".repeat(WORKSPACE_ID_MAX_LEN + 1)).is_err());
        assert!(PageRequest::try_new(0, 0).is_err());
        assert!(PageRequest::try_new(0, MAX_PAGE_SIZE + 1).is_err());
        assert!(PageRequest::try_new(u64::MAX, 1).is_err());
        assert!(PageRequest::try_new(i64::MAX as u64, 1).is_err());
        assert_eq!(PageRequest::try_new(10, 20).unwrap().offset, 10);
    }

    #[test]
    fn draft_and_patch_validation_reject_invalid_values() {
        let mut card = draft();
        card.title = "  ".to_string();
        assert!(card.validate().is_err());
        let mut card = draft();
        card.confidence = f32::NAN;
        assert!(card.validate().is_err());
        let mut card = draft();
        card.source_trust = SourceTrust::AgentDerived;
        assert!(card.validate().is_err());
        let patch = KnowledgeCardPatch {
            confidence: Some(f32::INFINITY),
            ..KnowledgeCardPatch::default()
        };
        assert!(patch.validate().is_err());
    }

    #[test]
    fn deprecation_requires_auditable_actor_and_reason() {
        assert!(Deprecation {
            actor: " ".to_string(),
            reason: "retired".to_string(),
        }
        .validate()
        .is_err());
        assert!(Deprecation {
            actor: "reviewer-1".to_string(),
            reason: "superseded by a verified source".to_string(),
        }
        .validate()
        .is_ok());
    }
}
