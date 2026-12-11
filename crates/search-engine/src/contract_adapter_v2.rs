//! Bridge from the typed L1 `RetrievalV2` contract to the local FTS5 index.
//!
//! v1 (`contract_adapter.rs`) stays untouched: it keeps accepting a JSON
//! `Value` and keeps producing JSON hits. This module adds the typed path next
//! to it, so old consumers see byte-identical behaviour while new consumers get
//! a compile-time-shaped request/response.
//!
//! Expressibility rule: the v2 filter surface is deliberately small, and this
//! backend can only honour it where v1 `SearchFilters` has an *exact* equivalent.
//! Anything v1 could only approximate (a `CANDIDATE`-only governance filter, a
//! lifecycle filter, a non-band `min_quality`) is rejected with
//! `ContractError::Invalid{module:"retrieval"}` instead of being silently
//! widened — a search that quietly returns extra rows is worse than a refusal.

use crate::model::{SearchFilters, SearchHit, SearchQuery};
use crate::SearchEngine;
use knowledge_contracts::error::ContractError;
use knowledge_contracts::retrieval_v2::{
    RetrievalHitV2, RetrievalRequestV2, RetrievalResponseV2, RetrievalV2,
};

/// Quality band lower bounds on the 0..=100 `quality_final_score` scale used by
/// the index (A >= 80, B >= 65, C >= 45, D otherwise; eri P1 口径).
const BAND_A: f64 = 0.80;
/// B 带下界（0..=1 归一）。
const BAND_B: f64 = 0.65;
/// C 带下界（0..=1 归一）。
const BAND_C: f64 = 0.45;

fn invalid(reason: impl Into<String>) -> ContractError {
    ContractError::Invalid {
        module: "retrieval",
        reason: reason.into(),
    }
}

/// 等级带上界比较的容差（浮点等值判断）。
const BAND_TOLERANCE: f64 = 1e-9;

/// 把阈值换算成 v1 能精确表达的等级过滤（`None` = 不是带边界）。
///
/// `0.0` 单独处理成「无过滤」：任何等级都 >= D 带下界，等价于 v1 不设
/// `grade` 条件。其余落在带中间的阈值没有精确对应，必须由调用方拒绝。
fn grade_for_min_quality(min_quality: f64) -> Option<&'static str> {
    let near = |bound: f64| (min_quality - bound).abs() < BAND_TOLERANCE;
    if near(BAND_A) {
        Some("A")
    } else if near(BAND_B) {
        Some("B")
    } else if near(BAND_C) {
        Some("C")
    } else {
        None
    }
}

/// 请求里是否存在 v1 过滤面无法精确表达的项。
///
/// 返回 `Err` 即「这个后端做不出你要的过滤」，必须在触碰索引之前拒绝。
fn reject_inexpressible(request: &RetrievalRequestV2) -> Result<(), ContractError> {
    let filters = &request.filters;
    if let Some(governance) = filters.governance.as_deref() {
        // v1 只有 include_candidates 位：false = 仅 ACTIVE，true = ACTIVE+CANDIDATE。
        // 只有「ACTIVE」能被精确表达；CANDIDATE-only 会被放宽成两者并集。
        if !governance.eq_ignore_ascii_case("ACTIVE") {
            return Err(invalid(format!(
                "governance filter '{governance}' is not expressible by the v1 index \
                 (only ACTIVE maps to an exact predicate)"
            )));
        }
    }
    if let Some(lifecycle) = filters.lifecycle.as_deref() {
        if !lifecycle.trim().is_empty() {
            return Err(invalid(format!(
                "lifecycle filter '{lifecycle}' has no v1 index column"
            )));
        }
    }
    if let Some(min_quality) = filters.min_quality {
        if min_quality > 0.0 && grade_for_min_quality(min_quality).is_none() {
            return Err(invalid(format!(
                "min_quality {min_quality} is not a quality-band boundary \
                 ({BAND_A}, {BAND_B}, {BAND_C}) and cannot be expressed exactly"
            )));
        }
    }
    Ok(())
}

/// v2 请求 -> v1 `SearchQuery` 的纯转换（可单测，不碰存储）。
///
/// 字段映射：
/// - `keywords` -> `SearchQuery::keywords`
/// - `limit` / `offset` -> 同名 `usize` 字段
/// - `filters.resource_type` -> `filters.resource_type`
/// - `filters.license_status` -> `filters.license_status`
/// - `filters.governance`（仅 ACTIVE）-> `filters.include_candidates = false`
/// - `filters.min_quality`（仅等级带边界）-> `filters.grade`
/// - `workspace_id` 无 v1 对应列：单库单 workspace 的索引里它只用于调用方
///   边界校验，不进入查询。
///
/// 调用方必须先跑 [`reject_inexpressible`]，否则不可表达的过滤项会被丢弃。
pub fn to_v1_query(request: &RetrievalRequestV2) -> SearchQuery {
    let mut filters = SearchFilters::default();
    filters.resource_type = request.filters.resource_type.clone();
    filters.license_status = request.filters.license_status.clone();
    if let Some(governance) = request.filters.governance.as_deref() {
        filters.include_candidates = !governance.eq_ignore_ascii_case("ACTIVE");
    }
    if let Some(min_quality) = request.filters.min_quality {
        filters.grade = grade_for_min_quality(min_quality).map(str::to_string);
    }
    SearchQuery {
        keywords: request.keywords.clone(),
        filters,
        limit: request.limit as usize,
        offset: request.offset as usize,
    }
}

fn to_hit(hit: SearchHit) -> RetrievalHitV2 {
    RetrievalHitV2 {
        resource_id: hit.resource_id,
        name: hit.name,
        description: hit.description,
        canonical_url: hit.canonical_url,
        resource_type: hit.resource_type,
        score: hit.score,
        source_annotations: hit.source_annotations,
    }
}

impl RetrievalV2 for SearchEngine {
    fn search_v2(
        &self,
        request: &RetrievalRequestV2,
    ) -> Result<RetrievalResponseV2, ContractError> {
        // 先校验再开库：非法请求不会产生任何索引读。
        request.validate()?;
        reject_inexpressible(request)?;
        let query = to_v1_query(request);
        let hits = SearchEngine::search(self, &query).map_err(|error| match error {
            crate::SearchError::InvalidQuery(reason) => ContractError::Invalid {
                module: "retrieval",
                reason,
            },
            other => ContractError::Io {
                module: "retrieval",
                reason: other.to_string(),
            },
        })?;
        Ok(RetrievalResponseV2 {
            total: hits.total_matched as u64,
            hits: hits.hits.into_iter().map(to_hit).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use knowledge_contracts::retrieval_v2::RetrievalFiltersV2;

    fn request() -> RetrievalRequestV2 {
        RetrievalRequestV2 {
            keywords: vec!["fuzzing".to_string()],
            filters: RetrievalFiltersV2::default(),
            limit: 10,
            offset: 0,
            workspace_id: "default".to_string(),
        }
    }

    #[test]
    fn convert_maps_all_expressible_fields() {
        let mut req = request();
        req.limit = 7;
        req.offset = 3;
        req.filters.resource_type = Some("github_repo".to_string());
        req.filters.license_status = Some("IDENTIFIED".to_string());
        req.filters.governance = Some("ACTIVE".to_string());
        req.filters.min_quality = Some(BAND_B);
        let query = to_v1_query(&req);
        assert_eq!(query.keywords, vec!["fuzzing".to_string()]);
        assert_eq!(query.limit, 7);
        assert_eq!(query.offset, 3);
        assert_eq!(query.filters.resource_type.as_deref(), Some("github_repo"));
        assert_eq!(query.filters.license_status.as_deref(), Some("IDENTIFIED"));
        assert!(!query.filters.include_candidates);
        assert_eq!(query.filters.grade.as_deref(), Some("B"));
    }

    #[test]
    fn inexpressible_filters_are_rejected() {
        let mut candidate_only = request();
        candidate_only.filters.governance = Some("CANDIDATE".to_string());
        assert!(matches!(
            reject_inexpressible(&candidate_only),
            Err(ContractError::Invalid {
                module: "retrieval",
                ..
            })
        ));

        let mut lifecycle = request();
        lifecycle.filters.lifecycle = Some("INDEXED".to_string());
        assert!(matches!(
            reject_inexpressible(&lifecycle),
            Err(ContractError::Invalid {
                module: "retrieval",
                ..
            })
        ));

        let mut off_band = request();
        off_band.filters.min_quality = Some(0.5);
        assert!(matches!(
            reject_inexpressible(&off_band),
            Err(ContractError::Invalid {
                module: "retrieval",
                ..
            })
        ));

        let mut zero_floor = request();
        zero_floor.filters.min_quality = Some(0.0);
        assert!(reject_inexpressible(&zero_floor).is_ok());
        assert_eq!(to_v1_query(&zero_floor).filters.grade, None);
    }
}
