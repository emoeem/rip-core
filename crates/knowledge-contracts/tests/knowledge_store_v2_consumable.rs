//! External-consumer conformance for the typed, workspace-scoped v2 port.

use std::collections::HashMap;
use std::sync::Mutex;

use domain::kcard::{
    EvidenceLevel, KnowledgeCardId, KnowledgeType, ReviewStatus, RiskFlag, SourceTrust,
    VerificationStatus,
};
use knowledge_contracts::error::ContractError;
use knowledge_contracts::knowledge_store_v2::{
    Deprecation, KnowledgeCardDraft, KnowledgeCardFilter, KnowledgeCardPatch, KnowledgeCardRecord,
    KnowledgeStoreV2, Page, PageRequest, WorkspaceId,
};
use serde_json::Value;

#[derive(Default)]
struct MemoryStore {
    next: Mutex<u64>,
    cards: Mutex<HashMap<(String, String), KnowledgeCardRecord>>,
    audit_log: Mutex<Vec<(String, String, String)>>,
}

impl MemoryStore {
    fn new() -> Self {
        Self::default()
    }

    fn not_found(id: &KnowledgeCardId) -> ContractError {
        ContractError::NotFound {
            module: "knowledge-store-v2",
            id: id.to_string(),
        }
    }
}

impl KnowledgeStoreV2 for MemoryStore {
    fn create(
        &self,
        workspace: &WorkspaceId,
        draft: KnowledgeCardDraft,
    ) -> Result<KnowledgeCardRecord, ContractError> {
        draft.validate()?;
        let mut next = self.next.lock().unwrap();
        *next += 1;
        let id = KnowledgeCardId::try_new(format!("kc-v2-{}", *next)).map_err(|e| {
            ContractError::Invalid {
                module: "knowledge-store-v2",
                reason: e.to_string(),
            }
        })?;
        let record = KnowledgeCardRecord {
            id: id.clone(),
            workspace_id: workspace.clone(),
            knowledge_type: draft.knowledge_type,
            title: draft.title,
            summary: draft.summary,
            content: draft.content,
            structured_content: draft.structured_content,
            confidence: draft.confidence,
            quality_score: None,
            verification: draft.verification,
            review_status: ReviewStatus::Discovered,
            evidence_level: draft.evidence_level,
            source_trust: draft.source_trust,
            ai_derived: draft.ai_derived,
            quality_flags: draft.quality_flags,
            created_at: "2026-12-10T00:00:00Z".to_string(),
            updated_at: "2026-12-10T00:00:00Z".to_string(),
        };
        self.cards.lock().unwrap().insert(
            (workspace.as_str().to_string(), id.to_string()),
            record.clone(),
        );
        Ok(record)
    }

    fn get(
        &self,
        workspace: &WorkspaceId,
        id: &KnowledgeCardId,
    ) -> Result<KnowledgeCardRecord, ContractError> {
        self.cards
            .lock()
            .unwrap()
            .get(&(workspace.as_str().to_string(), id.to_string()))
            .cloned()
            .ok_or_else(|| Self::not_found(id))
    }

    fn update(
        &self,
        workspace: &WorkspaceId,
        id: &KnowledgeCardId,
        patch: KnowledgeCardPatch,
    ) -> Result<KnowledgeCardRecord, ContractError> {
        patch.validate()?;
        let mut cards = self.cards.lock().unwrap();
        let record = cards
            .get_mut(&(workspace.as_str().to_string(), id.to_string()))
            .ok_or_else(|| Self::not_found(id))?;
        if let Some(title) = patch.title {
            record.title = title;
        }
        if let Some(summary) = patch.summary {
            record.summary = summary;
        }
        if let Some(content) = patch.content {
            record.content = content;
        }
        if let Some(payload) = patch.structured_content {
            record.structured_content = payload;
        }
        if let Some(confidence) = patch.confidence {
            record.confidence = confidence;
        }
        if let Some(verification) = patch.verification {
            record.verification = verification;
        }
        if let Some(evidence_level) = patch.evidence_level {
            record.evidence_level = evidence_level;
        }
        if let Some(source_trust) = patch.source_trust {
            record.source_trust = source_trust;
        }
        if let Some(ai_derived) = patch.ai_derived {
            record.ai_derived = ai_derived;
        }
        if let Some(quality_flags) = patch.quality_flags {
            record.quality_flags = quality_flags;
        }
        Ok(record.clone())
    }

    fn list(
        &self,
        workspace: &WorkspaceId,
        filter: &KnowledgeCardFilter,
        page: PageRequest,
    ) -> Result<Page<KnowledgeCardRecord>, ContractError> {
        let cards = self.cards.lock().unwrap();
        let mut records: Vec<_> = cards
            .iter()
            .filter(|((scope, _), record)| {
                scope == workspace.as_str()
                    && filter
                        .knowledge_type
                        .is_none_or(|v| v == record.knowledge_type)
                    && filter
                        .review_status
                        .is_none_or(|v| v == record.review_status)
                    && (!filter.verified_only
                        || record.verification == VerificationStatus::Verified)
                    && (!filter.ai_derived_only || record.ai_derived)
                    && (filter.review_status == Some(ReviewStatus::Deprecated)
                        || record.review_status != ReviewStatus::Deprecated)
            })
            .map(|(_, record)| record.clone())
            .collect();
        records.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
        let start = usize::try_from(page.offset)
            .unwrap_or(usize::MAX)
            .min(records.len());
        let end = start.saturating_add(page.limit as usize).min(records.len());
        let next_offset = (end < records.len()).then_some(end as u64);
        Ok(Page {
            items: records[start..end].to_vec(),
            next_offset,
        })
    }

    fn deprecate(
        &self,
        workspace: &WorkspaceId,
        id: &KnowledgeCardId,
        audit: &Deprecation,
    ) -> Result<KnowledgeCardRecord, ContractError> {
        audit.validate()?;
        let mut cards = self.cards.lock().unwrap();
        let key = (workspace.as_str().to_string(), id.to_string());
        let record = cards.get_mut(&key).ok_or_else(|| Self::not_found(id))?;
        if record.review_status != ReviewStatus::Deprecated {
            record.review_status = ReviewStatus::Deprecated;
            self.audit_log.lock().unwrap().push((
                id.to_string(),
                audit.actor.clone(),
                audit.reason.clone(),
            ));
        }
        Ok(record.clone())
    }
}

fn workspace(value: &str) -> WorkspaceId {
    WorkspaceId::try_new(value).unwrap()
}

fn draft(title: &str) -> KnowledgeCardDraft {
    KnowledgeCardDraft {
        knowledge_type: KnowledgeType::ResearchCase,
        title: title.to_string(),
        summary: String::new(),
        content: format!("body for {title}"),
        structured_content: None,
        confidence: 0.75,
        verification: VerificationStatus::Unverified,
        evidence_level: Some(EvidenceLevel::K1),
        source_trust: SourceTrust::Manual,
        ai_derived: false,
        quality_flags: Vec::<RiskFlag>::new(),
    }
}

#[test]
fn v2_requires_workspace_scope_and_has_explicit_deprecation_semantics() {
    let store = MemoryStore::new();
    let alpha = workspace("alpha");
    let beta = workspace("beta");
    let card = store.create(&alpha, draft("alpha card")).unwrap();

    assert_eq!(store.get(&alpha, &card.id).unwrap().title, "alpha card");
    assert!(matches!(
        store.get(&beta, &card.id),
        Err(ContractError::NotFound { .. })
    ));

    let updated = store
        .update(
            &alpha,
            &card.id,
            KnowledgeCardPatch {
                title: Some("updated".to_string()),
                structured_content: Some(Some(serde_json::json!({"source":"test"}))),
                ..KnowledgeCardPatch::default()
            },
        )
        .unwrap();
    assert_eq!(updated.title, "updated");
    assert_eq!(
        updated.structured_content,
        Some(serde_json::json!({"source":"test"}))
    );

    let _second = store.create(&alpha, draft("second")).unwrap();
    let first_page = store
        .list(
            &alpha,
            &KnowledgeCardFilter::default(),
            PageRequest::try_new(0, 1).unwrap(),
        )
        .unwrap();
    assert_eq!(first_page.items.len(), 1);
    assert_eq!(first_page.next_offset, Some(1));

    let audit = Deprecation {
        actor: "reviewer-1".to_string(),
        reason: "superseded by a verified record".to_string(),
    };
    let deprecated = store.deprecate(&alpha, &card.id, &audit).unwrap();
    assert_eq!(deprecated.review_status, ReviewStatus::Deprecated);
    store.deprecate(&alpha, &card.id, &audit).unwrap();
    assert_eq!(store.audit_log.lock().unwrap().len(), 1);

    let active = store
        .list(
            &alpha,
            &KnowledgeCardFilter::default(),
            PageRequest::try_new(0, 10).unwrap(),
        )
        .unwrap();
    assert_eq!(active.items.len(), 1);
    let tombstones = store
        .list(
            &alpha,
            &KnowledgeCardFilter {
                review_status: Some(ReviewStatus::Deprecated),
                ..KnowledgeCardFilter::default()
            },
            PageRequest::try_new(0, 10).unwrap(),
        )
        .unwrap();
    assert_eq!(tombstones.items.len(), 1);
}

#[test]
fn patch_can_clear_nullable_fields_without_ambiguity() {
    let store = MemoryStore::new();
    let scope = workspace("alpha");
    let card = store.create(&scope, draft("nullable")).unwrap();
    let with_payload = store
        .update(
            &scope,
            &card.id,
            KnowledgeCardPatch {
                structured_content: Some(Some(Value::Null)),
                ..KnowledgeCardPatch::default()
            },
        )
        .unwrap();
    assert_eq!(with_payload.structured_content, Some(Value::Null));
    let cleared = store
        .update(
            &scope,
            &card.id,
            KnowledgeCardPatch {
                structured_content: Some(None),
                ..KnowledgeCardPatch::default()
            },
        )
        .unwrap();
    assert!(cleared.structured_content.is_none());
}
