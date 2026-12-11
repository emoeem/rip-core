# Retrieval Contract Adapter

| Item | Value |
|---|---|
| Status | First concrete adapter implemented |
| Contract | `knowledge_contracts::retrieval::Retrieval` v1.0.0 |
| Adapters | `search_engine::SearchEngine`; `knowledge_orchestrator::retrieval_adapter::PostgresRetrieval` |
| Fusion | Shared `retrieval-fusion` RRF/MMR package |

## 1. Purpose

The L1 `Retrieval` trait already defined a backend-neutral JSON boundary, but no concrete engine implemented it. Both SQLite FTS5/BM25 and PostgreSQL BM25 + pgvector now implement that contract. The contract stays JSON-based, while each backend documents its request filter schema.

## 2. Payloads

### Search

SQLite `search` accepts a serialized `search_engine::SearchQuery` object:

```json
{
  "keywords": ["rust", "async"],
  "filters": { "resource_type": "github_repo" },
  "limit": 10,
  "offset": 0
}
```

Missing fields use `SearchQuery::default` / `SearchFilters::default`. The response is the serialized page of `SearchHit` values.

PostgreSQL `PostgresRetrieval::search` accepts the common query/workspace fields plus PG governance filters:

```json
{
  "query": "async rust",
  "workspace_id": "ws-1",
  "knowledge_type": "security_technique",
  "approved_only": true,
  "json_contains": {"language": "rust"},
  "limit": 10
}
```

`workspace_id` and a non-empty query are mandatory. `approved_only` defaults to true and is applied in SQL before returning hits; unknown `knowledge_type` and malformed filters fail closed. This path calls `hybrid_search` (Postgres BM25 + embedding vector + RRF) and preserves its existing workspace/review/risk predicates.

### RRF

`fuse` accepts:

```json
{
  "channels": [[{"resource_id":"a","name":"A","score":0.8}], []],
  "limit": 10,
  "k": 60.0
}
```

Each hit uses the `SearchHit` serde shape; unspecified fields default. It delegates to `retrieval-fusion::reciprocal_rank_fusion`.

### MMR

`diversify` accepts `{ "hits": [...], "limit": 10 }` and receives lambda as the trait argument. It delegates to `retrieval-fusion::maximal_marginal_relevance` and expects normalized relevance scores.

## 3. Error mapping

Malformed JSON payloads and invalid search parameters map to `ContractError::Invalid`. Index readiness and storage failures map to `ContractError::Io`; concrete SQLite errors do not escape the contract.

## 4. Verification

- `search-engine/src/contract_adapter.rs` tests valid RRF/MMR payloads and malformed channel input; 33 unit + 2 integration tests pass.
- `knowledge-orchestrator/src/retrieval_adapter.rs` tests workspace validation, approved-only default, knowledge-type allowlist and malformed filter rejection; all 17 orchestrator unit tests pass.
- PG end-to-end query tests still require a live PostgreSQL instance with pg_search and pgvector extensions; this environment's validation covers the adapter's input contract and compile path, not live extension behavior.

## 5. Scope and remaining work

Both existing backends now implement the L1 trait, but request JSON is adapter-specific because the original v1 contract used `serde_json::Value` instead of a typed request DTO. A future v2 contract should define a shared `RetrievalRequest` and typed hit envelope. Live PostgreSQL extension integration and cross-backend ranking parity are still required before claiming full backend parity.
