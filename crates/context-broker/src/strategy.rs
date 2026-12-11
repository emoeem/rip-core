//! 选择策略（P2：把「参与方式可替换」落成可换的排序策略，纯函数零 IO）。
//!
//! billion-context 的分层是 **Source（拥有数据）/ Strategy（决定怎么参与）/
//! Core（生成不可变 TurnView）**。RIP 的 Source 端口早已可换，但「怎么参与」
//! 之前是写死的：一律 `relevance` 降序、同分看 score。本模块把这一层抽成
//! [`StrategyKind`]，装配面只做一件事——按策略给出的**全序**装填预算。
//!
//! 已实现两种（都只用候选自身可知的字段，不做额外 IO）：
//! - [`StrategyKind::Relevance`]：现状口径（relevance 降序 → score 降序 → item_id 稳定序），
//!   追求「最相关的先装」；
//! - [`StrategyKind::CheapestFirst`]：先装便宜的（est_tokens 升序 → relevance 降序 →
//!   item_id），以及一个隐藏但重要的事实：预算紧张时它换的是**覆盖条目数**而不是
//!   单条完整度。文档口径要写清楚，不能宣称「更好」，只能说「同样是全序，取舍不同」。
//!
//! 未实现（明确不做，避免假装能力）：基于历史成功率的 online 学习排序——
//! `tool_execution` 的成功率数据在 Phase 4 恒空（见 `score.rs` w5 注释），没有数据
//! 就不能叫策略。

use crate::error::ContextBrokerError;
use std::cmp::Ordering;

/// 选择策略（装配排序口径）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StrategyKind {
    /// 相关优先（默认；与历史行为逐字节一致）。
    #[default]
    Relevance,
    /// 便宜优先（同等预算下提高覆盖条目数）。
    CheapestFirst,
}

impl StrategyKind {
    /// 线上词表值。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Relevance => "relevance",
            Self::CheapestFirst => "cheapest_first",
        }
    }

    /// 解析线上词表值（非法值报错，不静默回落默认）。
    pub fn parse(raw: &str) -> Result<Self, ContextBrokerError> {
        Ok(match raw.trim() {
            "relevance" => Self::Relevance,
            "cheapest_first" => Self::CheapestFirst,
            other => {
                return Err(ContextBrokerError::InvalidInput {
                    field: "strategy".to_string(),
                    reason: format!(
                        "unknown strategy {other:?}; expected one of {}",
                        Self::ALL.map(Self::as_str).join(", ")
                    ),
                })
            }
        })
    }

    /// 全部合法策略（错误信息与文档共用）。
    pub const ALL: [Self; 2] = [Self::Relevance, Self::CheapestFirst];
}

/// 排序键（装配面从候选算出；只含候选自身可知的字段）。
#[derive(Debug, Clone, PartialEq)]
pub struct OrderKey {
    /// 相关性命中数（intent 面 `matched_signals` 计数，越大越相关）。
    pub relevance_hits: usize,
    /// 综合分（五权重，score 面给出）。
    pub score: f64,
    /// 摘要形态 token 估算。
    pub est_tokens: u64,
    /// 条目 id（稳定序兜底）。
    pub item_id: String,
}

/// 按策略给出全序比较（纯函数；同一策略对同一输入必须给出稳定顺序）。
pub fn compare(kind: StrategyKind, a: &OrderKey, b: &OrderKey) -> Ordering {
    let tail = || {
        b.relevance_hits
            .cmp(&a.relevance_hits)
            .then_with(|| b.score.partial_cmp(&a.score).unwrap_or(Ordering::Equal))
            .then_with(|| a.item_id.cmp(&b.item_id))
    };
    match kind {
        StrategyKind::Relevance => tail(),
        StrategyKind::CheapestFirst => a.est_tokens.cmp(&b.est_tokens).then_with(tail),
    }
}
