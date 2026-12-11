use super::nuclei::{
    nuclei_template_metadata, nuclei_template_metadata_unavailable, read_nuclei_template_body,
};
use super::*;

// ---------------------------------------------------------------------------
// RTIS 三类采集（P6-5 原逻辑，逐行保留）
// ---------------------------------------------------------------------------

pub(super) fn collect_items(
    declared_kinds: &[String],
    package_dir: &Path,
) -> Result<Vec<CorpusItem>, RuntimeError> {
    let mut items: Vec<CorpusItem> = Vec::new();
    let db_path = package_dir.join("knowledge.db");
    let want_poc = declared_kinds.iter().any(|k| k == "poc");
    let want_skill = declared_kinds.iter().any(|k| k == "skill_md");
    let want_method = declared_kinds.iter().any(|k| k == "method_case");
    let (curated_meta, curated_relations) = if want_poc {
        load_rtis_meta_overlay(package_dir)?
    } else {
        (BTreeMap::new(), BTreeMap::new())
    };

    // 1) knowledge.db（mode=ro 只读，生产文件零改动）。
    if want_poc && db_path.is_file() {
        let conn = database::rusqlite::Connection::open_with_flags(
            &db_path,
            database::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                | database::rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| {
            RuntimeError::new(
                "ingest_source_open_failed",
                format!("open {db_path:?} ro: {e}"),
            )
        })?;
        // Older RTIS snapshots predate verified_note; select a NULL compatibility
        // column when absent so ingestion remains backward-compatible.
        let has_verified_note: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('poc') WHERE name='verified_note')",
                [],
                |row| row.get(0),
            )
            .map_err(|e| {
                RuntimeError::new("ingest_source_read_failed", format!("poc schema: {e}"))
            })?;
        let has_column = |name: &str| -> Result<bool, RuntimeError> {
            conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('poc') WHERE name = ?1)",
                [name],
                |row| row.get(0),
            )
            .map_err(|e| {
                RuntimeError::new(
                    "ingest_source_read_failed",
                    format!("poc schema {name}: {e}"),
                )
            })
        };
        let source_col = if has_column("source")? {
            "source"
        } else {
            "NULL"
        };
        let source_url_col = if has_column("source_url")? {
            "source_url"
        } else {
            "NULL"
        };
        let path_col = if has_column("path")? { "path" } else { "NULL" };
        let verified_note_col = if has_verified_note {
            "verified_note"
        } else {
            "NULL"
        };
        let poc_sql = format!(
            "SELECT id, code, title, content, usage, description, kind, category, cve,
                    component, versions, severity, language, tags, verified, {verified_note_col},
                    {source_col}, {source_url_col}, {path_col}
             FROM poc ORDER BY id"
        );
        let mut stmt = conn.prepare(&poc_sql).map_err(|e| {
            RuntimeError::new("ingest_source_read_failed", format!("poc table: {e}"))
        })?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, Option<String>>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<String>>(11)?,
                    r.get::<_, Option<String>>(12)?,
                    r.get::<_, Option<String>>(13)?,
                    r.get::<_, i64>(14)?,
                    r.get::<_, Option<String>>(15)?,
                    r.get::<_, Option<String>>(16)?,
                    r.get::<_, Option<String>>(17)?,
                    r.get::<_, Option<String>>(18)?,
                ))
            })
            .map_err(|e| {
                RuntimeError::new("ingest_source_read_failed", format!("poc query: {e}"))
            })?;
        for row in rows {
            let (
                id,
                code,
                title,
                content,
                usage,
                description,
                kind,
                category,
                cve,
                component,
                versions,
                severity,
                language,
                tags,
                verified,
                verified_note,
                source,
                source_url,
                source_path,
            ) = row.map_err(|e| {
                RuntimeError::new("ingest_source_read_failed", format!("poc row: {e}"))
            })?;
            let content_body = content.filter(|s| !s.trim().is_empty());
            // Nuclei rows intentionally keep `poc.content` empty and point to the
            // installed official template tree. Read only the known template root,
            // only for the trusted source marker, and only YAML files under 2 MiB.
            // If the local template tree is absent (e.g. another platform), retain
            // the existing usage/description fallback instead of failing ingestion.
            let template_body = if content_body.is_none()
                && category.as_deref() == Some("nuclei")
                && source.as_deref() == Some("nuclei")
                && source_url.as_deref()
                    == Some("https://github.com/projectdiscovery/nuclei-templates")
            {
                source_path.as_deref().and_then(read_nuclei_template_body)
            } else {
                None
            };
            let (body, body_source) = if let Some(body) = content_body {
                (body, "knowledge.db.content")
            } else if let Some(body) = template_body {
                (body, "nuclei_template_file")
            } else if let Some(body) = usage.clone().filter(|s| !s.trim().is_empty()) {
                (body, "poc.usage")
            } else if let Some(body) = description.clone().filter(|s| !s.trim().is_empty()) {
                (body, "poc.description")
            } else {
                (String::new(), "empty")
            };
            // Preserve the upstream verification caveat and descriptive summary.
            // A boolean `verified=true` alone can overstate partial verification
            // (e.g. only a self-account path was tested, not arbitrary third parties).
            let mut meta = json!({
                "code": code, "kind": kind, "category": category, "cve": cve,
                "component": component, "versions": versions, "severity": severity,
                "language": language, "tags": tags, "verified": verified != 0,
                "verified_note": verified_note, "description": description, "usage": usage,
                "source": source, "source_url": source_url, "source_path": source_path,
                "body_source": body_source,
            });
            if category.as_deref() == Some("nuclei")
                && source.as_deref() == Some("nuclei")
                && source_url.as_deref()
                    == Some("https://github.com/projectdiscovery/nuclei-templates")
            {
                // Keep the raw YAML as the searchable body, while exposing its
                // stable fields separately for filtering and structured retrieval.
                // Summary fallbacks are never parsed as if they were template YAML.
                if body_source == "nuclei_template_file" {
                    meta["nuclei_template"] = nuclei_template_metadata(&body);
                } else {
                    meta["nuclei_template"] = nuclei_template_metadata_unavailable();
                    meta["nuclei_template"]["template_path"] = json!(source_path);
                }
            }
            if let Some(curated) = curated_meta.get(&id) {
                apply_curation_metadata(&mut meta, curated);
            }
            if let Some(code) = code.as_deref() {
                if let Some(edges) = curated_relations.get(code) {
                    meta["curation_relations"] = json!(edges);
                }
            }
            let body_len = body.len();
            items.push((
                "poc".to_string(),
                title,
                Some(id.to_string()),
                body,
                body_len,
                Some(meta),
            ));
        }
    }

    // 2) skills/*.md（确定性排序）。
    if want_skill {
        let skills = package_dir.join("skills");
        if skills.is_dir() {
            let mut files: Vec<_> = std::fs::read_dir(&skills)
                .map_err(|e| RuntimeError::new("io", format!("read_dir skills: {e}")))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_file() && p.extension().map(|e| e == "md").unwrap_or(false))
                .collect();
            files.sort();
            for path in files {
                let title = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let body = std::fs::read_to_string(&path)
                    .map_err(|e| RuntimeError::new("io", format!("read {path:?}: {e}")))?;
                let body_len = body.len();
                items.push(("skill_md".to_string(), title, None, body, body_len, None));
            }
        }
    }

    // 3) pocs/ 递归全部文件（确定性排序）。
    if want_method {
        let pocs = package_dir.join("pocs");
        if pocs.is_dir() {
            let mut files = Vec::new();
            collect_files(&pocs, &mut files)?;
            files.sort();
            for path in files {
                let relative = path.strip_prefix(&pocs).unwrap_or(&path);
                if is_generated_method_case_noise(relative) {
                    continue;
                }
                let rel = relative.to_string_lossy().to_string();
                let body = std::fs::read(&path)
                    .map_err(|e| RuntimeError::new("io", format!("read {path:?}: {e}")))?;
                let body = String::from_utf8_lossy(&body).to_string();
                // Empty files and generated `stub` notes are not useful retrieval
                // documents. Their source files remain untouched in the RTIS tree.
                if body.trim().is_empty()
                    || (path.file_name().is_some_and(|name| name == "NOTES.md")
                        && body
                            .lines()
                            .any(|line| line.trim().starts_with("> 状态: `stub`")))
                {
                    continue;
                }
                let title = rel;
                let body_len = body.len();
                items.push(("method_case".to_string(), title, None, body, body_len, None));
            }
        }
    }
    Ok(items)
}

type RtIsCurationOverlay = (BTreeMap<i64, Value>, BTreeMap<String, Vec<Value>>);

/// Load the platform-owned curation overlay without mutating the protected RTIS DB.
/// Existing RTIS k_meta rows always win; overlay rows only fill metadata gaps.
pub(super) fn load_rtis_meta_overlay(
    package_dir: &Path,
) -> Result<RtIsCurationOverlay, RuntimeError> {
    let path = package_dir.join("curation/k_meta_overlay.json");
    if !path.is_file() {
        return Ok((BTreeMap::new(), BTreeMap::new()));
    }
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| RuntimeError::new("curation_overlay_read_failed", format!("{path:?}: {e}")))?;
    let root: Value = serde_json::from_str(&raw)
        .map_err(|e| RuntimeError::new("curation_overlay_invalid", format!("{path:?}: {e}")))?;
    if root.get("schema_version").and_then(Value::as_i64) != Some(1) {
        return Err(RuntimeError::new(
            "curation_overlay_invalid",
            format!("unsupported schema_version in {path:?}"),
        ));
    }
    let mut metadata = BTreeMap::new();
    for entry in root
        .get("entries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let id = entry
            .get("knowledge_id")
            .and_then(Value::as_i64)
            .ok_or_else(|| {
                RuntimeError::new(
                    "curation_overlay_invalid",
                    "entry missing integer knowledge_id",
                )
            })?;
        if metadata.insert(id, entry.clone()).is_some() {
            return Err(RuntimeError::new(
                "curation_overlay_invalid",
                format!("duplicate knowledge_id {id} in {path:?}"),
            ));
        }
    }
    let mut relations: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for edge in root
        .get("relations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        for endpoint in ["src", "dst"] {
            if let Some(key) = edge.get(endpoint).and_then(Value::as_str) {
                relations
                    .entry(key.to_string())
                    .or_default()
                    .push(edge.clone());
            }
        }
    }
    Ok((metadata, relations))
}

/// Apply RIP-owned curation metadata to the searchable projection only.
/// The RTIS source database remains read-only and retains its original note.
pub(super) fn apply_curation_metadata(meta: &mut Value, curated: &Value) {
    if curated.get("redact_verified_note").and_then(Value::as_bool) == Some(true) {
        let replacement = curated
            .get("redacted_verified_note")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or("[REDACTED: sensitive verification evidence]");
        meta["verified_note"] = json!(replacement);
    }
    for field in [
        "evidence_level",
        "lifecycle",
        "dedup_status",
        "source_integrity",
        "verification_result",
        "independent_knowledge_status",
        "missing_evidence",
        "source_path",
        "source_commit",
        "evidence_refs",
    ] {
        if let Some(value) = curated.get(field) {
            meta[field] = value.clone();
        }
    }
    meta["curation"] = curated.clone();
}

/// Exclude generated/interpreter artifacts and hidden corpus indexes from the
/// method-case retrieval corpus. This is an ingest-only filter: source files are
/// never removed or modified.
pub(super) fn is_generated_method_case_noise(relative: &Path) -> bool {
    if relative
        .components()
        .any(|component| component.as_os_str() == "__pycache__")
    {
        return true;
    }
    let Some(name) = relative.file_name() else {
        return true;
    };
    if name.to_string_lossy().starts_with('.') || name == "gen_notes.py" {
        return true;
    }
    matches!(
        relative.extension().and_then(|ext| ext.to_str()),
        Some("pyc" | "pyo")
    )
}

pub(super) fn collect_files(
    dir: &Path,
    out: &mut Vec<std::path::PathBuf>,
) -> Result<(), RuntimeError> {
    for entry in std::fs::read_dir(dir)
        .map_err(|e| RuntimeError::new("io", format!("read_dir {dir:?}: {e}")))?
    {
        let entry = entry.map_err(|e| RuntimeError::new("io", format!("entry: {e}")))?;
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}
