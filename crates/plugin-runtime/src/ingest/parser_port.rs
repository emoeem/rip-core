//! Caller-injectable parser port for the knowledge-source ingestion pipeline.

use super::{ExtendedItem, KindConfig, RuntimeError, SnapshotCtx};
use crate::knowledge_parse::FilterStats;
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
