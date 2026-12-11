use super::*;

/// CVE List V5 parser：官方 CVE 记录目录（合并文件由 builder 从钉定的
/// CVEProject/cvelistV5 检出按年份窗口合并）。只取 CVE ID、官方描述、
/// 受影响产品与引用计数等目录事实；state=PUBLISHED/REJECTED 保留原值，
/// CVSS/PoC/可利用性明确 not assessed。
pub(super) fn parse_cvelist_v5_json(
    cfg: &KindConfig,
    package_dir: &Path,
    snap: &SnapshotCtx,
) -> Result<(Vec<ExtendedItem>, kp::FilterStats), RuntimeError> {
    let root = package_dir.canonicalize().map_err(|e| {
        RuntimeError::new(
            "ingest_source_open_failed",
            format!("canonicalize package root: {e}"),
        )
    })?;
    let candidate = package_dir.join(&cfg.source_path);
    let path = candidate.canonicalize().map_err(|e| {
        RuntimeError::new(
            "ingest_source_open_failed",
            format!("resolve CVE V5 source {candidate:?}: {e}"),
        )
    })?;
    if !path.starts_with(&root) {
        return Err(RuntimeError::new(
            "ingest_source_path_escape",
            "CVE V5 source path resolves outside the pinned package",
        ));
    }
    let size = std::fs::metadata(&path)
        .map_err(|e| {
            RuntimeError::new(
                "ingest_source_read_failed",
                format!("stat CVE V5 source: {e}"),
            )
        })?
        .len();
    if size == 0 || size > MAX_CVE_V5_BYTES {
        return Err(RuntimeError::new(
            "ingest_source_size_invalid",
            format!("CVE V5 JSON size {size} is outside 1..={MAX_CVE_V5_BYTES} bytes"),
        ));
    }
    let bytes = std::fs::read(&path).map_err(|e| {
        RuntimeError::new(
            "ingest_source_read_failed",
            format!("read CVE V5 JSON: {e}"),
        )
    })?;
    let feed: Value = serde_json::from_slice(&bytes).map_err(|e| {
        RuntimeError::new(
            "ingest_source_parse_failed",
            format!("parse CVE V5 JSON: {e}"),
        )
    })?;
    require_upstream_commit(cfg, "CVE V5")?;
    let data_version = feed
        .get("dataVersion")
        .and_then(Value::as_str)
        .filter(|s| s.starts_with("5."))
        .ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_schema_invalid",
                "CVE V5 dataVersion missing or not 5.x",
            )
        })?;
    let records = feed
        .get("cveRecords")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_schema_invalid",
                "CVE V5 cveRecords array missing",
            )
        })?;
    let declared_count = feed.get("count").and_then(Value::as_u64).ok_or_else(|| {
        RuntimeError::new(
            "ingest_source_schema_invalid",
            "CVE V5 count missing or invalid",
        )
    })?;
    if declared_count != records.len() as u64 || records.is_empty() {
        return Err(RuntimeError::new(
            "ingest_source_count_mismatch",
            format!(
                "CVE V5 count={declared_count}, actual records={}",
                records.len()
            ),
        ));
    }
    let mut seen = std::collections::HashSet::with_capacity(records.len());
    let mut items = Vec::with_capacity(records.len());
    for record in records {
        let metadata = record.get("cveMetadata").ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_schema_invalid",
                "CVE V5 record missing cveMetadata",
            )
        })?;
        let cve_id = metadata
            .get("cveId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| is_cve_identifier(s))
            .ok_or_else(|| {
                RuntimeError::new(
                    "ingest_source_schema_invalid",
                    format!(
                        "CVE V5 record cveId missing or invalid: {:?}",
                        metadata.get("cveId")
                    ),
                )
            })?;
        if !seen.insert(cve_id.to_string()) {
            return Err(RuntimeError::new(
                "ingest_source_duplicate_key",
                format!("CVE V5 duplicate record for {cve_id}"),
            ));
        }
        let state = metadata
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("UNKNOWN");
        let assigner = metadata
            .get("assignerShortName")
            .and_then(Value::as_str)
            .unwrap_or("");
        let published = metadata
            .get("datePublished")
            .and_then(Value::as_str)
            .unwrap_or("");
        let containers = record.get("containers").and_then(Value::as_object);
        let (en_description, affected, reference_count) = containers
            .map(|c| {
                let cna = c.get("cna").cloned().unwrap_or(Value::Null);
                let en_description = cna
                    .get("descriptions")
                    .and_then(Value::as_array)
                    .and_then(|ds| {
                        ds.iter()
                            .find(|d| d.get("lang").and_then(Value::as_str) == Some("en"))
                    })
                    .and_then(|d| d.get("value"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_default();
                let affected: Vec<String> = cna
                    .get("affected")
                    .and_then(Value::as_array)
                    .map(|rows| {
                        rows.iter()
                            .filter_map(|r| {
                                let vendor = r.get("vendor").and_then(Value::as_str).unwrap_or("");
                                let product =
                                    r.get("product").and_then(Value::as_str).unwrap_or("");
                                if product.is_empty() {
                                    None
                                } else if vendor.is_empty() {
                                    Some(product.to_string())
                                } else {
                                    Some(format!("{vendor} {product}"))
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let reference_count = cna
                    .get("references")
                    .and_then(Value::as_array)
                    .map(|rs| rs.len())
                    .unwrap_or(0);
                (en_description, affected, reference_count)
            })
            .unwrap_or_default();
        let year = cve_id.split('-').nth(1).unwrap_or("");
        let body = format!(
            "CVE record (state {state}); affected products: {}; references: {reference_count}; CVSS: not asserted by this catalog projection; PoC status: not assessed",
            if affected.is_empty() {
                "not listed".to_string()
            } else {
                affected.join("; ")
            }
        );
        items.push(with_snapshot(
            ExtendedItem {
                kind: "catalog_entry".to_string(),
                item_key: cve_id.to_string(),
                title: cve_id.to_string(),
                description: if en_description.is_empty() {
                    None
                } else {
                    Some(en_description)
                },
                body,
                category_path: vec!["CVE".to_string(), year.to_string()],
                canonical_url: Some(format!("https://www.cve.org/CVERecord?id={cve_id}")),
                source_location: json!({"file": rel_to_package(package_dir, &path)}),
                meta: Some(json!({
                    "cve_record": {
                        "state": state,
                        "assigner": assigner,
                        "date_published": published,
                        "affected_products": affected,
                        "reference_count": reference_count,
                        "cvss_score": Value::Null,
                        "poc_status": "not_assessed",
                    },
                    "data_version": data_version,
                })),
                license_status: String::new(),
                rights_policy: String::new(),
                source_type: String::new(),
                source_url: String::new(),
                source_path: String::new(),
                source_commit: None,
            },
            cfg,
            snap,
        ));
    }
    Ok((items, kp::FilterStats::default()))
}
