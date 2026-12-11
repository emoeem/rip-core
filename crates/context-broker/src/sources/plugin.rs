//! 插件知识源（SK-1/P6-9 实装，替换 Phase 6 前空实现；设计稿 §4.3 候选
//! 第二类与 §7.2 失效信号；裁决 docs/phase6/SK1-INGEST-ADR.md 第七节）。
//!
//! 数据面：platform 库 `knowledge_source_entry`（011 迁移，SK-1 三类）。
//! 准入闸（candidates/load 逐查询重读，无进程内缓存即无失效信号缺口）：
//! - 内容闸：`review_status = 'APPROVED'`（审核未过的 DISCOVERED/REJECTED
//!   行对模型面不可见）；
//! - 插件闸：plugin 行 `is_active = 1 AND state IN ('ENABLED','LOADED',
//!   'ACTIVE') AND source_uninstalled = 0`（禁用即撤出匹配面，验收口径）。
//!
//! source 词表：`plugin:<id>` 前缀形态（008 source 列注释与 domain::
//! context::ContentRef 同口径），一个 [`PluginSource`] 实例承载一个插件，
//! [`PluginSource::mount_all`] 按库内插件清单挂载（含禁用插件：候选空集
//! 是合法结果，设计稿 §9.2 第 4 条）。
//!
//! 三级加载（计划 §8:437-443 层表）：L1 目录元数据走 assemble 的 catalog
//! digest 计数（kind=Plugin）；L2 摘要（description / 正文前 200 字符）；
//! L3 按需正文展开（[`ContextSource::load`] 返回全文，expand 记账在
//! assemble）。内容隔离：插件正文只作 L2/L3 参考内容，不入 L0 规则层。

use crate::error::ContextBrokerError;
use crate::source::{Candidate, Content, ContextSource};
use crate::{ContentRef, ContextItemKind, ContextLayer, IntentQuery};
use database::rusqlite::OptionalExtension;
use database::{rusqlite, DbResult, Pool};

/// 测试便捷构造（内存库；表缺失 = 空候选，fail-closed）。
#[cfg(test)]
pub(crate) fn memory_pool() -> Pool {
    Pool::open(database::PoolConfig {
        path: database::DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: std::time::Duration::from_secs(5),
    })
    .unwrap()
}

/// 源 id 前缀（008 source 词表 `plugin:<id>` 前缀形态）。
pub const PLUGIN_SOURCE_PREFIX: &str = "plugin:";

/// L2 摘要的正文截断长度（字符）。
const SUMMARY_SNIPPET_CHARS: usize = 200;

/// 预筛回传给 Rust 打分的行数上限（R8 第三轮）。
///
/// 前两轮把「扫多少行」压下来了，但高频词仍然要搬整批行：dev-p6.db 的
/// `knowledge.cve-v5|0.1.0` 有 144 449 条 APPROVED，命中 `cve` 的就是全部
/// 144 449 行，SQL 侧 80 ms（计数）/ 2 ms（带 LIMIT），真正花掉 2.6 s 的是
/// 把这 14 万行 `format!` 成 haystack 再逐条打分。
///
/// 所以这里给「搬运量」硬上限：SQL 侧按命中词数降序取前 `cap` 行。
/// `candidates()` 只要 `limit` 条，实际装配里 `limit` 远小于这个数，
/// 按命中词数降序截断于是不改变前 `limit` 名的构成。
const PREFILTER_ROW_CAP: usize = 4096;

/// 单插件知识源（pool 只读使用；写面归 plugin-runtime 摄取/审核管道）。
#[derive(Clone)]
pub struct PluginSource {
    pool: Pool,
    plugin_id: String,
    /// `plugin:<plugin_id>`（008 source 词表；构造即定，id() 借用返回）。
    source_id: String,
}

impl PluginSource {
    /// 构造单插件源（source id = `plugin:<plugin_id>`）。
    pub fn new(pool: Pool, plugin_id: impl Into<String>) -> Self {
        let plugin_id = plugin_id.into();
        let source_id = format!("{PLUGIN_SOURCE_PREFIX}{plugin_id}");
        Self {
            pool,
            plugin_id,
            source_id,
        }
    }

    /// 库内全部插件各挂一源（含禁用/未审插件：候选空集合法；表缺失 =
    /// 空挂载，旧库零回归）。
    pub fn mount_all(pool: &Pool) -> Vec<PluginSource> {
        let ids: Vec<String> = pool
            .with_conn(|c| -> rusqlite::Result<Vec<String>> {
                let exists: Option<String> = c
                    .query_row(
                        "SELECT name FROM sqlite_master WHERE type='table' AND name='plugin'",
                        [],
                        |r| r.get(0),
                    )
                    .optional()?;
                if exists.is_none() {
                    return Ok(Vec::new());
                }
                let mut stmt =
                    c.prepare("SELECT DISTINCT plugin_id FROM plugin ORDER BY plugin_id")?;
                let rows = stmt
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, rusqlite::Error>>()?;
                Ok(rows)
            })
            .unwrap_or_default();
        ids.into_iter()
            .map(|id| PluginSource::new(pool.clone(), id))
            .collect()
    }

    /// source id（`plugin:<id>`）。
    pub fn source_id(&self) -> &str {
        &self.source_id
    }

    /// 承载的插件 id。
    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    /// 当前可见插件版本（逐查询重读；禁用/卸载/升级立即生效）。
    /// 多个 active 版本属于状态损坏，fail-closed 返回 None。
    fn active_version(&self) -> DbResult<Option<String>> {
        self.pool
            .with_conn(|c| -> rusqlite::Result<Option<String>> {
                let exists: Option<String> = c
                    .query_row(
                        "SELECT name FROM sqlite_master WHERE type='table' AND name='plugin'",
                        [],
                        |r| r.get(0),
                    )
                    .optional()?;
                if exists.is_none() {
                    return Ok(None);
                }
                let mut stmt = c.prepare(
                    "SELECT version FROM plugin
                 WHERE plugin_id = ?1 AND is_active = 1
                   AND state IN ('ENABLED','LOADED','ACTIVE')
                   AND source_uninstalled = 0
                 ORDER BY version",
                )?;
                let versions = stmt
                    .query_map([self.plugin_id.as_str()], |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, rusqlite::Error>>()?;
                Ok((versions.len() == 1).then(|| versions[0].clone()))
            })
    }

    /// 审核通过条目（kind/item_key/标题/描述/正文/哈希/版本/URL）。
    ///
    /// `cap` 是回传行数上限（`usize::MAX` = 不限）。截断只发生在「命中词数
    /// 降序」之后的尾部，见 [`PREFILTER_ROW_CAP`]。
    #[allow(clippy::type_complexity)]
    fn approved_entries(
        &self,
        active_version: &str,
        terms: &[String],
        cap: usize,
    ) -> DbResult<
        Vec<(
            String,
            String,
            String,
            Option<String>,
            String,
            String,
            String,
            Option<String>,
        )>,
    > {
        // R8 性能修复：原先把该插件**全部** APPROVED 条目（含整段 body）拉进 Rust，
        // 再逐条 format! 出 haystack 打分。dev-p6.db 里 knowledge.cve-v5 有 144 449
        // 条、body 合计 29 MB，于是单次 assemble 有 3.24 s 花在这个源上（占 97%）。
        //
        // 两级预筛，都必须保持「[`crate::score::relevance_score`] 的超集」：
        // 1. 首选 044 迁移建的 `knowledge_source_entry_fts`（contentless trigram
        //    FTS5，索引列 = 打分用的 haystack 四段）。trigram 支持任意子串，
        //    与「词是 haystack 子串」口径天然一致，实测 dev-p6.db：
        //      kingdee           236.6 ms -> 1.1 ms
        //      apache+struts     416.0 ms -> 20.4 ms
        //      sql+injection     421.6 ms -> 73.8 ms
        //      apache+struts+rce 614.7 ms -> 91.7 ms
        //    高频词（cve 144 449 行）两者同量级，代价都在搬行，不亏。
        // 2. 小于 3 个字符的词 trigram 索引不到（实测 `"端口"` MATCH 0 行而
        //    instr 命中 10 行），这类词**逐词回退**到 instr 子句；索引表不
        //    存在（老库未迁移 044）时整条查询回退 instr，行为与 R8 首版一致。
        // 最终相关性仍由 Rust 侧同一函数判定，这里只负责少搬数据。
        self.pool.with_conn(|c| -> rusqlite::Result<Vec<(String, String, String, Option<String>, String, String, String, Option<String>)>> {
            let exists: Option<String> = c
                .query_row(
                    "SELECT name FROM sqlite_master WHERE type='table' AND name='knowledge_source_entry'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Ok(Vec::new());
            }
            let fts_ready: bool = c
                .query_row(
                    "SELECT 1 FROM sqlite_master WHERE type='table' AND name='knowledge_source_entry_fts'",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
                .is_some();
            // 打分用的 haystack = item_key + title + description + body 前 N 字符。
            // 逐列 instr 而不是先拼一个大字符串：拼串要为每行分配一次，14 万行就是
            // 14 万次分配；逐列还能短路（前面的列命中就不再算后面的）。逐列命中
            // 必然蕴含"拼起来也命中"，所以仍是 relevance_score 的超集。
            let cols = [
                "lower(item_key)",
                "lower(title)",
                "lower(ifnull(description, ''))",
                "lower(substr(body, 1, 200))",
            ];
            let mut sql = String::from(
                "SELECT entry_kind, item_key, title, description, substr(body, 1, 200),
                        content_sha256, plugin_version, canonical_url
                 FROM knowledge_source_entry
                 WHERE plugin_id = ?1 AND plugin_version = ?2 AND review_status = 'APPROVED'",
            );
            let mut params: Vec<Box<dyn rusqlite::ToSql>> = Vec::with_capacity(terms.len() * 2 + 2);
            params.push(Box::new(self.plugin_id.clone()));
            params.push(Box::new(active_version.to_string()));
            // 命中词数表达式（多词时既当门槛也当排序键）。
            let mut hit_sum: Option<String> = None;
            if !terms.is_empty() {
                // 每个词一条「命中」表达式（0/1），后续既用于 OR（单词查询）
                // 也用于「命中词数 >= 门槛」的多词预筛。
                let mut clauses: Vec<String> = Vec::with_capacity(terms.len());
                let mut next_ordinal = 3usize;
                for term in terms {
                    // trigram 至少要 3 个字符才建得出索引项；不足则只能扫。
                    if fts_ready && term.chars().count() >= 3 {
                        clauses.push(format!(
                            "entry_id IN (SELECT rowid FROM knowledge_source_entry_fts
                              WHERE knowledge_source_entry_fts MATCH ?{next_ordinal})"
                        ));
                        // 包一层双引号：词是字面量，不是 FTS 语法（- . : 等会被当算子）。
                        params.push(Box::new(format!("\"{}\"", term.replace('"', ""))));
                        next_ordinal += 1;
                    } else {
                        let any: Vec<String> = cols
                            .iter()
                            .map(|col| format!("instr({col}, ?{next_ordinal}) > 0"))
                            .collect();
                        clauses.push(format!("({})", any.join(" OR ")));
                        params.push(Box::new(term.clone()));
                        next_ordinal += 1;
                    }
                }
                // 相关性门槛（`crate::score::relevance_score`）要求候选命中
                // `terms.len().min(2)` 个不同查询词。词元命中必然蕴含子串命中，
                // 所以「子串命中词数 >= 同一门槛」仍是打分结果的超集；反之只
                // 要求命中任意一个词会搬来大量注定被打成 0 的行（实测
                // `sql injection` 15817 行 -> 7379 行，查询 65ms -> 17ms）。
                let minimum = terms.len().min(2);
                if minimum <= 1 {
                    sql.push_str(&format!(" AND ({})", clauses.join(" OR ")));
                    hit_sum = Some(format!("(CASE WHEN {} THEN 1 ELSE 0 END)", clauses[0]));
                } else {
                    let counted: Vec<String> = clauses
                        .iter()
                        .map(|c| format!("(CASE WHEN {c} THEN 1 ELSE 0 END)"))
                        .collect();
                    let sum = counted.join(" + ");
                    sql.push_str(&format!(" AND ({sum}) >= {minimum}"));
                    hit_sum = Some(sum);
                }
            }
            // R8 第三轮：命中词多的排前面，再按稳定键兜底。截断点落在
            // 「命中词数相同时」的尾部，靠 `entry_kind, item_key` 保证确定。
            match &hit_sum {
                Some(sum) => sql.push_str(&format!(" ORDER BY ({sum}) DESC, entry_kind, item_key")),
                None => sql.push_str(" ORDER BY entry_kind, item_key"),
            }
            if cap != usize::MAX {
                sql.push_str(&format!(" LIMIT {cap}"));
            }
            let mut stmt = c.prepare(&sql)?;
            let bound: Vec<&dyn rusqlite::ToSql> = params.iter().map(|p| p.as_ref()).collect();
            let rows = stmt
                .query_map(bound.as_slice(), |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, Option<String>>(7)?,
                    ))
                })?
                .collect::<Result<Vec<_>, rusqlite::Error>>()?;
            Ok(rows)
        })
    }
}

/// Plugin candidates are ranked by specific query-term overlap before applying
/// the caller's limit. Scanning the complete approved active-version set avoids
/// returning the first arbitrary 64 records that merely contain "CVE".
fn keyword_relevance(query: &str, haystack: &str) -> usize {
    crate::score::relevance_score(query, haystack)
}

impl ContextSource for PluginSource {
    fn id(&self) -> &str {
        &self.source_id
    }

    fn candidates(
        &self,
        q: &IntentQuery,
        limit: usize,
    ) -> Result<Vec<Candidate>, ContextBrokerError> {
        // 插件闸先判（禁用即空集，合法结果，设计稿 §9.2 第 4 条）。
        let Some(active_version) =
            self.active_version()
                .map_err(|e| ContextBrokerError::Source {
                    source: self.source_id.to_string(),
                    reason: e.to_string(),
                })?
        else {
            return Ok(Vec::new());
        };
        // 关键词取 coverage_tokens（resource-engine ASCII 词 + CJK 2-gram，
        // search-engine 覆盖计分同源口径；CJK 意图同样可召回）。
        let keywords = crate::score::relevance_terms(&q.text_normalized);
        if keywords.is_empty() {
            return Ok(Vec::new());
        }
        // 上限不得低于调用方真正要的条数（否则截断会吃掉合法结果）。
        let cap = PREFILTER_ROW_CAP.max(limit);
        let entries = self
            .approved_entries(&active_version, &keywords, cap)
            .map_err(|e| ContextBrokerError::Source {
                source: self.source_id.to_string(),
                reason: e.to_string(),
            })?;
        let mut ranked = Vec::new();
        for (kind, key, title, description, body, sha, version, url) in entries {
            let snippet: String = body.chars().take(SUMMARY_SNIPPET_CHARS).collect();
            let summary = description.clone().unwrap_or(snippet.clone());
            let haystack = format!("{key} {title} {summary} {snippet}");
            let relevance = keyword_relevance(&q.text_normalized, &haystack);
            if relevance == 0 {
                continue;
            }
            ranked.push((
                relevance, kind, key, title, summary, snippet, sha, version, url,
            ));
        }
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
        let mut out = Vec::new();
        for (_, kind, key, title, summary, _snippet, sha, version, url) in
            ranked.into_iter().take(limit.max(1))
        {
            let ref_id = format!("kse:{}:{kind}:{key}", self.plugin_id);
            out.push(Candidate {
                item_id: ref_id.clone(),
                kind: ContextItemKind::Plugin,
                layer: ContextLayer::L2,
                title,
                summary: summary.clone(),
                family: None,
                governance: Some("ACTIVE".to_string()),
                quality_grade: None,
                reference: ContentRef {
                    source: self.source_id.clone(),
                    ref_id,
                    ref_version: Some(version),
                    content_hash: Some(sha),
                    uri: url,
                },
                est_tokens: crate::est_tokens(&summary),
            });
        }
        Ok(out)
    }

    fn load(&self, r: &ContentRef) -> Result<Content, ContextBrokerError> {
        if r.source != self.source_id {
            return Err(ContextBrokerError::Source {
                source: self.source_id.clone(),
                reason: format!("ref source {:?} is not {}", r.source, self.source_id),
            });
        }
        // 双闸复核（load 与 candidates 同口径；ref 无法解析或未过闸即拒绝）。
        let active_version = self
            .active_version()
            .map_err(|e| ContextBrokerError::Source {
                source: self.source_id.clone(),
                reason: e.to_string(),
            })?
            .ok_or_else(|| ContextBrokerError::Source {
                source: self.source_id.clone(),
                reason: format!(
                    "plugin {:?} has no unique active version (disabled/uninstalled/ambiguous); access denied",
                    self.plugin_id
                ),
            })?;
        if r.ref_version.as_deref() != Some(active_version.as_str()) {
            return Err(ContextBrokerError::Source {
                source: self.source_id.clone(),
                reason: format!(
                    "stale plugin ref version {:?}; active version is {active_version}",
                    r.ref_version
                ),
            });
        }
        // ref_id 词形：kse:<plugin_id>:<kind>:<key>。
        let prefix = format!("kse:{}:", self.plugin_id);
        let rest = r
            .ref_id
            .strip_prefix(&prefix)
            .ok_or_else(|| ContextBrokerError::Source {
                source: self.source_id.clone(),
                reason: format!(
                    "ref_id {:?} is not a kse ref of plugin {:?}",
                    r.ref_id, self.plugin_id
                ),
            })?;
        let (kind, key) = rest
            .split_once(':')
            .ok_or_else(|| ContextBrokerError::Source {
                source: self.source_id.clone(),
                reason: format!("ref_id {:?} lacks <entry_kind>:<item_key> tail", r.ref_id),
            })?;
        let row = self
            .pool
            .with_conn(|c| {
                c.query_row(
                    "SELECT title, body, content_sha256, plugin_version, canonical_url, review_status
                     FROM knowledge_source_entry
                     WHERE plugin_id = ?1 AND plugin_version = ?2
                       AND entry_kind = ?3 AND item_key = ?4",
                    rusqlite::params![self.plugin_id, active_version, kind, key],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, Option<String>>(4)?,
                            row.get::<_, String>(5)?,
                        ))
                    },
                )
                .optional()
            })
            .map_err(|e| ContextBrokerError::Source {
                source: self.source_id.clone(),
                reason: e.to_string(),
            })?;
        let Some((title, body, sha, version, url, review)) = row else {
            return Err(ContextBrokerError::Source {
                source: self.source_id.clone(),
                reason: format!("entry {:?} not found", r.ref_id),
            });
        };
        if review != "APPROVED" {
            return Err(ContextBrokerError::Source {
                source: self.source_id.clone(),
                reason: format!(
                    "entry {:?} review_status={review}; only APPROVED expands",
                    r.ref_id
                ),
            });
        }
        Ok(Content {
            reference: ContentRef {
                source: self.source_id.clone(),
                ref_id: r.ref_id.clone(),
                ref_version: Some(version),
                content_hash: Some(sha),
                uri: url,
            },
            est_tokens: crate::est_tokens(&format!("{title}\n{body}")),
            body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed(pool: &Pool) {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
        database::migrate(pool, &dir).unwrap();
    }

    fn insert_entry(
        pool: &Pool,
        plugin: &str,
        kind: &str,
        key: &str,
        title: &str,
        body: &str,
        review: &str,
    ) {
        pool.with_conn(|c| {
            c.execute(
                "INSERT INTO knowledge_source_entry (plugin_id, plugin_version, corpus_id,
                    entry_kind, item_key, title, body, content_sha256, metadata_sha256,
                    first_seen_at, last_seen_at, review_status)
                 VALUES (?1,'0.1.0','c',?2,?3,?4,?5,'deadbeef','meta','2026-11-12T00:00:00Z','2026-11-12T00:00:00Z',?6)",
                rusqlite::params![plugin, kind, key, title, body, review],
            )
        })
        .unwrap();
    }

    fn query(text: &str) -> IntentQuery {
        IntentQuery {
            text_normalized: text.to_string(),
            families: Vec::new(),
            knowledge_intents: Vec::new(),
            target_slots: Vec::new(),
            task_verbs: Vec::new(),
            constraints: Vec::new(),
            confidence: 1.0,
        }
    }

    #[test]
    fn candidates_only_when_visible_and_approved() {
        let pool = memory_pool();
        seed(&pool);
        insert_entry(
            &pool,
            "p.a",
            "catalog_entry",
            "https://x/1",
            "端口扫描工具",
            "body",
            "APPROVED",
        );
        insert_entry(
            &pool,
            "p.a",
            "catalog_entry",
            "https://x/2",
            "未审条目",
            "body",
            "DISCOVERED",
        );
        let src = PluginSource::new(pool.clone(), "p.a");
        // 插件未登记：空集（fail-closed）。
        assert!(src.candidates(&query("端口"), 10).unwrap().is_empty());
        pool.with_conn(|c| {
            c.execute(
                "INSERT INTO plugin (plugin_id, version, name, kind, description, license, trust_level, state, source_type, source_ref, manifest_json, created_at, updated_at, is_active) VALUES ('p.a','0.1.0','A','knowledge','d','MIT','local','ENABLED','local_dir','.','{}','2026-11-12T00:00:00Z','2026-11-12T00:00:00Z',1)",
                [],
            )
        })
        .unwrap();
        let hits = src.candidates(&query("端口扫描"), 10).unwrap();
        assert_eq!(hits.len(), 1, "only APPROVED row surfaces");
        assert_eq!(hits[0].kind, ContextItemKind::Plugin);
        assert_eq!(hits[0].reference.source, "plugin:p.a");
        assert_eq!(
            hits[0].reference.ref_id,
            "kse:p.a:catalog_entry:https://x/1"
        );
        // 禁用即撤出。
        pool.with_conn(|c| {
            c.execute(
                "UPDATE plugin SET state='DISABLED' WHERE plugin_id='p.a'",
                [],
            )
        })
        .unwrap();
        assert!(src.candidates(&query("端口扫描"), 10).unwrap().is_empty());
        // load 同闸拒绝。
        let r = ContentRef {
            source: "plugin:p.a".to_string(),
            ref_id: "kse:p.a:catalog_entry:https://x/1".to_string(),
            ref_version: Some("0.1.0".to_string()),
            content_hash: None,
            uri: None,
        };
        assert!(src.load(&r).is_err());
    }

    #[test]
    fn nuclei_templates_are_visible_to_context_only_after_approval() {
        let pool = memory_pool();
        seed(&pool);
        insert_entry(
            &pool,
            "p.nuclei",
            "nuclei_template",
            "cloud/cves/2025/CVE-2025-00001.yaml",
            "Unrelated CVE SQL Injection",
            "id: cve-2025-00001\ninfo:\n  severity: medium\n",
            "APPROVED",
        );
        insert_entry(
            &pool,
            "p.nuclei",
            "nuclei_template",
            "cloud/cves/2025/CVE-2025-12345.yaml",
            "Example SQL Injection",
            "id: cve-2025-12345\ninfo:\n  severity: high\n  tags: cve,sqli\n",
            "APPROVED",
        );
        insert_entry(
            &pool,
            "p.nuclei",
            "nuclei_template",
            "cloud/cves/2025/CVE-2025-99999.yaml",
            "Unreviewed SQL Injection",
            "id: cve-2025-99999\n",
            "DISCOVERED",
        );
        pool.with_conn(|c| {
            c.execute(
                "INSERT INTO plugin (plugin_id, version, name, kind, description, license,
                    trust_level, state, source_type, source_ref, manifest_json, created_at,
                    updated_at, is_active)
                 VALUES ('p.nuclei','0.1.0','Nuclei','knowledge','d','UNKNOWN','local',
                    'ENABLED','local_dir','.','{}','2026-11-26T00:00:00Z',
                    '2026-11-26T00:00:00Z',1)",
                [],
            )
        })
        .unwrap();
        let source = PluginSource::new(pool, "p.nuclei");
        let hits = source.candidates(&query("CVE-2025-12345"), 1).unwrap();
        assert_eq!(
            hits.len(),
            1,
            "DISCOVERED templates must not reach model context"
        );
        assert_eq!(
            hits[0].reference.ref_id,
            "kse:p.nuclei:nuclei_template:cloud/cves/2025/CVE-2025-12345.yaml"
        );
        let reference = ContentRef {
            source: "plugin:p.nuclei".to_string(),
            ref_id: hits[0].reference.ref_id.clone(),
            ref_version: Some("0.1.0".to_string()),
            content_hash: None,
            uri: None,
        };
        let loaded = source.load(&reference).unwrap();
        assert!(loaded.body.contains("severity: high"));
    }

    #[test]
    fn load_returns_full_body_when_approved_and_visible() {
        let pool = memory_pool();
        seed(&pool);
        insert_entry(
            &pool,
            "p.b",
            "document_markdown",
            "docs/g.md",
            "指南",
            "全文正文",
            "APPROVED",
        );
        pool.with_conn(|c| {
            c.execute(
                "INSERT INTO plugin (plugin_id, version, name, kind, description, license, trust_level, state, source_type, source_ref, manifest_json, created_at, updated_at, is_active) VALUES ('p.b','0.1.0','B','knowledge','d','MIT','local','ENABLED','local_dir','.','{}','2026-11-12T00:00:00Z','2026-11-12T00:00:00Z',1)",
                [],
            )
        })
        .unwrap();
        let src = PluginSource::new(pool, "p.b");
        let r = ContentRef {
            source: "plugin:p.b".to_string(),
            ref_id: "kse:p.b:document_markdown:docs/g.md".to_string(),
            ref_version: Some("0.1.0".to_string()),
            content_hash: None,
            uri: None,
        };
        let content = src.load(&r).unwrap();
        assert_eq!(content.body, "全文正文");
        assert_eq!(content.reference.content_hash.as_deref(), Some("deadbeef"));
    }

    #[test]
    fn candidates_and_expand_are_pinned_to_active_plugin_version() {
        let pool = memory_pool();
        seed(&pool);
        pool.with_conn(|c| {
            c.execute_batch(
                "INSERT INTO plugin (plugin_id, version, name, kind, description, license, trust_level, state, source_type, source_ref, manifest_json, created_at, updated_at, is_active)
                 VALUES ('p.versioned','0.1.0','Old','knowledge','d','MIT','local','DISABLED','local_dir','.','{}','2026-11-12T00:00:00Z','2026-11-12T00:00:00Z',0),
                        ('p.versioned','0.2.0','New','knowledge','d','MIT','local','ENABLED','local_dir','.','{}','2026-11-12T00:00:00Z','2026-11-12T00:00:00Z',1);
                 INSERT INTO knowledge_source_entry (plugin_id,plugin_version,corpus_id,entry_kind,item_key,title,body,content_sha256,metadata_sha256,first_seen_at,last_seen_at,review_status)
                 VALUES ('p.versioned','0.1.0','c','catalog_entry','https://x/old','旧版本','old body','oldhash','m','2026-11-12T00:00:00Z','2026-11-12T00:00:00Z','APPROVED'),
                        ('p.versioned','0.2.0','c','catalog_entry','https://x/new','当前版本','new body','newhash','m','2026-11-12T00:00:00Z','2026-11-12T00:00:00Z','APPROVED');",
            )
        })
        .unwrap();
        let src = PluginSource::new(pool, "p.versioned");
        let hits = src.candidates(&query("当前版本"), 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "当前版本");
        assert_eq!(hits[0].reference.ref_version.as_deref(), Some("0.2.0"));

        let stale = ContentRef {
            source: "plugin:p.versioned".to_string(),
            ref_id: "kse:p.versioned:catalog_entry:https://x/old".to_string(),
            ref_version: Some("0.1.0".to_string()),
            content_hash: None,
            uri: None,
        };
        assert!(src.load(&stale).is_err(), "stale refs must not expand");
        let current = src.load(&hits[0].reference).unwrap();
        assert_eq!(current.body, "new body");
    }

    /// **预筛必须是打分的超集**（R8 性能改动的安全性判据）。
    ///
    /// SQL 侧 `instr` 子串预筛只是"少搬数据"，最终相关性仍由
    /// [`crate::score::relevance_score`] 判。若预筛漏掉任何一条打分 > 0 的条目，
    /// 召回就变了——这条用例把两件事直接对撞：
    ///   全集 = 该插件全部 APPROVED 条目，逐条算 relevance_score；
    ///   预筛集 = approved_entries(terms) 返回的 item_key。
    /// 断言「打分为正 ⇒ 在预筛集里」。故意塞进四种难例：正文超过 200 字符
    /// （只有前 200 参与打分）、关键词只在大写形态出现、只在下划线键名里出现、
    /// 以及一条完全无关的条目（必须两边都不命中）。
    #[test]
    fn sql_prefilter_is_superset_of_relevance_scoring() {
        let pool = memory_pool();
        seed(&pool);
        // 过闸条件：plugin 表要有行 + 版本活跃（mount_all / active_version 依赖它）。
        pool.with_conn(|c| -> rusqlite::Result<()> {
            c.execute(
                "INSERT INTO plugin (plugin_id, version, name, kind, description, license,
                                     trust_level, state, update_pending, is_active, governance,
                                     source_type, source_ref, manifest_json, source_uninstalled,
                                     schema_version, created_at, updated_at)
                 VALUES ('sup','0.1.0','sup','knowledge','d','UNLICENSED','local','REGISTERED',0,1,
                         'ACTIVE','git','x','{}',0,'1',
                         '2026-11-12T00:00:00Z','2026-11-12T00:00:00Z')",
                [],
            )?;
            Ok(())
        })
        .unwrap_or_else(|e| panic!("plugin insert: {e}"));

        let long_body: String = format!("{} TAILONLYTOKEN", "x".repeat(400));
        insert_entry(
            &pool,
            "sup",
            "poc",
            "CVE-2024-1111",
            "Apache Struts RCE",
            &long_body,
            "APPROVED",
        );
        insert_entry(
            &pool,
            "sup",
            "poc",
            "cve-2024-2222",
            "UPPERCASE Apache Struts",
            "body",
            "APPROVED",
        );
        insert_entry(
            &pool,
            "sup",
            "poc",
            "poc_apache_struts_demo",
            "demo",
            "body",
            "APPROVED",
        );
        insert_entry(
            &pool,
            "sup",
            "document_markdown",
            "unrelated",
            "nothing here",
            "nothing",
            "APPROVED",
        );
        // 关键词**只**在正文第 200 字符之后出现：不该命中（打分只看前 200 字符，
        // 预筛用 substr(body,1,200) 也是同一窗口，两者必须一致）。
        let tail_only = format!("{} Apache Struts", "y".repeat(400));
        insert_entry(
            &pool,
            "sup",
            "document_markdown",
            "tail-only",
            "head",
            &tail_only,
            "APPROVED",
        );

        let src = PluginSource::new(pool.clone(), "sup");
        let q = query("Apache Struts RCE");
        let terms = crate::score::relevance_terms(&q.text_normalized);
        let prefiltered: Vec<String> = src
            .approved_entries("0.1.0", &terms, usize::MAX)
            .unwrap()
            .into_iter()
            .map(|r| r.1)
            .collect();

        let all: Vec<(String, String, String, String)> = pool
            .with_conn(
                |c| -> rusqlite::Result<Vec<(String, String, String, String)>> {
                    let mut stmt = c.prepare(
                        "SELECT item_key, title, ifnull(description,''), substr(body,1,200)
                     FROM knowledge_source_entry
                     WHERE plugin_id='sup' AND plugin_version='0.1.0' AND review_status='APPROVED'",
                    )?;
                    let rows = stmt
                        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                        .collect::<Result<Vec<_>, rusqlite::Error>>()?;
                    Ok(rows)
                },
            )
            .unwrap();

        let mut scored_positive = 0;
        for (key, title, desc, body) in &all {
            let haystack = format!("{key} {title} {desc} {body}");
            if crate::score::relevance_score(&q.text_normalized, &haystack) > 0 {
                scored_positive += 1;
                assert!(
                    prefiltered.contains(key),
                    "预筛漏掉打分命中的条目 {key} —— 召回被改坏了"
                );
            }
        }
        // ---- 第二组：判别力对照 ----
        // 上面那组如果查询词恰好都被每条命中，OR/AND 的差别显不出来（负控实测过）。
        // 这里造一个三词查询，其中一条**只命中两个词**——按 relevance_score 的
        // 「至少两个独立锚点」规则它是正命中，所以任何"需要全部词"的预筛都会漏掉它。
        insert_entry(
            &pool,
            "sup",
            "poc",
            "two-of-three",
            "zzalpha zzbeta",
            "body",
            "APPROVED",
        );
        let q2 = query("zzalpha zzbeta zzgamma");
        let terms2 = crate::score::relevance_terms(&q2.text_normalized);
        let pre2: Vec<String> = src
            .approved_entries("0.1.0", &terms2, usize::MAX)
            .unwrap()
            .into_iter()
            .map(|r| r.1)
            .collect();
        let hits_two = pool
            .with_conn(|c| -> rusqlite::Result<(String, String, String, String)> {
                c.query_row(
                    "SELECT item_key, title, ifnull(description,''), substr(body,1,200)
                     FROM knowledge_source_entry WHERE item_key='two-of-three'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
            })
            .unwrap();
        let hay_two = format!(
            "{} {} {} {}",
            hits_two.0, hits_two.1, hits_two.2, hits_two.3
        );
        assert!(
            crate::score::relevance_score(&q2.text_normalized, &hay_two) > 0,
            "夹具本身要正命中，否则第二组没有判别力"
        );
        assert!(
            pre2.contains(&"two-of-three".to_string()),
            "只命中两个词的条目必须留在预筛集里（预筛不能要求全部词）"
        );

        // 判据自身要有判别力：至少真有条目被打分命中，否则这条用例是真空绿。
        assert!(
            scored_positive >= 3,
            "打分命中数={scored_positive}，用例没有覆盖到场景"
        );
        // 200 字符之后的词不能把条目救回来（预筛与打分必须同窗口）。
        let positive_keys: Vec<&String> = all
            .iter()
            .filter(|(k, t, d, b)| {
                crate::score::relevance_score(&q.text_normalized, &format!("{k} {t} {d} {b}")) > 0
            })
            .map(|(k, _, _, _)| k)
            .collect();
        assert!(
            !positive_keys.iter().any(|k| k.as_str() == "tail-only"),
            "200 字符之后的词不该让它命中"
        );
    }

    #[test]
    fn mount_all_covers_every_plugin() {
        let pool = memory_pool();
        seed(&pool);
        pool.with_conn(|c| {
            c.execute_batch(
                "INSERT INTO plugin (plugin_id, version, name, kind, description, license, trust_level, state, source_type, source_ref, manifest_json, created_at, updated_at, is_active)
                 VALUES ('p.x','0.1.0','X','knowledge','d','MIT','local','ENABLED','local_dir','.','{}','2026-11-12T00:00:00Z','2026-11-12T00:00:00Z',1),
                        ('p.y','0.1.0','Y','tool','d','MIT','local','DISABLED','local_dir','.','{}','2026-11-12T00:00:00Z','2026-11-12T00:00:00Z',1);",
            )
        })
        .unwrap();
        let sources = PluginSource::mount_all(&pool);
        let ids: Vec<&str> = sources.iter().map(|s| s.id()).collect();
        assert_eq!(ids, vec!["plugin:p.x", "plugin:p.y"]);
    }

    /// **多词预筛必须与打分同一个门槛**（R8 第二轮性能改动的安全性判据）。
    ///
    /// 打分要求候选命中 `terms.len().min(2)` 个**不同**词，只沾一个词的条目
    /// relevance 为 0。若预筛退回「命中任意一个词」（OR），SQL 会搬来大量注定
    /// 被丢的行——实测 `sql injection` 15817 行降到 7379 行。
    ///
    /// 这条用例直接看预筛集，不经 `candidates()`：后者有 Rust 侧
    /// `relevance == 0 → continue` 兜底，改坏预筛也照样绿（负控实测过）。
    #[test]
    fn multi_term_prefilter_applies_the_scoring_minimum() {
        let pool = memory_pool();
        seed(&pool);
        // a：只命中 kingdee；b：命中 kingdee + 泄露；c：两个都不沾。
        insert_entry(
            &pool,
            "sup",
            "catalog_entry",
            "only-kingdee",
            "Kingdee EAS 端口",
            "kingdee eas 端口 8888",
            "APPROVED",
        );
        insert_entry(
            &pool,
            "sup",
            "catalog_entry",
            "both-terms",
            "Kingdee 数据泄露",
            "kingdee 平台用户数据泄露事件",
            "APPROVED",
        );
        insert_entry(
            &pool,
            "sup",
            "catalog_entry",
            "neither",
            "unrelated",
            "nothing here",
            "APPROVED",
        );
        let src = PluginSource::new(pool, "sup");
        let terms = vec!["kingdee".to_string(), "泄露".to_string()];
        let got: Vec<String> = src
            .approved_entries("0.1.0", &terms, usize::MAX)
            .unwrap()
            .into_iter()
            .map(|r| r.1)
            .collect();
        assert_eq!(
            got,
            vec!["both-terms".to_string()],
            "只命中一个词的条目必须在 SQL 阶段被门槛挡掉"
        );
        // 负控（同一次运行内）：单词语查询没有门槛，两条都得回来 —— 证明
        // only-kingdee 确实在库里，上面的缺失来自门槛而不是没入库。
        let single: Vec<String> = src
            .approved_entries("0.1.0", &["kingdee".to_string()], usize::MAX)
            .unwrap()
            .into_iter()
            .map(|r| r.1)
            .collect();
        assert_eq!(single.len(), 2, "{single:?}");
    }

    /// **截断只砍低命中行**（R8 第三轮 `PREFILTER_ROW_CAP` 的安全性判据）。
    ///
    /// 上限是唯一一处**有意**收窄召回的地方：`PREFILTER_ROW_CAP` 之后的行不
    /// 再进 Rust 打分。它安全的前提是「排序键 = 命中词数降序」，所以高命中的
    /// 条目永远在截断点之前，不论它的 `item_key` 字母序排得多靠后。
    ///
    /// 这条用例把那个前提直接钉住：200 条沾 2 词的行（键名 `a000`…`a199`，
    /// 字母序全在前面）+ 1 条沾 3 词但键名 `zzz-last` 的行，`cap=1` 必须只回
    /// `zzz-last`。若排序键退回 `entry_kind, item_key`，这里会回 `a000` —— 当场红。
    #[test]
    fn row_cap_keeps_the_highest_hit_rows() {
        let pool = memory_pool();
        seed(&pool);
        for i in 0..200 {
            insert_entry(
                &pool,
                "cap",
                "catalog_entry",
                &format!("a{i:03}"),
                "Kingdee leak 端口",
                "kingdee leak eas",
                "APPROVED",
            );
        }
        insert_entry(
            &pool,
            "cap",
            "catalog_entry",
            "zzz-last",
            "Kingdee leak highrisk",
            "kingdee leak highrisk 事件",
            "APPROVED",
        );
        let src = PluginSource::new(pool.clone(), "cap");
        let terms = vec![
            "kingdee".to_string(),
            "leak".to_string(),
            "highrisk".to_string(),
        ];

        let capped: Vec<String> = src
            .approved_entries("0.1.0", &terms, 1)
            .unwrap()
            .into_iter()
            .map(|r| r.1)
            .collect();
        assert_eq!(
            capped,
            vec!["zzz-last".to_string()],
            "截断必须保留命中词最多的行，而不是字母序最靠前的"
        );

        // 负控（同一次运行内）：不限上限时 201 条都在，证明 200 条确实入库，
        // 上面的 len==1 来自 cap 而不是数据缺失。
        let uncapped = src.approved_entries("0.1.0", &terms, usize::MAX).unwrap();
        assert_eq!(uncapped.len(), 201, "两条词门槛都过，201 条都该回来");
        assert_eq!(
            uncapped.first().map(|r| r.1.as_str()),
            Some("zzz-last"),
            "排序键必须是命中词数降序"
        );
    }
}
