//! PostgreSQL persistence for card embedding vectors.
//!
//! Inference and batching belong to the orchestration layer; this module owns
//! the authoritative writes to `knowledge_card_vectors`.

use crate::{IntelError, IntelResult, PgPool};

/// Atomically upsert one embedding batch for existing knowledge cards.
///
/// The caller validates model output and workspace eligibility before calling
/// this repository function. Conflict behavior intentionally matches the
/// original worker: update embedding/version/timestamp, retaining the stored
/// model identity and dimension columns.
pub fn upsert_card_vectors(
    pool: &PgPool,
    vectors: &[(String, pgvector::Vector)],
    model_id: &str,
    embedding_version: &str,
) -> IntelResult<usize> {
    if model_id.trim().is_empty() || embedding_version.trim().is_empty() {
        return Err(IntelError::Invalid(
            "embedding model id and version must be non-empty".to_string(),
        ));
    }
    if vectors.is_empty() {
        return Ok(0);
    }

    let mut conn = pool.get()?;
    let mut tx = conn.transaction()?;
    for (card_id, vector) in vectors {
        if card_id.trim().is_empty() {
            return Err(IntelError::Invalid(
                "card_id must be non-empty when persisting an embedding".to_string(),
            ));
        }
        tx.execute(
            "INSERT INTO knowledge_card_vectors (card_id, embedding, embedding_model_id,
                 embedding_version, dimension)
             VALUES ($1,$2,$3,$4,512)
             ON CONFLICT (card_id) DO UPDATE SET embedding = EXCLUDED.embedding,
                 embedding_version = EXCLUDED.embedding_version, updated_at = now()",
            &[&card_id, vector, &model_id, &embedding_version],
        )?;
    }
    tx.commit()?;
    Ok(vectors.len())
}
