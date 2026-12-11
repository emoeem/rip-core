//! 中性 POC 索引导出文件的读取侧。
//!
//! 对端（domain / `rtis-kit`）用 `rt poc export-index` 产出这份文件；本模块是内核
//! 唯一被允许知道它形状的地方。
//!
//! 为什么不再直接读 RTIS 库：原实现里 `search-engine` 自己拿 SQL 查 `poc` 与
//! `k_meta`，还先查 `sqlite_master` 判断 `k_meta` 在不在——这等于内核掌握了 domain
//! 的私有 schema。表改名/拆表/换存储都会静默打断检索（编译期毫无提示），而内核也
//! 无法在不知道 domain 布局的前提下写测试（F5 审计 C-3）。
//!
//! 现在内核只知道解这一个 JSON。它不知道背后是 SQLite 还是 PG，也不知道 `k_meta`
//! 是否存在——**存在性判断已下沉到导出侧**（`rtis-kit::export::has_k_meta`）。
//!
//! 契约（`schema_version = 1`）：
//!
//! ```json
//! { "schema_version": 1, "generated_at": "...", "source_system": "rtis",
//!   "row_count": 1, "rows": [ { "id": 19, "code": "...", "title": "...",
//!   "kind": "poc", "category": "unauthorized", "cve": "CVE-2025-9999",
//!   "component": "...", "versions": "3.1.x", "severity": "high",
//!   "language": null, "source": "self", "source_url": "https://...",
//!   "tags": "a,b", "verified": 1, "updated_at": "...",
//!   "evidence_level": "K2", "lifecycle": "Researched" } ] }
//! ```
//!
//! 严格性取舍：
//! - `schema_version` 不匹配 → 直接失败（宁可整库重建报错，也不要读进半个索引）。
//! - 缺 `rows` 或不是数组 → 失败。
//! - 单行缺 `id` / `code` / `title` → 失败（这三项是身份，缺了 CID 会崩）。
//! - 其余字段缺失一律按 `None`，**不报错**——它们的缺失有业务含义（没证据分级就
//!   是没分级），报错会让一次 domain 侧的加字段变成内核的停机。

use std::path::Path;

use serde_json::Value;

use crate::error::SearchError;

/// 支持的中性导出版本。与 `rtis-kit::export::EXPORT_SCHEMA_VERSION` 必须同值
/// （两处各自独立定义，改一处就有一侧报错 —— 这是故意的，防单边漂移）。
pub const NEUTRAL_EXPORT_SCHEMA_VERSION: i64 = 1;

/// 一条中性 POC 行。字段名与导出侧 `EXPORT_FIELDS` 一一对应。
#[derive(Debug, Clone, Default)]
pub struct NeutralPoc {
    /// POC 的稳定整数标识（overlay 用它做锚）。
    pub id: i64,
    /// 稳定短码，人读用；overlay 里也带，用于校验两侧同一快照。
    pub code: String,
    /// 标题。检索命中的 name 就是它。
    pub title: String,
    /// 条目类型（`poc` / `technique` …）。
    pub kind: Option<String>,
    /// 攻击类别（rce / sqli / unauthorized …）。
    pub category: Option<String>,
    /// CVE 编号（可能为空或逗号分隔多值）。
    pub cve: Option<String>,
    /// 受影响组件名。
    pub component: Option<String>,
    /// 受影响版本描述（自由文本）。
    pub versions: Option<String>,
    /// 严重级（domain 侧口径，内核不改写）。
    pub severity: Option<String>,
    /// 实现语言。
    pub language: Option<String>,
    /// 来源系统（`self` / `nuclei` …）。导出侧已排除 nuclei。
    pub source: Option<String>,
    /// 参考链接（http/https 才算数，其余由内核按缺证据处理）。
    pub source_url: Option<String>,
    /// 标签，逗号分隔。
    pub tags: Option<String>,
    /// 1 = 旧库遗留的「已验证」声明。**仅为历史字段**，不代表当前证据等级。
    pub verified: i64,
    /// 上次更新时间的字符串快照（不解析，只透传为 source_version）。
    pub updated_at: Option<String>,
    /// 证据等级（K0–K4）。缺 `k_meta` 的旧库为 `None`。
    pub evidence_level: Option<String>,
    /// 知识生命周期（Researched / Verified …）。缺 `k_meta` 的旧库为 `None`。
    pub lifecycle: Option<String>,
}

/// 一份完整的中性导出。
#[derive(Debug, Clone, Default)]
pub struct NeutralExport {
    /// 导出生成时间（RFC3339，秒级）。用于判断导出是否比索引新。
    pub generated_at: Option<String>,
    /// 行数（来自 `rows.len()`，不信任文件里自报的 `row_count`）。
    pub row_count: usize,
    /// 全部行。
    pub rows: Vec<NeutralPoc>,
}

fn opt_string(row: &Value, key: &str) -> Option<String> {
    row.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn req_string(row: &Value, key: &str, id: i64) -> Result<String, SearchError> {
    opt_string(row, key).ok_or_else(|| {
        SearchError::IndexNotReady(format!("neutral export row {id} 缺少必填字段 `{key}`"))
    })
}

/// 解析中性导出的 JSON 文本。
pub fn parse_export(raw: &str, origin: &Path) -> Result<NeutralExport, SearchError> {
    let doc: Value = serde_json::from_str(raw).map_err(|e| {
        SearchError::IndexNotReady(format!("中性导出不是合法 JSON {}: {e}", origin.display()))
    })?;
    let version = doc.get("schema_version").and_then(Value::as_i64);
    if version != Some(NEUTRAL_EXPORT_SCHEMA_VERSION) {
        return Err(SearchError::IndexNotReady(format!(
            "中性导出 {} 的 schema_version={version:?}，本内核只认 {NEUTRAL_EXPORT_SCHEMA_VERSION}（需重新导出）",
            origin.display()
        )));
    }
    let rows = doc.get("rows").and_then(Value::as_array).ok_or_else(|| {
        SearchError::IndexNotReady(format!(
            "中性导出 {} 的 `rows` 必须是数组",
            origin.display()
        ))
    })?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let id = row.get("id").and_then(Value::as_i64).ok_or_else(|| {
            SearchError::IndexNotReady(format!(
                "中性导出 {} 存在没有整数 `id` 的行",
                origin.display()
            ))
        })?;
        out.push(NeutralPoc {
            id,
            code: req_string(row, "code", id)?,
            title: req_string(row, "title", id)?,
            kind: opt_string(row, "kind"),
            category: opt_string(row, "category"),
            cve: opt_string(row, "cve"),
            component: opt_string(row, "component"),
            versions: opt_string(row, "versions"),
            severity: opt_string(row, "severity"),
            language: opt_string(row, "language"),
            source: opt_string(row, "source"),
            source_url: opt_string(row, "source_url"),
            tags: opt_string(row, "tags"),
            verified: row.get("verified").and_then(Value::as_i64).unwrap_or(0),
            updated_at: opt_string(row, "updated_at"),
            evidence_level: opt_string(row, "evidence_level"),
            lifecycle: opt_string(row, "lifecycle"),
        });
    }
    Ok(NeutralExport {
        generated_at: opt_string(&doc, "generated_at"),
        row_count: rows.len(),
        rows: out,
    })
}

/// 从路径读并解析。
pub fn load_export(path: &Path) -> Result<NeutralExport, SearchError> {
    let raw = std::fs::read_to_string(path).map_err(|e| {
        SearchError::IndexNotReady(format!("读不到中性导出 {}: {e}", path.display()))
    })?;
    parse_export(&raw, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(version: i64) -> String {
        serde_json::json!({
            "schema_version": version,
            "generated_at": "2026-12-05T03:00:00Z",
            "source_system": "rtis",
            "row_count": 2,
            "rows": [
                {"id": 1, "code": "a", "title": "Alpha", "kind": "poc", "category": "rce",
                 "cve": "CVE-2025-0001", "component": "A", "versions": "1.0", "severity": "high",
                 "language": null, "source": "self", "source_url": "https://example.org/a",
                 "tags": "x,y", "verified": 1, "updated_at": "2026-01-01",
                 "evidence_level": "K2", "lifecycle": "Researched"},
                {"id": 2, "code": "b", "title": "Beta"}
            ]
        })
        .to_string()
    }

    #[test]
    fn parses_rows_and_tolerates_missing_optional_fields() {
        let doc = parse_export(&sample(1), Path::new("mem.json")).unwrap();
        assert_eq!(doc.row_count, 2);
        assert_eq!(doc.rows[0].id, 1);
        assert_eq!(doc.rows[0].evidence_level.as_deref(), Some("K2"));
        assert_eq!(doc.rows[0].verified, 1);
        // 第二行只有身份三件套，其余全 None，不报错
        assert_eq!(doc.rows[1].id, 2);
        assert_eq!(doc.rows[1].kind, None);
        assert_eq!(doc.rows[1].verified, 0);
    }

    #[test]
    fn rejects_unknown_schema_version() {
        let err = parse_export(&sample(2), Path::new("mem.json")).unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("schema_version"), "错误串应点名版本: {msg}");
    }

    #[test]
    fn rejects_row_without_identity() {
        let raw = serde_json::json!({
            "schema_version": 1,
            "rows": [{"id": 7, "code": "c"}]
        })
        .to_string();
        let err = parse_export(&raw, Path::new("mem.json")).unwrap_err();
        assert!(
            format!("{err}").contains("title"),
            "缺 title 应被点名: {err}"
        );
    }

    #[test]
    fn rejects_non_array_rows() {
        let raw = serde_json::json!({"schema_version": 1, "rows": {}}).to_string();
        assert!(parse_export(&raw, Path::new("mem.json")).is_err());
    }

    #[test]
    fn loads_from_disk() {
        let dir = std::env::temp_dir().join(format!("neutral-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rtis-index.json");
        std::fs::write(&path, sample(1)).unwrap();
        let doc = load_export(&path).unwrap();
        assert_eq!(doc.rows.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
