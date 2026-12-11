//! SQLite 支撑的长期记忆空间：幂等写入 + 只追加 revision。

use crate::error::MemoryError;
use crate::model::{
    content_sha256_hex, derived_id, estimate_tokens, now_millis_text, Importance, MemoryBody,
    MemoryCandidate, MemoryHit, MemoryQuery, MemoryRef, MemoryRevision, MemorySource, MemoryTier,
    RecallOutcome, SpaceBinding, WriteReceipt,
};
use crate::workspace::WorkspaceId;
use database::rusqlite::{params, OptionalExtension};
use database::Pool;

/// 空间内正文摘要的最大字符数。
const SUMMARY_CHARS: usize = 120;

/// 记忆空间源。
///
/// 一个实例对应「一个 workspace 作用域内、名为 `name` 的空间」；`space_id` 由
/// workspace 与 name 共同派生，因此不同 workspace 的同名空间互不相通。
pub struct SpaceSource {
    pool: Pool,
    name: String,
    strategy: String,
    source_id: String,
}

impl SpaceSource {
    /// 以连接池与空间名构造（strategy 默认 `layered`）。
    pub fn new(pool: Pool, name: impl Into<String>) -> Self {
        let name = name.into();
        let source_id = format!("space:{name}");
        Self {
            pool,
            name,
            strategy: "layered".to_string(),
            source_id,
        }
    }

    /// 指定空间策略（`layered` / `general` / `light-ceiling`，P2 使用）。
    pub fn with_strategy(mut self, strategy: impl Into<String>) -> Self {
        self.strategy = strategy.into();
        self
    }

    /// 连接池（测试与上层审计直接读取行数）。
    pub fn pool(&self) -> &Pool {
        &self.pool
    }

    /// 空间名。
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 某 workspace 下的空间 id（跨 workspace 互不相同）。
    pub fn space_id_for(&self, ws: &WorkspaceId) -> String {
        format!("msp:{}:{}", ws.as_str(), self.name)
    }

    /// 绑定空间到某消费方（幂等：同 `(ws, space, kind, target)` 只落一行）。
    pub fn bind(&self, ws: &WorkspaceId, kind: &str, target: &str) -> Result<(), MemoryError> {
        if kind.trim().is_empty() || target.trim().is_empty() {
            return Err(MemoryError::Invalid {
                reason: "bind 的 kind / target 不能为空".to_string(),
            });
        }
        let space_id = self.space_id_for(ws);
        let binding_id = derived_id(
            "bind",
            &format!("{}|{}|{}|{}", ws.as_str(), space_id, kind, target),
        );
        let now = now_millis_text();
        self.pool.with_tx(|tx| -> Result<(), database::rusqlite::Error> {
            tx.execute(
                "INSERT OR IGNORE INTO memory_space (space_id, workspace_id, name, strategy, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![space_id, ws.as_str(), self.name, self.strategy, now],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO memory_space_binding
                   (binding_id, space_id, workspace_id, bound_kind, bound_id, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![binding_id, space_id, ws.as_str(), kind, target, now],
            )?;
            Ok(())
        })?;
        Ok(())
    }

    /// 某 workspace 下本空间的全部绑定（按 kind / target 排序）。
    pub fn bindings(&self, ws: &WorkspaceId) -> Result<Vec<SpaceBinding>, MemoryError> {
        let space_id = self.space_id_for(ws);
        let rows = self
            .pool
            .with_conn(|conn| -> Result<_, database::rusqlite::Error> {
                let mut stmt = conn.prepare(
                    "SELECT binding_id, space_id, bound_kind, bound_id, created_at
                 FROM memory_space_binding
                 WHERE workspace_id = ?1 AND space_id = ?2
                 ORDER BY bound_kind ASC, bound_id ASC",
                )?;
                let mapped = stmt.query_map(params![ws.as_str(), space_id], |row| {
                    Ok(SpaceBinding {
                        binding_id: row.get(0)?,
                        space_id: row.get(1)?,
                        kind: row.get(2)?,
                        target: row.get(3)?,
                        created_at: row.get(4)?,
                    })
                })?;
                let mut out = Vec::new();
                for row in mapped {
                    out.push(row?);
                }
                Ok(out)
            })?;
        Ok(rows)
    }

    fn summarize(body: &str) -> String {
        let mut out: String = body.chars().take(SUMMARY_CHARS).collect();
        if body.chars().count() > SUMMARY_CHARS {
            out.push('…');
        }
        out
    }
}

impl MemorySource for SpaceSource {
    fn id(&self) -> &str {
        &self.source_id
    }

    fn tier(&self) -> MemoryTier {
        MemoryTier::Space
    }

    fn recall(
        &self,
        ws: &WorkspaceId,
        query: &MemoryQuery,
        budget_tokens: u64,
    ) -> Result<RecallOutcome, MemoryError> {
        let space_id = self.space_id_for(ws);
        let rows = self
            .pool
            .with_conn(|conn| -> Result<_, database::rusqlite::Error> {
                let mut stmt = conn.prepare(
                    "SELECT entry_id, subject, body, importance
                 FROM memory_entry
                 WHERE space_id = ?1 AND workspace_id = ?2",
                )?;
                let mapped = stmt.query_map(params![space_id, ws.as_str()], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                })?;
                let mut out = Vec::new();
                for row in mapped {
                    out.push(row?);
                }
                Ok(out)
            })?;

        let needle = query.text.to_lowercase();
        let mut matched: Vec<(String, String, String, Importance)> = rows
            .into_iter()
            .filter(|(_, subject, _, _)| match &query.subject {
                Some(wanted) => subject == wanted,
                None => true,
            })
            .filter(|(_, subject, body, _)| {
                needle.is_empty()
                    || subject.to_lowercase().contains(&needle)
                    || body.to_lowercase().contains(&needle)
            })
            .map(|(entry_id, subject, body, raw)| {
                (entry_id, subject, body, Importance::parse(&raw))
            })
            .collect();
        matched.sort_by(|a, b| {
            b.3.rank()
                .cmp(&a.3.rank())
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.0.cmp(&b.0))
        });

        let mut hits = Vec::new();
        let mut est_tokens = 0u64;
        let mut truncated = false;
        for (entry_id, subject, body, importance) in matched {
            if hits.len() >= query.limit {
                truncated = true;
                break;
            }
            let summary = Self::summarize(&body);
            let cost = estimate_tokens(&summary);
            if est_tokens + cost > budget_tokens {
                truncated = true;
                break;
            }
            est_tokens += cost;
            hits.push(MemoryHit {
                reference: MemoryRef {
                    source_id: self.source_id.clone(),
                    ref_id: entry_id,
                    tier: MemoryTier::Space,
                },
                subject,
                summary,
                importance,
            });
        }
        Ok(RecallOutcome {
            hits,
            truncated,
            est_tokens,
        })
    }

    fn load(&self, ws: &WorkspaceId, reference: &MemoryRef) -> Result<MemoryBody, MemoryError> {
        let space_id = self.space_id_for(ws);
        let row = self
            .pool
            .with_conn(|conn| -> Result<_, database::rusqlite::Error> {
                conn.query_row(
                    "SELECT subject, body, category, importance
                 FROM memory_entry
                 WHERE entry_id = ?1 AND space_id = ?2 AND workspace_id = ?3",
                    params![reference.ref_id, space_id, ws.as_str()],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                        ))
                    },
                )
                .optional()
            })?;
        let (subject, body, category, raw_importance) =
            row.ok_or_else(|| MemoryError::NotFound {
                reference: reference.ref_id.clone(),
            })?;
        Ok(MemoryBody {
            reference: MemoryRef {
                source_id: self.source_id.clone(),
                ref_id: reference.ref_id.clone(),
                tier: MemoryTier::Space,
            },
            subject,
            body,
            category,
            importance: Importance::parse(&raw_importance),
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
        let space_id = self.space_id_for(ws);
        let content_hash = content_sha256_hex(&candidate.body);
        let entities_json =
            serde_json::to_string(&candidate.entities).map_err(|err| MemoryError::Invalid {
                reason: format!("entities 序列化失败: {err}"),
            })?;
        let now = now_millis_text();
        let receipt =
            self.pool
                .with_tx(|tx| -> Result<WriteReceipt, database::rusqlite::Error> {
                    tx.execute(
                        "INSERT OR IGNORE INTO memory_space
                       (space_id, workspace_id, name, strategy, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![space_id, ws.as_str(), self.name, self.strategy, now],
                    )?;
                    let existing: Option<String> = tx
                        .query_row(
                            "SELECT entry_id FROM memory_entry
                         WHERE space_id = ?1 AND content_sha256 = ?2",
                            params![space_id, content_hash],
                            |row| row.get(0),
                        )
                        .optional()?;
                    if let Some(entry_id) = existing {
                        let revision_id: i64 = tx.query_row(
                            "SELECT COALESCE(MAX(revision_id), 0) FROM memory_revision
                         WHERE entry_id = ?1 AND workspace_id = ?2",
                            params![entry_id, ws.as_str()],
                            |row| row.get(0),
                        )?;
                        return Ok(WriteReceipt {
                            space_id: space_id.clone(),
                            entry_id,
                            revision_id,
                            deduped: true,
                        });
                    }
                    let entry_id = derived_id(
                        "memp",
                        &format!("{}|{}|{}", space_id, candidate.subject, content_hash),
                    );
                    tx.execute(
                        "INSERT INTO memory_entry
                       (entry_id, space_id, workspace_id, subject, content_sha256, body,
                        category, importance, entities_json, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
                        params![
                            entry_id,
                            space_id,
                            ws.as_str(),
                            candidate.subject,
                            content_hash,
                            candidate.body,
                            candidate.category,
                            candidate.importance.as_str(),
                            entities_json,
                            now
                        ],
                    )?;
                    tx.execute(
                        "INSERT INTO memory_revision (entry_id, workspace_id, body, created_at)
                     VALUES (?1, ?2, ?3, ?4)",
                        params![entry_id, ws.as_str(), candidate.body, now],
                    )?;
                    let revision_id = tx.last_insert_rowid();
                    Ok(WriteReceipt {
                        space_id: space_id.clone(),
                        entry_id,
                        revision_id,
                        deduped: false,
                    })
                })?;
        Ok(receipt)
    }

    fn revisions(&self, ws: &WorkspaceId, id: &str) -> Result<Vec<MemoryRevision>, MemoryError> {
        let rows = self
            .pool
            .with_conn(|conn| -> Result<_, database::rusqlite::Error> {
                let mut stmt = conn.prepare(
                    "SELECT revision_id, entry_id, body, created_at
                 FROM memory_revision
                 WHERE workspace_id = ?1 AND entry_id = ?2
                 ORDER BY revision_id ASC",
                )?;
                let mapped = stmt.query_map(params![ws.as_str(), id], |row| {
                    Ok(MemoryRevision {
                        revision_id: row.get(0)?,
                        entry_id: row.get(1)?,
                        body: row.get(2)?,
                        created_at: row.get(3)?,
                    })
                })?;
                let mut out = Vec::new();
                for row in mapped {
                    out.push(row?);
                }
                Ok(out)
            })?;
        if !rows.is_empty() {
            return Ok(rows);
        }
        // `id` 也可以是空间 id：返回该空间的全量历史（按 revision_id 稳定排序）。
        let space_rows = self
            .pool
            .with_conn(|conn| -> Result<_, database::rusqlite::Error> {
                let mut stmt = conn.prepare(
                    "SELECT revision_id, entry_id, body, created_at
                 FROM memory_revision
                 WHERE workspace_id = ?1
                   AND entry_id IN (SELECT entry_id FROM memory_entry WHERE space_id = ?2)
                 ORDER BY revision_id ASC",
                )?;
                let mapped = stmt.query_map(params![ws.as_str(), id], |row| {
                    Ok(MemoryRevision {
                        revision_id: row.get(0)?,
                        entry_id: row.get(1)?,
                        body: row.get(2)?,
                        created_at: row.get(3)?,
                    })
                })?;
                let mut out = Vec::new();
                for row in mapped {
                    out.push(row?);
                }
                Ok(out)
            })?;
        Ok(space_rows)
    }
}
