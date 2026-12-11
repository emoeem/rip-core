//! 项目文档源：先检索后读。recall 只返回标题摘要与引用，load 才给正文。

use crate::error::MemoryError;
use crate::model::{
    content_sha256_hex, derived_id, now_millis_text, Importance, MemoryBody, MemoryCandidate,
    MemoryHit, MemoryQuery, MemoryRef, MemoryRevision, MemorySource, MemoryTier, RecallOutcome,
    WriteReceipt,
};
use crate::workspace::WorkspaceId;
use std::sync::Mutex;

struct DocumentEntry {
    workspace: String,
    doc_id: String,
    title: String,
    body: String,
    category: String,
    created_at: String,
}

/// 文档源（内存实现，P1 只承担「检索摘要 / 正文分离」的契约）。
pub struct DocumentsSource {
    source_id: String,
    docs: Mutex<Vec<DocumentEntry>>,
}

impl DocumentsSource {
    /// 构造文档源。
    pub fn new(source_id: impl Into<String>) -> Self {
        Self {
            source_id: source_id.into(),
            docs: Mutex::new(Vec::new()),
        }
    }

    /// 登记一篇文档，返回 doc id；同 workspace 同正文视为同一篇（返回既有 id）。
    pub fn add(
        &self,
        ws: &WorkspaceId,
        title: impl Into<String>,
        body: impl Into<String>,
    ) -> String {
        let title = title.into();
        let body = body.into();
        let content_hash = content_sha256_hex(&body);
        let mut docs = self.docs.lock().expect("documents lock");
        if let Some(existing) = docs
            .iter()
            .find(|doc| ws.owns(&doc.workspace) && content_sha256_hex(&doc.body) == content_hash)
        {
            return existing.doc_id.clone();
        }
        let doc_id = derived_id(
            "doc",
            &format!("{}|{}|{}", ws.as_str(), title, content_hash),
        );
        docs.push(DocumentEntry {
            workspace: ws.as_str().to_string(),
            doc_id: doc_id.clone(),
            title,
            body,
            category: "document".to_string(),
            created_at: now_millis_text(),
        });
        doc_id
    }

    /// 当前文档数。
    pub fn len(&self) -> usize {
        self.docs.lock().expect("documents lock").len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl MemorySource for DocumentsSource {
    fn id(&self) -> &str {
        &self.source_id
    }

    fn tier(&self) -> MemoryTier {
        MemoryTier::Document
    }

    fn recall(
        &self,
        ws: &WorkspaceId,
        query: &MemoryQuery,
        budget_tokens: u64,
    ) -> Result<RecallOutcome, MemoryError> {
        let needle = query.text.to_lowercase();
        let docs = self.docs.lock().expect("documents lock");
        let mut hits = Vec::new();
        let mut est_tokens = 0u64;
        let mut truncated = false;
        for doc in docs.iter() {
            if !ws.owns(&doc.workspace) {
                continue;
            }
            if let Some(subject) = &query.subject {
                if doc.title != *subject {
                    continue;
                }
            }
            let matched = needle.is_empty()
                || doc.title.to_lowercase().contains(&needle)
                || doc.body.to_lowercase().contains(&needle);
            if !matched {
                continue;
            }
            if hits.len() >= query.limit {
                truncated = true;
                break;
            }
            // 摘要只给标题：正文必须经 load 才可见。
            let summary = format!("{}（正文按需 load）", doc.title);
            let cost = crate::model::estimate_tokens(&summary);
            if est_tokens + cost > budget_tokens {
                truncated = true;
                break;
            }
            est_tokens += cost;
            hits.push(MemoryHit {
                reference: MemoryRef {
                    source_id: self.source_id.clone(),
                    ref_id: doc.doc_id.clone(),
                    tier: MemoryTier::Document,
                },
                subject: doc.title.clone(),
                summary,
                importance: Importance::Normal,
            });
        }
        Ok(RecallOutcome {
            hits,
            truncated,
            est_tokens,
        })
    }

    fn load(&self, ws: &WorkspaceId, reference: &MemoryRef) -> Result<MemoryBody, MemoryError> {
        let docs = self.docs.lock().expect("documents lock");
        let doc = docs
            .iter()
            .find(|doc| ws.owns(&doc.workspace) && doc.doc_id == reference.ref_id)
            .ok_or_else(|| MemoryError::NotFound {
                reference: reference.ref_id.clone(),
            })?;
        Ok(MemoryBody {
            reference: MemoryRef {
                source_id: self.source_id.clone(),
                ref_id: doc.doc_id.clone(),
                tier: MemoryTier::Document,
            },
            subject: doc.title.clone(),
            body: doc.body.clone(),
            category: doc.category.clone(),
            importance: Importance::Normal,
        })
    }

    fn write(
        &self,
        ws: &WorkspaceId,
        candidate: MemoryCandidate,
    ) -> Result<WriteReceipt, MemoryError> {
        if candidate.subject.trim().is_empty() {
            return Err(MemoryError::Invalid {
                reason: "文档标题不能为空".to_string(),
            });
        }
        let content_hash = content_sha256_hex(&candidate.body);
        let mut docs = self.docs.lock().expect("documents lock");
        if let Some(existing) = docs
            .iter()
            .find(|doc| ws.owns(&doc.workspace) && content_sha256_hex(&doc.body) == content_hash)
        {
            return Ok(WriteReceipt {
                space_id: self.source_id.clone(),
                entry_id: existing.doc_id.clone(),
                revision_id: 1,
                deduped: true,
            });
        }
        let doc_id = derived_id(
            "doc",
            &format!("{}|{}|{}", ws.as_str(), candidate.subject, content_hash),
        );
        docs.push(DocumentEntry {
            workspace: ws.as_str().to_string(),
            doc_id: doc_id.clone(),
            title: candidate.subject,
            body: candidate.body,
            category: candidate.category,
            created_at: now_millis_text(),
        });
        Ok(WriteReceipt {
            space_id: self.source_id.clone(),
            entry_id: doc_id,
            revision_id: 1,
            deduped: false,
        })
    }

    fn revisions(&self, ws: &WorkspaceId, id: &str) -> Result<Vec<MemoryRevision>, MemoryError> {
        let docs = self.docs.lock().expect("documents lock");
        Ok(docs
            .iter()
            .find(|doc| ws.owns(&doc.workspace) && doc.doc_id == id)
            .map(|doc| {
                vec![MemoryRevision {
                    revision_id: 1,
                    entry_id: doc.doc_id.clone(),
                    body: doc.body.clone(),
                    created_at: doc.created_at.clone(),
                }]
            })
            .unwrap_or_default())
    }
}
