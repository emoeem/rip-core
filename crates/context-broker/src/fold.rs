//! 上下文折叠账本（P3：billion-context 的 `compress` / `decompress` /
//! `search_context` / `status` 四方法语义，落在本地只追加账本上）。
//!
//! 设计纪律（区分于普通摘要功能）：
//! 1. **保真清单是硬门**：[`FoldSummary::facts`] 为空直接拒绝。折叠允许
//!    丢掉叙述细节，不允许丢掉可核对事实（路径带行号、签名、错误原文、
//!    精确值、决策理由、约束、用户意图、未完成目标）；
//! 2. **只追加**：折叠行与还原标记都是 append-only；
//! 3. **经济学**：`saved_tokens` 与 `repay_tokens` 都记账，并给出 breakeven
//!    轮次；小于 `min_fold_tokens` 的折叠请求被拒绝（折太小反而亏）；
//! 4. **workspace 隔离**：所有读写都带 workspace，跨租户一律 `not found`。

use crate::error::ContextBrokerError;
use crate::workspace::WorkspaceId;
use database::Pool;
use serde::{Deserialize, Serialize};

/// fact 种类（保真清单的机器可校验维度）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FactKind {
    /// 文件路径（必须带 `file:line` 行号）。
    Path,
    /// 函数/类型签名原文。
    Signature,
    /// 错误原文（日志/堆栈/测试输出）。
    Error,
    /// 精确值（版本、阈值、配置键、魔法数字）。
    Value,
    /// 决策与其理由（「选了 X 因为 Y」）。
    Decision,
    /// 约束（「必须支持 Node 22」「不许新增依赖」）。
    Constraint,
    /// 用户意图原话。
    Intent,
    /// 未完成目标。
    OpenObjective,
}

impl FactKind {
    /// 线上词表值。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::Signature => "signature",
            Self::Error => "error",
            Self::Value => "value",
            Self::Decision => "decision",
            Self::Constraint => "constraint",
            Self::Intent => "intent",
            Self::OpenObjective => "open_objective",
        }
    }

    /// 解析线上词表值。
    pub fn parse(raw: &str) -> Result<Self, ContextBrokerError> {
        Ok(match raw {
            "path" => Self::Path,
            "signature" => Self::Signature,
            "error" => Self::Error,
            "value" => Self::Value,
            "decision" => Self::Decision,
            "constraint" => Self::Constraint,
            "intent" => Self::Intent,
            "open_objective" => Self::OpenObjective,
            other => {
                return Err(ContextBrokerError::InvalidInput {
                    field: "facts.kind".to_string(),
                    reason: format!("unknown fact kind {other:?}"),
                })
            }
        })
    }
}

/// 一条保真事实。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldFact {
    /// 种类词表值（序列化形态；构造时用 [`FactKind`]）。
    pub kind: String,
    /// 正文（path 类必须是 `path/to/file.rs:123` 形态）。
    pub text: String,
    /// 备注（可空；给「为什么保留它」）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl FoldFact {
    /// 用类型化 kind 构造。
    pub fn new(kind: FactKind, text: impl Into<String>) -> Self {
        Self {
            kind: kind.as_str().to_string(),
            text: text.into(),
            note: None,
        }
    }

    /// 附注。
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

/// 折叠摘要（账本里保存的正文）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldSummary {
    /// 这一段的叙述摘要（允许丢细节）。
    pub narrative: String,
    /// 保真事实（**必填且非空**）。
    pub facts: Vec<FoldFact>,
}

impl FoldSummary {
    /// 构造并做保真校验（facts 非空；path 类必须带行号）。
    pub fn checked(
        narrative: impl Into<String>,
        facts: Vec<FoldFact>,
    ) -> Result<Self, ContextBrokerError> {
        let summary = Self {
            narrative: narrative.into(),
            facts,
        };
        summary.validate()?;
        Ok(summary)
    }

    /// 保真校验（也用于从库回读时的防御）。
    pub fn validate(&self) -> Result<(), ContextBrokerError> {
        if self.facts.is_empty() {
            return Err(ContextBrokerError::InvalidInput {
                field: "facts".to_string(),
                reason: "折叠摘要必须至少保留一条保真事实（facts 不得为空）".to_string(),
            });
        }
        for fact in &self.facts {
            let kind = FactKind::parse(&fact.kind)?;
            if fact.text.trim().is_empty() {
                return Err(ContextBrokerError::InvalidInput {
                    field: "facts.text".to_string(),
                    reason: "保真事实不得为空".to_string(),
                });
            }
            if kind == FactKind::Path && !has_line_suffix(&fact.text) {
                return Err(ContextBrokerError::InvalidInput {
                    field: "facts.text".to_string(),
                    reason: format!(
                        "path 类事实必须带行号（形如 path/to/file.rs:123），得到 {:?}",
                        fact.text
                    ),
                });
            }
        }
        Ok(())
    }

    /// 估算 token 数（与 broker 的 est_tokens 同口径：按字符数近似 1:1）。
    pub fn est_tokens(&self) -> u64 {
        let narrative = self.narrative.chars().count() as u64;
        let facts: u64 = self
            .facts
            .iter()
            .map(|f| {
                (f.text.chars().count() + f.note.as_deref().unwrap_or("").chars().count()) as u64
            })
            .sum();
        narrative + facts
    }
}

fn has_line_suffix(text: &str) -> bool {
    match text.rsplit_once(':') {
        Some((_, line)) => {
            let line = line.trim();
            !line.is_empty() && line.chars().all(|c| c.is_ascii_digit())
        }
        None => false,
    }
}

/// 折叠参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldOpts {
    /// 被折叠区间的原始 token 数（调用方按未折叠内容估算）。
    pub range_tokens: u64,
    /// 小于该阈值的区间拒绝折叠（折太小反而亏：re-pay 成本 > 省下的）。
    pub min_fold_tokens: u64,
}

impl Default for FoldOpts {
    fn default() -> Self {
        Self {
            range_tokens: 0,
            min_fold_tokens: 512,
        }
    }
}

/// 折叠回执。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldReceipt {
    /// 账本 id。
    pub fold_id: String,
    /// 被折叠区间。
    pub from_seq: u64,
    /// 区间右端（不含）。
    pub to_seq: u64,
    /// 省下的 token（range - summary）。
    pub saved_tokens: u64,
    /// 摘要自身占用的 token（再读一次摘要要付的成本）。
    pub repay_tokens: u64,
    /// 回本所需轮次（repay / saved，向上取整，至少 1）。
    pub breakeven_turns: u64,
    /// 保留的保真事实条数。
    pub facts_kept: usize,
}

/// 还原结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    /// 账本 id。
    pub fold_id: String,
    /// 摘要正文（facts 保真）。
    pub summary: FoldSummary,
    /// 还原时刻。
    pub restored_at: String,
}

/// 检索命中。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldHit {
    /// 账本 id。
    pub fold_id: String,
    /// 区间。
    pub from_seq: u64,
    /// 区间右端。
    pub to_seq: u64,
    /// 命中的事实（已按关键词过滤；narrative 命中时为空）。
    pub matched_facts: Vec<FoldFact>,
    /// 叙述摘要（截断到 280 字符）。
    pub narrative_snippet: String,
}

/// 折叠状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldStatus {
    /// 账本行数。
    pub folds: usize,
    /// 累计省下 token。
    pub saved_tokens: u64,
    /// 累计 re-pay token。
    pub repay_tokens: u64,
    /// 综合回本轮次。
    pub breakeven_turns: u64,
    /// 已还原的折叠数。
    pub restored: usize,
    /// 每行明细（fold_id / 区间 / saved）。
    pub rows: Vec<(String, u64, u64, u64)>,
}

/// 折叠账本（pool 支撑；读写都按 workspace 过滤）。
pub struct FoldLedger {
    pool: Pool,
}

impl FoldLedger {
    /// 用连接池构造。
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// 折叠已消费区间（`[from_seq, to_seq)`）。
    pub fn compress(
        &self,
        workspace: &WorkspaceId,
        manifest_id: &str,
        from_seq: u64,
        to_seq: u64,
        summary: &FoldSummary,
        opts: &FoldOpts,
    ) -> Result<FoldReceipt, ContextBrokerError> {
        if manifest_id.trim().is_empty() {
            return Err(ContextBrokerError::InvalidInput {
                field: "manifest_id".to_string(),
                reason: "must be a non-empty string".to_string(),
            });
        }
        if to_seq <= from_seq {
            return Err(ContextBrokerError::InvalidInput {
                field: "to_seq".to_string(),
                reason: format!("区间为空：from_seq={from_seq}, to_seq={to_seq}"),
            });
        }
        summary.validate()?;
        if opts.range_tokens < opts.min_fold_tokens {
            return Err(ContextBrokerError::InvalidInput {
                field: "range_tokens".to_string(),
                reason: format!(
                    "区间仅 {} tokens，小于折叠阈值 {}（折太小反而亏）",
                    opts.range_tokens, opts.min_fold_tokens
                ),
            });
        }
        let repay_tokens = summary.est_tokens();
        if repay_tokens >= opts.range_tokens {
            return Err(ContextBrokerError::InvalidInput {
                field: "facts".to_string(),
                reason: format!(
                    "摘要 {} tokens 不小于原区间 {} tokens：折叠无收益",
                    repay_tokens, opts.range_tokens
                ),
            });
        }
        let saved_tokens = opts.range_tokens - repay_tokens;
        let fold_id = new_fold_id(workspace.as_str(), manifest_id, from_seq);
        let summary_json =
            serde_json::to_string(summary).map_err(|e| ContextBrokerError::Source {
                source: "fold".to_string(),
                reason: format!("serialize summary: {e}"),
            })?;
        let created_at = domain::time::now_iso();
        self.pool
            .with_conn(|c| {
                c.execute(
                    "INSERT INTO context_fold (fold_id, workspace_id, manifest_id, from_seq,
                        to_seq, summary_json, saved_tokens, repay_tokens, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    database::rusqlite::params![
                        fold_id,
                        workspace.as_str(),
                        manifest_id,
                        from_seq as i64,
                        to_seq as i64,
                        summary_json,
                        saved_tokens as i64,
                        repay_tokens as i64,
                        created_at,
                    ],
                )?;
                Ok::<(), database::rusqlite::Error>(())
            })
            .map_err(|e| ContextBrokerError::Source {
                source: "fold".to_string(),
                reason: e.to_string(),
            })?;
        Ok(FoldReceipt {
            fold_id,
            from_seq,
            to_seq,
            saved_tokens,
            repay_tokens,
            breakeven_turns: breakeven(saved_tokens, repay_tokens),
            facts_kept: summary.facts.len(),
        })
    }

    /// 还原（追加还原标记并回吐摘要；折叠行本身不动）。
    pub fn decompress(
        &self,
        workspace: &WorkspaceId,
        fold_id: &str,
    ) -> Result<Restored, ContextBrokerError> {
        let summary_json: String = self
            .pool
            .with_conn(|c| {
                c.query_row(
                    "SELECT summary_json FROM context_fold WHERE fold_id = ?1 AND workspace_id = ?2",
                    database::rusqlite::params![fold_id, workspace.as_str()],
                    |r| r.get(0),
                )
            })
            .map_err(|e| match e {
                database::DbError::Sqlite(database::rusqlite::Error::QueryReturnedNoRows) => {
                    ContextBrokerError::InvalidInput {
                        field: "fold_id".to_string(),
                        reason: format!("fold {fold_id:?} not found"),
                    }
                }
                other => ContextBrokerError::Source {
                    source: "fold".to_string(),
                    reason: other.to_string(),
                },
            })?;
        let summary: FoldSummary =
            serde_json::from_str(&summary_json).map_err(|e| ContextBrokerError::Source {
                source: "fold".to_string(),
                reason: format!("decode summary: {e}"),
            })?;
        summary.validate()?;
        let restored_at = domain::time::now_iso();
        self.pool
            .with_conn(|c| {
                c.execute(
                    "INSERT OR IGNORE INTO context_fold_restore (fold_id, workspace_id, restored_at)
                     VALUES (?1, ?2, ?3)",
                    database::rusqlite::params![fold_id, workspace.as_str(), restored_at],
                )?;
                Ok::<(), database::rusqlite::Error>(())
            })
            .map_err(|e| ContextBrokerError::Source {
                source: "fold".to_string(),
                reason: e.to_string(),
            })?;
        Ok(Restored {
            fold_id: fold_id.to_string(),
            summary,
            restored_at,
        })
    }

    /// 在折叠账本里按关键词检索（叙述 + 事实，大小写不敏感子串）。
    pub fn search_context(
        &self,
        workspace: &WorkspaceId,
        manifest_id: &str,
        keyword: &str,
    ) -> Result<Vec<FoldHit>, ContextBrokerError> {
        let needle = keyword.trim().to_lowercase();
        if needle.is_empty() {
            return Err(ContextBrokerError::InvalidInput {
                field: "keyword".to_string(),
                reason: "must be a non-empty string".to_string(),
            });
        }
        let rows = self.rows(workspace, manifest_id)?;
        let mut hits = Vec::new();
        for (fold_id, from_seq, to_seq, summary) in rows {
            let matched_facts: Vec<FoldFact> = summary
                .facts
                .iter()
                .filter(|f| {
                    f.text.to_lowercase().contains(&needle)
                        || f.kind.to_lowercase().contains(&needle)
                        || f.note
                            .as_deref()
                            .is_some_and(|n| n.to_lowercase().contains(&needle))
                })
                .cloned()
                .collect();
            let narrative_hit = summary.narrative.to_lowercase().contains(&needle);
            if matched_facts.is_empty() && !narrative_hit {
                continue;
            }
            hits.push(FoldHit {
                fold_id,
                from_seq,
                to_seq,
                matched_facts,
                narrative_snippet: summary.narrative.chars().take(280).collect(),
            });
        }
        Ok(hits)
    }

    /// 账本状态（经济学汇总）。
    pub fn status(
        &self,
        workspace: &WorkspaceId,
        manifest_id: &str,
    ) -> Result<FoldStatus, ContextBrokerError> {
        let rows = self
            .pool
            .with_conn(|c| {
                let mut stmt = c.prepare(
                    "SELECT fold_id, from_seq, to_seq, saved_tokens, repay_tokens
                     FROM context_fold WHERE workspace_id = ?1 AND manifest_id = ?2
                     ORDER BY from_seq",
                )?;
                let out = stmt
                    .query_map(
                        database::rusqlite::params![workspace.as_str(), manifest_id],
                        |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, i64>(1)?,
                                r.get::<_, i64>(2)?,
                                r.get::<_, i64>(3)?,
                                r.get::<_, i64>(4)?,
                            ))
                        },
                    )?
                    .collect::<Result<Vec<_>, database::rusqlite::Error>>()?;
                Ok::<Vec<(String, i64, i64, i64, i64)>, database::rusqlite::Error>(out)
            })
            .map_err(|e| ContextBrokerError::Source {
                source: "fold".to_string(),
                reason: e.to_string(),
            })?;
        let restored: i64 = self
            .pool
            .with_conn(|c| {
                c.query_row(
                    "SELECT COUNT(DISTINCT fold_id) FROM context_fold_restore WHERE workspace_id = ?1",
                    [workspace.as_str()],
                    |r| r.get(0),
                )
            })
            .unwrap_or(0);
        let saved_tokens: u64 = rows.iter().map(|r| r.3.max(0) as u64).sum();
        let repay_tokens: u64 = rows.iter().map(|r| r.4.max(0) as u64).sum();
        Ok(FoldStatus {
            folds: rows.len(),
            saved_tokens,
            repay_tokens,
            breakeven_turns: breakeven(saved_tokens, repay_tokens),
            restored: restored.max(0) as usize,
            rows: rows
                .into_iter()
                .map(|r| (r.0, r.1.max(0) as u64, r.2.max(0) as u64, r.3.max(0) as u64))
                .collect(),
        })
    }

    fn rows(
        &self,
        workspace: &WorkspaceId,
        manifest_id: &str,
    ) -> Result<Vec<(String, u64, u64, FoldSummary)>, ContextBrokerError> {
        let raw = self
            .pool
            .with_conn(|c| {
                let mut stmt = c.prepare(
                    "SELECT fold_id, from_seq, to_seq, summary_json FROM context_fold
                     WHERE workspace_id = ?1 AND manifest_id = ?2 ORDER BY from_seq",
                )?;
                let out = stmt
                    .query_map(
                        database::rusqlite::params![workspace.as_str(), manifest_id],
                        |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, i64>(1)?,
                                r.get::<_, i64>(2)?,
                                r.get::<_, String>(3)?,
                            ))
                        },
                    )?
                    .collect::<Result<Vec<_>, database::rusqlite::Error>>()?;
                Ok::<Vec<(String, i64, i64, String)>, database::rusqlite::Error>(out)
            })
            .map_err(|e| ContextBrokerError::Source {
                source: "fold".to_string(),
                reason: e.to_string(),
            })?;
        let mut out = Vec::with_capacity(raw.len());
        for (id, from, to, json) in raw {
            let summary: FoldSummary =
                serde_json::from_str(&json).map_err(|e| ContextBrokerError::Source {
                    source: "fold".to_string(),
                    reason: format!("decode summary {id}: {e}"),
                })?;
            out.push((id, from.max(0) as u64, to.max(0) as u64, summary));
        }
        Ok(out)
    }
}

fn breakeven(saved: u64, repay: u64) -> u64 {
    if saved == 0 {
        return u64::MAX;
    }
    repay.div_ceil(saved).max(1)
}

fn new_fold_id(workspace: &str, manifest_id: &str, from_seq: u64) -> String {
    let mut h = 0xcbf29ce484222325u64;
    for byte in workspace
        .bytes()
        .chain(b"|".iter().copied())
        .chain(manifest_id.bytes())
        .chain(b"|".iter().copied())
        .chain(from_seq.to_le_bytes())
    {
        h ^= byte as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("fold-{h:016x}")
}
