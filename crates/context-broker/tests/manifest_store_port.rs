//! External adapter proof for the Broker's manifest persistence port.

use std::collections::HashMap;
use std::sync::Mutex;

use context_broker::{
    AssembleRequest, Broker, BudgetPolicy, ContextBrokerError, ContextManifestStore, IntentConfig,
    ItemRow, ManifestRow, RefEvent, RefEventRow,
};
use knowledge_contracts::context::Context as ContextPort;
use serde_json::Value;

#[derive(Default)]
struct MemoryManifestStore {
    manifests: Mutex<HashMap<String, ManifestRow>>,
    items: Mutex<Vec<ItemRow>>,
    events: Mutex<Vec<RefEventRow>>,
    next_id: Mutex<i64>,
}

impl ContextManifestStore for MemoryManifestStore {
    fn insert_manifest(&self, row: &ManifestRow) -> Result<(), ContextBrokerError> {
        let mut manifests = self.manifests.lock().unwrap();
        if manifests.contains_key(&row.manifest_id) {
            return Err(ContextBrokerError::Source {
                source: "memory-manifest-store".into(),
                reason: "duplicate manifest id".into(),
            });
        }
        manifests.insert(row.manifest_id.clone(), row.clone());
        Ok(())
    }

    fn insert_item(&self, row: &ItemRow) -> Result<(), ContextBrokerError> {
        self.items.lock().unwrap().push(row.clone());
        Ok(())
    }

    fn append_ref_event(
        &self,
        _workspace_id: &str,
        manifest_id: &str,
        item_id: &str,
        event: RefEvent,
        detail_json: &str,
    ) -> Result<i64, ContextBrokerError> {
        let mut next = self.next_id.lock().unwrap();
        *next += 1;
        let id = *next;
        self.events.lock().unwrap().push(RefEventRow {
            log_id: id,
            manifest_id: manifest_id.into(),
            item_id: item_id.into(),
            event,
            detail_json: detail_json.into(),
            created_at: "2026-12-10T00:00:00Z".into(),
        });
        Ok(id)
    }

    fn manifest(
        &self,
        _workspace_id: &str,
        manifest_id: &str,
    ) -> Result<Option<ManifestRow>, ContextBrokerError> {
        Ok(self.manifests.lock().unwrap().get(manifest_id).cloned())
    }

    fn items(
        &self,
        _workspace_id: &str,
        manifest_id: &str,
    ) -> Result<Vec<ItemRow>, ContextBrokerError> {
        Ok(self
            .items
            .lock()
            .unwrap()
            .iter()
            .filter(|row| row.manifest_id == manifest_id)
            .cloned()
            .collect())
    }

    fn ref_events(
        &self,
        _workspace_id: &str,
        manifest_id: &str,
    ) -> Result<Vec<RefEventRow>, ContextBrokerError> {
        Ok(self
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|row| row.manifest_id == manifest_id)
            .cloned()
            .collect())
    }

    fn expanded_tokens(
        &self,
        workspace_id: &str,
        manifest_id: &str,
    ) -> Result<u64, ContextBrokerError> {
        let events = self.ref_events(workspace_id, manifest_id)?;
        Ok(events
            .iter()
            .filter(|row| row.event == RefEvent::Expanded)
            .filter_map(|row| serde_json::from_str::<Value>(&row.detail_json).ok())
            .filter_map(|value| value.get("granted_tokens").and_then(Value::as_u64))
            .sum())
    }
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

#[test]
fn broker_can_assemble_and_read_back_through_a_caller_owned_store() {
    let store = MemoryManifestStore::default();
    let broker = Broker::new(
        Vec::new(),
        BudgetPolicy::default_for(8192).expect("valid budget"),
        IntentConfig::from_dir(&repo_root().join("rulepacks/rip-rules")).expect("intent config"),
        store,
        None,
    );

    let assembled = broker
        .assemble(&AssembleRequest {
            task_id: "task-external-store".into(),
            text: "summarize the project architecture".into(),
            correlation_id: "corr-external-store".into(),
            trace_id: None,
            actor: "external-consumer-test".into(),
        })
        .expect("broker should persist through the injected port");

    let manifest = broker
        .manifest(&assembled.manifest_id)
        .expect("manifest read should use the same port");
    assert_eq!(manifest.manifest.task_id, "task-external-store");
    assert_eq!(manifest.manifest.manifest_id, assembled.manifest_id);
    assert_eq!(manifest.items.len(), 1);
    assert_eq!(manifest.items[0].item_id, "catalog:digest");
    assert_eq!(manifest.ref_events.len(), 1);
    assert_eq!(manifest.ref_events[0].event, RefEvent::Assembled);
}

#[test]
fn broker_implements_the_l1_context_contract() {
    let broker = Broker::new(
        Vec::new(),
        BudgetPolicy::default_for(8192).expect("valid budget"),
        IntentConfig::from_dir(&repo_root().join("rulepacks/rip-rules")).expect("intent config"),
        MemoryManifestStore::default(),
        None,
    );
    let assembled = ContextPort::assemble(
        &broker,
        &serde_json::json!({
            "task_id": "task-context-contract",
            "text": "summarize the project architecture",
            "correlation_id": "corr-context-contract",
            "trace_id": null,
            "actor": "context-contract-test"
        }),
    )
    .expect("L1 context contract should delegate to Broker");
    assert_eq!(assembled["task_id"], "task-context-contract");

    let budget = ContextPort::budget_report(&broker, &assembled)
        .expect("budget report should be exposed through the contract");
    assert_eq!(budget["total_tokens"], 8192);
    assert!(ContextPort::expand(&broker, &serde_json::json!({})).is_err());
}
