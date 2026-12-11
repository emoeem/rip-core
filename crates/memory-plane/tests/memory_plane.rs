//! P1 验收：分层记忆平面 8 条实断言（真内存 SQLite + 真迁移）。

use database::rusqlite::params;
use database::{migrate, DbPath, Pool, PoolConfig};
use memory_plane::{
    DocumentsSource, Importance, MemoryCandidate, MemoryQuery, MemorySource, RuntimeMemory,
    SpaceSource, WorkspaceId,
};
use std::path::Path;
use std::time::Duration;

/// 新内存库 + 执行 `migrations/` 全链（含 039）。
fn test_pool() -> Pool {
    let pool = Pool::open(PoolConfig {
        path: DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .expect("open memory pool");
    let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../migrations"));
    let applied = migrate(&pool, dir).expect("run migrations");
    assert!(
        applied.iter().any(|m| m.version == 39),
        "039_memory_plane.sql 必须在全新内存库上被执行"
    );
    pool
}

fn ws(raw: &str) -> WorkspaceId {
    WorkspaceId::new(raw).expect("valid workspace id")
}

fn seed_runtime(source: &RuntimeMemory, ws: &WorkspaceId) {
    for (subject, importance) in [
        ("alpha", Importance::Low),
        ("bravo", Importance::High),
        ("charlie", Importance::Critical),
    ] {
        // 正文必须各不相同（同内容会被幂等写入合并成一条）。
        let body = format!("{subject}:{}", "x".repeat(40 - subject.len() - 1));
        assert_eq!(body.chars().count(), 40, "每条正文固定 40 token");
        let mut candidate = MemoryCandidate::new(subject, body);
        candidate.importance = importance;
        source.write(ws, candidate).expect("runtime write");
    }
}

// a. Runtime 常驻条目在硬上限内全部返回；超限被截断且 truncated=true。
#[test]
fn runtime_resident_respects_hard_cap_and_reports_truncation() {
    let ws = ws("ws-runtime");
    let capped = RuntimeMemory::new("runtime", 80);
    seed_runtime(&capped, &ws);

    let outcome = capped
        .recall(&ws, &MemoryQuery::new(""), 1000)
        .expect("runtime recall");
    assert_eq!(
        outcome.hits.len(),
        2,
        "硬上限 80 只装得下两条 40-token 条目"
    );
    assert!(outcome.truncated, "预算/硬上限截断必须显式报告");
    assert_eq!(outcome.est_tokens, 80);
    assert_eq!(outcome.hits[0].importance, Importance::Critical);
    assert_eq!(outcome.hits[1].importance, Importance::High);

    let roomy = RuntimeMemory::new("runtime-roomy", 500);
    seed_runtime(&roomy, &ws);
    let all = roomy
        .recall(&ws, &MemoryQuery::new(""), 1000)
        .expect("runtime recall roomy");
    assert_eq!(all.hits.len(), 3, "硬上限内必须全部返回");
    assert!(!all.truncated);
    assert_eq!(all.est_tokens, 120);
}

// b. Documents 的 recall 只给摘要（不含正文），load 才给正文。
#[test]
fn documents_recall_returns_summary_but_not_body() {
    let ws = ws("ws-docs");
    let docs = DocumentsSource::new("documents");
    let doc_id = docs.add(
        &ws,
        "记忆平面设计",
        "内部正文 MARKER-SECRET-9：先检索后读，正文只在 load 时返回。",
    );
    docs.add(&ws, "另一个文档", "无关正文");

    let outcome = docs
        .recall(&ws, &MemoryQuery::new("记忆平面"), 1000)
        .expect("documents recall");
    assert_eq!(outcome.hits.len(), 1, "只有标题命中");
    let hit = &outcome.hits[0];
    assert_eq!(hit.reference.ref_id, doc_id);
    assert!(
        !hit.summary.contains("MARKER-SECRET-9") && !hit.summary.contains("内部正文"),
        "recall 摘要不得泄漏正文，实际 summary = {}",
        hit.summary
    );

    let loaded = docs.load(&ws, &hit.reference).expect("documents load");
    assert!(loaded.body.contains("MARKER-SECRET-9"), "load 必须返回正文");
    assert_eq!(loaded.subject, "记忆平面设计");
}

// c. Space 写入成功后 recall 能查到。
#[test]
fn space_write_is_visible_to_recall() {
    let pool = test_pool();
    let ws = ws("ws-space");
    let space = SpaceSource::new(pool, "orders");
    let receipt = space
        .write(
            &ws,
            MemoryCandidate::new("折扣口径", "折扣按分计算，不做四舍五入"),
        )
        .expect("space write");
    assert!(!receipt.deduped);

    let outcome = space
        .recall(&ws, &MemoryQuery::new("折扣"), 1000)
        .expect("space recall");
    assert_eq!(outcome.hits.len(), 1);
    assert!(!outcome.truncated);
    assert_eq!(outcome.hits[0].reference.ref_id, receipt.entry_id);
    assert_eq!(outcome.hits[0].reference.source_id, space.id());
    assert_eq!(outcome.hits[0].subject, "折扣口径");

    let loaded = space
        .load(&ws, &outcome.hits[0].reference)
        .expect("space load");
    assert!(loaded.body.contains("按分计算"));
}

// d. 同内容二次写 deduped=true 且 memory_entry 行数不变（直接 SQL count）。
#[test]
fn space_duplicate_write_is_idempotent() {
    let pool = test_pool();
    let ws = ws("ws-dedup");
    let space = SpaceSource::new(pool.clone(), "dedup");
    let candidate = || MemoryCandidate::new("统一口径", "同一条正文，重复写入不应新增行");

    let first = space.write(&ws, candidate()).expect("first write");
    let second = space.write(&ws, candidate()).expect("second write");

    assert!(!first.deduped);
    assert!(second.deduped, "同内容二次写必须 deduped");
    assert_eq!(second.entry_id, first.entry_id);
    assert_eq!(second.revision_id, first.revision_id);

    let space_id = space.space_id_for(&ws);
    let entry_count: i64 = pool
        .with_conn(|conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM memory_entry WHERE space_id = ?1",
                params![space_id],
                |row| row.get(0),
            )
        })
        .expect("count entries");
    let revision_count: i64 = pool
        .with_conn(|conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM memory_revision WHERE workspace_id = ?1",
                params![ws.as_str()],
                |row| row.get(0),
            )
        })
        .expect("count revisions");
    assert_eq!(entry_count, 1, "幂等写入不得新增 memory_entry 行");
    assert_eq!(revision_count, 1, "幂等写入不得新增 revision");
}

// e. 同 subject 不同内容 → 两条独立 entry（不合并）。
#[test]
fn same_subject_different_content_keeps_two_entries() {
    let pool = test_pool();
    let ws = ws("ws-subject");
    let space = SpaceSource::new(pool.clone(), "versions");
    let first = space
        .write(&ws, MemoryCandidate::new("同一主题", "版本 A 的正文"))
        .expect("write A");
    let second = space
        .write(&ws, MemoryCandidate::new("同一主题", "版本 B 的正文"))
        .expect("write B");

    assert!(!first.deduped && !second.deduped);
    assert_ne!(
        first.entry_id, second.entry_id,
        "同 subject 不同内容不得合并"
    );

    let space_id = space.space_id_for(&ws);
    let count: i64 = pool
        .with_conn(|conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM memory_entry WHERE space_id = ?1 AND subject = '同一主题'",
                params![space_id],
                |row| row.get(0),
            )
        })
        .expect("count by subject");
    assert_eq!(count, 2);
}

// f. revision 全量可回读且顺序稳定（连续写两次不同内容 → 空间级 history 长度 2）。
#[test]
fn revisions_are_append_only_and_stably_ordered() {
    let pool = test_pool();
    let ws = ws("ws-revisions");
    let space = SpaceSource::new(pool, "history");
    let first = space
        .write(&ws, MemoryCandidate::new("主题", "第一条正文"))
        .expect("write 1");
    let second = space
        .write(&ws, MemoryCandidate::new("主题", "第二条正文"))
        .expect("write 2");

    let entry_revisions = space
        .revisions(&ws, &first.entry_id)
        .expect("entry revisions");
    assert_eq!(entry_revisions.len(), 1);
    assert_eq!(entry_revisions[0].body, "第一条正文");

    let space_revisions = space
        .revisions(&ws, &space.space_id_for(&ws))
        .expect("space revisions");
    assert_eq!(space_revisions.len(), 2, "两次不同内容写入 = 两条 revision");
    assert!(space_revisions[0].revision_id < space_revisions[1].revision_id);
    assert_eq!(space_revisions[0].body, "第一条正文");
    assert_eq!(space_revisions[1].body, "第二条正文");
    assert_eq!(space_revisions[0].entry_id, first.entry_id);
    assert_eq!(space_revisions[1].entry_id, second.entry_id);
}

// g. 跨 workspace：ws-A 写的 entry 用 ws-B recall 查不到（负向）。
#[test]
fn cross_workspace_entries_are_invisible() {
    let pool = test_pool();
    let ws_a = ws("ws-a");
    let ws_b = ws("ws-b");
    let space = SpaceSource::new(pool, "shared-name");
    let receipt = space
        .write(&ws_a, MemoryCandidate::new("机密", "只属于 ws-a 的正文"))
        .expect("write in ws-a");
    assert_ne!(space.space_id_for(&ws_a), space.space_id_for(&ws_b));

    let outcome = space
        .recall(&ws_b, &MemoryQuery::new("机密"), 1000)
        .expect("recall in ws-b");
    assert!(outcome.hits.is_empty(), "ws-b 不得看到 ws-a 的条目");

    let reference = memory_plane::MemoryRef {
        source_id: space.id().to_string(),
        ref_id: receipt.entry_id.clone(),
        tier: memory_plane::MemoryTier::Space,
    };
    assert!(
        space.load(&ws_b, &reference).is_err(),
        "跨 ws load 必须失败"
    );
    assert!(
        space
            .revisions(&ws_b, &receipt.entry_id)
            .expect("revisions")
            .is_empty(),
        "跨 ws 不得读到 revision"
    );
}

// h. 空 workspace 字符串被拒（类型构造层）。
#[test]
fn workspace_id_rejects_empty_blank_and_oversized() {
    assert!(WorkspaceId::new("").is_err(), "空串必须被拒");
    assert!(WorkspaceId::new("   \t\n").is_err(), "纯空白必须被拒");
    assert!(
        WorkspaceId::new(&"a".repeat(WorkspaceId::MAX_LEN + 1)).is_err(),
        "超过 128 字节必须被拒"
    );
    let ok = WorkspaceId::new("  ws-trim  ").expect("合法 workspace");
    assert_eq!(ok.as_str(), "ws-trim", "首尾空白必须被 trim");
    assert!(ok.owns("ws-trim"));
    assert!(!ok.owns("ws-other"));
}
