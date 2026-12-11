use super::*;

#[derive(Debug)]
struct RtisCandidateRow {
    id: i64,
    code: String,
    title: String,
    kind: Option<String>,
    category: Option<String>,
    cve: Option<String>,
    component: Option<String>,
    versions: Option<String>,
    severity: Option<String>,
    language: Option<String>,
    source: Option<String>,
    source_url: Option<String>,
    tags: Option<String>,
    legacy_verified: i64,
    updated_at: Option<String>,
    evidence_level: Option<String>,
    knowledge_lifecycle: Option<String>,
}

/// Index non-Nuclei RTIS assets as explicit candidates, never as trusted POCs.
/// The loader reads metadata only: it deliberately excludes content, usage,
/// verified_note and local source files from the retrieval projection.
pub(super) fn load_candidate_weapons(
    export: &crate::neutral::NeutralExport,
    overlay_path: &Path,
    docs: &mut Vec<IndexDoc>,
) -> Result<(), SearchError> {
    let raw = std::fs::read_to_string(overlay_path).map_err(|e| {
        SearchError::IndexNotReady(format!(
            "cannot read RTIS curation overlay {}: {e}",
            overlay_path.display()
        ))
    })?;
    let overlay: serde_json::Value = serde_json::from_str(&raw).map_err(|e| {
        SearchError::IndexNotReady(format!(
            "invalid RTIS curation overlay {}: {e}",
            overlay_path.display()
        ))
    })?;
    let curated_ids: std::collections::HashSet<i64> = overlay
        .get("entries")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            entry
                .get("knowledge_id")
                .and_then(serde_json::Value::as_i64)
        })
        .collect();
    // REJECTED 台账决策的排除面（batch_review apply 写入的可选键；
    // 缺键 = 旧行为不变）。
    let excluded_ids: std::collections::HashSet<i64> = overlay
        .get("excluded_knowledge_ids")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_i64)
        .collect();

    // 内核不再触碰 domain 库：候选面来自中性导出，字段名由本 crate 自己定义。
    // 排序与「排除 nuclei 源」都在导出侧完成（rtis-kit::export），这里只重建。
    let rows: Vec<RtisCandidateRow> = export
        .rows
        .iter()
        .map(|poc| RtisCandidateRow {
            id: poc.id,
            code: poc.code.clone(),
            title: poc.title.clone(),
            kind: poc.kind.clone(),
            category: poc.category.clone(),
            cve: poc.cve.clone(),
            component: poc.component.clone(),
            versions: poc.versions.clone(),
            severity: poc.severity.clone(),
            language: poc.language.clone(),
            source: poc.source.clone(),
            source_url: poc.source_url.clone(),
            tags: poc.tags.clone(),
            legacy_verified: poc.verified,
            updated_at: poc.updated_at.clone(),
            evidence_level: poc.evidence_level.clone(),
            knowledge_lifecycle: poc.lifecycle.clone(),
        })
        .collect();
    // 候选面里的条目若已在 overlay 明确审核/排除，则不在候选通道重复出现
    // （沿用上面从 overlay 读出的两个集合）。

    for row in rows {
        let RtisCandidateRow {
            id,
            code,
            title,
            kind,
            category,
            cve,
            component,
            versions,
            severity,
            language,
            source,
            source_url,
            tags,
            legacy_verified,
            updated_at,
            evidence_level,
            knowledge_lifecycle,
        } = row;
        if curated_ids.contains(&id) || excluded_ids.contains(&id) {
            continue;
        }
        let mut topics = parse_topics(tags.as_deref());
        if let Some(raw_tags) = tags.as_deref() {
            if topics.is_empty() {
                topics.extend(
                    raw_tags
                        .split(',')
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        .map(str::to_string),
                );
            }
        }
        let mut add_topic = |value: Option<String>| {
            if let Some(value) = value.filter(|v| !v.trim().is_empty()) {
                if !topics
                    .iter()
                    .any(|existing| existing.eq_ignore_ascii_case(&value))
                {
                    topics.push(value);
                }
            }
        };
        add_topic(kind.clone());
        add_topic(category.clone());
        add_topic(component.clone());
        add_topic(cve.clone());
        add_topic(severity.clone());
        add_topic(source.clone());
        let cve_ids: Vec<String> = cve
            .as_deref()
            .unwrap_or("")
            .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-'))
            .map(str::trim)
            .filter(|token| {
                let upper = token.to_ascii_uppercase();
                upper.starts_with("CVE-")
                    && upper.len() >= 13
                    && upper.len() <= 27
                    && upper[4..8].bytes().all(|b| b.is_ascii_digit())
                    && upper[9..].bytes().all(|b| b.is_ascii_digit())
            })
            .map(str::to_ascii_uppercase)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut missing = Vec::new();
        if source_url
            .as_deref()
            .map(str::trim)
            .filter(|v| v.starts_with("http://") || v.starts_with("https://"))
            .is_none()
        {
            missing.push("source_url_missing".to_string());
        }
        if versions
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .is_none()
        {
            missing.push("affected_versions_missing".to_string());
        }
        let source_urls = source_url
            .into_iter()
            .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
            .collect();
        let is_true_poc = kind
            .as_deref()
            .map(|v| v.eq_ignore_ascii_case("poc"))
            .unwrap_or(false);
        docs.push(IndexDoc {
            resource_id: format!("rtis:weapon-candidate:{id}"),
            name: title,
            description: None,
            canonical_url: format!("rtis://weapon-candidate/{id}"),
            resource_type: "rtis_weapon_candidate".to_string(),
            lifecycle: "DISCOVERED".to_string(),
            governance: "CANDIDATE".to_string(),
            license_status: "UNKNOWN".to_string(),
            maintenance_status: "UNKNOWN".to_string(),
            topics,
            language,
            evidence_level,
            knowledge_lifecycle,
            poc_category: category,
            poc_severity: severity,
            poc_cve_id: cve.clone(),
            poc_verification_result: Some(if legacy_verified == 1 { "legacy_claim_only" } else { "not_assessed" }.to_string()),
            poc_source_integrity: Some("unknown".to_string()),
            poc_dedup_status: Some("unreviewed".to_string()),
            poc_independent_knowledge_status: Some("unreviewed".to_string()),
            poc_missing_evidence: missing,
            poc_review_gate: Some("Candidate only: review provenance, license, affected versions, safety and reproducibility before activation.".to_string()),
            poc_source_urls: source_urls,
            identity: Some(crate::model::SearchIdentity {
                entity_type: if is_true_poc { Some("poc".to_string()) } else { None },
                canonical_key: if is_true_poc { Some(format!("rtis:poc:{id}")) } else { None },
                source_system: Some("rtis".to_string()),
                source_entity_id: Some(id.to_string()),
                source_version: updated_at.or_else(|| Some("rtis-snapshot".to_string())),
                vulnerability_ids: cve_ids,
                ..crate::model::SearchIdentity::default()
            }),
            ..IndexDoc::default()
        });
        let _ = code; // Stable RTIS ID is the identity; code is intentionally not exported.
    }
    Ok(())
}

type CuratedPocRow = (
    i64,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Append only POCs explicitly present in the RIP curation overlay.
/// Only metadata columns are selected from RTIS. POC body, description, usage,
/// verified_note and other free-form verification material are not read.
pub(super) fn load_curated_pocs(
    export: &crate::neutral::NeutralExport,
    overlay_path: &Path,
    docs: &mut Vec<IndexDoc>,
) -> Result<(), SearchError> {
    let raw = std::fs::read_to_string(overlay_path).map_err(|e| {
        SearchError::IndexNotReady(format!(
            "cannot read RTIS curation overlay {}: {e}",
            overlay_path.display()
        ))
    })?;
    let overlay: serde_json::Value = serde_json::from_str(&raw).map_err(|e| {
        SearchError::IndexNotReady(format!(
            "invalid RTIS curation overlay {}: {e}",
            overlay_path.display()
        ))
    })?;
    if overlay
        .get("schema_version")
        .and_then(serde_json::Value::as_i64)
        != Some(1)
    {
        return Err(SearchError::IndexNotReady(
            "unsupported RTIS curation overlay schema_version".into(),
        ));
    }
    let entries = overlay
        .get("entries")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| {
            SearchError::IndexNotReady("RTIS curation overlay entries must be an array".into())
        })?;
    let relations = overlay
        .get("relations")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| {
            SearchError::IndexNotReady("RTIS curation overlay relations must be an array".into())
        })?;
    let mut code_to_id = std::collections::HashMap::<String, String>::new();
    let mut seen_ids = std::collections::HashSet::<i64>::new();
    for entry in entries {
        let id = entry
            .get("knowledge_id")
            .and_then(serde_json::Value::as_i64)
            .ok_or_else(|| {
                SearchError::IndexNotReady("curation entry has invalid knowledge_id".into())
            })?;
        let code = entry
            .get("code")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                SearchError::IndexNotReady(format!("curation entry {id} has no code"))
            })?;
        if !seen_ids.insert(id) {
            return Err(SearchError::IndexNotReady(format!(
                "duplicate POC ID in curation overlay: {id}"
            )));
        }
        if code_to_id
            .insert(code.to_string(), id.to_string())
            .is_some()
        {
            return Err(SearchError::IndexNotReady(format!(
                "duplicate POC code in curation overlay: {code}"
            )));
        }
    }
    let external_entities = overlay
        .get("external_entities")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    let external_codes: std::collections::HashSet<String> = external_entities
        .iter()
        .filter_map(|entity| entity.get("code").and_then(serde_json::Value::as_str))
        .map(str::to_string)
        .collect();
    let mut related = std::collections::HashMap::<String, Vec<String>>::new();
    let mut related_external = std::collections::HashMap::<String, Vec<String>>::new();
    for edge in relations {
        let (Some(src), Some(dst), Some(kind)) = (
            edge.get("src").and_then(serde_json::Value::as_str),
            edge.get("dst").and_then(serde_json::Value::as_str),
            edge.get("type").and_then(serde_json::Value::as_str),
        ) else {
            return Err(SearchError::IndexNotReady(
                "curation relation has invalid endpoints/type".into(),
            ));
        };
        let src_id = code_to_id.get(src);
        let dst_id = code_to_id.get(dst);
        if src_id.is_none() && dst_id.is_none() {
            continue;
        }
        if src_id.is_none() && !external_codes.contains(src) {
            return Err(SearchError::IndexNotReady(format!(
                "unresolved curation relation source: {src}"
            )));
        }
        if dst_id.is_none() && !external_codes.contains(dst) {
            return Err(SearchError::IndexNotReady(format!(
                "unresolved curation relation target: {dst}"
            )));
        }
        match (src_id, dst_id) {
            (Some(src_id), Some(dst_id)) => {
                related
                    .entry(src_id.clone())
                    .or_default()
                    .push(format!("{kind}:{dst_id}"));
                related
                    .entry(dst_id.clone())
                    .or_default()
                    .push(format!("{kind}:{src_id}"));
            }
            (Some(src_id), None) => related_external
                .entry(src_id.clone())
                .or_default()
                .push(format!("{kind}:{dst}")),
            (None, Some(dst_id)) => related_external
                .entry(dst_id.clone())
                .or_default()
                .push(format!("{kind}:{src}")),
            (None, None) => {}
        }
    }
    // 内核只在中性导出里找行 —— 不看 domain 库，也不知道 code 存在哪一列。
    let by_id: std::collections::HashMap<i64, &crate::neutral::NeutralPoc> =
        export.rows.iter().map(|poc| (poc.id, poc)).collect();
    let mut rows: Vec<CuratedPocRow> = Vec::with_capacity(entries.len());
    for entry in entries {
        let id = entry
            .get("knowledge_id")
            .and_then(serde_json::Value::as_i64)
            .expect("validated above");
        let expected_code = entry
            .get("code")
            .and_then(serde_json::Value::as_str)
            .expect("validated above");
        let Some(poc) = by_id.get(&id) else {
            return Err(SearchError::IndexNotReady(format!(
                "curation overlay 引用的 POC {id}（{expected_code}）不在中性导出里：\n                 overlay 与导出不是同一快照，请用同一版 `rt poc export-index` 重新导出后再建索引"
            )));
        };
        if poc.code != expected_code {
            return Err(SearchError::IndexNotReady(format!(
                "curation overlay 的 POC {id} code=`{expected_code}`，但中性导出里是 `{}`：\n                 overlay 与导出不是同一快照（code 是 overlay 与导出之间的稳定锚，必须一致）",
                poc.code
            )));
        }
        rows.push((
            poc.id,
            poc.code.clone(),
            poc.title.clone(),
            poc.kind.clone(),
            poc.category.clone(),
            poc.cve.clone(),
            poc.component.clone(),
            poc.severity.clone(),
            poc.tags.clone(),
        ));
    }
    for (id, _code, title, kind, category, cve, component, severity, tags) in rows {
        let entry = entries
            .iter()
            .find(|e| e.get("knowledge_id").and_then(serde_json::Value::as_i64) == Some(id))
            .expect("entry matched row");
        let string_field = |key: &str| {
            entry
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        };
        let category = category.filter(|value| !value.trim().is_empty());
        let cve = cve.filter(|value| !value.trim().is_empty());
        let component = component.filter(|value| !value.trim().is_empty());
        let severity = severity.filter(|value| !value.trim().is_empty());
        let mut topics = Vec::<String>::new();
        let mut add = |value: Option<String>| {
            if let Some(value) = value.filter(|s| !s.trim().is_empty()) {
                if !topics.iter().any(|v| v.eq_ignore_ascii_case(&value)) {
                    topics.push(value);
                }
            }
        };
        for raw_tags in [
            tags,
            string_field("technology_tags"),
            string_field("method_tags"),
            string_field("archetypes"),
        ]
        .into_iter()
        .flatten()
        {
            if let Ok(values) = serde_json::from_str::<Vec<String>>(&raw_tags) {
                for value in values {
                    add(Some(value));
                }
            } else {
                for value in raw_tags.split(',').map(str::trim).filter(|v| !v.is_empty()) {
                    add(Some(value.to_string()));
                }
            }
        }
        add(category.clone());
        add(component.clone());
        add(cve.clone());
        add(severity.clone());
        add(string_field("original_category"));
        add(string_field("normalized_type"));
        let mut related_ids = related.remove(&id.to_string()).unwrap_or_default();
        related_ids.sort();
        related_ids.dedup();
        let source_path = string_field("source_path");
        let source_commit = string_field("source_commit");
        let mut related_entities = related_external.remove(&id.to_string()).unwrap_or_default();
        related_entities.sort();
        related_entities.dedup();
        docs.push(IndexDoc {
            resource_id: format!("rtis:poc:{id}"),
            name: title,
            description: None,
            canonical_url: format!("rtis://poc/{id}"),
            resource_type: "rtis_poc".to_string(),
            lifecycle: "CURATED".to_string(),
            governance: "ACTIVE".to_string(),
            quality_final_score: None,
            quality_grade: None,
            license_status: "UNKNOWN".to_string(),
            maintenance_status: "UNKNOWN".to_string(),
            topics,
            language: kind,
            source_sections: source_path.iter().cloned().collect(),
            source_repositories: Vec::new(),
            nuclei_severity: None,
            nuclei_protocols: Vec::new(),
            nuclei_cve_ids: Vec::new(),
            nuclei_cwe_ids: Vec::new(),
            nuclei_tags: Vec::new(),
            evidence_level: string_field("evidence_level"),
            knowledge_lifecycle: string_field("lifecycle"),
            poc_category: category,
            poc_severity: severity,
            poc_cve_id: cve.clone(),
            source_path,
            source_commit,
            identity: Some(crate::model::SearchIdentity {
                entity_type: Some("poc".to_string()),
                canonical_key: Some(format!("rtis:poc:{id}")),
                source_system: Some("rtis".to_string()),
                source_entity_id: Some(id.to_string()),
                source_version: Some("curation-overlay-v1".to_string()),
                vulnerability_ids: cve.iter().map(|value| value.to_ascii_uppercase()).collect(),
                ..crate::model::SearchIdentity::default()
            }),
            related_poc_ids: related_ids,
            related_entities,
            poc_source_integrity: string_field("source_integrity"),
            poc_verification_result: string_field("verification_result"),
            poc_dedup_status: string_field("dedup_status"),
            poc_independent_knowledge_status: string_field("independent_knowledge_status"),
            poc_missing_evidence: entry
                .get("missing_evidence")
                .and_then(serde_json::Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
            poc_evidence_refs: entry
                .get("evidence_refs")
                .and_then(serde_json::Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
            poc_review_gate: string_field("review_gate"),
            poc_source_urls: entry
                .get("source_urls")
                .and_then(serde_json::Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        });
    }
    Ok(())
}
