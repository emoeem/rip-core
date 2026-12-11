//! 中性索引导出：把 domain 私有表的投影交给内核时**只给中性词汇**。
//!
//! 为什么需要它：`search-engine` 原先直接用 SQL 读 `poc` / `k_meta` 两张 domain
//! 私有表（`FROM poc p LEFT JOIN k_meta m ON ...`），并把「表在不在」当成版本探测
//! （`SELECT ... FROM sqlite_master WHERE name='k_meta'`）。这属于 F5 审计里的 C-3：
//! 内核知道了 domain 的私有 schema —— 表改名、加列、拆表都会悄无声息地打断检索，
//! 而且内核无法在不知道 domain 布局的情况下独立测试。
//!
//! 现在反过来：**domain 自己**把「检索需要什么」导成一份中性 JSON，内核只认这份
//! 文件的字段名（`id` / `title` / `evidence_level` / `lifecycle` …），不知道它背后
//! 是 SQLite 的 `poc`+`k_meta`、还是将来的 PG 表、还是一个常量数组。
//!
//! 中性契约（`schema_version = 1`）：
//!
//! ```json
//! {
//!   "schema_version": 1,
//!   "generated_at": "2026-12-05T03:00:00Z",
//!   "source_system": "rtis",
//!   "rows": [
//!     {
//!       "id": 19,
//!       "code": "gateway-openapi",
//!       "title": "Spring Gateway OpenAPI exposure",
//!       "kind": "poc",
//!       "category": "unauthorized",
//!       "cve": "CVE-2025-9999",
//!       "component": "Spring Cloud Gateway",
//!       "versions": "3.1.x",
//!       "severity": "high",
//!       "language": null,
//!       "source": "self",
//!       "source_url": "https://example.org/x",
//!       "tags": "spring,gateway",
//!       "verified": 1,
//!       "updated_at": "2026-12-01T00:00:00Z",
//!       "evidence_level": "K2",
//!       "lifecycle": "Researched"
//!     }
//!   ]
//! }
//! ```
//!
//! 约束：
//! - `rows` 只含**元数据**，不含 `content` / `usage` / `verified_note`（正文不进检索投影，
//!   这是既有安全口径）。
//! - `source = 'nuclei'` 的行不导出（Nuclei 模板走 `document-router` 的另一条通路）。
//! - 缺 `k_meta` 时 `evidence_level` / `lifecycle` 为 `null`，**不报错**——旧库照常导出，
//!   这正是原先那条「先查 sqlite_master 再决定 SELECT」分支想达成的效果，现在由
//!   domain 侧判断，内核不需要知道表存不存在。

use std::path::Path;

use rusqlite::Connection;
use serde_json::{json, Map, Value};

use crate::poc;

/// 中性导出的 schema 版本。内核按它决定能不能读。
pub const EXPORT_SCHEMA_VERSION: i64 = 1;

/// 行投影的字段名（顺序即 JSON 里的键序，便于人读 diff）。
pub const EXPORT_FIELDS: [&str; 17] = [
    "id",
    "code",
    "title",
    "kind",
    "category",
    "cve",
    "component",
    "versions",
    "severity",
    "language",
    "source",
    "source_url",
    "tags",
    "verified",
    "updated_at",
    "evidence_level",
    "lifecycle",
];

/// `k_meta` 是否存在。不存在 = 旧库，证据层字段按 `null` 导出。
fn has_k_meta(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='k_meta')",
        [],
        |row| row.get::<_, bool>(0),
    )
    .unwrap_or(false)
}

/// 导出全部可检索的 POC 元数据（中性词汇，不含正文）。
///
/// 返回的是 `Value`，调用方直接序列化写盘或从 CLI 打印。
pub fn export_index(conn: &Connection) -> Result<Value, String> {
    let sql = if has_k_meta(conn) {
        "SELECT p.id, p.code, p.title, p.kind, p.category, p.cve, p.component, p.versions,
                p.severity, p.language, p.source, p.source_url, p.tags, p.verified, p.updated_at,
                m.evidence_level, m.lifecycle
         FROM poc p LEFT JOIN k_meta m ON m.knowledge_id = p.id
         WHERE lower(COALESCE(p.source, '')) <> 'nuclei'
         ORDER BY p.id"
    } else {
        "SELECT p.id, p.code, p.title, p.kind, p.category, p.cve, p.component, p.versions,
                p.severity, p.language, p.source, p.source_url, p.tags, p.verified, p.updated_at,
                NULL, NULL
         FROM poc p
         WHERE lower(COALESCE(p.source, '')) <> 'nuclei'
         ORDER BY p.id"
    };
    let rows = poc::rows_json(conn, sql)?;

    // 只保留契约字段，防止将来加了列就自动漏进内核（白名单比黑名单稳）。
    let rows: Vec<Value> = rows
        .into_iter()
        .map(|mut row| {
            let mut out = Map::new();
            for field in EXPORT_FIELDS {
                out.insert(field.to_string(), row.remove(field).unwrap_or(Value::Null));
            }
            Value::Object(out)
        })
        .collect();

    Ok(json!({
        "schema_version": EXPORT_SCHEMA_VERSION,
        "generated_at": domain_time_now(),
        "source_system": "rtis",
        "row_count": rows.len(),
        "rows": rows,
    }))
}

fn domain_time_now() -> String {
    // rtis-kit 不带 chrono 之外的依赖；RFC3339 秒级即可（导出文件只用于判断新鲜度）。
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// 导出到文件（原子替换：同目录临时文件 + rename）。
pub fn export_index_to_path(conn: &Connection, path: &Path) -> Result<Value, String> {
    let doc = export_index(conn)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建导出目录失败 {}: {e}", parent.display()))?;
        }
    }
    let text = serde_json::to_string_pretty(&doc).map_err(|e| format!("序列化导出失败: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, format!("{text}\n"))
        .map_err(|e| format!("写导出临时文件失败 {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("替换导出文件失败 {}: {e}", path.display()))?;
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem_db(with_k_meta: bool) -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE poc (id INTEGER PRIMARY KEY, code TEXT NOT NULL, title TEXT NOT NULL,
                kind TEXT, category TEXT, cve TEXT, component TEXT, versions TEXT, severity TEXT,
                language TEXT, source TEXT, source_url TEXT, tags TEXT,
                verified INTEGER DEFAULT 0, updated_at TEXT,
                content TEXT, usage TEXT, verified_note TEXT);
             INSERT INTO poc (id,code,title,kind,category,cve,component,versions,severity,source,tags,verified,updated_at,content)
             VALUES (1,'a','Alpha','poc','rce','CVE-2025-0001','A','1.0','high','self','x,y',1,'2026-01-01','SECRET-BODY'),
                    (2,'b','Beta','poc','sqli',NULL,'B',NULL,'low','nuclei','z',0,'2026-01-02','SECRET-BODY');",
        )
        .unwrap();
        if with_k_meta {
            conn.execute_batch(
                "CREATE TABLE k_meta (knowledge_id INTEGER PRIMARY KEY, evidence_level TEXT,
                    lifecycle TEXT, verification_basis TEXT);
                 INSERT INTO k_meta (knowledge_id, evidence_level, lifecycle) VALUES (1,'K2','Researched');",
            )
            .unwrap();
        }
        conn
    }

    #[test]
    fn export_carries_metadata_and_drops_bodies() {
        let conn = mem_db(true);
        let doc = export_index(&conn).unwrap();
        assert_eq!(doc["schema_version"], json!(EXPORT_SCHEMA_VERSION));
        let rows = doc["rows"].as_array().unwrap();
        // nuclei 源被排除，只剩 1 行
        assert_eq!(rows.len(), 1, "nuclei 源不应进中性导出: {rows:?}");
        let row = &rows[0];
        assert_eq!(row["id"], json!(1));
        assert_eq!(row["title"], json!("Alpha"));
        assert_eq!(row["evidence_level"], json!("K2"));
        assert_eq!(row["lifecycle"], json!("Researched"));
        // 正文绝不外泄
        let text = serde_json::to_string(&doc).unwrap();
        assert!(
            !text.contains("SECRET-BODY"),
            "导出不得包含 POC 正文: {text}"
        );
        // 白名单：契约外字段一个都不出现
        for key in row.as_object().unwrap().keys() {
            assert!(
                EXPORT_FIELDS.contains(&key.as_str()),
                "导出出现契约外字段 {key}"
            );
        }
    }

    #[test]
    fn export_degrades_gracefully_without_k_meta() {
        let conn = mem_db(false);
        let doc = export_index(&conn).unwrap();
        let rows = doc["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["evidence_level"], Value::Null);
        assert_eq!(rows[0]["lifecycle"], Value::Null);
    }

    #[test]
    fn export_to_path_is_atomic_and_leaves_no_tmp() {
        let conn = mem_db(true);
        let dir = std::env::temp_dir().join(format!("rtis-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("index.json");
        let doc = export_index_to_path(&conn, &out).unwrap();
        assert_eq!(doc["row_count"], json!(1));
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.ends_with('\n'), "导出文件应以换行结尾");
        assert!(
            !dir.join("index.json.tmp").exists(),
            "临时文件应已 rename 掉"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
