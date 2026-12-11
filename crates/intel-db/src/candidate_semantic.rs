//! PostgreSQL persistence for review-only candidate similarity indexing.
//!
//! Candidate selection, embedding inference and thresholding are orchestration
//! concerns. This module owns the candidate vector and suggestion write tables.

use crate::{IntelError, IntelResult, PgPool};

/// One candidate vector prepared by the embedding orchestration layer.
pub struct CandidateVectorWrite<'a> {
    /// Stable candidate identifier.
    pub candidate_id: &'a str,
    /// Workspace that owns the candidate.
    pub workspace_id: &'a str,
    /// Validated pgvector embedding.
    pub embedding: &'a pgvector::Vector,
    /// SHA-256 of the normalized embedding input.
    pub input_sha256: &'a str,
}

/// A thresholded similarity pair to be persisted as a review-only suggestion.
pub struct CandidateSimilarityWrite<'a> {
    /// Candidate from the requested ingestion.
    pub source_candidate_id: &'a str,
    /// Similar candidate in the same workspace/type.
    pub matched_candidate_id: &'a str,
    /// Cosine similarity, already thresholded by the caller.
    pub similarity: f32,
}

/// Atomically upsert prepared candidate vectors.
pub fn upsert_candidate_vectors(
    pool: &PgPool,
    rows: &[CandidateVectorWrite<'_>],
    model_id: &str,
    embedding_version: &str,
) -> IntelResult<usize> {
    if model_id.trim().is_empty() || embedding_version.trim().is_empty() {
        return Err(IntelError::Invalid(
            "embedding model id and version must be non-empty".to_string(),
        ));
    }
    if rows.is_empty() {
        return Ok(0);
    }
    let mut conn = pool.get()?;
    let mut tx = conn.transaction()?;
    for row in rows {
        if row.candidate_id.trim().is_empty()
            || row.workspace_id.trim().is_empty()
            || row.input_sha256.trim().is_empty()
        {
            return Err(IntelError::Invalid(
                "candidate id, workspace id and input hash must be non-empty".to_string(),
            ));
        }
        tx.execute(
            "INSERT INTO knowledge_ingestion_candidate_vectors
                (candidate_id,workspace_id,candidate_type,embedding,embedding_model_id,
                 embedding_version,embedding_input_sha256,dimension)
             VALUES ($1,$2,'nuclei_template',$3,$4,$5,$6,512)
             ON CONFLICT (candidate_id) DO UPDATE SET
                embedding=EXCLUDED.embedding,
                embedding_model_id=EXCLUDED.embedding_model_id,
                embedding_version=EXCLUDED.embedding_version,
                embedding_input_sha256=EXCLUDED.embedding_input_sha256,
                dimension=EXCLUDED.dimension,updated_at=now()",
            &[
                &row.candidate_id,
                &row.workspace_id,
                row.embedding,
                &model_id,
                &embedding_version,
                &row.input_sha256,
            ],
        )?;
    }
    tx.commit()?;
    Ok(rows.len())
}

/// Replace the suggestion snapshot for one ingestion/workspace atomically.
pub fn replace_candidate_similarity_suggestions(
    pool: &PgPool,
    ingestion_id: &str,
    workspace_id: &str,
    suggestions: &[CandidateSimilarityWrite<'_>],
    threshold: f32,
    model_id: &str,
    embedding_version: &str,
) -> IntelResult<usize> {
    if !crate::ingestion::valid_source_id(ingestion_id, "ing-") {
        return Err(IntelError::Invalid("ingestion_id is invalid".to_string()));
    }
    if workspace_id.trim().is_empty()
        || !threshold.is_finite()
        || !(0.0..=1.0).contains(&threshold)
        || threshold == 0.0
        || model_id.trim().is_empty()
        || embedding_version.trim().is_empty()
    {
        return Err(IntelError::Invalid(
            "workspace, threshold and embedding identity are invalid".to_string(),
        ));
    }

    let mut conn = pool.get()?;
    let mut tx = conn.transaction()?;
    tx.execute(
        "DELETE FROM knowledge_ingestion_candidate_similarity_suggestions
         WHERE ingestion_id=$1 AND workspace_id=$2",
        &[&ingestion_id, &workspace_id],
    )?;
    for row in suggestions {
        if row.source_candidate_id.trim().is_empty()
            || row.matched_candidate_id.trim().is_empty()
            || !row.similarity.is_finite()
            || !(0.0..=1.0).contains(&row.similarity)
        {
            return Err(IntelError::Invalid(
                "candidate ids and cosine similarity must be valid".to_string(),
            ));
        }
        tx.execute(
            "INSERT INTO knowledge_ingestion_candidate_similarity_suggestions
                (ingestion_id,source_candidate_id,matched_candidate_id,workspace_id,
                 candidate_type,cosine_similarity,threshold,embedding_model_id,embedding_version)
             VALUES ($1,$2,$3,$4,'nuclei_template',$5,$6,$7,$8)",
            &[
                &ingestion_id,
                &row.source_candidate_id,
                &row.matched_candidate_id,
                &workspace_id,
                &row.similarity,
                &threshold,
                &model_id,
                &embedding_version,
            ],
        )?;
    }
    tx.commit()?;
    Ok(suggestions.len())
}
