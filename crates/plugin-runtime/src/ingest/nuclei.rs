use super::*;

pub(super) fn parse_nuclei_template_items_from_root(
    cfg: &KindConfig,
    package_dir: &Path,
    template_root: &Path,
    snap: &SnapshotCtx,
) -> Result<(Vec<ExtendedItem>, kp::FilterStats), RuntimeError> {
    const OFFICIAL_SOURCE_URL: &str = "https://github.com/projectdiscovery/nuclei-templates";
    let source_commit = cfg
        .source_commit
        .as_deref()
        .or(snap.source_commit.as_deref())
        .filter(|commit| commit.len() == 40 && commit.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| {
            RuntimeError::new(
                "nuclei_source_commit_invalid",
                "Nuclei source requires a full 40-character hexadecimal commit pin",
            )
        })?;
    let db_path = package_dir.join(&cfg.source_path);
    let conn = database::rusqlite::Connection::open_with_flags(
        &db_path,
        database::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
            | database::rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| {
        RuntimeError::new(
            "ingest_source_open_failed",
            format!("open RTIS source {db_path:?} ro for Nuclei templates: {e}"),
        )
    })?;
    let mut stmt = conn
        .prepare(
            "SELECT id, code, title, description, usage, severity, cve, tags, path
             FROM poc
             WHERE category = 'nuclei'
               AND source = 'nuclei'
               AND source_url = ?1
             ORDER BY id",
        )
        .map_err(|e| {
            RuntimeError::new("ingest_source_read_failed", format!("Nuclei query: {e}"))
        })?;
    let rows = stmt
        .query_map([OFFICIAL_SOURCE_URL], |r| {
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
            ))
        })
        .map_err(|e| RuntimeError::new("ingest_source_read_failed", format!("Nuclei rows: {e}")))?;

    let mut items = Vec::new();
    for row in rows {
        let (
            id,
            code,
            upstream_title,
            upstream_description,
            usage,
            upstream_severity,
            cve,
            tags,
            path,
        ) = row.map_err(|e| {
            RuntimeError::new("ingest_source_read_failed", format!("Nuclei row: {e}"))
        })?;
        let yaml_body = path
            .as_deref()
            .and_then(|p| read_nuclei_template_body_from_root(template_root, p));
        let body_source = if yaml_body.is_some() {
            "nuclei_template_file"
        } else {
            "body_unavailable"
        };
        let template_meta = yaml_body
            .as_deref()
            .map(nuclei_template_metadata)
            .unwrap_or_else(nuclei_template_metadata_unavailable);
        let title = template_meta
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&upstream_title)
            .to_string();
        let description = template_meta
            .get("description")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .or(upstream_description);
        let severity = template_meta
            .get("severity")
            .and_then(Value::as_str)
            .or(upstream_severity.as_deref())
            .map(str::to_ascii_lowercase);
        let relative_path = path.as_deref().and_then(|value| {
            Path::new(value)
                .strip_prefix(NUCLEI_TEMPLATE_SOURCE_ROOT)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
        });
        let item_key = relative_path
            .clone()
            .filter(|s| !s.is_empty() && !s.starts_with("../"))
            .unwrap_or_else(|| format!("rtis-poc:{id}"));
        let body = yaml_body
            .or(usage)
            .or_else(|| description.clone())
            .unwrap_or_default();
        let protocols = template_meta
            .get("protocols")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let template_tags = template_meta
            .get("tags")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let category_path = std::iter::once("Nuclei".to_string())
            .chain(severity.clone())
            .collect::<Vec<_>>();
        let license_evidence_url = format!("{OFFICIAL_SOURCE_URL}/blob/{source_commit}/LICENSE.md");
        let source_location = json!({
            "file": relative_path,
            "line": 1,
            "anchor": template_meta.get("template_id").and_then(Value::as_str),
        });
        let meta = json!({
            "nuclei_template": template_meta,
            "rtis_source": {
                "poc_id": id,
                "code": code,
                "cve": cve,
                "tags": tags,
                "severity": upstream_severity,
                "source_path": path,
                "body_source": body_source,
            },
            "protocols": protocols,
            "tags": template_tags,
            "source_license": {
                "spdx_id": "MIT",
                "evidence_url": license_evidence_url,
            },
        });
        items.push(ExtendedItem {
            kind: "nuclei_template".to_string(),
            item_key,
            title,
            description,
            body,
            category_path,
            canonical_url: None,
            source_location,
            meta: Some(meta),
            // Nuclei templates are a separate upstream source with a pinned commit.
            license_status: "MIT".to_string(),
            rights_policy: cfg.license_policy.clone(),
            source_type: "git".to_string(),
            source_url: OFFICIAL_SOURCE_URL.to_string(),
            source_path: cfg.source_path.clone(),
            source_commit: Some(source_commit.clone()),
        });
    }
    Ok((items, kp::FilterStats::default()))
}

/// Parse stable Nuclei template fields into a compact, queryable metadata object.
/// The original YAML remains the document body; this projection is additive and
/// deliberately does not infer exploitability or verification from template fields.
pub(super) fn nuclei_template_metadata(body: &str) -> Value {
    let template_content_sha256 = sha256_hex(body.as_bytes());
    let status = |parse_status: &str, yaml_syntax_status: &str, shape_status: &str| {
        json!({
            "parse_status": parse_status,
            "yaml_syntax_status": yaml_syntax_status,
            "template_shape_status": shape_status,
            "detection_validation_status": "NOT_TESTED",
            "template_content_sha256": template_content_sha256,
        })
    };
    let yaml: serde_yaml_ng::Value = match serde_yaml_ng::from_str(body) {
        Ok(value) => value,
        Err(_) => return status("invalid_yaml", "invalid", "invalid_yaml"),
    };
    let root = match serde_json::to_value(yaml) {
        Ok(Value::Object(value)) => Value::Object(value),
        Ok(_) => return status("invalid_template", "valid", "root_not_mapping"),
        Err(_) => return status("invalid_template", "valid", "not_json_compatible"),
    };
    let Some(info) = root.get("info").and_then(Value::as_object) else {
        let has_id = root.get("id").and_then(Value::as_str).is_some();
        return status(
            if has_id {
                "missing_info"
            } else {
                "not_template"
            },
            "valid",
            if has_id {
                "missing_info"
            } else {
                "not_template"
            },
        );
    };
    let Some(template_id) = root.get("id").and_then(Value::as_str) else {
        return status("missing_template_id", "valid", "missing_template_id");
    };

    fn values(value: Option<&Value>, split_commas: bool) -> Vec<String> {
        let mut out = match value {
            Some(Value::String(value)) => {
                if split_commas {
                    value
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect()
                } else {
                    vec![value.trim().to_string()]
                }
            }
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect(),
            Some(value) if value.is_number() || value.is_boolean() => vec![value.to_string()],
            _ => Vec::new(),
        };
        out.sort();
        out.dedup();
        out
    }

    fn collect_named(value: &Value, key: &str, out: &mut Vec<Value>) {
        match value {
            Value::Object(object) => {
                for (name, child) in object {
                    if name == key {
                        match child {
                            Value::Array(items) => out.extend(items.iter().cloned()),
                            Value::Null => {}
                            value => out.push(value.clone()),
                        }
                    }
                    collect_named(child, key, out);
                }
            }
            Value::Array(items) => {
                for item in items {
                    collect_named(item, key, out);
                }
            }
            _ => {}
        }
    }

    const PROTOCOL_KEYS: [&str; 13] = [
        "http",
        "dns",
        "tcp",
        "ssl",
        "websocket",
        "headless",
        "code",
        "javascript",
        "file",
        "network",
        "whois",
        "cloud",
        "workflows",
    ];
    let protocols: Vec<String> = PROTOCOL_KEYS
        .iter()
        .filter(|key| root.get(**key).is_some())
        .map(|key| (*key).to_string())
        .collect();
    let request_count: usize = PROTOCOL_KEYS
        .iter()
        .map(|key| {
            root.get(*key)
                .map(|value| value.as_array().map_or(1, Vec::len))
                .unwrap_or(0)
        })
        .sum();

    let classification = info.get("classification").cloned().unwrap_or(Value::Null);
    let template_metadata = info.get("metadata").cloned().unwrap_or(Value::Null);
    let mut matchers = Vec::new();
    collect_named(&root, "matchers", &mut matchers);
    let mut extractors = Vec::new();
    collect_named(&root, "extractors", &mut extractors);
    let mut projected = status("parsed", "valid", "metadata_projected");
    let fields = json!({
        "template_id": template_id,
        "name": info.get("name").and_then(Value::as_str),
        "author": values(info.get("author"), false),
        "severity": info.get("severity").and_then(Value::as_str)
            .map(str::to_ascii_lowercase),
        "description": info.get("description").and_then(Value::as_str),
        "tags": values(info.get("tags"), true),
        "references": values(info.get("reference"), false),
        "classification": classification,
        "template_metadata": template_metadata,
        "protocols": protocols,
        "request_block_count": request_count,
        "matcher_count": matchers.len(),
        "extractor_count": extractors.len(),
        "matchers": matchers,
        "extractors": extractors,
        "has_flow": root.get("flow").is_some(),
    });
    projected
        .as_object_mut()
        .expect("Nuclei metadata status is a JSON object")
        .extend(
            fields
                .as_object()
                .expect("Nuclei metadata fields are a JSON object")
                .clone(),
        );
    projected
}

pub(super) fn nuclei_template_metadata_unavailable() -> Value {
    json!({
        "parse_status": "body_unavailable",
        "yaml_syntax_status": "unavailable",
        "template_shape_status": "unavailable",
        "detection_validation_status": "NOT_TESTED",
        "template_content_sha256": Value::Null,
    })
}

/// Read a Nuclei template only when its source path maps below the trusted root.
/// Canonicalization rejects traversal and symlinks that escape the root.
pub(super) fn read_nuclei_template_body(source_path: &str) -> Option<String> {
    read_nuclei_template_body_from_root(Path::new(NUCLEI_TEMPLATE_SOURCE_ROOT), source_path)
}

pub(super) fn read_nuclei_template_body_from_root(
    root: &Path,
    source_path: &str,
) -> Option<String> {
    let canonical_root = root.canonicalize().ok()?;
    let relative = Path::new(source_path)
        .strip_prefix(NUCLEI_TEMPLATE_SOURCE_ROOT)
        .ok()?;
    if relative.as_os_str().is_empty()
        || relative.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
        || !matches!(
            relative.extension().and_then(|ext| ext.to_str()),
            Some("yaml" | "yml")
        )
    {
        return None;
    }
    let resolved = canonical_root.join(relative).canonicalize().ok()?;
    if !resolved.starts_with(&canonical_root) || !resolved.is_file() {
        return None;
    }
    if resolved.metadata().ok()?.len() > MAX_NUCLEI_TEMPLATE_BYTES {
        return None;
    }
    std::fs::read_to_string(resolved).ok()
}
