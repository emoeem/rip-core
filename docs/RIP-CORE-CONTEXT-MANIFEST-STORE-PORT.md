# Context Broker Manifest Store Port

| Item | Value |
|---|---|
| Status | Implemented; caller-owned adapter integration test passes |
| Port | `ContextManifestStore` in `context-broker` |
| Default adapter | `ManifestStore` (SQLite) |
| Broker shape | `Broker<M: ContextManifestStore = ManifestStore>` |
| L1 contract | `knowledge_contracts::context::Context` implemented by `Broker<M>` |

## 1. Boundary

`ContextSource` already separated candidate/content acquisition from assembly. The remaining storage coupling was `Broker` holding a concrete SQLite `ManifestStore`. The Broker now depends on the `ContextManifestStore` port, while the existing `ManifestStore` remains the default SQLite implementation.

The trait covers the append-only manifest header, item and reference-event writes, read-back views, and expanded-token accounting. It deliberately does not prescribe a database or persistence technology.

## 2. Public contract

```rust
pub trait ContextManifestStore: Send + Sync {
    fn insert_manifest(&self, row: &ManifestRow) -> Result<(), ContextBrokerError>;
    fn insert_item(&self, row: &ItemRow) -> Result<(), ContextBrokerError>;
    fn append_ref_event(&self, manifest_id: &str, item_id: &str,
        event: RefEvent, detail_json: &str) -> Result<i64, ContextBrokerError>;
    fn manifest(&self, manifest_id: &str) -> Result<Option<ManifestRow>, ContextBrokerError>;
    fn items(&self, manifest_id: &str) -> Result<Vec<ItemRow>, ContextBrokerError>;
    fn ref_events(&self, manifest_id: &str) -> Result<Vec<RefEventRow>, ContextBrokerError>;
    fn expanded_tokens(&self, manifest_id: &str) -> Result<u64, ContextBrokerError>;
}
```

`Broker::new` is generic over the store type, with `ManifestStore` as the default type parameter. Existing construction and `store()` usage continue to infer the original SQLite type; a custom implementation can be supplied without changing the assembly algorithm.

## 3. Persistence semantics required of adapters

1. Manifest headers, items and reference events are append-only. Do not overwrite an existing manifest identity.
2. Reads must return a consistent manifest-scoped view in stable order.
3. `expanded_tokens` is derived from persisted `Expanded` events' `granted_tokens`; do not mutate an earlier manifest snapshot.
4. `append_ref_event` returns a store-local sequence identifier; callers must not treat it as a globally portable ID.
5. An adapter should preserve all rows for a manifest or return an error; partial success must not be reported as complete.

## 4. Compatibility and verification

- `ManifestStore` retains its existing public methods and SQLite behavior.
- `Broker` defaults to `ManifestStore`, preserving existing call sites.
- New integration test `crates/context-broker/tests/manifest_store_port.rs` implements the trait with an in-memory store, runs a real `Broker::assemble`, and reads the manifest back through the injected port.
- Existing `assemble_contract` tests continue to verify append-only behavior, budget enforcement, deterministic selection, citations and expand accounting.

## 5. L1 Context contract adapter

`Broker<M>` now implements `knowledge_contracts::context::Context` directly:

- `assemble` accepts a JSON object with `task_id`, `text`, `correlation_id`, `actor`, and optional nullable `trace_id`; it calls the existing typed Broker method and serializes `AssembledContext`.
- `expand` accepts `{ "manifest_id": "...", "item_id": "..." }`, delegates to the existing budgeted L3 expansion, and returns the content reference/body/token projection.
- `budget_report` extracts and validates the `budget_report` object from an assembled context.
- Input and source errors are mapped to the L1 `ContractError`; no rusqlite or internal ContextBrokerError type crosses the trait boundary.

The integration test invokes the Broker through the L1 trait, verifies the assembled task and budget report, and checks malformed expand input is rejected. This proves the trait has a production implementation without changing the SQLite default or the existing typed API.

## 6. Remaining decoupling

This is still not a fully neutral Context SDK. `Candidate`, `ContentRef`, `IntentQuery`, layer/kind enums and source DTOs still come from `context-broker` / `domain`; intent classification, tokenization, scoring, cache, audit and evidence integrations also remain in the Broker crate. The v1 trait uses `serde_json::Value`, so a typed v2 request/response package remains a follow-up. The L1 adapter also intentionally exposes only `assemble`, `expand` and `budget_report`, not the lower-level manifest administration API.
