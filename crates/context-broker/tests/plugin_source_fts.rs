//! R8：`PluginSource::approved_entries` 的 FTS5 预筛（044 迁移）。
//!
//! 目标是证明三件事：
//! 1. 有 FTS 索引时，长词（≥3 字符）走索引，命中集与 instr 口径**一致**
//!    （不能丢召回，也不能多召回）；
//! 2. 短词（<3 字符，trigram 建不出项）逐词回退 instr —— 老库实测
//!    `"端口"` MATCH 0 行而 instr 命中 10 行，回退缺失就是静默丢召回；
//! 3. 索引表不存在时（未迁移 044 的老库）整条查询回退 instr，行为与 R8
//!    首版一致。
//!
//! 044 迁移里的触发器也在这里验：插入/审核更新后立刻可检索。

use context_broker::{ContextSource, IntentQuery, PluginSource};
use database::{rusqlite, DbPath, Pool, PoolConfig};
use std::time::Duration;

fn memory_pool() -> Pool {
    Pool::open(PoolConfig {
        path: DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .unwrap()
}

/// 建最小数据面（plugin + knowledge_source_entry），再执行真实 044 迁移脚本。
fn seed_pool(pool: &Pool, with_fts: bool) {
    pool.with_conn(|c| -> rusqlite::Result<()> {
        c.execute_batch(
            r#"
            CREATE TABLE plugin (
                plugin_id TEXT NOT NULL, version TEXT NOT NULL,
                is_active INTEGER NOT NULL DEFAULT 1,
                state TEXT NOT NULL DEFAULT 'ENABLED',
                source_uninstalled INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE knowledge_source_entry (
                entry_id INTEGER PRIMARY KEY AUTOINCREMENT,
                plugin_id TEXT NOT NULL, plugin_version TEXT NOT NULL,
                corpus_id TEXT NOT NULL DEFAULT 'c',
                entry_kind TEXT NOT NULL,
                item_key TEXT NOT NULL, title TEXT NOT NULL,
                description TEXT, body TEXT NOT NULL DEFAULT '',
                body_bytes INTEGER NOT NULL DEFAULT 0,
                content_sha256 TEXT NOT NULL DEFAULT 'h',
                metadata_sha256 TEXT NOT NULL DEFAULT 'm',
                category_path_json TEXT NOT NULL DEFAULT '[]',
                canonical_url TEXT, source_type TEXT NOT NULL DEFAULT '',
                source_url TEXT NOT NULL DEFAULT '', source_path TEXT NOT NULL DEFAULT '',
                source_commit TEXT, license_status TEXT NOT NULL DEFAULT 'UNKNOWN',
                rights_policy TEXT NOT NULL DEFAULT 'catalog_only',
                review_status TEXT NOT NULL DEFAULT 'DISCOVERED',
                risk_flags_json TEXT NOT NULL DEFAULT '[]',
                source_location_json TEXT NOT NULL DEFAULT '{}',
                meta_json TEXT, filtered_note TEXT,
                first_seen_at TEXT NOT NULL DEFAULT 'now',
                last_seen_at TEXT NOT NULL DEFAULT 'now',
                upstream_missing INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE schema_version (
                version INTEGER PRIMARY KEY, name TEXT, description TEXT,
                applied_at TEXT, applied_by TEXT
            );
            INSERT INTO plugin(plugin_id, version) VALUES ('knowledge.x', '1.0.0');
            "#,
        )?;
        if with_fts {
            let sql = std::fs::read_to_string(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../migrations/044_knowledge_source_fts.sql"
            ))
            .expect("044 migration on disk");
            c.execute_batch(&sql)?;
        }
        Ok(())
    })
    .unwrap();
}

fn insert_entry(pool: &Pool, key: &str, title: &str, body: &str, status: &str) {
    pool.with_conn(|c| -> rusqlite::Result<()> {
        c.execute(
            "INSERT INTO knowledge_source_entry
             (plugin_id, plugin_version, entry_kind, item_key, title, description, body, review_status)
             VALUES ('knowledge.x','1.0.0','catalog_entry',?1,?2,NULL,?3,?4)",
            rusqlite::params![key, title, body, status],
        )?;
        Ok(())
    })
    .unwrap();
}

fn intent(text: &str) -> IntentQuery {
    IntentQuery {
        text_normalized: text.to_string(),
        families: Vec::new(),
        knowledge_intents: Vec::new(),
        target_slots: Vec::new(),
        task_verbs: Vec::new(),
        constraints: Vec::new(),
        confidence: 0.0,
    }
}

fn keys(source: &PluginSource, text: &str) -> Vec<String> {
    let mut out: Vec<String> = source
        .candidates(&intent(text), 100)
        .expect("candidates")
        .into_iter()
        .map(|c| c.item_id)
        .collect();
    out.sort();
    out
}

const ENTRIES: &[(&str, &str, &str)] = &[
    (
        "a",
        "Apache Struts RCE",
        "remote code execution in apache struts 2",
    ),
    (
        "b",
        "Kingdee EAS SQL injection",
        "金蝶 EAS 系统 sql injection 漏洞，端口 8888",
    ),
    (
        "c",
        "数据泄露事件",
        "某平台用户数据泄露，涉及 sql injection 与端口暴露",
    ),
    ("d", "Unrelated record", "nothing to see here"),
];

#[test]
fn fts_prefilter_matches_instr_recall() {
    let with_fts = memory_pool();
    seed_pool(&with_fts, true);
    let without = memory_pool();
    seed_pool(&without, false);

    for (key, title, body) in ENTRIES {
        insert_entry(&with_fts, key, title, body, "APPROVED");
        insert_entry(&without, key, title, body, "APPROVED");
    }
    let a = PluginSource::new(with_fts, "knowledge.x");
    let b = PluginSource::new(without, "knowledge.x");

    for q in [
        "apache struts rce",
        "apache struts",
        "kingdee",
        "sql injection",
        "数据泄露",
        // 短词：trigram 建不出项，必须逐词回退 instr
        "端口",
        "a",
        "zzz-nothing",
    ] {
        let fts = keys(&a, q);
        let instr = keys(&b, q);
        assert_eq!(
            fts, instr,
            "query {q:?}: FTS path must match the instr path exactly"
        );
    }
}

#[test]
fn short_terms_fall_back_to_instr_while_long_terms_use_fts() {
    // 混合查询：「端口」2 字符走 instr，「kingdee」6 字符走 FTS。两者是 OR
    // 关系，所以 b（只有 kingdee）必须出现在结果里，仅含「端口」的 c 也在。
    let pool = memory_pool();
    seed_pool(&pool, true);
    for (key, title, body) in ENTRIES {
        insert_entry(&pool, key, title, body, "APPROVED");
    }
    let source = PluginSource::new(pool, "knowledge.x");
    // 短词单独查：「泄露」是 2 个 Han 字，trigram 建不出索引项（实测 FTS5
    // trigram 对 2 字符 MATCH 返回 0 行），必须由 instr 回退捞到。用「泄露」
    // 而不是「端口」是因为后者经 CJK_BRIDGE 扩成 recon/scan/端口 三词，
    // 相关性门槛要求命中两词，单含「端口」的行本来就该被 Rust 侧挡掉 ——
    // 那是打分口径，不是召回缺失。
    let short_only = keys(&source, "泄露");
    assert_eq!(
        short_only.len(),
        1,
        "泄露 must be found via instr: {short_only:?}"
    );
    assert!(short_only[0].ends_with(":c"), "{short_only:?}");
    // 长词走 FTS：b 只有 kingdee，命中 1 条。两路结果必须与 instr-only 老库
    // 完全一致（上面 fts_prefilter_matches_instr_recall 已逐查询比对）。
    let long_only = keys(&source, "kingdee");
    assert_eq!(long_only.len(), 1, "{long_only:?}");
    assert!(long_only[0].ends_with(":b"), "{long_only:?}");
}

#[test]
fn review_gate_and_triggers_apply_immediately() {
    let pool = memory_pool();
    seed_pool(&pool, true);
    insert_entry(&pool, "p", "Apache Struts RCE", "body", "APPROVED");
    insert_entry(&pool, "q", "Kingdee EAS", "body", "DISCOVERED");
    let source = PluginSource::new(pool.clone(), "knowledge.x");

    assert_eq!(keys(&source, "apache struts").len(), 1);
    // DISCOVERED 不可见（内容闸），即便 FTS 索引里已有该行。
    assert!(keys(&source, "kingdee").is_empty());

    // 审核通过 → 看到。UPDATE 触发器必须把旧行从索引里换掉，否则这里可能
    // 仍查不到（索引只建在 INSERT 时）。
    pool.with_conn(|c| -> rusqlite::Result<()> {
        c.execute(
            "UPDATE knowledge_source_entry SET review_status='APPROVED' WHERE item_key='q'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(keys(&source, "kingdee").len(), 1);
}
