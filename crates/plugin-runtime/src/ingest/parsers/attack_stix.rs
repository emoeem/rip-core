use super::*;

/// ATT&CK STIX parser：enterprise-attack.json bundle 的 attack-pattern 对象
/// 按 Technique ID（Txxxx[.xxx]）建立目录条目；revoked/deprecated 排除；
/// 只取官方名称/描述/kill chain 阶段/平台，不做任何推理或映射。
pub(super) fn parse_attack_stix_json(
    cfg: &KindConfig,
    package_dir: &Path,
    snap: &SnapshotCtx,
) -> Result<(Vec<ExtendedItem>, kp::FilterStats), RuntimeError> {
    // 上层（Plugin Orchestrator）已用钉住 ToolRun 解码并注入 bundle 时，
    // 本层不再读盘；直跑路径（CLI/测试）保持原语义。
    if let Some(bundle) = &snap.attack_stix_bundle {
        // 上层注入 = 已经过来源权利闸的路径：metadata_only 决策下正文必须留空，
        // 只保留标题/URL/元数据（retrieval 的 http 抓取受同一 scope 约束）。
        // 本地直跑路径（CLI/单测）无权利决策，保持既有正文语义。
        return parse_attack_stix_objects(
            &bundle.objects,
            cfg,
            snap,
            &format!("{}::decoded", cfg.source_path),
            true,
        );
    }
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
            format!("resolve ATT&CK STIX source {candidate:?}: {e}"),
        )
    })?;
    if !path.starts_with(&root) {
        return Err(RuntimeError::new(
            "ingest_source_path_escape",
            "ATT&CK STIX source path resolves outside the pinned package",
        ));
    }
    let size = std::fs::metadata(&path)
        .map_err(|e| {
            RuntimeError::new(
                "ingest_source_read_failed",
                format!("stat ATT&CK STIX source: {e}"),
            )
        })?
        .len();
    if size == 0 || size > MAX_ATTACK_STIX_BYTES {
        return Err(RuntimeError::new(
            "ingest_source_size_invalid",
            format!("ATT&CK STIX JSON size {size} is outside 1..={MAX_ATTACK_STIX_BYTES} bytes"),
        ));
    }
    let bytes = std::fs::read(&path).map_err(|e| {
        RuntimeError::new(
            "ingest_source_read_failed",
            format!("read ATT&CK STIX JSON: {e}"),
        )
    })?;
    let bundle: Value = serde_json::from_slice(&bytes).map_err(|e| {
        RuntimeError::new(
            "ingest_source_parse_failed",
            format!("parse ATT&CK STIX JSON: {e}"),
        )
    })?;
    require_upstream_commit(cfg, "ATT&CK STIX")?;
    if bundle.get("type").and_then(Value::as_str) != Some("bundle") {
        return Err(RuntimeError::new(
            "ingest_source_schema_invalid",
            "ATT&CK STIX source is not a STIX bundle",
        ));
    }
    let objects = bundle
        .get("objects")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_schema_invalid",
                "ATT&CK STIX bundle objects array missing",
            )
        })?;
    let label = rel_to_package(package_dir, &path);
    parse_attack_stix_objects(objects, cfg, snap, &label, false)
}

pub(super) fn parse_attack_stix_objects(
    objects: &[Value],
    cfg: &KindConfig,
    snap: &SnapshotCtx,
    source_label: &str,
    metadata_only_body: bool,
) -> Result<(Vec<ExtendedItem>, kp::FilterStats), RuntimeError> {
    let is_technique_id = |value: &str| -> bool {
        match value.split_once('.') {
            Some((base, sub)) => {
                base.len() == 5
                    && base.starts_with('T')
                    && base[1..].bytes().all(|b| b.is_ascii_digit())
                    && sub.len() == 3
                    && sub.bytes().all(|b| b.is_ascii_digit())
            }
            None => {
                value.len() == 5
                    && value.starts_with('T')
                    && value[1..].bytes().all(|b| b.is_ascii_digit())
            }
        }
    };
    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::new();
    for obj in objects {
        if obj.get("type").and_then(Value::as_str) != Some("attack-pattern") {
            continue;
        }
        if obj.get("revoked").and_then(Value::as_bool) == Some(true)
            || obj.get("x_mitre_deprecated").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        let ext_id = obj
            .get("external_references")
            .and_then(Value::as_array)
            .and_then(|rs| {
                rs.iter()
                    .find(|r| r.get("source_name").and_then(Value::as_str) == Some("mitre-attack"))
            })
            .and_then(|r| r.get("external_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| is_technique_id(s))
            .ok_or_else(|| {
                RuntimeError::new(
                    "ingest_source_schema_invalid",
                    "ATT&CK attack-pattern missing a valid mitre-attack external_id",
                )
            })?;
        if !seen.insert(ext_id.to_string()) {
            return Err(RuntimeError::new(
                "ingest_source_duplicate_key",
                format!("ATT&CK duplicate technique external_id {ext_id}"),
            ));
        }
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                RuntimeError::new(
                    "ingest_source_schema_invalid",
                    format!("ATT&CK technique {ext_id} missing name"),
                )
            })?;
        let description = obj.get("description").and_then(Value::as_str).unwrap_or("");
        let domain = obj
            .get("x_mitre_domains")
            .and_then(Value::as_array)
            .and_then(|ds| ds.first())
            .and_then(Value::as_str)
            .unwrap_or("enterprise-attack");
        let phase = obj
            .get("kill_chain_phases")
            .and_then(Value::as_array)
            .and_then(|ps| ps.first())
            .and_then(|p| p.get("phase_name"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let platforms: Vec<String> = obj
            .get("x_mitre_platforms")
            .and_then(Value::as_array)
            .map(|ps| {
                ps.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let url = match ext_id.split_once('.') {
            Some((base, sub)) => format!("https://attack.mitre.org/techniques/{base}/{sub}/"),
            None => format!("https://attack.mitre.org/techniques/{ext_id}/"),
        };
        items.push(with_snapshot(
            ExtendedItem {
                kind: "catalog_entry".to_string(),
                item_key: ext_id.to_string(),
                title: name.to_string(),
                description: None,
                // 技术 ID 必须进正文首行：检索索引的 FTS 文本取 title 与
                // body 前 200 字符，ID 只在 item_key 会导致「按 T1059 查不到
                // T1059 自身」（对手技术 ID 是主查询面）。
                // metadata_only 权利下正文整列为空：描述文本本身是受许可约束的
                // 内容，只允许留标题/外部 ID/URL/元数据。
                body: if metadata_only_body {
                    String::new()
                } else {
                    format!("Technique {ext_id}: {name}\n\n{description}")
                },
                category_path: vec!["ATT&CK".to_string(), domain.to_string()],
                canonical_url: Some(url),
                source_location: json!({"file": source_label}),
                meta: Some(json!({
                    "attack_technique": {
                        "domain": domain,
                        "kill_chain_phase": phase,
                        "platforms": platforms,
                        "has_detection_field": obj.get("x_mitre_detection").is_some(),
                    }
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
    if items.is_empty() {
        return Err(RuntimeError::new(
            "ingest_source_schema_invalid",
            "ATT&CK STIX bundle contains no non-revoked attack-pattern objects",
        ));
    }
    Ok((items, kp::FilterStats::default()))
}
