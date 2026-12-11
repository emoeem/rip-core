# Standalone Retrieval Fusion Package

| Item | Value |
|---|---|
| Status | Implemented; standalone path-consumer verified |
| Package | `crates/retrieval-fusion` (`retrieval-fusion` 0.2.0) |
| Dependencies | None |
| Workspace membership | Explicitly excluded; does not alter the protected three-way architecture baseline |
| Integration | `knowledge-orchestrator` retains compatibility wrappers |

## 1. Why it is separate

RRF and MMR are ranking primitives, not PostgreSQL or RIP-domain behavior. Previously they lived in `knowledge-orchestrator/src/search.rs` next to `PgPool`, `SearchFilters`, embedding dispatch, governance fingerprints and reranking workers. That made reuse needlessly expensive and obscured the true boundary.

The new package contains only a generic `FusionHit` contract and two pure functions. It has no third-party dependencies, no database, no serde, no domain model and no runtime assets. It is explicitly excluded from the root Cargo workspace so the existing architecture tier baseline remains unchanged; CI tests, formats and lints this package by its own manifest.

## 2. Public API

```rust
pub trait FusionHit: Clone {
    fn fusion_id(&self) -> &str;
    fn fusion_score(&self) -> f32;
    fn set_fusion_score(&mut self, score: f32);
    fn set_fusion_source(&mut self);
    fn fusion_text(&self) -> &str;
}

pub fn reciprocal_rank_fusion<T: FusionHit>(
    channels: &[Vec<T>], limit: usize, k: f32,
) -> Vec<T>;

pub fn maximal_marginal_relevance<T: FusionHit>(
    hits: &[T], lambda: f32, limit: usize,
) -> Vec<T>;
```

`DEFAULT_RRF_K = 60.0`; `DEFAULT_MMR_LAMBDA = 0.7`.

### RRF

Each ranked channel contributes `1 / (k + one_based_rank)`. Hits with the same stable identity are merged. Output is deterministic: descending fused score, then ascending stable identity. Invalid `k` values fall back to the default. The caller controls the source/provenance marker through `set_fusion_source`.

### MMR

MMR greedily selects by `lambda * relevance - (1-lambda) * max_similarity_to_selected`. Scores should be normalized to `[0,1]`. The dependency-free implementation uses lowercase whitespace-token Jaccard similarity as its lexical fallback; it does not pretend this is vector cosine similarity. `lambda` is clamped to `[0,1]`, non-finite values use the default, and `limit=0` returns an empty list.

## 3. Compatibility adapter

`knowledge-orchestrator::search::SearchHit` implements `FusionHit`. Existing functions remain available with their original signatures:

- `rrf_fuse(&[Vec<SearchHit>], u32)`
- `mmr_diversify(&[SearchHit], f32, u32)`
- `RRF_K` and `DEFAULT_MMR_LAMBDA`

The hybrid-search and rerank flow is unchanged: RRF combines BM25/vector channels; MMR remains after reranking, where scores are normalized. `unified-search` continues using the same orchestrator API.

## 4. Consumer example

```toml
[dependencies]
retrieval-fusion = { path = "/path/to/rip-core/crates/retrieval-fusion" }
```

Implement `FusionHit` for the consumer's own result type and call the two pure functions. No RIP workspace membership, PostgreSQL, SQLite, or `domain` dependency is required.

## 5. Verification

CI runs the standalone package independently:

```bash
cargo fmt --manifest-path crates/retrieval-fusion/Cargo.toml -- --check
cargo test --offline --manifest-path crates/retrieval-fusion/Cargo.toml
cargo clippy --offline --manifest-path crates/retrieval-fusion/Cargo.toml --all-targets -- -D warnings
```

The external-consumer smoke also includes this package and implements `FusionHit` from a temporary Cargo package outside the repository. Unit coverage includes cross-channel consensus, deterministic tie ordering, MMR topic diversification, lambda bounds and zero limit.

## 6. Boundaries

- MMR's Jaccard similarity is a transparent lexical fallback, not semantic embedding similarity. Callers needing semantic MMR should add an explicit similarity-provider API in a separate change rather than silently changing this contract.
- `knowledge-orchestrator` still owns PostgreSQL BM25/vector retrieval, embedding, governance filtering, query cache and reranker orchestration.
- This package is not yet published to crates.io and no SemVer stability guarantee is made. A clean Git-revision fetch and release packaging remain part of the wider Core release work.
