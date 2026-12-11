//! `KnowledgeStoreV2` conformance 的 SQLite 执行面（B3 收口）。
//!
//! 这个文件存在的意义不是「再测一遍 CRUD」，而是：
//! 1. **证明 SQLite 实现满足同一套契约判据** —— 判据本身住在
//!    `knowledge_contracts::store_conformance`，PG 实现与 SQLite 实现共用一份，
//!    谁改契约就两边一起红，不会出现「PG 改了、SQLite 悄悄漏了」；
//! 2. **证明这套判据有辨别力** —— `bad_store_is_caught` 拿一个故意写坏的存储
//!    （`get`/`list` 忽略 workspace）跑同一份 `run_all`，必须红。没有这条负控，
//!    「全绿」可能只是「判据什么都没查」。

use knowledge_contracts::knowledge_store_v2::{
    Deprecation, KnowledgeCardDraft, KnowledgeCardFilter, KnowledgeCardPatch, KnowledgeCardRecord,
    KnowledgeStoreV2, Page, PageRequest, WorkspaceId,
};
use knowledge_contracts::store_conformance;
use knowledge_orchestrator::SqliteKnowledgeStoreV2;

fn ws(value: &str) -> WorkspaceId {
    WorkspaceId::try_new(value).expect("test workspace id must be valid")
}

#[test]
fn sqlite_store_satisfies_knowledge_store_v2_conformance() {
    let store = SqliteKnowledgeStoreV2::in_memory().expect("in-memory db + migrations");
    // 迁移真跑到位（不是空库上假绿）。
    assert_eq!(
        store.schema_version().expect("PRAGMA user_version"),
        45,
        "in-memory store must carry migration 045"
    );

    let ws_a = ws("conformance-ws-a");
    let ws_b = ws("conformance-ws-b");
    let results = store_conformance::run_all(&store, &ws_a, &ws_b);

    // 判据条数下限：契约面（create/get/update/list/deprecate + 租户 + 分页 +
    // 合并校验）不能被悄悄删减。
    assert!(
        results.len() >= 8,
        "conformance suite shrank to {} cases; it must keep at least 8",
        results.len()
    );

    let failed: Vec<String> = results
        .iter()
        .filter_map(|r| r.outcome.as_ref().err().map(|e| format!("{}: {e}", r.name)))
        .collect();
    assert!(
        failed.is_empty(),
        "SqliteKnowledgeStoreV2 violated {} conformance case(s):\n{}",
        failed.len(),
        failed.join("\n")
    );
}

/// 变异负控：一个 `get`/`list`/`update`/`deprecate` 全都无视入参 workspace、
/// 一律路由到固定 workspace 的实现。它「功能齐全」但租户边界是假的，判据必须抓。
struct BadStore {
    inner: SqliteKnowledgeStoreV2,
    pinned: WorkspaceId,
}

impl BadStore {
    fn new(inner: SqliteKnowledgeStoreV2, pinned: WorkspaceId) -> Self {
        Self { inner, pinned }
    }
}

impl KnowledgeStoreV2 for BadStore {
    fn create(
        &self,
        _workspace: &WorkspaceId,
        draft: KnowledgeCardDraft,
    ) -> Result<KnowledgeCardRecord, knowledge_contracts::ContractError> {
        self.inner.create(&self.pinned, draft)
    }

    fn get(
        &self,
        _workspace: &WorkspaceId,
        id: &domain::kcard::KnowledgeCardId,
    ) -> Result<KnowledgeCardRecord, knowledge_contracts::ContractError> {
        // 缺陷：忽略调用方 workspace —— 跨租户读得到别人的卡。
        self.inner.get(&self.pinned, id)
    }

    fn update(
        &self,
        _workspace: &WorkspaceId,
        id: &domain::kcard::KnowledgeCardId,
        patch: KnowledgeCardPatch,
    ) -> Result<KnowledgeCardRecord, knowledge_contracts::ContractError> {
        self.inner.update(&self.pinned, id, patch)
    }

    fn list(
        &self,
        _workspace: &WorkspaceId,
        filter: &KnowledgeCardFilter,
        page: PageRequest,
    ) -> Result<Page<KnowledgeCardRecord>, knowledge_contracts::ContractError> {
        self.inner.list(&self.pinned, filter, page)
    }

    fn deprecate(
        &self,
        _workspace: &WorkspaceId,
        id: &domain::kcard::KnowledgeCardId,
        audit: &Deprecation,
    ) -> Result<KnowledgeCardRecord, knowledge_contracts::ContractError> {
        self.inner.deprecate(&self.pinned, id, audit)
    }
}

#[test]
fn bad_store_is_caught() {
    let inner = SqliteKnowledgeStoreV2::in_memory().expect("in-memory db + migrations");
    let bad = BadStore::new(inner, ws("conformance-ws-a"));

    let ws_a = ws("conformance-ws-a");
    let ws_b = ws("conformance-ws-b");
    let results = store_conformance::run_all(&bad, &ws_a, &ws_b);

    let failed: Vec<&str> = results
        .iter()
        .filter(|r| r.outcome.is_err())
        .map(|r| r.name)
        .collect();
    assert!(
        !failed.is_empty(),
        "conformance suite passed a store that ignores the workspace boundary — \
         the cases have no discriminating power"
    );
    // 明确点名：跨租户读这条必须红（其余可能连带红，不做过度约束）。
    assert!(
        failed.contains(&"case_cross_workspace_get_is_not_found"),
        "cross-workspace get case did not fire on a workspace-ignoring store; failed: {failed:?}"
    );
}
