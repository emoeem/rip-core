//! SQLite persistence adapter for plugin knowledge-source ingestion.
//!
//! This module owns the SQLite schema, transaction and snapshot reconciliation
//! details. The parser/orchestrator talks only to [`super::KnowledgeSourceStore`].

use super::*;

pub(super) struct SqliteKnowledgeSourceStore<'a> {
    pool: &'a Pool,
}

impl<'a> SqliteKnowledgeSourceStore<'a> {
    pub(super) fn new(pool: &'a Pool) -> Self {
        Self { pool }
    }
}

impl KnowledgeSourceStore for SqliteKnowledgeSourceStore<'_> {
    fn validate_source_rights(&self, manifest: &Value) -> Result<(), RuntimeError> {
        crate::source_rights::validate_stix_source_rights(self.pool, manifest)
    }

    fn persist(
        &self,
        batch: IngestBatch,
        dry_run: bool,
    ) -> Result<IngestWriteReport, RuntimeError> {
        let IngestBatch {
            plugin_id,
            plugin_version,
            corpus_id,
            rtis_items,
            extended_items,
            nuclei_snapshot_complete,
            created_at,
        } = batch;
        let result = if dry_run {
            self.pool
                .with_conn(|c| -> Result<_, database::rusqlite::Error> {
                    c.execute_batch("SAVEPOINT ingest_dry_run")?;
                    let outcome = (|| {
                        let result = write_all(
                            c,
                            &plugin_id,
                            &plugin_version,
                            &corpus_id,
                            &rtis_items,
                            &extended_items,
                            &created_at,
                        )?;
                        if nuclei_snapshot_complete {
                            reconcile_nuclei_source_snapshot(
                                c,
                                &plugin_id,
                                &plugin_version,
                                &extended_items,
                            )?;
                        }
                        Ok(result)
                    })();
                    let _ = c.execute_batch(
                        "ROLLBACK TO SAVEPOINT ingest_dry_run; RELEASE SAVEPOINT ingest_dry_run;",
                    );
                    outcome
                })
                .map_err(RuntimeError::from)?
        } else {
            self.pool
                .with_tx(|tx| -> Result<_, database::rusqlite::Error> {
                    let result = write_all(
                        tx,
                        &plugin_id,
                        &plugin_version,
                        &corpus_id,
                        &rtis_items,
                        &extended_items,
                        &created_at,
                    )?;
                    if nuclei_snapshot_complete {
                        reconcile_nuclei_source_snapshot(
                            tx,
                            &plugin_id,
                            &plugin_version,
                            &extended_items,
                        )?;
                    }
                    Ok(result)
                })
                .map_err(RuntimeError::from)?
        };
        let (counts, skipped_by_kind, skipped, total_bytes, changed) = result;
        Ok(IngestWriteReport {
            counts,
            skipped_by_kind,
            skipped,
            total_bytes,
            changed,
        })
    }
}

fn reconcile_nuclei_source_snapshot(
    c: &database::rusqlite::Connection,
    plugin_id: &str,
    plugin_version: &str,
    items: &[ExtendedItem],
) -> Result<(), database::rusqlite::Error> {
    let plugin_table_exists: bool = c.query_row(
        "SELECT EXISTS (
            SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'plugin'
         )",
        [],
        |row| row.get(0),
    )?;
    if !plugin_table_exists {
        return Ok(());
    }
    let active_version: bool = c.query_row(
        "SELECT EXISTS (
            SELECT 1 FROM plugin
            WHERE plugin_id = ?1 AND version = ?2 AND is_active = 1
              AND source_uninstalled = 0
              AND state IN ('ENABLED','LOADED','ACTIVE')
         )",
        database::rusqlite::params![plugin_id, plugin_version],
        |row| row.get(0),
    )?;
    if !active_version {
        return Ok(());
    }

    let mut snapshots = BTreeMap::<(String, String), Vec<String>>::new();
    for item in items.iter().filter(|item| item.kind == "nuclei_template") {
        snapshots
            .entry((item.source_url.clone(), item.source_path.clone()))
            .or_default()
            .push(item.item_key.clone());
    }
    for ((source_url, source_path), mut item_keys) in snapshots {
        item_keys.sort();
        item_keys.dedup();
        if item_keys.is_empty() {
            continue;
        }
        let current_keys = serde_json::to_string(&item_keys)
            .map_err(|error| database::rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
        c.execute(
            super::SQL_RECONCILE_NUCLEI_SOURCE_SNAPSHOT,
            database::rusqlite::params![plugin_id, source_url, source_path, current_keys],
        )?;
    }
    Ok(())
}

/// 写步（RTIS 与 SK-1 两写面在同一连接/事务内；dry-run 由调用方 SAVEPOINT 回滚）。
#[allow(clippy::type_complexity)]
pub(super) fn write_all(
    c: &database::rusqlite::Connection,
    plugin_id: &str,
    plugin_version: &str,
    corpus_id: &str,
    rtis_items: &[CorpusItem],
    extended_items: &[ExtendedItem],
    now: &str,
) -> Result<(BTreeMap<String, u64>, BTreeMap<String, u64>, u64, u64, u64), database::rusqlite::Error>
{
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut skipped_by_kind: BTreeMap<String, u64> = BTreeMap::new();
    let mut skipped = 0u64;
    let mut total_bytes = 0u64;
    let mut changed = 0u64;

    // 1) RTIS 三类 → knowledge_ingest（P6-5 原写面，逐字段一致）。
    for (kind, title, source_pk, body, body_bytes, meta) in rtis_items {
        let sha = sha256_hex(body.as_bytes());
        let mut stmt = c.prepare_cached(super::SQL_INSERT_KNOWLEDGE_INGEST)?;
        let source_path = match source_pk {
            Some(pk) => format!("knowledge.db:/poc#{pk}"),
            None => format!(
                "{kind}:{}",
                sha256_hex(title.as_bytes()).get(..12).unwrap_or_default()
            ),
        };
        let n = stmt.execute(database::rusqlite::params![
            plugin_id,
            plugin_version,
            corpus_id,
            kind,
            title,
            source_path,
            source_pk,
            body,
            *body_bytes as i64,
            sha,
            meta.as_ref().map(|m| m.to_string()),
            now,
        ])?;
        if n > 0 {
            *counts.entry(kind.clone()).or_insert(0) += 1;
            total_bytes += *body_bytes as u64;
        } else {
            skipped += 1;
            *skipped_by_kind.entry(kind.clone()).or_insert(0) += 1;
        }
    }

    // 2) SK-1 与 Nuclei 扩展类型 → knowledge_source_entry（011/032）。
    // 同一批次内的重复 item_key 只计 skipped，不误报为跨批次内容变更。
    let mut seen_extended_keys = std::collections::BTreeSet::new();
    for item in extended_items {
        let is_in_pass_duplicate =
            !seen_extended_keys.insert((item.kind.clone(), item.item_key.clone()));
        let sha = sha256_hex(item.body.as_bytes());
        let cat_json = serde_json::to_string(&item.category_path)
            .map_err(|e| database::rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let loc_json = item.source_location.to_string();
        let meta_json = item.meta.as_ref().map(|m| m.to_string());
        let metadata_material = format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
            item.title,
            cat_json,
            loc_json,
            item.description.clone().unwrap_or_default(),
            meta_json.as_deref().unwrap_or_default(),
            item.source_type,
            item.source_url,
            item.source_path,
            item.source_commit.as_deref().unwrap_or_default(),
            item.license_status,
        );
        let metadata_sha = sha256_hex(metadata_material.as_bytes());
        let mut stmt = c.prepare_cached(super::SQL_INSERT_KNOWLEDGE_SOURCE_ENTRY)?;
        let n = stmt.execute(database::rusqlite::params![
            plugin_id,
            plugin_version,
            corpus_id,
            item.kind,
            item.item_key,
            item.title,
            item.description,
            item.body,
            item.body.len() as i64,
            sha,
            metadata_sha,
            cat_json,
            item.canonical_url,
            item.source_type,
            item.source_url,
            item.source_path,
            item.source_commit,
            item.license_status,
            item.rights_policy,
            ReviewStatus::Discovered.as_str(),
            "[]",
            loc_json,
            meta_json,
            now,
            now,
        ])?;
        if n > 0 {
            *counts.entry(item.kind.clone()).or_insert(0) += 1;
            total_bytes += item.body.len() as u64;
        } else {
            // 键已存在：内容变 = changed（不覆盖历史行，ADR 第四节）。
            let existing: Option<(String, String)> = c
                .query_row(
                    "SELECT content_sha256, metadata_sha256 FROM knowledge_source_entry
                     WHERE plugin_id = ?1 AND plugin_version = ?2 AND entry_kind = ?3 AND item_key = ?4",
                    database::rusqlite::params![plugin_id, plugin_version, item.kind, item.item_key],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map(Some)
                .or_else(|e| match e {
                    database::rusqlite::Error::QueryReturnedNoRows => Ok(None),
                    other => Err(other),
                })?;
            let metadata_changed = match existing.as_ref() {
                Some((content_hash, metadata_hash)) => {
                    content_hash != &sha || metadata_hash != &metadata_sha
                }
                None => true,
            };
            if !is_in_pass_duplicate && metadata_changed {
                changed += 1;
            }
            skipped += 1;
            *skipped_by_kind.entry(item.kind.clone()).or_insert(0) += 1;
        }
    }
    Ok((counts, skipped_by_kind, skipped, total_bytes, changed))
}
