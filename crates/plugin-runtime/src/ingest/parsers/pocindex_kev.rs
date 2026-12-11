use super::*;

/// PoC Index CVE enrichment parser：只导入 CVSS/EPSS/公告链接与 Nuclei 元数据，不导入 PoC 正文。
/// 所有评分保留原始来源字段；PoC Index KEV membership 仅表示该 CVE 出现在聚合索引中。
pub(super) fn parse_pocindex_kev_json(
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
            format!("canonicalize PoC Index JSON: {e}"),
        )
    })?;
    if !path.starts_with(&root) || !path.is_file() {
        return Err(RuntimeError::new(
            "ingest_source_path_invalid",
            "PoC Index JSON path escapes the package or is not a file",
        ));
    }
    const MAX_BYTES: u64 = 16 * 1024 * 1024;
    let size = std::fs::metadata(&path)
        .map_err(|e| RuntimeError::new("io", format!("stat {path:?}: {e}")))?
        .len();
    if size == 0 || size > MAX_BYTES {
        return Err(RuntimeError::new(
            "ingest_source_size_invalid",
            format!("PoC Index JSON size {size} is outside 1..={MAX_BYTES}"),
        ));
    }
    let bytes =
        std::fs::read(&path).map_err(|e| RuntimeError::new("io", format!("read {path:?}: {e}")))?;
    let payload: Value = serde_json::from_slice(&bytes).map_err(|e| {
        RuntimeError::new(
            "ingest_source_json_invalid",
            format!("parse PoC Index JSON: {e}"),
        )
    })?;
    if payload.get("schema").and_then(Value::as_str) != Some("pocindex-kev-enrichment-v1") {
        return Err(RuntimeError::new(
            "ingest_source_schema_invalid",
            "unsupported PoC Index enrichment schema",
        ));
    }
    let repo_commit = cfg
        .source_commit
        .as_deref()
        .filter(|value| value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_provenance_invalid",
                "PoC Index parser requires a full 40-character repository commit pin",
            )
        })?;
    let snapshot = payload.get("snapshot").ok_or_else(|| {
        RuntimeError::new(
            "ingest_source_snapshot_invalid",
            "PoC Index snapshot metadata missing",
        )
    })?;
    if snapshot.get("repository").and_then(Value::as_str)
        != Some("https://github.com/0xMarcio/pocindex")
        || snapshot.get("repository_commit").and_then(Value::as_str) != Some(repo_commit)
        || snapshot.get("cdn").and_then(Value::as_str) != Some("https://pocindex.io")
    {
        return Err(RuntimeError::new(
            "ingest_source_snapshot_invalid",
            "PoC Index snapshot repository/commit/CDN does not match the pinned source",
        ));
    }
    let retrieved_at = snapshot
        .get("retrieved_at")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !retrieved_at.contains('T') {
        return Err(RuntimeError::new(
            "ingest_source_snapshot_invalid",
            "PoC Index retrieved_at must be an ISO-8601 timestamp",
        ));
    }
    let files = snapshot
        .get("files")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_snapshot_invalid",
                "PoC Index file provenance missing",
            )
        })?;
    for name in ["kev.json", "epss.json", "cve_metadata.json", "nuclei.json"] {
        let file = files.get(name).and_then(Value::as_object).ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_snapshot_invalid",
                format!("PoC Index file provenance missing {name}"),
            )
        })?;
        let sha = file
            .get("sha256")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(RuntimeError::new(
                "ingest_source_snapshot_invalid",
                format!("PoC Index {name} SHA-256 is invalid"),
            ));
        }
        if file.get("bytes").and_then(Value::as_u64).unwrap_or(0) == 0
            || file
                .get("url")
                .and_then(Value::as_str)
                .is_none_or(|url| !url.starts_with("https://pocindex.io/"))
        {
            return Err(RuntimeError::new(
                "ingest_source_snapshot_invalid",
                format!("PoC Index {name} file provenance is incomplete"),
            ));
        }
    }
    let records = payload
        .get("records")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_schema_invalid",
                "PoC Index records array missing",
            )
        })?;
    let count = payload.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
    if records.is_empty() || records.len() != count || records.len() > 2_000 {
        return Err(RuntimeError::new(
            "ingest_source_count_mismatch",
            format!(
                "PoC Index count {count} does not match {} records",
                records.len()
            ),
        ));
    }
    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::with_capacity(records.len());
    for record in records {
        let cve_id = record
            .get("cve_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !is_cve_identifier(cve_id) || !seen.insert(cve_id.to_string()) {
            return Err(RuntimeError::new(
                "ingest_source_record_invalid",
                format!("invalid or duplicate PoC Index CVE ID: {cve_id:?}"),
            ));
        }
        let cisa_date_added = record
            .get("cisa_date_added")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !is_iso_date(cisa_date_added) {
            return Err(RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: invalid CISA date_added"),
            ));
        }
        let kev_present = record
            .get("pocindex_kev_present")
            .and_then(Value::as_bool)
            .ok_or_else(|| {
                RuntimeError::new(
                    "ingest_source_record_invalid",
                    format!("{cve_id}: pocindex_kev_present must be boolean"),
                )
            })?;
        let kev_value = record
            .get("pocindex_kev_value")
            .filter(|value| !value.is_null());
        if kev_present != kev_value.is_some() || kev_value.is_some_and(|value| !value.is_array()) {
            return Err(RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: PoC Index KEV membership/value mismatch"),
            ));
        }
        let optional_score = |key: &str| -> Result<Option<f64>, RuntimeError> {
            match record.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(value) => {
                    let score = value.as_f64().ok_or_else(|| {
                        RuntimeError::new(
                            "ingest_source_record_invalid",
                            format!("{cve_id}: {key} must be numeric"),
                        )
                    })?;
                    if !(0.0..=1.0).contains(&score) {
                        return Err(RuntimeError::new(
                            "ingest_source_record_invalid",
                            format!("{cve_id}: {key} outside 0..=1"),
                        ));
                    }
                    Ok(Some(score))
                }
            }
        };
        let epss_score = optional_score("epss_score")?;
        let epss_percentile = optional_score("epss_percentile")?;
        if epss_score.is_some() != epss_percentile.is_some() {
            return Err(RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: EPSS score and percentile must both be present or absent"),
            ));
        }
        let cvss_values = record
            .get("cvss_assessments")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                RuntimeError::new(
                    "ingest_source_record_invalid",
                    format!("{cve_id}: cvss_assessments must be an array"),
                )
            })?;
        let mut cvss_assessments = Vec::with_capacity(cvss_values.len());
        for assessment in cvss_values {
            let version = assessment
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let score = assessment
                .get("score")
                .and_then(Value::as_f64)
                .ok_or_else(|| {
                    RuntimeError::new(
                        "ingest_source_record_invalid",
                        format!("{cve_id}: CVSS score missing"),
                    )
                })?;
            let severity = assessment
                .get("severity")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let vector = assessment
                .get("vector")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let source = assessment
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let assessment_type = assessment
                .get("assessment_type")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !matches!(version, "2.0" | "3.0" | "3.1" | "4.0")
                || !(0.0..=10.0).contains(&score)
                || !matches!(severity, "NONE" | "LOW" | "MEDIUM" | "HIGH" | "CRITICAL")
                || vector.is_empty()
                || source.is_empty()
                || assessment_type.is_empty()
            {
                return Err(RuntimeError::new(
                    "ingest_source_record_invalid",
                    format!("{cve_id}: malformed CVSS assessment"),
                ));
            }
            cvss_assessments.push(assessment.clone());
        }
        let advisory_values = record
            .get("advisories")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                RuntimeError::new(
                    "ingest_source_record_invalid",
                    format!("{cve_id}: advisories must be an array"),
                )
            })?;
        let mut advisories = Vec::with_capacity(advisory_values.len());
        for advisory in advisory_values {
            let url = advisory
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let tags = advisory
                .get("tags")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    RuntimeError::new(
                        "ingest_source_record_invalid",
                        format!("{cve_id}: advisory tags must be an array"),
                    )
                })?;
            if !(url.starts_with("https://") || url.starts_with("http://"))
                || tags.iter().any(|tag| !tag.is_string())
            {
                return Err(RuntimeError::new(
                    "ingest_source_record_invalid",
                    format!("{cve_id}: malformed advisory URL/tags"),
                ));
            }
            advisories.push(advisory.clone());
        }
        let nuclei_metadata = record
            .get("nuclei_metadata")
            .filter(|value| !value.is_null());
        if let Some(nuclei) = nuclei_metadata {
            let severity = nuclei
                .get("severity")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !matches!(
                severity,
                "info" | "low" | "medium" | "high" | "critical" | "unknown"
            ) {
                return Err(RuntimeError::new(
                    "ingest_source_record_invalid",
                    format!("{cve_id}: invalid Nuclei severity"),
                ));
            }
            if let Some(score) = nuclei.get("cvss").filter(|value| !value.is_null()) {
                let score = score.as_f64().ok_or_else(|| {
                    RuntimeError::new(
                        "ingest_source_record_invalid",
                        format!("{cve_id}: Nuclei CVSS must be numeric"),
                    )
                })?;
                if !(0.0..=10.0).contains(&score) {
                    return Err(RuntimeError::new(
                        "ingest_source_record_invalid",
                        format!("{cve_id}: Nuclei CVSS outside 0..=10"),
                    ));
                }
            }
        }
        let title = format!("{cve_id} — PoC Index risk enrichment");
        let mut body = format!(
            "PoC Index CVE enrichment\nCVE: {cve_id}\nCISA KEV date added: {cisa_date_added}\nPoC Index KEV map membership: {kev_present}\nEPSS score: {}\nEPSS percentile: {}\nCVSS assessments: {}\nAdvisories: {}\n",
            epss_score.map_or_else(|| "not available".to_string(), |v| v.to_string()),
            epss_percentile.map_or_else(|| "not available".to_string(), |v| v.to_string()),
            cvss_assessments.len(),
            advisories.len(),
        );
        for assessment in &cvss_assessments {
            body.push_str(&format!(
                "CVSS {}: {} {} [{}; {}]\n",
                assessment["version"].as_str().unwrap_or_default(),
                assessment["score"].as_f64().unwrap_or_default(),
                assessment["severity"].as_str().unwrap_or_default(),
                assessment["source"].as_str().unwrap_or_default(),
                assessment["assessment_type"].as_str().unwrap_or_default(),
            ));
        }
        if let Some(nuclei) = nuclei_metadata {
            body.push_str(&format!(
                "PoC Index Nuclei metadata: severity={}, CVSS={}, CWE={}\n",
                nuclei
                    .get("severity")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown"),
                nuclei
                    .get("cvss")
                    .map_or("not available".to_string(), |v| v.to_string()),
                nuclei
                    .get("cwe")
                    .and_then(Value::as_str)
                    .unwrap_or("not available"),
            ));
        }
        let meta = json!({
            "pocindex_record": {
                "cve_id": cve_id,
                "cisa_date_added": cisa_date_added,
                "pocindex_kev_present": kev_present,
                "pocindex_kev_value": kev_value,
                "epss_score": epss_score,
                "epss_percentile": epss_percentile,
                "cvss_assessments": cvss_assessments,
                "advisories": advisories,
                "nuclei_metadata": nuclei_metadata,
                "snapshot": snapshot,
            }
        });
        let source_location = json!({"file": cfg.source_path, "snapshot": snapshot});
        items.push(ExtendedItem {
            kind: "catalog_entry".to_string(),
            item_key: cve_id.to_string(),
            title,
            description: Some(
                "CVSS/EPSS and advisory metadata aggregated by PoC Index; no PoC body included"
                    .to_string(),
            ),
            body,
            category_path: vec!["PoC Index".to_string(), "CISA KEV enrichment".to_string()],
            canonical_url: Some("https://github.com/0xMarcio/pocindex".to_string()),
            source_location,
            meta: Some(meta),
            license_status: snap.license_status.clone(),
            rights_policy: cfg.license_policy.clone(),
            source_type: "http_snapshot".to_string(),
            source_url: "https://pocindex.io".to_string(),
            source_path: cfg.source_path.clone(),
            source_commit: Some(repo_commit.to_string()),
        });
    }
    Ok((items, kp::FilterStats::default()))
}
