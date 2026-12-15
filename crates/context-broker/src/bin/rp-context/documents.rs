//! User-selected text documents for the local, document-only CLI mode.

use context_broker::{
    est_tokens, Candidate, Content, ContentRef, ContextBrokerError, ContextItemKind, ContextLayer,
    ContextSource, IntentQuery, WorkspaceId,
};
use domain::{DocumentId, DocumentRevisionId};
use intel_db::document_repo::{text_revision, TextRevision};
use intel_db::object_store::LocalFsStore;
use intel_db::{open_pool, PgConfig, PgPool};
use std::collections::HashSet;

const SOURCE: &str = "documents";
pub(super) const MAX_DOCUMENTS: usize = 64;
const MAX_OBJECT_BYTES: u64 = 64 * 1024;
const MAX_EXCERPT_CHARS: usize = 512;

pub(super) struct DocumentSource {
    pool: PgPool,
    store: LocalFsStore,
    workspace: WorkspaceId,
    selected: Vec<Candidate>,
}

fn error(reason: impl ToString) -> ContextBrokerError {
    ContextBrokerError::Source {
        source: SOURCE.into(),
        reason: reason.to_string(),
    }
}

impl DocumentSource {
    pub(super) fn open(
        workspace: &WorkspaceId,
        ids: &[String],
    ) -> Result<Self, ContextBrokerError> {
        let dsn = std::env::var("RP_PG_DSN")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| error("set RP_PG_DSN for document mode"))?;
        let pool = open_pool(&PgConfig {
            dsn,
            max_connections: 1,
        })
        .map_err(error)?;
        let mut source = Self {
            pool,
            store: LocalFsStore::from_env(),
            workspace: workspace.clone(),
            selected: Vec::new(),
        };
        let mut seen = HashSet::new();
        for raw_id in ids {
            if seen.insert(raw_id) {
                let id = DocumentId::try_new(raw_id.clone()).map_err(error)?;
                source.selected.push(source.candidate(&id)?);
            }
        }
        Ok(source)
    }

    fn candidate(&self, id: &DocumentId) -> Result<Candidate, ContextBrokerError> {
        let revision =
            text_revision(&self.pool, self.workspace.as_str(), id, None).map_err(error)?;
        let summary = if revision.size_bytes > MAX_OBJECT_BYTES {
            String::new()
        } else {
            let text = self.read_text(&revision)?;
            let start = text.trim_start();
            start
                .lines()
                .take_while(|line| !line.trim().is_empty())
                .flat_map(|line| line.trim().chars().chain(std::iter::once(' ')))
                .take(MAX_EXCERPT_CHARS)
                .collect::<String>()
                .trim_end()
                .to_owned()
        };
        Ok(Candidate {
            item_id: format!("{SOURCE}:{id}"),
            kind: ContextItemKind::Doc,
            layer: ContextLayer::L2,
            title: revision.title,
            est_tokens: est_tokens(&summary),
            summary,
            family: None,
            governance: None,
            quality_grade: None,
            reference: ContentRef {
                source: SOURCE.into(),
                ref_id: id.to_string(),
                ref_version: Some(revision.revision_id.to_string()),
                content_hash: Some(revision.content_hash),
                uri: Some(revision.storage_uri),
            },
        })
    }

    fn read_text(&self, revision: &TextRevision) -> Result<String, ContextBrokerError> {
        if revision.size_bytes > MAX_OBJECT_BYTES {
            return Err(error(format!(
                "document exceeds {MAX_OBJECT_BYTES} bytes for text expansion"
            )));
        }
        if revision.storage_uri.strip_prefix("cas://") != Some(revision.content_hash.as_str()) {
            return Err(error("document revision and CAS key disagree"));
        }
        let bytes = self
            .store
            .read_bounded(&revision.storage_uri, MAX_OBJECT_BYTES)
            .map_err(error)?;
        if bytes.contains(&0) {
            return Err(error("document contains a NUL byte"));
        }
        String::from_utf8(bytes).map_err(error)
    }
}

impl ContextSource for DocumentSource {
    fn id(&self) -> &str {
        SOURCE
    }

    fn candidates(
        &self,
        _: &IntentQuery,
        limit: usize,
    ) -> Result<Vec<Candidate>, ContextBrokerError> {
        Ok(self.selected.iter().take(limit).cloned().collect())
    }

    fn load(&self, reference: &ContentRef) -> Result<Content, ContextBrokerError> {
        let id = DocumentId::try_new(reference.ref_id.clone()).map_err(error)?;
        let pin = reference
            .ref_version
            .as_deref()
            .ok_or_else(|| error("document revision pin required"))?;
        let pin = DocumentRevisionId::try_new(pin).map_err(error)?;
        let revision =
            text_revision(&self.pool, self.workspace.as_str(), &id, Some(&pin)).map_err(error)?;
        if reference.content_hash.as_deref() != Some(revision.content_hash.as_str()) {
            return Err(error("pinned document hash changed"));
        }
        let body = self.read_text(&revision)?;
        let mut reference = reference.clone();
        reference.uri = Some(revision.storage_uri);
        Ok(Content {
            reference,
            est_tokens: est_tokens(&body),
            body,
        })
    }
}
