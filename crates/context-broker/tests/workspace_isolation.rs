//! E10 R3：上下文清单的 workspace 隔离（跨租户读必须被拒）。
//!
//! 判据面（每条都对应一个真实可失败的断言，不是形式覆盖）：
//! 1. 同 workspace 写后自读通过（正向控制，防「全拒」假绿）；
//! 2. 换 workspace 读同一 manifest_id → 报 not found（不泄漏存在性）；
//! 3. 换 workspace 展开同一 item → 被拒；
//! 4. 兼容入口（`assemble`）落 `'default'`，真实 workspace 读不到它；
//! 5. 两个 workspace 各自装配互不干扰，store 层 SQL 过滤生效（直接查表验证
//!    workspace 列写入正确）。

use context_broker::{
    AssembleRequest, Broker, BudgetPolicy, IntentConfig, ManifestStore, WorkspaceId,
};
use database::{DbPath, Pool, PoolConfig};
use std::path::PathBuf;
use std::time::Duration;

fn migrated_pool() -> Pool {
    let pool = Pool::open(PoolConfig {
        path: DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .expect("memory pool");
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    database::migrate(&pool, &dir).expect("migrate");
    pool
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn broker(pool: &Pool) -> Broker {
    Broker::new(
        Vec::new(),
        BudgetPolicy::default_for(8192).expect("budget"),
        IntentConfig::from_dir(&repo_root().join("rulepacks/rip-rules")).expect("intent config"),
        ManifestStore::new(pool.clone()),
        None,
    )
}

fn request(task: &str) -> AssembleRequest {
    AssembleRequest {
        task_id: task.to_string(),
        text: "summarize the project architecture".to_string(),
        correlation_id: format!("corr-{task}"),
        trace_id: None,
        actor: "workspace-isolation-test".to_string(),
    }
}

#[test]
fn same_workspace_round_trip_still_works() {
    let pool = migrated_pool();
    let broker = broker(&pool);
    let ws = WorkspaceId::new("ws-alpha").unwrap();
    let assembled = broker
        .assemble_in(&ws, &request("task-alpha"))
        .expect("assemble in own workspace");
    let view = broker
        .manifest_in(&ws, &assembled.manifest_id)
        .expect("read back in own workspace");
    assert_eq!(view.manifest.workspace_id, "ws-alpha");
    assert!(!view.items.is_empty());
    assert!(view.items.iter().all(|i| i.workspace_id == "ws-alpha"));
}

#[test]
fn cross_workspace_manifest_read_is_rejected() {
    let pool = migrated_pool();
    let broker = broker(&pool);
    let alpha = WorkspaceId::new("ws-alpha").unwrap();
    let beta = WorkspaceId::new("ws-beta").unwrap();
    let assembled = broker
        .assemble_in(&alpha, &request("task-leak"))
        .expect("assemble");

    let err = broker
        .manifest_in(&beta, &assembled.manifest_id)
        .expect_err("cross-workspace read must fail");
    let text = err.to_string();
    assert!(text.contains("not found"), "got: {text}");
    // 不泄漏存在性：错误里不出现真实 workspace 归属。
    assert!(!text.contains("ws-alpha"), "leaked owner: {text}");
}

#[test]
fn cross_workspace_expand_is_rejected() {
    let pool = migrated_pool();
    let broker = broker(&pool);
    let alpha = WorkspaceId::new("ws-alpha").unwrap();
    let beta = WorkspaceId::new("ws-beta").unwrap();
    let assembled = broker
        .assemble_in(&alpha, &request("task-expand"))
        .expect("assemble");
    let item_id = broker
        .manifest_in(&alpha, &assembled.manifest_id)
        .expect("view")
        .items[0]
        .item_id
        .clone();

    let err = broker
        .expand_in(&beta, &assembled.manifest_id, &item_id)
        .expect_err("cross-workspace expand must fail");
    assert!(err.to_string().contains("not found"), "got: {err}");
}

#[test]
fn legacy_entrypoint_lands_in_default_and_is_not_readable_elsewhere() {
    let pool = migrated_pool();
    let broker = broker(&pool);
    let assembled = broker.assemble(&request("task-legacy")).expect("assemble");
    let default_ws = WorkspaceId::legacy_default();
    assert_eq!(
        broker
            .manifest_in(&default_ws, &assembled.manifest_id)
            .expect("default workspace can read its own row")
            .manifest
            .workspace_id,
        "default"
    );
    let alpha = WorkspaceId::new("ws-alpha").unwrap();
    assert!(
        broker.manifest_in(&alpha, &assembled.manifest_id).is_err(),
        "legacy 'default' rows must not be visible to a real workspace"
    );
}

#[test]
fn workspaces_do_not_see_each_other_in_store_layer() {
    let pool = migrated_pool();
    let broker = broker(&pool);
    let alpha = WorkspaceId::new("ws-alpha").unwrap();
    let beta = WorkspaceId::new("ws-beta").unwrap();
    let a = broker.assemble_in(&alpha, &request("task-a")).expect("a");
    let b = broker.assemble_in(&beta, &request("task-b")).expect("b");
    assert_ne!(a.manifest_id, b.manifest_id);

    let store = broker.store();
    let rows_a = store.items("ws-alpha", &a.manifest_id).expect("items a");
    let rows_b = store.items("ws-beta", &a.manifest_id).expect("items b");
    assert!(!rows_a.is_empty());
    assert!(
        rows_b.is_empty(),
        "SQL must filter by workspace, got {} rows",
        rows_b.len()
    );

    // 直接查表核对写入的 workspace 列（不是只看 API 返回值）。
    let db_ws: Vec<String> = pool
        .with_conn(|c| {
            let mut stmt = c.prepare(
                "SELECT DISTINCT workspace_id FROM context_manifest WHERE manifest_id IN (?1, ?2)",
            )?;
            let rows = stmt
                .query_map([&a.manifest_id, &b.manifest_id], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok::<Vec<String>, database::rusqlite::Error>(rows)
        })
        .expect("query workspace column");
    let mut sorted = db_ws.clone();
    sorted.sort();
    assert_eq!(sorted, vec!["ws-alpha".to_string(), "ws-beta".to_string()]);
}
