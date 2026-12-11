use super::*;

pub(super) fn parse_catalog_markdown_entries(
    cfg: &KindConfig,
    package_dir: &Path,
    snap: &SnapshotCtx,
) -> Result<(Vec<ExtendedItem>, kp::FilterStats), RuntimeError> {
    let mut items = Vec::new();
    let mut total_stats = kp::FilterStats::default();
    for file in resolve_md_files(package_dir, &cfg.source_path)? {
        let text = std::fs::read_to_string(&file)
            .map_err(|e| RuntimeError::new("io", format!("read {file:?}: {e}")))?;
        let rel = rel_to_package(package_dir, &file);
        let headings = kp::extract_headings(&text);
        let (links, stats) = kp::extract_markdown_links(&text);
        total_stats.scheme_rejected += stats.scheme_rejected;
        total_stats.no_scheme += stats.no_scheme;
        for link in links {
            let Some(canonical) = kp::normalize_url(&link.url) else {
                continue;
            };
            let title = if link.text.trim().is_empty() {
                canonical.clone()
            } else {
                link.text.trim().to_string()
            };
            let category_path = kp::heading_path_at(&headings, link.line);
            let anchor = category_path.last().map(|h| kp::slugify(h));
            let body = if link.description.is_empty() {
                title.clone()
            } else {
                format!("{}: {}", title, link.description)
            };
            let source_location = json!({
                "file": rel,
                "line": link.line,
                "anchor": anchor,
            });
            let meta = json!({
                "raw_link_text": link.text,
                "in_table": link.in_table,
                "resource_kind": "link",
            });
            items.push(with_snapshot(
                ExtendedItem {
                    kind: "catalog_entry".to_string(),
                    item_key: canonical,
                    title,
                    description: if link.description.is_empty() {
                        None
                    } else {
                        Some(link.description)
                    },
                    body,
                    category_path,
                    canonical_url: Some(link.url),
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
    }
    Ok((items, total_stats))
}
