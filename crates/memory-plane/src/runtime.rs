//! 常驻运行时记忆：条目在 recall 时按 importance 排序，总量受硬上限约束。

use crate::error::MemoryError;
use crate::model::{
    content_sha256_hex, derived_id, estimate_tokens, now_millis_text, Importance, MemoryBody,
    MemoryCandidate, MemoryHit, MemoryQuery, MemoryRef, MemoryRevision, MemorySource, MemoryTier,
    RecallOutcome, WriteReceipt,
};
use crate::workspace::WorkspaceId;
use std::sync::Mutex;

struct ResidentEntry {
    workspace: String,
    entry_id: String,
    subject: String,
    body: String,
    category: String,
    importance: Importance,
    created_at: String,
}

/// 常驻记忆源。
///
/// `hard_max_tokens` 是无论调用方给多大预算都不会突破的硬上限；recall 先按
/// importance 降序（同 importance 按 subject 升序）排序，再按预算前缀截断，
/// 一旦有命中被截掉就返回 `truncated: true`。
pub struct RuntimeMemory {
    source_id: String,
    hard_max_tokens: u64,
    entries: Mutex<Vec<ResidentEntry>>,
}

impl RuntimeMemory {
    /// 构造常驻源。
    pub fn new(source_id: impl Into<String>, hard_max_tokens: u64) -> Self {
        Self {
            source_id: source_id.into(),
            hard_max_tokens,
            entries: Mutex::new(Vec::new()),
        }
    }

    /// 硬上限（token）。
    pub fn hard_max_tokens(&self) -> u64 {
        self.hard_max_tokens
    }

    /// 当前常驻条目数。
    pub fn len(&self) -> usize {
        self.entries.lock().expect("runtime entries lock").len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<ResidentEntry>> {
        self.entries.lock().expect("runtime entries lock")
    }
}

impl MemorySource for RuntimeMemory {
    fn id(&self) -> &str {
        &self.source_id
    }

    fn tier(&self) -> MemoryTier {
        MemoryTier::Resident
    }

    fn recall(
        &self,
        ws: &WorkspaceId,
        query: &MemoryQuery,
        budget_tokens: u64,
    ) -> Result<RecallOutcome, MemoryError> {
        let needle = query.text.to_lowercase();
        let entries = self.lock();
        let mut matched: Vec<&ResidentEntry> = entries
            .iter()
            .filter(|entry| ws.owns(&entry.workspace))
            .filter(|entry| match &query.subject {
                Some(subject) => entry.subject == *subject,
                None => true,
            })
            .filter(|entry| {
                needle.is_empty()
                    || entry.subject.to_lowercase().contains(&needle)
                    || entry.body.to_lowercase().contains(&needle)
            })
            .collect();
        matched.sort_by(|a, b| {
            b.importance
                .rank()
                .cmp(&a.importance.rank())
                .then_with(|| a.subject.cmp(&b.subject))
                .then_with(|| a.entry_id.cmp(&b.entry_id))
        });

        let cap = budget_tokens.min(self.hard_max_tokens);
        let mut hits = Vec::new();
        let mut est_tokens = 0u64;
        let mut truncated = false;
        for entry in matched {
            if hits.len() >= query.limit {
                truncated = true;
                break;
            }
            let cost = estimate_tokens(&entry.body);
            if est_tokens + cost > cap {
                truncated = true;
                break;
            }
            est_tokens += cost;
            hits.push(MemoryHit {
                reference: MemoryRef {
                    source_id: self.source_id.clone(),
                    ref_id: entry.entry_id.clone(),
                    tier: MemoryTier::Resident,
                },
                subject: entry.subject.clone(),
                summary: entry.body.clone(),
                importance: entry.importance,
            });
        }
        Ok(RecallOutcome {
            hits,
            truncated,
            est_tokens,
        })
    }

    fn load(&self, ws: &WorkspaceId, reference: &MemoryRef) -> Result<MemoryBody, MemoryError> {
        let entries = self.lock();
        let entry = entries
            .iter()
            .find(|entry| ws.owns(&entry.workspace) && entry.entry_id == reference.ref_id)
            .ok_or_else(|| MemoryError::NotFound {
                reference: reference.ref_id.clone(),
            })?;
        Ok(MemoryBody {
            reference: MemoryRef {
                source_id: self.source_id.clone(),
                ref_id: entry.entry_id.clone(),
                tier: MemoryTier::Resident,
            },
            subject: entry.subject.clone(),
            body: entry.body.clone(),
            category: entry.category.clone(),
            importance: entry.importance,
        })
    }

    fn write(
        &self,
        ws: &WorkspaceId,
        candidate: MemoryCandidate,
    ) -> Result<WriteReceipt, MemoryError> {
        if candidate.subject.trim().is_empty() {
            return Err(MemoryError::Invalid {
                reason: "subject 不能为空".to_string(),
            });
        }
        let content_hash = content_sha256_hex(&candidate.body);
        let mut entries = self.lock();
        // 幂等口径是正文 sha256（与 SQLite 源一致）：再写同内容即 deduped。
        let entry_id = derived_id(
            "rtm",
            &format!("{}|{}|{}", ws.as_str(), candidate.subject, content_hash),
        );
        if let Some(existing) = entries.iter().find(|entry| {
            ws.owns(&entry.workspace) && content_sha256_hex(&entry.body) == content_hash
        }) {
            return Ok(WriteReceipt {
                space_id: self.source_id.clone(),
                entry_id: existing.entry_id.clone(),
                revision_id: 1,
                deduped: true,
            });
        }
        entries.push(ResidentEntry {
            workspace: ws.as_str().to_string(),
            entry_id: entry_id.clone(),
            subject: candidate.subject,
            body: candidate.body,
            category: candidate.category,
            importance: candidate.importance,
            created_at: now_millis_text(),
        });
        Ok(WriteReceipt {
            space_id: self.source_id.clone(),
            entry_id,
            revision_id: 1,
            deduped: false,
        })
    }

    fn revisions(&self, ws: &WorkspaceId, id: &str) -> Result<Vec<MemoryRevision>, MemoryError> {
        let entries = self.lock();
        Ok(entries
            .iter()
            .find(|entry| ws.owns(&entry.workspace) && entry.entry_id == id)
            .map(|entry| {
                vec![MemoryRevision {
                    revision_id: 1,
                    entry_id: entry.entry_id.clone(),
                    body: entry.body.clone(),
                    created_at: entry.created_at.clone(),
                }]
            })
            .unwrap_or_default())
    }
}
