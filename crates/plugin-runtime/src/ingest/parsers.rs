use super::*;

/// 40 位上游 Git commit 钉（cisa/cvelist/attack 三 parser 共用门槛）。
mod attack_stix;
mod catalog_markdown;
mod cisa_kev;
mod cvelist_v5;
mod pocindex_kev;

/// catalog_entry：链接目录条目（markdown_links）。
pub fn parse_catalog_entry(
    cfg: &KindConfig,
    package_dir: &Path,
    snap: &SnapshotCtx,
) -> Result<(Vec<ExtendedItem>, kp::FilterStats), RuntimeError> {
    match cfg.parser.as_str() {
        "markdown_links" => {
            catalog_markdown::parse_catalog_markdown_entries(cfg, package_dir, snap)
        }
        "cisa_kev_json" => cisa_kev::parse_cisa_kev_json(cfg, package_dir, snap),
        "pocindex_kev_json" => pocindex_kev::parse_pocindex_kev_json(cfg, package_dir, snap),
        "cvelist_v5_json" => cvelist_v5::parse_cvelist_v5_json(cfg, package_dir, snap),
        "attack_stix_json" => attack_stix::parse_attack_stix_json(cfg, package_dir, snap),
        other => Err(RuntimeError::new(
            "ingest_kind_parser_mismatch",
            format!("unsupported catalog_entry parser {other:?}"),
        )),
    }
}

pub(super) fn require_upstream_commit(
    cfg: &KindConfig,
    source: &str,
) -> Result<String, RuntimeError> {
    cfg.source_commit
        .as_deref()
        .filter(|value| value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_string)
        .ok_or_else(|| {
            RuntimeError::new(
                "ingest_source_provenance_invalid",
                format!("{source} parser requires a full 40-character upstream Git commit pin"),
            )
        })
}

pub(super) fn is_cve_identifier(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("CVE-") else {
        return false;
    };
    let Some((year, sequence)) = rest.split_once('-') else {
        return false;
    };
    year.len() == 4
        && year.bytes().all(|b| b.is_ascii_digit())
        && (4..=19).contains(&sequence.len())
        && sequence.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn is_cwe_identifier(value: &str) -> bool {
    let Some(sequence) = value.strip_prefix("CWE-") else {
        return false;
    };
    !sequence.is_empty() && sequence.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn is_iso_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| matches!(i, 4 | 7) || b.is_ascii_digit())
}
