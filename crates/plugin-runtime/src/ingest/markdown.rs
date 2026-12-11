use super::*;

/// document_markdown：Markdown 文档正文（markdown_doc）。
pub fn parse_document_markdown(
    cfg: &KindConfig,
    package_dir: &Path,
    snap: &SnapshotCtx,
) -> Result<(Vec<ExtendedItem>, kp::FilterStats), RuntimeError> {
    let mut items = Vec::new();
    for file in resolve_md_files(package_dir, &cfg.source_path)? {
        let text = std::fs::read_to_string(&file)
            .map_err(|e| RuntimeError::new("io", format!("read {file:?}: {e}")))?;
        let rel = rel_to_package(package_dir, &file);
        let fm = kp::strip_frontmatter(&text);
        let headings = kp::extract_headings(&text);
        let title = fm
            .pairs
            .get("title")
            .cloned()
            .or_else(|| headings.first().map(|h| h.text.clone()))
            .unwrap_or_else(|| {
                file.file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default()
            });
        // 分类路径：h1/h2 级前三个标题（文档级分类，非逐段路径）。
        let category_path: Vec<String> = headings
            .iter()
            .filter(|h| h.level <= 2)
            .take(3)
            .map(|h| h.text.clone())
            .collect();
        let anchor = headings
            .first()
            .map(|h| kp::slugify(&h.text))
            .filter(|s| !s.is_empty());
        let body = fm.body;
        let source_location = json!({
            "file": rel,
            "line": headings.first().map(|h| h.line),
            "anchor": anchor,
        });
        let meta = json!({
            "frontmatter_present": fm.present,
            "frontmatter": fm.pairs,
        });
        items.push(with_snapshot(
            ExtendedItem {
                kind: "document_markdown".to_string(),
                item_key: rel,
                title,
                description: fm.pairs.get("description").cloned(),
                body,
                category_path,
                canonical_url: None,
                source_location,
                meta: Some(meta),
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

/// skill_candidate：Skill/Agent/MCP 候选元数据（skill_frontmatter）。
pub fn parse_skill_candidate(
    cfg: &KindConfig,
    package_dir: &Path,
    snap: &SnapshotCtx,
) -> Result<(Vec<ExtendedItem>, kp::FilterStats), RuntimeError> {
    let mut items = Vec::new();
    for file in resolve_md_files(package_dir, &cfg.source_path)? {
        let text = std::fs::read_to_string(&file)
            .map_err(|e| RuntimeError::new("io", format!("read {file:?}: {e}")))?;
        let rel = rel_to_package(package_dir, &file);
        let fm = kp::strip_frontmatter(&text);
        let name = fm.pairs.get("name").cloned().unwrap_or_else(|| {
            file.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default()
        });
        let description = fm.pairs.get("description").cloned();
        // metadata_only 语义：正文 = 声明的描述（正文列允许短，ADR 第五节）。
        let body = description.clone().unwrap_or_default();
        let source_location = json!({
            "file": rel,
            "line": if fm.present { Some(1u64) } else { None },
            "anchor": kp::slugify(&name),
        });
        let meta = json!({
            "candidate_kind": "skill",
            "frontmatter_present": fm.present,
            "frontmatter": fm.pairs,
        });
        items.push(with_snapshot(
            ExtendedItem {
                kind: "skill_candidate".to_string(),
                item_key: rel,
                title: name,
                description: description.clone(),
                body,
                category_path: Vec::new(),
                canonical_url: None,
                source_location,
                meta: Some(meta),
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
