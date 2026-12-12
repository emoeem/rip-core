//! Knowledge 插件摄取管道（PLUGIN-CONTRACT §2 原则 2 第一红线 + §3.2；
//! ROADMAP P6-5 + P6-9/SK-1 通用化，裁决 docs/phase6/SK1-INGEST-ADR.md）。
//!
//! 红线语义落进代码：
//! - 权限闸：Manifest `permissions.data_access` 必须为
//!   [`INGEST_PERMISSION_REQUIRED`]（ingest_via_api），其余取值（read_only/
//!   none/缺省）一律拒绝，插件不得直写主库表，知识入主库只能经本管道；
//! - 溯源三元组：每行携带 plugin_id + plugin_version + corpus_id
//!   （RTIS 三类 → knowledge_ingest 表，010 迁移；SK-1 三类与 Nuclei 专用
//!   nuclei_template → knowledge_source_entry 表，011/032 迁移；卸载插件不删已入主库知识）；
//! - 幂等：knowledge_ingest 用 UNIQUE(plugin_id, plugin_version,
//!   content_kind, content_sha256) + INSERT OR IGNORE（M6 ETL Replay 口径）；
//!   knowledge_source_entry 用 UNIQUE(plugin_id, plugin_version, entry_kind,
//!   item_key) + INSERT OR IGNORE，键同内容变的行 skipped 并计入
//!   [`IngestReport::changed`]（不覆盖历史行，Evidence 可复核，ADR 第四节）；
//! - dry-run：[`IngestOptions::dry_run`] 以 SAVEPOINT 包裹写步后 ROLLBACK，
//!   报告计数与实跑完全同构，零落盘（P6-9 验收「三类新内容完成 dry-run」）。
//!
//! per-kind parser 注册表（P6-9 第 3/4 步）：
//! - RTIS 三类（poc/skill_md/method_case）：原逻辑逐行保留（knowledge.db
//!   mode=ro 只读、skills/*.md、pocs/ 递归），写 knowledge_ingest；
//! - SK-1 三类（catalog_entry/document_markdown/skill_candidate）：解析器为
//!   [`crate::knowledge_parse`] 纯文本实现（不执行 Markdown/HTML 任何代码、不访问链接，
//!   scheme 白名单 http/https）；Nuclei nuclei_template 使用 nuclei_yaml 专用
//!   解析器保留 YAML 原文并投影结构化字段。四类均写入 knowledge_source_entry，
//!   初始 review_status = DISCOVERED（检索/上下文面只收 APPROVED，
//!   翻转走 [`crate::knowledge_review`] 受控写面）。
//!
//! RTIS knowledge.db 条数口径（2026-11-11 实查收敛）：poc 表 14717 行，
//! rtis.py 头注「14664 条」为 2026-11-02 陈旧快照，README 的 14717 为当前
//! 实数（详见 docs/phase6/RTIS-REDTEAM-PLUGIN-NOTES.md）。

use std::collections::BTreeMap;
use std::path::Path;

const NUCLEI_TEMPLATE_SOURCE_ROOT: &str = "/usr/share/nuclei-templates";
const MAX_NUCLEI_TEMPLATE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_CISA_KEV_BYTES: u64 = 16 * 1024 * 1024;
/// CVE List V5 合并包（builder 按年份窗口合并；1 GiB 硬帽，2025+2026
/// 双年窗口实测 587 MiB）。
const MAX_CVE_V5_BYTES: u64 = 1024 * 1024 * 1024;
/// ATT&CK STIX bundle（enterprise-attack.json 全量；256 MiB 硬帽）。
const MAX_ATTACK_STIX_BYTES: u64 = 256 * 1024 * 1024;

// F2 data-ownership contract: the source-ingestion module owns the canonical
// SQL statements for its two SQLite tables. The SQLite adapter executes these
// statements inside its transaction / SAVEPOINT boundary.
pub(super) const SQL_RECONCILE_NUCLEI_SOURCE_SNAPSHOT: &str = r#"UPDATE knowledge_source_entry
    SET upstream_missing = CASE
        WHEN item_key IN (SELECT value FROM json_each(?4)) THEN 0 ELSE 1 END
    WHERE plugin_id = ?1 AND entry_kind = 'nuclei_template'
      AND source_url = ?2 AND source_path = ?3"#;

pub(super) const SQL_INSERT_KNOWLEDGE_INGEST: &str = r#"INSERT OR IGNORE INTO knowledge_ingest (plugin_id, plugin_version, corpus_id,
    content_kind, title, source_path, source_pk, body, body_bytes,
    content_sha256, meta_json, ingested_at)
 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)"#;

pub(super) const SQL_INSERT_KNOWLEDGE_SOURCE_ENTRY: &str = r#"INSERT OR IGNORE INTO knowledge_source_entry (plugin_id, plugin_version, corpus_id,
    entry_kind, item_key, title, description, body, body_bytes,
    content_sha256, metadata_sha256, category_path_json, canonical_url,
    source_type, source_url, source_path, source_commit, license_status,
    rights_policy, review_status, risk_flags_json, source_location_json,
    meta_json, first_seen_at, last_seen_at, upstream_missing)
 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,0)"#;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::knowledge_parse as kp;
use crate::RuntimeError;
use database::Pool;
use domain::knowledge::ReviewStatus;
use domain::time::now_iso;
use plugin_registry::hash::sha256_hex;

/// 摄取权限闸要求的唯一合法取值（PLUGIN-CONTRACT §2 原则 2）。
pub const INGEST_PERMISSION_REQUIRED: &str = "ingest_via_api";

/// 七类语料词表（v1.json capability content_kinds；010 三类 + SK-1 三类 + Nuclei 一类）。
pub const CONTENT_KINDS: [&str; 7] = [
    "poc",
    "skill_md",
    "method_case",
    "catalog_entry",
    "document_markdown",
    "skill_candidate",
    "nuclei_template",
];

/// RTIS 既有三类（knowledge_ingest 权威落点，010；本管道对这三类的解析与
/// 写面行为与 P6-5 逐字节一致，计数零回归）。
pub const RTIS_CONTENT_KINDS: [&str; 3] = ["poc", "skill_md", "method_case"];

/// 扩展四类（SK-1 三类 + Nuclei；knowledge_source_entry 权威落点，011/032）。
pub const EXTENDED_CONTENT_KINDS: [&str; 4] = [
    "catalog_entry",
    "document_markdown",
    "skill_candidate",
    "nuclei_template",
];

/// parser 注册表键与内容类型的配对（validate rule 3 同款，双处防御）。
pub const KIND_PARSER: [(&str, &str); 8] = [
    ("catalog_entry", "markdown_links"),
    ("catalog_entry", "cisa_kev_json"),
    ("catalog_entry", "pocindex_kev_json"),
    ("catalog_entry", "cvelist_v5_json"),
    ("catalog_entry", "attack_stix_json"),
    ("document_markdown", "markdown_doc"),
    ("skill_candidate", "skill_frontmatter"),
    ("nuclei_template", "nuclei_yaml"),
];

/// license/rights policy 词表（011 rights_policy CHECK 域）。
pub const LICENSE_POLICIES: [&str; 3] = ["catalog_only", "approved_only", "metadata_only"];

/// 语料条目中间形态（RTIS 三类；kind / title / source_pk / body / body_bytes / meta）。
pub type CorpusItem = (String, String, Option<String>, String, usize, Option<Value>);

/// SK-1 每类型摄取声明（provides.kinds.<kind>；validate rule 3 已保证存在）。
#[derive(Debug, Clone)]
pub struct KindConfig {
    /// 包内相对解析入口（单文件或目录）。
    pub source_path: String,
    /// 解析器键（KIND_PARSER 配对值）。
    pub parser: String,
    /// 许可与持久化策略（LICENSE_POLICIES 之一）。
    pub license_policy: String,
    /// 单类型条数硬上限（超限截断并在报告 filtered 显式计数）。
    pub max_entries: Option<u64>,
    /// 来源快照基准 Commit（缺省回落 manifest source.pinned.value）。
    pub source_commit: Option<String>,
}

/// 扩展知识类型共享的溯源列族值（Snapshot 为 ADR 3.1 列族形态）。
#[derive(Debug, Clone)]
pub struct SnapshotCtx {
    /// 来源许可（manifest license 原值）。
    pub license_status: String,
    /// 来源类型（manifest source.type 原值）。
    pub source_type: String,
    /// 来源主页/仓库 URL。
    pub source_url: String,
    /// 快照 Commit（kinds 声明优先，回落 source.pinned.value）。
    pub source_commit: Option<String>,
    /// 上层注入的已解码 STIX bundle（`Some` 时不再本地读盘）。
    pub attack_stix_bundle: Option<StixDecodedBundle>,
}

/// 扩展知识类型条目中间形态（011/032 knowledge_source_entry 行前身）。
#[derive(Debug, Clone)]
pub struct ExtendedItem {
    /// 内容类型（EXTENDED_CONTENT_KINDS 之一）。
    pub kind: String,
    /// 稳定条目键（catalog=规范化 URL；document/skill=包内相对路径）。
    pub item_key: String,
    /// 条目标题。
    pub title: String,
    /// 描述（可空）。
    pub description: Option<String>,
    /// 正文。
    pub body: String,
    /// 分类路径（章节标题路径，自顶向下）。
    pub category_path: Vec<String>,
    /// 规范化 URL（catalog_entry 必有）。
    pub canonical_url: Option<String>,
    /// 源位置 JSON（file/line/anchor）。
    pub source_location: Value,
    /// 其余源侧元数据 JSON。
    pub meta: Option<Value>,
    /// 许可状态（快照列族）。
    pub license_status: String,
    /// 许可与持久化策略（快照列族）。
    pub rights_policy: String,
    /// 来源类型（快照列族）。
    pub source_type: String,
    /// 来源主页/仓库 URL（快照列族）。
    pub source_url: String,
    /// 解析入口（provides.kinds 声明值，快照列族）。
    pub source_path: String,
    /// 快照 Commit。
    pub source_commit: Option<String>,
}

/// 摄取选项（P6-9 dry-run 载体 + ATT&CK STIX 注入面）。
#[derive(Debug, Clone, Default)]
pub struct IngestOptions {
    /// dry-run：完整解析 + 去重判定，写步以 SAVEPOINT 包裹后回滚，零落盘。
    pub dry_run: bool,
    /// ATT&CK STIX bundle 的已解码结果。`Some` 时 `attack_stix_json` 解析器
    /// 不再本地读盘，改用上层（Plugin Orchestrator 经 Tool Engine）钉住
    /// ToolRun 解出的对象面；`None` 时保持本地解析现状（CLI 直跑路径）。
    pub attack_stix_bundle: Option<StixDecodedBundle>,
}

/// 已解码的 STIX bundle（由上层钉住 ToolRun 产出，本层只做解析消费）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StixDecodedBundle {
    /// bundle 源字节的 SHA-256（64 位小写 hex）。
    pub source_sha256: String,
    /// bundle 源字节数。
    pub source_bytes: u64,
    /// 全量 STIX 对象（已按解码 Worker 白名单裁剪）。
    pub objects: Vec<Value>,
    /// 元数据图谱投影白名单对象（不含正文/描述）。
    pub graph_objects: Vec<Value>,
}

/// 摄取报告（机器可读；CLI 与审计 detail 复用）。
#[derive(Debug, Clone, Serialize)]
pub struct IngestReport {
    /// 来源插件 id。
    pub plugin_id: String,
    /// 来源插件版本。
    pub plugin_version: String,
    /// 语料标识。
    pub corpus_id: String,
    /// 各类新插入条数（RTIS 三类与扩展四类合并口径）。
    pub counts: BTreeMap<String, u64>,
    /// 幂等跳过条数（内容不变行）。
    pub skipped: u64,
    /// 新插入正文总字节。
    pub total_bytes: u64,
    /// 各类跳过明细（幂等复核用）。
    pub skipped_by_kind: BTreeMap<String, u64>,
    /// 键同内容变的行数（knowledge_source_entry 专有；不覆盖历史行）。
    #[serde(default)]
    pub changed: u64,
    /// 解析期过滤计数（scheme 拒绝 / 无 scheme / max_entries 截断）。
    #[serde(default)]
    pub filtered: BTreeMap<String, u64>,
    /// 本次是否 dry-run（写步回滚，零落盘）。
    #[serde(default)]
    pub dry_run: bool,
}

/// A fully parsed source batch passed from the ingestion pipeline to a storage adapter.
#[derive(Debug, Clone)]
pub struct IngestBatch {
    /// Source plugin identifier.
    pub plugin_id: String,
    /// Source plugin version.
    pub plugin_version: String,
    /// Declared corpus identifier.
    pub corpus_id: String,
    /// Legacy RTIS corpus rows; retained as a separate compatibility stream.
    pub rtis_items: Vec<CorpusItem>,
    /// Structured SK-1 and Nuclei entries.
    pub extended_items: Vec<ExtendedItem>,
    /// Whether the Nuclei snapshot is complete enough to reconcile removals.
    pub nuclei_snapshot_complete: bool,
    /// Timestamp shared by all rows in this batch.
    pub created_at: String,
}

/// Result returned by a storage adapter after committing or simulating a batch.
#[derive(Debug, Clone, Default)]
pub struct IngestWriteReport {
    /// Inserted entries by content kind.
    pub counts: BTreeMap<String, u64>,
    /// Skipped entries by content kind.
    pub skipped_by_kind: BTreeMap<String, u64>,
    /// Total idempotently skipped entries.
    pub skipped: u64,
    /// Total bytes inserted.
    pub total_bytes: u64,
    /// Existing keys whose content or metadata differs from this snapshot.
    pub changed: u64,
}

/// Persistence boundary for plugin knowledge-source ingestion.
///
/// Implementations must validate source rights and persist the complete batch
/// atomically. When `dry_run` is true, they must return the same counters as a
/// real write while leaving persistent state unchanged.
pub trait KnowledgeSourceStore: Send + Sync {
    /// Validate source licensing/rights before parsing or persistence proceeds.
    fn validate_source_rights(&self, manifest: &Value) -> Result<(), RuntimeError>;

    /// Persist one parsed batch, or simulate it without durable changes.
    fn persist(&self, batch: IngestBatch, dry_run: bool)
        -> Result<IngestWriteReport, RuntimeError>;
}

/// 摄取一个 Knowledge 插件包（knowledge_source capability）到数据面。
pub fn ingest_knowledge_source(
    pool: &Pool,
    manifest: &Value,
    package_dir: &Path,
) -> Result<IngestReport, RuntimeError> {
    ingest_knowledge_source_with_opts(pool, manifest, package_dir, &IngestOptions::default())
}

/// 摄取（带选项；dry-run 走 SAVEPOINT 回滚）。
pub fn ingest_knowledge_source_with_opts(
    pool: &Pool,
    manifest: &Value,
    package_dir: &Path,
    opts: &IngestOptions,
) -> Result<IngestReport, RuntimeError> {
    let store = SqliteKnowledgeSourceStore::new(pool);
    ingest_knowledge_source_with_store(&store, manifest, package_dir, opts)
}

/// Ingest a plugin knowledge source through a caller-provided persistence adapter.
///
/// The adapter owns source-rights validation, atomic persistence and dry-run
/// rollback semantics. The parser/orchestrator does not depend on a concrete
/// database pool. Existing callers should normally keep using
/// [`ingest_knowledge_source_with_opts`], which supplies the SQLite adapter.
pub fn ingest_knowledge_source_with_store(
    store: &dyn KnowledgeSourceStore,
    manifest: &Value,
    package_dir: &Path,
    opts: &IngestOptions,
) -> Result<IngestReport, RuntimeError> {
    let parser = BuiltinKnowledgeSourceParser;
    ingest_knowledge_source_with_adapters(store, &parser, manifest, package_dir, opts)
}

/// Ingest a plugin knowledge source through caller-owned parser and persistence adapters.
///
/// The parser receives only validated content-kind declarations and the source
/// snapshot context. The store continues to own rights validation, atomic
/// persistence and dry-run semantics. The default API remains backed by
/// [`BuiltinKnowledgeSourceParser`].
pub fn ingest_knowledge_source_with_adapters(
    store: &dyn KnowledgeSourceStore,
    parser: &dyn KnowledgeSourceParser,
    manifest: &Value,
    package_dir: &Path,
    opts: &IngestOptions,
) -> Result<IngestReport, RuntimeError> {
    let collector = BuiltinKnowledgeSourceCollector;
    ingest_knowledge_source_with_full_adapters(
        store,
        parser,
        &collector,
        manifest,
        package_dir,
        opts,
    )
}

/// Ingest through caller-owned parser **and** collector adapters.
///
/// `collector` owns the RTIS three-kind read path (poc / skill_md / method_case,
/// which reads RTIS snapshot tables out of `knowledge.db`); `parser` owns the
/// extended four kinds. Splitting them is what makes the RTIS layout replaceable
/// without touching the orchestrator. Constraints owned by the orchestrator —
/// manifest permissions, parser-key allowlist, license policy, `max_entries`
/// truncation, kind consistency and persistence — are unchanged and cannot be
/// bypassed by either adapter.
pub fn ingest_knowledge_source_with_full_adapters(
    store: &dyn KnowledgeSourceStore,
    parser: &dyn KnowledgeSourceParser,
    collector: &dyn KnowledgeSourceCollector,
    manifest: &Value,
    package_dir: &Path,
    opts: &IngestOptions,
) -> Result<IngestReport, RuntimeError> {
    ingest_knowledge_source_with_store_and_template_root(
        store,
        parser,
        collector,
        manifest,
        package_dir,
        opts,
        Path::new(NUCLEI_TEMPLATE_SOURCE_ROOT),
    )
}

#[cfg(test)]
fn ingest_knowledge_source_with_template_root(
    pool: &Pool,
    manifest: &Value,
    package_dir: &Path,
    opts: &IngestOptions,
    nuclei_template_root: &Path,
) -> Result<IngestReport, RuntimeError> {
    let store = SqliteKnowledgeSourceStore::new(pool);
    let parser = BuiltinKnowledgeSourceParser;
    let collector = BuiltinKnowledgeSourceCollector;
    ingest_knowledge_source_with_store_and_template_root(
        &store,
        &parser,
        &collector,
        manifest,
        package_dir,
        opts,
        nuclei_template_root,
    )
}

#[allow(clippy::too_many_arguments)]
fn ingest_knowledge_source_with_store_and_template_root(
    store: &dyn KnowledgeSourceStore,
    parser: &dyn KnowledgeSourceParser,
    collector: &dyn KnowledgeSourceCollector,
    manifest: &Value,
    package_dir: &Path,
    opts: &IngestOptions,
    nuclei_template_root: &Path,
) -> Result<IngestReport, RuntimeError> {
    let obj = manifest
        .as_object()
        .ok_or_else(|| RuntimeError::new("manifest_invalid", "manifest must be a JSON object"))?;
    let plugin_id = obj
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| RuntimeError::new("manifest_invalid", "manifest has no `id`"))?
        .to_string();
    let plugin_version = obj
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| RuntimeError::new("manifest_invalid", "manifest has no `version`"))?
        .to_string();

    // 权限闸（原则 2）：非 ingest_via_api 一律拒绝。
    let data_access = obj
        .get("permissions")
        .and_then(|p| p.get("data_access"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if data_access != INGEST_PERMISSION_REQUIRED {
        return Err(RuntimeError::new(
            "ingest_permission_denied",
            format!(
                "permissions.data_access {data_access:?} is not {INGEST_PERMISSION_REQUIRED:?}; plugins must not write main tables directly (PLUGIN-CONTRACT 2 principle 2)"
            ),
        ));
    }

    store.validate_source_rights(manifest)?;

    // corpus_id 与 content_kinds（knowledge_source capability）。
    let mut corpus_id = plugin_id.clone();
    let mut declared_kinds: Vec<String> = CONTENT_KINDS.iter().map(|s| s.to_string()).collect();
    if let Some(caps) = obj.get("capabilities").and_then(Value::as_array) {
        for cap in caps {
            if cap.get("type").and_then(Value::as_str) == Some("knowledge_source") {
                if let Some(provides) = cap.get("provides").and_then(Value::as_object) {
                    if let Some(cid) = provides.get("corpus_id").and_then(Value::as_str) {
                        corpus_id = cid.to_string();
                    }
                    if let Some(kinds) = provides.get("content_kinds").and_then(Value::as_array) {
                        declared_kinds = kinds
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect();
                    }
                }
            }
        }
    }
    for kind in &declared_kinds {
        if !CONTENT_KINDS.contains(&kind.as_str()) {
            return Err(RuntimeError::new(
                "ingest_kind_unknown",
                format!("content_kind {kind:?} not in {:?}", CONTENT_KINDS),
            ));
        }
    }

    // 来源快照列族字段（ADR 3.1：kinds 声明优先，回落 source.pinned.value）。
    let (source_type, source_url, pinned_commit) = source_snapshot_fields(obj);

    // RTIS 三类：原路径原行为（写 knowledge_ingest）。
    let rtis_declared: Vec<String> = declared_kinds
        .iter()
        .filter(|k| RTIS_CONTENT_KINDS.contains(&k.as_str()))
        .cloned()
        .collect();
    let rtis_items = collector.collect(&rtis_declared, package_dir)?;

    // 扩展四类：per-kind parser 注册表（写 knowledge_source_entry）。
    let extended_declared: Vec<String> = declared_kinds
        .iter()
        .filter(|k| EXTENDED_CONTENT_KINDS.contains(&k.as_str()))
        .cloned()
        .collect();
    let mut extended_items: Vec<ExtendedItem> = Vec::new();
    let mut filtered: BTreeMap<String, u64> = BTreeMap::new();
    let mut nuclei_snapshot_complete = false;
    for kind in &extended_declared {
        let cfg = kind_config(obj, kind)?;
        let parser_registered = KIND_PARSER.iter().any(|(registered_kind, parser)| {
            *registered_kind == kind.as_str() && *parser == cfg.parser
        });
        if !parser_registered {
            let expected = KIND_PARSER
                .iter()
                .filter(|(registered_kind, _)| *registered_kind == kind.as_str())
                .map(|(_, parser)| *parser)
                .collect::<Vec<_>>();
            return Err(RuntimeError::new(
                "ingest_kind_parser_mismatch",
                format!(
                    "content_kind {kind:?} requires one of parsers {expected:?}, declared {:?}",
                    cfg.parser
                ),
            ));
        }
        if !LICENSE_POLICIES.contains(&cfg.license_policy.as_str()) {
            return Err(RuntimeError::new(
                "ingest_rights_policy_unknown",
                format!(
                    "rights_policy {:?} not in {LICENSE_POLICIES:?} for content_kind {kind:?}",
                    cfg.license_policy
                ),
            ));
        }
        let mut snap = SnapshotCtx {
            license_status: obj
                .get("license")
                .and_then(Value::as_str)
                .unwrap_or("UNKNOWN")
                .to_string(),
            source_type: source_type.clone(),
            source_url: source_url.clone(),
            source_commit: cfg.source_commit.clone().or_else(|| pinned_commit.clone()),
            attack_stix_bundle: opts.attack_stix_bundle.clone(),
        };
        // Nuclei's parser historically canonicalizes its pinned commit to lowercase.
        if kind == "nuclei_template" {
            snap.source_commit = snap.source_commit.as_deref().map(str::to_ascii_lowercase);
        }
        let (parsed_items, stats) =
            parser.parse(kind, &cfg, package_dir, nuclei_template_root, &snap)?;
        let mut items = Vec::with_capacity(parsed_items.len());
        for item in parsed_items {
            if item.kind != *kind {
                return Err(RuntimeError::new(
                    "ingest_parser_kind_mismatch",
                    format!("parser for {kind:?} returned item kind {:?}", item.kind),
                ));
            }
            // Parser output is untrusted with respect to source provenance: the
            // manifest snapshot and validated KindConfig remain authoritative.
            items.push(with_snapshot(item, &cfg, &snap));
        }
        // max_entries 截断（计划 §6.2A 超量条目截断报告）。
        let mut complete_snapshot = true;
        if let Some(cap) = cfg.max_entries {
            if items.len() as u64 > cap {
                let dropped = items.len() as u64 - cap;
                *filtered
                    .entry(format!("{kind}:max_entries_truncated"))
                    .or_insert(0) += dropped;
                items.truncate(cap as usize);
                complete_snapshot = false;
            }
        }
        if kind == "nuclei_template" {
            if items.is_empty() {
                filtered.insert(
                    "nuclei_template:empty_snapshot_not_reconciled".to_string(),
                    1,
                );
                complete_snapshot = false;
            }
            nuclei_snapshot_complete = complete_snapshot;
        }
        if stats.scheme_rejected > 0 {
            *filtered.entry("scheme_rejected".to_string()).or_insert(0) += stats.scheme_rejected;
        }
        if stats.no_scheme > 0 {
            *filtered.entry("no_scheme".to_string()).or_insert(0) += stats.no_scheme;
        }
        extended_items.extend(items);
    }

    // 持久化通过存储端口执行；SQLite 事务与 dry-run 回滚由具体 Adapter 保证。
    let write = store.persist(
        IngestBatch {
            plugin_id: plugin_id.clone(),
            plugin_version: plugin_version.clone(),
            corpus_id: corpus_id.clone(),
            rtis_items,
            extended_items,
            nuclei_snapshot_complete,
            created_at: now_iso(),
        },
        opts.dry_run,
    )?;

    Ok(IngestReport {
        plugin_id,
        plugin_version,
        corpus_id,
        counts: write.counts,
        skipped: write.skipped,
        total_bytes: write.total_bytes,
        skipped_by_kind: write.skipped_by_kind,
        changed: write.changed,
        filtered,
        dry_run: opts.dry_run,
    })
}

/// manifest source 对象的快照字段（source_type/source_url/pinned commit）。
fn source_snapshot_fields(
    obj: &serde_json::Map<String, Value>,
) -> (String, String, Option<String>) {
    let source = obj.get("source").and_then(Value::as_object);
    let source_type = source
        .and_then(|s| s.get("type"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let url = source
        .and_then(|s| {
            s.get("url")
                .or_else(|| s.get("path"))
                .or_else(|| s.get("base_url"))
                .and_then(Value::as_str)
        })
        .unwrap_or_default()
        .to_string();
    let pinned = source
        .and_then(|s| s.get("pinned"))
        .and_then(|p| p.get("value"))
        .and_then(Value::as_str)
        .map(str::to_string);
    (source_type, url, pinned)
}

/// 取某 SK-1 类型的摄取声明（validate rule 3 已管存在性，此处幂等防御）。
fn kind_config(
    obj: &serde_json::Map<String, Value>,
    kind: &str,
) -> Result<KindConfig, RuntimeError> {
    let provides = obj
        .get("capabilities")
        .and_then(Value::as_array)
        .and_then(|caps| {
            caps.iter()
                .find(|c| c.get("type").and_then(Value::as_str) == Some("knowledge_source"))
                .and_then(|c| c.get("provides"))
                .and_then(Value::as_object)
        })
        .ok_or_else(|| {
            RuntimeError::new(
                "ingest_kind_config_missing",
                format!(
                    "content_kind {kind:?} requires a knowledge_source capability provides.kinds.{kind} declaration"
                ),
            )
        })?;
    let decl = provides
        .get("kinds")
        .and_then(Value::as_object)
        .and_then(|k| k.get(kind))
        .and_then(Value::as_object)
        .ok_or_else(|| {
            RuntimeError::new(
                "ingest_kind_config_missing",
                format!(
                    "content_kind {kind:?} requires provides.kinds.{kind} (source_path/parser/license_policy)"
                ),
            )
        })?;
    let get_str = |key: &str| decl.get(key).and_then(Value::as_str).map(str::to_string);
    Ok(KindConfig {
        source_path: get_str("source_path").ok_or_else(|| {
            RuntimeError::new(
                "ingest_kind_config_missing",
                format!("provides.kinds.{kind}.source_path missing"),
            )
        })?,
        parser: get_str("parser").unwrap_or_default(),
        license_policy: get_str("license_policy").unwrap_or_default(),
        max_entries: decl.get("max_entries").and_then(Value::as_u64),
        source_commit: get_str("source_commit"),
    })
}

// ---------------------------------------------------------------------------
// SK-1 parser 注册表实现（catalog_entry / document_markdown / skill_candidate）
// ---------------------------------------------------------------------------

/// 解析入口文件集合：source_path 为单文件或目录（目录即递归 *.md，确定性排序）。
fn resolve_md_files(
    base: &Path,
    source_path: &str,
) -> Result<Vec<std::path::PathBuf>, RuntimeError> {
    let root = base.join(source_path);
    let mut files = Vec::new();
    if root.is_file() {
        files.push(root);
    } else if root.is_dir() {
        collect_md_files(&root, &mut files)?;
        files.sort();
    }
    Ok(files)
}

fn collect_md_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> Result<(), RuntimeError> {
    for entry in std::fs::read_dir(dir)
        .map_err(|e| RuntimeError::new("io", format!("read_dir {dir:?}: {e}")))?
    {
        let entry = entry.map_err(|e| RuntimeError::new("io", format!("entry: {e}")))?;
        let path = entry.path();
        if path.is_dir() {
            collect_md_files(&path, out)?;
        } else if path.extension().map(|e| e == "md").unwrap_or(false) {
            out.push(path);
        }
    }
    Ok(())
}

/// 包内相对路径（item_key 与 source_location.file 的统一口径）。
fn rel_to_package(base: &Path, path: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .to_string_lossy()
        .trim_start_matches('/')
        .to_string()
}

/// 给条目补齐快照列族（三类 parser 共用收尾）。
fn with_snapshot(mut item: ExtendedItem, cfg: &KindConfig, snap: &SnapshotCtx) -> ExtendedItem {
    item.license_status = snap.license_status.clone();
    item.rights_policy = cfg.license_policy.clone();
    item.source_type = snap.source_type.clone();
    item.source_url = snap.source_url.clone();
    item.source_path = cfg.source_path.clone();
    item.source_commit = snap.source_commit.clone();
    item
}

mod markdown;
mod nuclei;
mod parser_port;
pub use parser_port::{
    BuiltinKnowledgeSourceCollector, BuiltinKnowledgeSourceParser, KindParserFn,
    KnowledgeSourceCollector, KnowledgeSourceParser, ParserRegistry,
};
mod parsers;
mod source_collection;
mod sqlite_store;

pub use markdown::{parse_document_markdown, parse_skill_candidate};
#[cfg(test)]
use nuclei::parse_nuclei_template_items_from_root;
pub use parsers::parse_catalog_entry;
use source_collection::collect_items as collect_source_items;
#[cfg(test)]
use sqlite_store::write_all;
use sqlite_store::SqliteKnowledgeSourceStore;

/// IngestReport 单行 JSON。
pub fn report_json(report: &IngestReport) -> Value {
    json!({
        "plugin_id": report.plugin_id,
        "plugin_version": report.plugin_version,
        "corpus_id": report.corpus_id,
        "counts": report.counts,
        "skipped": report.skipped,
        "skipped_by_kind": report.skipped_by_kind,
        "total_bytes": report.total_bytes,
        "changed": report.changed,
        "filtered": report.filtered,
        "dry_run": report.dry_run,
    })
}

#[cfg(test)]
mod tests;
