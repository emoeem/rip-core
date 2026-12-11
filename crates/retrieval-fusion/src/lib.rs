//! Database-agnostic retrieval fusion primitives.
//!
//! This crate owns only ranking mathematics. It deliberately knows nothing about
//! SQL, embeddings, workspaces, governance, or RIP domain entities.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

pub mod metrics;

/// Default reciprocal-rank fusion constant from the common RRF formulation.
pub const DEFAULT_RRF_K: f32 = 60.0;

/// Default MMR relevance/diversity balance.
pub const DEFAULT_MMR_LAMBDA: f32 = 0.7;

/// Minimal hit contract required by the generic fusion algorithms.
pub trait FusionHit: Clone {
    /// Stable identity used to merge hits across retrieval channels.
    fn fusion_id(&self) -> &str;
    /// Current relevance score. MMR assumes scores are normalized to `[0, 1]`.
    fn fusion_score(&self) -> f32;
    /// Replace the relevance score with the fused score.
    fn set_fusion_score(&mut self, score: f32);
    /// Set the provenance marker after cross-channel fusion.
    fn set_fusion_source(&mut self);
    /// Text used by the lexical similarity fallback in MMR.
    fn fusion_text(&self) -> &str;
}

/// Reciprocal Rank Fusion over independently ranked channels.
///
/// Each channel contributes `1 / (k + rank)` using one-based ranks. Duplicate
/// identities are merged. Output order is deterministic: score descending,
/// then stable identity ascending. The source marker is delegated to the hit.
pub fn reciprocal_rank_fusion<T: FusionHit>(channels: &[Vec<T>], limit: usize, k: f32) -> Vec<T> {
    if limit == 0 || channels.is_empty() {
        return Vec::new();
    }

    let k = if k.is_finite() && k >= 0.0 {
        k
    } else {
        DEFAULT_RRF_K
    };
    let mut merged: HashMap<String, (f32, T)> = HashMap::new();

    for channel in channels {
        for (zero_based_rank, hit) in channel.iter().enumerate() {
            let rank = zero_based_rank as f32 + 1.0;
            let contribution = 1.0 / (k + rank);
            let entry = merged
                .entry(hit.fusion_id().to_owned())
                .or_insert_with(|| (0.0, hit.clone()));
            entry.0 += contribution;
        }
    }

    let mut output: Vec<(f32, String, T)> = merged
        .into_iter()
        .map(|(id, (score, mut hit))| {
            hit.set_fusion_score(score);
            hit.set_fusion_source();
            (score, id, hit)
        })
        .collect();
    output.sort_by(|a, b| compare_scores_desc(a.0, b.0).then_with(|| a.1.cmp(&b.1)));
    output.truncate(limit);
    output.into_iter().map(|(_, _, hit)| hit).collect()
}

/// Maximal Marginal Relevance selection using lexical Jaccard similarity.
///
/// `lambda` balances relevance and diversity (`1` = relevance only, `0` =
/// diversity only). Input scores should be normalized to `[0, 1]`; text is a
/// dependency-free fallback until a caller supplies vector similarity.
pub fn maximal_marginal_relevance<T: FusionHit>(hits: &[T], lambda: f32, limit: usize) -> Vec<T> {
    if limit == 0 || hits.is_empty() {
        return Vec::new();
    }
    if hits.len() == 1 {
        return vec![hits[0].clone()];
    }

    let lambda = if lambda.is_finite() {
        lambda.clamp(0.0, 1.0)
    } else {
        DEFAULT_MMR_LAMBDA
    };
    let token_sets: Vec<HashSet<String>> = hits
        .iter()
        .map(|hit| {
            hit.fusion_text()
                .split_whitespace()
                .map(str::to_lowercase)
                .collect()
        })
        .collect();

    let mut selected: Vec<usize> = Vec::with_capacity(limit.min(hits.len()));
    let mut candidates: Vec<usize> = (0..hits.len()).collect();

    while selected.len() < limit && !candidates.is_empty() {
        let mut best: Option<(usize, f32)> = None;
        for &candidate in &candidates {
            let relevance = finite_score(hits[candidate].fusion_score());
            let max_similarity = selected
                .iter()
                .map(|&chosen| jaccard(&token_sets[candidate], &token_sets[chosen]))
                .fold(0.0_f32, f32::max);
            let score = lambda * relevance - (1.0 - lambda) * max_similarity;
            let replace = match best {
                None => true,
                Some((best_index, best_score)) => {
                    score > best_score || (score == best_score && candidate < best_index)
                }
            };
            if replace {
                best = Some((candidate, score));
            }
        }
        let Some((chosen, _)) = best else { break };
        selected.push(chosen);
        candidates.retain(|&candidate| candidate != chosen);
    }

    selected
        .into_iter()
        .map(|index| hits[index].clone())
        .collect()
}

fn finite_score(score: f32) -> f32 {
    if score.is_finite() {
        score
    } else {
        0.0
    }
}

fn compare_scores_desc(left: f32, right: f32) -> Ordering {
    finite_score(right)
        .partial_cmp(&finite_score(left))
        .unwrap_or(Ordering::Equal)
}

fn jaccard(left: &HashSet<String>, right: &HashSet<String>) -> f32 {
    if left.is_empty() && right.is_empty() {
        return 0.0;
    }
    let intersection = left.intersection(right).count();
    let union = left.union(right).count();
    intersection as f32 / union.max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    struct Hit {
        id: String,
        title: String,
        score: f32,
        source: String,
    }

    impl Hit {
        fn new(id: &str, title: &str, score: f32) -> Self {
            Self {
                id: id.into(),
                title: title.into(),
                score,
                source: "source".into(),
            }
        }
    }

    impl FusionHit for Hit {
        fn fusion_id(&self) -> &str {
            &self.id
        }
        fn fusion_score(&self) -> f32 {
            self.score
        }
        fn set_fusion_score(&mut self, score: f32) {
            self.score = score;
        }
        fn set_fusion_source(&mut self) {
            self.source = "rrf".into();
        }
        fn fusion_text(&self) -> &str {
            &self.title
        }
    }

    #[test]
    fn rrf_rewards_cross_channel_consensus() {
        let a = vec![Hit::new("x", "x", 0.9), Hit::new("y", "y", 0.8)];
        let b = vec![Hit::new("y", "y", 0.7), Hit::new("z", "z", 0.6)];
        let fused = reciprocal_rank_fusion(&[a, b], 10, DEFAULT_RRF_K);
        assert_eq!(fused[0].id, "y");
        assert_eq!(fused[0].source, "rrf");
        assert_eq!(fused.len(), 3);
    }

    #[test]
    fn rrf_ties_are_deterministic() {
        let a = vec![Hit::new("z", "z", 0.9), Hit::new("a", "a", 0.8)];
        let fused = reciprocal_rank_fusion(&[a], 10, DEFAULT_RRF_K);
        assert_eq!(
            fused.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
            ["z", "a"]
        );
    }

    #[test]
    fn mmr_selects_a_distinct_topic_after_the_top_hit() {
        let hits = vec![
            Hit::new("a", "dup one alpha", 0.9),
            Hit::new("b", "dup one alpha again", 0.85),
            Hit::new("c", "distinct beta topic", 0.6),
        ];
        let output = maximal_marginal_relevance(&hits, 0.5, 3);
        assert_eq!(output[0].id, "a");
        assert_eq!(output[1].id, "c");
    }

    #[test]
    fn mmr_clamps_lambda_and_honors_zero_limit() {
        let hits = vec![Hit::new("a", "alpha", 0.9)];
        assert!(maximal_marginal_relevance(&hits, 0.5, 0).is_empty());
        assert_eq!(maximal_marginal_relevance(&hits, 2.0, 1)[0].id, "a");
    }
}
