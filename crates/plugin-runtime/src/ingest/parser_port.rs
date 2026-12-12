//! Caller-injectable parser port for the knowledge-source ingestion pipeline.

use super::{ExtendedItem, KindConfig, RuntimeError, SnapshotCtx};
use crate::knowledge_parse::FilterStats;
use std::collections::HashMap;
use std::path::Path;

/// Parser boundary for one already-validated content-kind declaration.
///
/// Implementations may replace or extend the built-in parsing behavior for
/// supported content kinds. Manifest permission, parser-key allowlisting,
/// license-policy checks, max-entry caps and persistence remain owned by the
/// ingestion orchestrator and cannot be bypassed by this trait.
pub trait KnowledgeSourceParser: Send + Sync {
    /// Parse one declared content kind into provenance-rich normalized items.
    fn parse(
        &self,
        kind: &str,
        config: &KindConfig,
        package_dir: &Path,
        nuclei_template_root: &Path,
        snapshot: &SnapshotCtx,
    ) -> Result<(Vec<ExtendedItem>, FilterStats), RuntimeError>;
}

/// Default parser adapter preserving the existing built-in parser behavior.
#[derive(Debug, Clone, Copy, Default)]
pub struct BuiltinKnowledgeSourceParser;

impl KnowledgeSourceParser for BuiltinKnowledgeSourceParser {
    fn parse(
        &self,
        kind: &str,
        config: &KindConfig,
        package_dir: &Path,
        nuclei_template_root: &Path,
        snapshot: &SnapshotCtx,
    ) -> Result<(Vec<ExtendedItem>, FilterStats), RuntimeError> {
        match kind {
            "catalog_entry" => super::parsers::parse_catalog_entry(config, package_dir, snapshot),
            "document_markdown" => {
                super::markdown::parse_document_markdown(config, package_dir, snapshot)
            }
            "skill_candidate" => {
                super::markdown::parse_skill_candidate(config, package_dir, snapshot)
            }
            "nuclei_template" => super::nuclei::parse_nuclei_template_items_from_root(
                config,
                package_dir,
                nuclei_template_root,
                snapshot,
            ),
            other => Err(RuntimeError::new(
                "ingest_kind_unknown",
                format!("no parser registered for content_kind {other:?}"),
            )),
        }
    }
}

/// 单个 (content_kind, parser_key) 的解析契约。
///
/// 与 [`KnowledgeSourceParser`] 的区别：那个按 **kind** 分发（一个 kind 一个
/// 入口），这个按 **kind + parser 键** 分发——`KIND_PARSER` 里的配对是封闭
/// 词表，所以「替换其中一个 parser」必须能精确到配对粒度，否则换
/// `cisa_kev_json` 会连带换掉同 kind 的 `markdown_links`。
pub type KindParserFn = dyn Fn(&KindConfig, &Path, &SnapshotCtx) -> Result<(Vec<ExtendedItem>, FilterStats), RuntimeError>
    + Send
    + Sync;

/// 可替换解析器注册表（B3「可替换 parser」这一层的落地形态）。
///
/// 语义：
/// - 未注册的 `(kind, parser)` 回落 [`BuiltinKnowledgeSourceParser`] 的内建实现；
/// - 已注册的覆盖内建实现；
/// - **不改变**编排面拥有的约束：manifest 权限、parser 键白名单、license 策略、
///   max_entries 截断、kind 一致性校验、持久化，仍由
///   [`super::ingest_knowledge_source_with_adapters`] 内的逻辑执行——注册表
///   只能换「怎么从包目录里解析出条目」，不能换「什么条目被允许入库」。
#[derive(Default)]
pub struct ParserRegistry {
    overrides: HashMap<(String, String), Box<KindParserFn>>,
}

impl ParserRegistry {
    /// 空注册表：行为与 [`BuiltinKnowledgeSourceParser`] 完全一致。
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册/覆盖一个 (kind, parser) 的实现。覆盖是幂等的（同键后写生效）。
    pub fn register<F>(&mut self, kind: &str, parser: &str, f: F)
    where
        F: Fn(
                &KindConfig,
                &Path,
                &SnapshotCtx,
            ) -> Result<(Vec<ExtendedItem>, FilterStats), RuntimeError>
            + Send
            + Sync
            + 'static,
    {
        self.overrides
            .insert((kind.to_string(), parser.to_string()), Box::new(f));
    }

    /// 该配对是否被覆盖（供测试与运维自查：改了哪个解析器）。
    pub fn is_overridden(&self, kind: &str, parser: &str) -> bool {
        self.overrides
            .contains_key(&(kind.to_string(), parser.to_string()))
    }

    /// 已覆盖的配对数。
    pub fn len(&self) -> usize {
        self.overrides.len()
    }

    /// 是否没有任何覆盖。
    pub fn is_empty(&self) -> bool {
        self.overrides.is_empty()
    }
}

impl KnowledgeSourceParser for ParserRegistry {
    fn parse(
        &self,
        kind: &str,
        config: &KindConfig,
        package_dir: &Path,
        nuclei_template_root: &Path,
        snapshot: &SnapshotCtx,
    ) -> Result<(Vec<ExtendedItem>, FilterStats), RuntimeError> {
        // parser 键白名单先判：未在 KIND_PARSER 里的配对连注册都算无效，
        // 否则「注册一个不存在的 parser 键」会变成绕过校验的后门。
        let key = (kind.to_string(), config.parser.clone());
        if !super::KIND_PARSER
            .iter()
            .any(|(k, p)| *k == kind && *p == config.parser)
        {
            return Err(RuntimeError::new(
                "ingest_kind_parser_mismatch",
                format!(
                    "content_kind {kind:?} does not allow parser {:?}",
                    config.parser
                ),
            ));
        }
        match self.overrides.get(&key) {
            Some(f) => f(config, package_dir, snapshot),
            None => BuiltinKnowledgeSourceParser.parse(
                kind,
                config,
                package_dir,
                nuclei_template_root,
                snapshot,
            ),
        }
    }
}

// ---------------------------------------------------------------------------
// RTIS 三类（poc / skill_md / method_case）的采集边界
// ---------------------------------------------------------------------------
//
// 为什么要有它：`KnowledgeSourceParser` 只管扩展四类（按 kind 从包目录解析文本），
// RTIS 三类的入口是另一回事——它们从 `knowledge.db` 的**专有表结构**里读条目
// （`poc` / `skills` / `method_cases` 的列族由 RTIS 快照决定），所以那一路的
// 「怎么把包变成一个条目流」被硬编码在 `source_collection::collect_items` 里。
// 结果就是：换一种 RTIS 快照布局（比如换成 ndjson 导出）必须改 orchestrator。
//
// `KnowledgeSourceCollector` 把这一步变成可注入边界，默认实现（
// [`BuiltinKnowledgeSourceCollector`]）逐行保持原有行为。约束与 parser port 同款：
// 采集器只能决定「从包目录里读出哪些条目」，manifest 权限、parser 键白名单、
// license 策略、max_entries 截断与持久化仍在编排面。

/// 一个已校验的内容种类声明，交给采集器读出条目。
pub trait KnowledgeSourceCollector: Send + Sync {
    /// 采集声明的 RTIS 三类条目。`declared_kinds` 只含
    /// [`super::RTIS_CONTENT_KINDS`] 里的值，编排面已做完白名单校验。
    fn collect(
        &self,
        declared_kinds: &[String],
        package_dir: &Path,
    ) -> Result<Vec<super::CorpusItem>, RuntimeError>;
}

/// 默认采集器：与 [`super::collect_source_items`] 逐行等价。
#[derive(Debug, Clone, Copy, Default)]
pub struct BuiltinKnowledgeSourceCollector;

impl KnowledgeSourceCollector for BuiltinKnowledgeSourceCollector {
    fn collect(
        &self,
        declared_kinds: &[String],
        package_dir: &Path,
    ) -> Result<Vec<super::CorpusItem>, RuntimeError> {
        super::collect_source_items(declared_kinds, package_dir)
    }
}
