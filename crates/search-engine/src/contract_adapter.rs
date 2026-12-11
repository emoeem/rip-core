//! Adapter from the generic L1 Retrieval contract to the local FTS5 index.

use crate::model::{SearchHit, SearchQuery};
use crate::SearchEngine;
use knowledge_contracts::error::ContractError;
use knowledge_contracts::retrieval::Retrieval;
use retrieval_fusion::FusionHit;
use serde_json::Value;

impl FusionHit for SearchHit {
    fn fusion_id(&self) -> &str {
        &self.resource_id
    }

    fn fusion_score(&self) -> f32 {
        self.score as f32
    }

    fn set_fusion_score(&mut self, score: f32) {
        self.score = score as f64;
    }

    fn set_fusion_source(&mut self) {
        self.source_annotations.push("rrf".to_string());
    }

    fn fusion_text(&self) -> &str {
        &self.name
    }
}

impl Retrieval for SearchEngine {
    fn search(&self, query: &Value) -> Result<Vec<Value>, ContractError> {
        let query: SearchQuery =
            serde_json::from_value(query.clone()).map_err(|error| ContractError::Invalid {
                module: "retrieval",
                reason: format!("invalid SearchQuery payload: {error}"),
            })?;
        SearchEngine::search(self, &query)
            .map(|hits| {
                hits.hits
                    .into_iter()
                    .filter_map(|hit| serde_json::to_value(hit).ok())
                    .collect()
            })
            .map_err(|error| match error {
                crate::SearchError::InvalidQuery(reason) => ContractError::Invalid {
                    module: "retrieval",
                    reason,
                },
                other => ContractError::Io {
                    module: "retrieval",
                    reason: other.to_string(),
                },
            })
    }

    fn fuse(&self, channels: &Value) -> Result<Vec<Value>, ContractError> {
        let object = channels.as_object().ok_or_else(|| ContractError::Invalid {
            module: "retrieval",
            reason: "fuse payload must be an object with channels[]".into(),
        })?;
        let channel_values = object
            .get("channels")
            .and_then(Value::as_array)
            .ok_or_else(|| ContractError::Invalid {
                module: "retrieval",
                reason: "fuse.channels must be an array of hit arrays".into(),
            })?;
        let parsed: Vec<Vec<SearchHit>> = channel_values
            .iter()
            .map(|channel| {
                serde_json::from_value(channel.clone()).map_err(|error| ContractError::Invalid {
                    module: "retrieval",
                    reason: format!("invalid channel hit: {error}"),
                })
            })
            .collect::<Result<_, _>>()?;
        let limit = object.get("limit").and_then(Value::as_u64).unwrap_or(10) as usize;
        let k = object
            .get("k")
            .and_then(Value::as_f64)
            .map(|value| value as f32)
            .unwrap_or(retrieval_fusion::DEFAULT_RRF_K);
        retrieval_fusion::reciprocal_rank_fusion(&parsed, limit, k)
            .into_iter()
            .map(|hit| {
                serde_json::to_value(hit).map_err(|error| ContractError::Io {
                    module: "retrieval",
                    reason: format!("serialize fused hit: {error}"),
                })
            })
            .collect()
    }

    fn diversify(&self, hits: &Value, lambda: f32) -> Result<Vec<Value>, ContractError> {
        let object = hits.as_object().ok_or_else(|| ContractError::Invalid {
            module: "retrieval",
            reason: "diversify payload must be an object with hits[]".into(),
        })?;
        let hit_values = object
            .get("hits")
            .and_then(Value::as_array)
            .ok_or_else(|| ContractError::Invalid {
                module: "retrieval",
                reason: "diversify.hits must be an array".into(),
            })?;
        let parsed: Vec<SearchHit> = serde_json::from_value(Value::Array(hit_values.clone()))
            .map_err(|error| ContractError::Invalid {
                module: "retrieval",
                reason: format!("invalid hit: {error}"),
            })?;
        let limit = object
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(parsed.len() as u64) as usize;
        retrieval_fusion::maximal_marginal_relevance(&parsed, lambda, limit)
            .into_iter()
            .map(|hit| {
                serde_json::to_value(hit).map_err(|error| ContractError::Io {
                    module: "retrieval",
                    reason: format!("serialize diversified hit: {error}"),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use database::{DbPath, Pool, PoolConfig};
    use std::time::Duration;

    fn engine() -> SearchEngine {
        let pool = Pool::open(PoolConfig {
            path: DbPath::Memory,
            readonly: false,
            max_connections: 1,
            busy_timeout: Duration::from_secs(1),
        })
        .expect("memory pool");
        SearchEngine::new(pool)
    }

    fn hit(id: &str, name: &str, score: f64) -> Value {
        serde_json::json!({"resource_id":id,"name":name,"score":score})
    }

    #[test]
    fn retrieval_contract_fuses_and_diversifies_external_hit_payloads() {
        let engine = engine();
        let fused = Retrieval::fuse(
            &engine,
            &serde_json::json!({
                "channels": [
                    [hit("shared", "shared topic", 0.9), hit("a", "alpha", 0.8)],
                    [hit("shared", "shared topic", 0.7), hit("b", "beta", 0.6)]
                ],
                "limit": 5
            }),
        )
        .expect("RRF contract should accept generic hit channels");
        assert_eq!(fused[0]["resource_id"], "shared");
        let fused_score = fused[0]["score"].as_f64().expect("fused score");
        assert!((fused_score - 2.0 / 61.0).abs() < 1e-8);

        let diversified = Retrieval::diversify(
            &engine,
            &serde_json::json!({
                "hits": [
                    hit("a", "dup one alpha", 0.9),
                    hit("b", "dup one alpha again", 0.85),
                    hit("c", "distinct beta topic", 0.6)
                ],
                "limit": 3
            }),
            0.5,
        )
        .expect("MMR contract should accept ranked hits");
        assert_eq!(diversified[0]["resource_id"], "a");
        assert_eq!(diversified[1]["resource_id"], "c");
    }

    #[test]
    fn retrieval_contract_rejects_malformed_payloads() {
        let engine = engine();
        assert!(matches!(
            Retrieval::fuse(&engine, &serde_json::json!({"channels": "not-an-array"})),
            Err(ContractError::Invalid { .. })
        ));
    }
}
