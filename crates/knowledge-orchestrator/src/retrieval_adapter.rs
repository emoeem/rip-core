//! PostgreSQL BM25 + pgvector adapter for the L1 Retrieval contract.

use crate::embed_worker::EmbedWorkerConfig;
use crate::search::{self, SearchFilters, SearchHit};
use intel_db::{IntelError, PgPool};
use knowledge_contracts::error::ContractError;
use knowledge_contracts::retrieval::Retrieval;
use serde_json::Value;

/// PostgreSQL retrieval adapter. Workspace and review predicates are enforced
/// inside the existing SQL functions before hits leave the database.
pub struct PostgresRetrieval<'a> {
    pool: &'a PgPool,
    embed_config: &'a EmbedWorkerConfig,
    mmr_lambda: f32,
}

impl<'a> PostgresRetrieval<'a> {
    /// Construct the adapter around an existing PG pool and embedding worker config.
    pub fn new(pool: &'a PgPool, embed_config: &'a EmbedWorkerConfig) -> Self {
        Self {
            pool,
            embed_config,
            mmr_lambda: search::DEFAULT_MMR_LAMBDA,
        }
    }

    /// Override the relevance/diversity balance used by `diversify`.
    pub fn with_mmr_lambda(mut self, lambda: f32) -> Self {
        self.mmr_lambda = if lambda.is_finite() {
            lambda.clamp(0.0, 1.0)
        } else {
            search::DEFAULT_MMR_LAMBDA
        };
        self
    }
}

fn parse_filters(value: &Value) -> Result<SearchFilters, ContractError> {
    let workspace_id = value
        .get("workspace_id")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| invalid("workspace_id must be a non-empty string"))?;
    let mut filters = SearchFilters::new(workspace_id);
    if let Some(knowledge_type) = value.get("knowledge_type") {
        let raw = knowledge_type
            .as_str()
            .ok_or_else(|| invalid("knowledge_type must be a string"))?;
        filters.knowledge_type = Some(
            domain::kcard::KnowledgeType::parse(raw)
                .map_err(|error| invalid(format!("unknown knowledge_type: {error}")))?,
        );
    }
    if let Some(approved_only) = value.get("approved_only") {
        filters.approved_only = approved_only
            .as_bool()
            .ok_or_else(|| invalid("approved_only must be a boolean"))?;
    }
    if let Some(json_contains) = value.get("json_contains") {
        if !json_contains.is_object() {
            return Err(invalid("json_contains must be a JSON object"));
        }
        filters.json_contains = Some(json_contains.clone());
    }
    Ok(filters)
}

fn invalid(reason: impl Into<String>) -> ContractError {
    ContractError::Invalid {
        module: "retrieval",
        reason: reason.into(),
    }
}

fn map_intel_error(error: IntelError) -> ContractError {
    match error {
        IntelError::Invalid(reason) => invalid(reason),
        other => ContractError::Io {
            module: "retrieval",
            reason: other.to_string(),
        },
    }
}

fn parse_hits(value: &Value, key: &str) -> Result<Vec<SearchHit>, ContractError> {
    let hits = value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| invalid(format!("{key} must be an array")))?;
    serde_json::from_value(Value::Array(hits.clone()))
        .map_err(|error| invalid(format!("invalid {key} hit: {error}")))
}

fn parse_search_request(value: &Value) -> Result<(String, SearchFilters, u32), ContractError> {
    let text = value
        .get("query")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .ok_or_else(|| invalid("query must be a non-empty string"))?;
    let filters = parse_filters(value)?;
    let limit = value.get("limit").and_then(Value::as_u64).unwrap_or(10);
    if limit == 0 {
        return Err(invalid("limit must be greater than zero"));
    }
    Ok((text.to_string(), filters, limit.min(100) as u32))
}

fn serialize_hits(hits: Vec<SearchHit>) -> Result<Vec<Value>, ContractError> {
    hits.into_iter()
        .map(|hit| {
            serde_json::to_value(hit).map_err(|error| ContractError::Io {
                module: "retrieval",
                reason: format!("serialize retrieval hit: {error}"),
            })
        })
        .collect()
}

impl Retrieval for PostgresRetrieval<'_> {
    fn search(&self, query: &Value) -> Result<Vec<Value>, ContractError> {
        let (text, filters, limit) = parse_search_request(query)?;
        let hits = search::hybrid_search(
            self.pool,
            self.embed_config,
            &filters,
            &text,
            limit,
            self.mmr_lambda,
        )
        .map_err(map_intel_error)?;
        serialize_hits(hits)
    }

    fn fuse(&self, channels: &Value) -> Result<Vec<Value>, ContractError> {
        let channel_values = channels
            .get("channels")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("fuse.channels must be an array of hit arrays"))?;
        let parsed: Vec<Vec<SearchHit>> = channel_values
            .iter()
            .map(|channel| {
                serde_json::from_value(channel.clone())
                    .map_err(|error| invalid(format!("invalid channel hit: {error}")))
            })
            .collect::<Result<_, _>>()?;
        let limit = channels
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(10)
            .min(100) as usize;
        let k = channels
            .get("k")
            .and_then(Value::as_f64)
            .map(|value| value as f32)
            .unwrap_or(search::RRF_K);
        serialize_hits(retrieval_fusion::reciprocal_rank_fusion(&parsed, limit, k))
    }

    fn diversify(&self, hits: &Value, lambda: f32) -> Result<Vec<Value>, ContractError> {
        let parsed = parse_hits(hits, "hits")?;
        let limit = hits
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(parsed.len() as u64)
            .min(100) as u32;
        serialize_hits(search::mmr_diversify(&parsed, lambda, limit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postgres_filter_parser_fails_closed_and_preserves_approved_default() {
        let parsed = parse_filters(&serde_json::json!({"workspace_id":"ws-1"})).unwrap();
        assert_eq!(parsed.workspace_id, "ws-1");
        assert!(parsed.approved_only);
        assert!(parsed.knowledge_type.is_none());

        assert!(matches!(
            parse_filters(&serde_json::json!({"workspace_id":"ws-1","knowledge_type":"unknown"})),
            Err(ContractError::Invalid { .. })
        ));
        assert!(matches!(
            parse_filters(&serde_json::json!({"workspace_id":"ws-1","approved_only":"yes"})),
            Err(ContractError::Invalid { .. })
        ));
    }

    #[test]
    fn postgres_search_requires_workspace_and_non_empty_query() {
        assert!(matches!(
            parse_filters(&serde_json::json!({"workspace_id":" "})),
            Err(ContractError::Invalid { .. })
        ));
        assert!(matches!(
            parse_search_request(
                &serde_json::json!({"workspace_id":"ws-1","query":" ","limit":10})
            ),
            Err(ContractError::Invalid { .. })
        ));
        assert!(matches!(
            parse_search_request(
                &serde_json::json!({"workspace_id":"ws-1","query":"test","limit":0})
            ),
            Err(ContractError::Invalid { .. })
        ));
        assert!(matches!(
            parse_hits(&serde_json::json!({"hits":"bad"}), "hits"),
            Err(ContractError::Invalid { .. })
        ));
    }
}
