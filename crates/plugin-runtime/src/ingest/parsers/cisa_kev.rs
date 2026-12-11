use super::*;

/// CISA KEV JSON parser：只导入官方目录的漏洞元数据，不导入或执行 PoC。
/// 每条记录以 CVE ID 作为稳定键；CVSS/EPSS/PoC 状态明确留空或未评估，
/// 避免把 KEV 收录误读为 CVSS 分数、PoC 可用性或目标当前仍易受攻击。
pub(super) fn parse_cisa_kev_json(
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
            format!("resolve CISA KEV source {candidate:?}: {e}"),
        )
    })?;
    if !path.starts_with(&root) {
        return Err(RuntimeError::new(
            "ingest_source_path_escape",
            "CISA KEV source path resolves outside the pinned package",
        ));
    }
    let size = std::fs::metadata(&path)
        .map_err(|e| {
            RuntimeError::new(
                "ingest_source_read_failed",
                format!("stat CISA KEV source: {e}"),
            )
        })?
        .len();
    if size == 0 || size > MAX_CISA_KEV_BYTES {
        return Err(RuntimeError::new(
            "ingest_source_size_invalid",
            format!("CISA KEV JSON size {size} is outside 1..={MAX_CISA_KEV_BYTES} bytes"),
        ));
    }
    let bytes = std::fs::read(&path).map_err(|e| {
        RuntimeError::new(
            "ingest_source_read_failed",
            format!("read CISA KEV JSON: {e}"),
        )
    })?;
    let feed: Value = serde_json::from_slice(&bytes).map_err(|e| {
        RuntimeError::new(
            "ingest_source_parse_failed",
            format!("parse CISA KEV JSON: {e}"),
        )
    })?;
    let upstream_commit = cfg
        .source_commit
        .as_deref()
        .filter(|value| value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_provenance_invalid",
                "CISA KEV parser requires a full 40-character upstream Git commit pin",
            )
        })?;
    let catalog_version = feed
        .get("catalogVersion")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_schema_invalid",
                "CISA KEV catalogVersion missing",
            )
        })?;
    let date_released = feed
        .get("dateReleased")
        .and_then(Value::as_str)
        .filter(|s| s.len() >= 20 && s.as_bytes().get(10) == Some(&b'T'))
        .ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_schema_invalid",
                "CISA KEV dateReleased missing or not an ISO date-time",
            )
        })?;
    let vulnerabilities = feed
        .get("vulnerabilities")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_schema_invalid",
                "CISA KEV vulnerabilities array missing",
            )
        })?;
    let declared_count = feed.get("count").and_then(Value::as_u64).ok_or_else(|| {
        RuntimeError::new(
            "ingest_source_schema_invalid",
            "CISA KEV count missing or invalid",
        )
    })?;
    if declared_count != vulnerabilities.len() as u64 || vulnerabilities.is_empty() {
        return Err(RuntimeError::new(
            "ingest_source_count_mismatch",
            format!(
                "CISA KEV count={declared_count}, actual records={}",
                vulnerabilities.len()
            ),
        ));
    }

    let mut seen = std::collections::HashSet::with_capacity(vulnerabilities.len());
    let mut items = Vec::with_capacity(vulnerabilities.len());
    for (index, record) in vulnerabilities.iter().enumerate() {
        let field = |name: &str| {
            record
                .get(name)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        };
        let cve_id = field("cveID").ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_record_invalid",
                format!("CISA KEV record {index}: cveID missing"),
            )
        })?;
        if !is_cve_identifier(cve_id) || !seen.insert(cve_id.to_string()) {
            return Err(RuntimeError::new(
                "ingest_source_record_invalid",
                format!("CISA KEV record {index}: invalid or duplicate CVE ID {cve_id:?}"),
            ));
        }
        let vendor = field("vendorProject").ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: vendorProject missing"),
            )
        })?;
        let product = field("product").ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: product missing"),
            )
        })?;
        let vulnerability_name = field("vulnerabilityName").ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: vulnerabilityName missing"),
            )
        })?;
        let short_description = field("shortDescription").ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: shortDescription missing"),
            )
        })?;
        let date_added = field("dateAdded").ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: dateAdded missing"),
            )
        })?;
        if !is_iso_date(date_added) {
            return Err(RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: invalid dateAdded {date_added:?}"),
            ));
        }
        let due_date = field("dueDate").ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: dueDate missing"),
            )
        })?;
        if !is_iso_date(due_date) {
            return Err(RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: invalid dueDate {due_date:?}"),
            ));
        }
        let required_action = field("requiredAction").ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: requiredAction missing"),
            )
        })?;
        for optional_string in ["knownRansomwareCampaignUse", "forensicTriage", "notes"] {
            if record
                .get(optional_string)
                .is_some_and(|value| !value.is_string())
            {
                return Err(RuntimeError::new(
                    "ingest_source_record_invalid",
                    format!("{cve_id}: {optional_string} must be a string when present"),
                ));
            }
        }
        let ransomware_use = field("knownRansomwareCampaignUse").unwrap_or("Unknown");
        if !matches!(ransomware_use, "Known" | "Unknown") {
            return Err(RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: unexpected ransomware-use value {ransomware_use:?}"),
            ));
        }
        let forensic_triage = field("forensicTriage").unwrap_or("Unknown");
        if !matches!(forensic_triage, "Yes" | "No" | "Unknown") {
            return Err(RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: unexpected forensicTriage value {forensic_triage:?}"),
            ));
        }
        let notes = field("notes");
        let cwes = match record.get("cwes") {
            None => Vec::new(),
            Some(Value::Array(values)) => values
                .iter()
                .map(|value| {
                    value.as_str().map(str::to_string).ok_or_else(|| {
                        RuntimeError::new(
                            "ingest_source_record_invalid",
                            format!("{cve_id}: each CWE value must be a string"),
                        )
                    })
                })
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => {
                return Err(RuntimeError::new(
                    "ingest_source_record_invalid",
                    format!("{cve_id}: cwes must be an array when present"),
                ));
            }
        };
        if cwes.iter().any(|cwe| !is_cwe_identifier(cwe)) {
            return Err(RuntimeError::new(
                "ingest_source_record_invalid",
                format!("{cve_id}: invalid CWE value in {cwes:?}"),
            ));
        }
        let title = format!("{cve_id} — {vulnerability_name}");
        let description = if short_description.is_empty() {
            None
        } else {
            Some(short_description.to_string())
        };
        let body = format!(
            "CISA Known Exploited Vulnerabilities (KEV)\nCVE: {cve_id}\nVendor: {vendor}\nProduct: {product}\nVulnerability: {vulnerability_name}\nDate added: {date_added}\nDue date: {}\nKnown ransomware campaign use: {ransomware_use}\nForensic triage (BOD 26-04): {forensic_triage}\nCWE: {}\nDescription: {short_description}\nRequired action: {required_action}\nNotes: {}\nCatalog version: {catalog_version}\nCatalog released: {date_released}\nCVSS: not supplied by the KEV feed\nEPSS: not supplied by the KEV feed\nPoC status: not assessed\nCurrent target status: not tested",
            due_date,
            if cwes.is_empty() { "not supplied".to_string() } else { cwes.join(", ") },
            notes.unwrap_or("none"),
        );
        let meta = json!({
            "cve_record": {
                "schema": "cisa-kev-v1",
                "cve_id": cve_id,
                "source_authority": "CISA",
                "record_type": "known_exploited",
                "known_exploited": true,
                "vendor_project": vendor,
                "product": product,
                "vulnerability_name": vulnerability_name,
                "short_description": short_description,
                "date_added": date_added,
                "due_date": due_date,
                "known_ransomware_campaign_use": ransomware_use,
                "forensic_triage": forensic_triage,
                "required_action": required_action,
                "notes": notes,
                "cwes": cwes,
                "catalog_version": catalog_version,
                "catalog_date_released": date_released,
                "cvss_score": null,
                "cvss_severity": "not_provided_by_kev",
                "epss_score": null,
                "epss_percentile": null,
                "poc_status": "not_assessed",
                "current_target_status": "not_tested"
            }
        });
        items.push(ExtendedItem {
            kind: "catalog_entry".to_string(),
            item_key: cve_id.to_string(),
            title,
            description,
            body,
            category_path: vec!["CISA KEV".to_string(), vendor.to_string(), product.to_string()],
            canonical_url: Some(format!("https://www.cisa.gov/known-exploited-vulnerabilities-catalog?field_cve={cve_id}")),
            source_location: json!({"file": cfg.source_path, "record_index": index, "catalog_version": catalog_version}),
            meta: Some(meta),
            license_status: snap.license_status.clone(),
            rights_policy: cfg.license_policy.clone(),
            source_type: "git".to_string(),
            source_url: "https://github.com/cisagov/kev-data".to_string(),
            source_path: cfg.source_path.clone(),
            source_commit: Some(upstream_commit.to_string()),
        });
    }
    Ok((items, kp::FilterStats::default()))
}
