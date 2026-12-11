#![cfg(test)]

#[cfg(test)]
use super::nuclei::{nuclei_template_metadata, read_nuclei_template_body_from_root};
use super::source_collection::apply_curation_metadata;
use super::*;

#[test]
fn method_case_ingest_excludes_generated_noise_and_stub_notes() {
    let root = std::env::temp_dir().join(format!("rip-method-filter-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let pocs = root.join("pocs");
    std::fs::create_dir_all(pocs.join("case-a/__pycache__")).unwrap();
    std::fs::create_dir_all(pocs.join("case-b")).unwrap();
    std::fs::create_dir_all(pocs.join("_lib/__pycache__")).unwrap();
    std::fs::write(pocs.join("case-a/poc.sh"), "#!/bin/sh\necho safe\n").unwrap();
    std::fs::write(
        pocs.join("case-b/NOTES.md"),
        "> 状态: `script_ok` — 配套脚本 `poc.sh`\n\n实证说明。\n",
    )
    .unwrap();
    std::fs::write(
        pocs.join("case-a/NOTES.md"),
        "> 状态: `stub` — 只有方法论，无自动脚本。\n",
    )
    .unwrap();
    std::fs::write(pocs.join("_lib/gen_notes.py"), "# internal generator\n").unwrap();
    std::fs::write(
        pocs.join("_lib/__pycache__/gen_notes.cpython-314.pyc"),
        [0, 1, 2],
    )
    .unwrap();
    std::fs::write(pocs.join(".nuclei-index.json"), "{}\n").unwrap();
    std::fs::write(pocs.join("empty.txt"), "  ").unwrap();

    let items = collect_source_items(&["method_case".to_string()], &root).unwrap();
    let titles: Vec<&str> = items.iter().map(|item| item.1.as_str()).collect();
    assert_eq!(titles, vec!["case-a/poc.sh", "case-b/NOTES.md"]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[ignore = "manual end-to-end ingestion against the installed RTIS/Nuclei corpus; disposable in-memory DB"]
fn audit_rtis_nuclei_full_ingest_into_disposable_database() {
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../integrations/rtis");
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../schemas/plugin-manifest/examples/knowledge.rtis-redteam.json");
    let manifest: Value = serde_json::from_slice(&std::fs::read(manifest_path).unwrap()).unwrap();
    let pool = database::Pool::open(database::PoolConfig {
        path: database::DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: std::time::Duration::from_secs(10),
    })
    .unwrap();
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    database::migrate(&pool, &migrations).unwrap();
    let report =
        ingest_knowledge_source_with_opts(&pool, &manifest, &package, &IngestOptions::default())
            .expect("complete RTIS/Nuclei ingestion into disposable memory DB");
    assert_eq!(report.counts.get("nuclei_template"), Some(&14_111));
    let (total, discovered, parsed, invalid, unavailable): (i64, i64, i64, i64, i64) =
            pool.with_conn(|c| {
                c.query_row(
                    "SELECT COUNT(*),
                            SUM(review_status='DISCOVERED'),
                            SUM(json_extract(meta_json,'$.nuclei_template.parse_status')='parsed'),
                            SUM(json_extract(meta_json,'$.nuclei_template.parse_status')='invalid_yaml'),
                            SUM(json_extract(meta_json,'$.nuclei_template.parse_status')='body_unavailable')
                     FROM knowledge_source_entry
                     WHERE plugin_id='knowledge.rtis-redteam' AND entry_kind='nuclei_template'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
            })
            .unwrap();
    assert_eq!(total, 14_111);
    assert_eq!(
        discovered, 14_111,
        "all templates must enter the review queue"
    );
    assert_eq!(parsed, 14_109);
    assert_eq!(invalid, 1);
    assert_eq!(unavailable, 1);
    let legacy_count: i64 = pool
            .with_conn(|c| {
                c.query_row(
                    "SELECT COUNT(*) FROM knowledge_ingest
                     WHERE plugin_id='knowledge.rtis-redteam' AND content_kind IN ('poc','skill_md','method_case')",
                    [],
                    |r| r.get(0),
                )
            })
            .unwrap();
    for code in [
            "n-a-configuration-exposure-spring-cloud-alibaba-actuator-泄露-nacos-凭据-绕过-show-val",
            "com.mltech.sign-签名密钥下发接口未授权利用-自传公钥换回-hmac-key-免签路径清单-rsa-oaep-sha256-aes-256-gcm",
            "明文身份-cookie-伪造-user_id-user_time-无签名即完成鉴权-thinkphp-后台任意用户接管",
        ] {
            let (note, redact_flag): (String, i64) = pool
                .with_conn(|c| {
                    c.query_row(
                        "SELECT json_extract(meta_json,'$.verified_note'),
                                json_extract(meta_json,'$.curation.redact_verified_note')
                         FROM knowledge_ingest
                         WHERE plugin_id='knowledge.rtis-redteam'
                           AND content_kind='poc'
                           AND json_extract(meta_json,'$.code')=?1",
                        [code],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                })
                .unwrap();
            assert!(note.starts_with("[REDACTED:"), "sensitive note leaked for {code}");
            assert_eq!(redact_flag, 1, "redaction marker missing for {code}");
        }

    let overlay: Value = serde_json::from_slice(
        &std::fs::read(package.join("curation/k_meta_overlay.json")).unwrap(),
    )
    .unwrap();
    let overlay_entries = overlay["entries"].as_array().unwrap();
    for entry in overlay_entries {
        let code = entry["code"].as_str().unwrap();
        let projected: String = pool
            .with_conn(|c| {
                c.query_row(
                    "SELECT meta_json FROM knowledge_ingest
                         WHERE plugin_id='knowledge.rtis-redteam'
                           AND content_kind='poc'
                           AND json_extract(meta_json,'$.code')=?1",
                    [code],
                    |r| r.get(0),
                )
            })
            .unwrap_or_else(|e| panic!("missing projected overlay entry {code}: {e}"));
        let projected: Value = serde_json::from_str(&projected).unwrap();
        assert_eq!(
            projected["evidence_level"], entry["evidence_level"],
            "evidence facet mismatch for {code}"
        );
        assert_eq!(
            projected["lifecycle"], entry["lifecycle"],
            "lifecycle facet mismatch for {code}"
        );
        assert_eq!(
            projected["curation"]["source_path"], entry["source_path"],
            "source path mismatch for {code}"
        );
    }
    let relation_count = overlay["relations"].as_array().unwrap().len();
    let projected_relation_count: i64 = pool
        .with_conn(|c| {
            c.query_row(
                "SELECT COUNT(DISTINCT json_extract(meta_json,'$.curation_relations'))
                     FROM knowledge_ingest
                     WHERE plugin_id='knowledge.rtis-redteam'
                       AND content_kind='poc'
                       AND json_type(meta_json,'$.curation_relations')='array'",
                [],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert!(projected_relation_count > 0);
    assert!(relation_count > 0, "overlay relation set must not be empty");
    println!(
            "Disposable RTIS ingest: nuclei_template={} parsed={} invalid_yaml={} body_unavailable={} legacy_rows={} overlay_entries={} relations={} projected_relation_rows={}",
            total, parsed, invalid, unavailable, legacy_count, overlay_entries.len(), relation_count, projected_relation_count
        );
}

#[test]
#[ignore = "manual audit against the installed RTIS/Nuclei corpus; read-only"]
fn audit_rtis_nuclei_template_ingest_projection() {
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../integrations/rtis");
    let cfg = KindConfig {
        source_path: "knowledge.db".to_string(),
        parser: "nuclei_yaml".to_string(),
        license_policy: "approved_only".to_string(),
        max_entries: Some(20_000),
        source_commit: Some("a346d8f00c61bf95bbd30365f12cf923be51ba3d".to_string()),
    };
    let snap = SnapshotCtx {
        license_status: "UNLICENSED".to_string(),
        source_type: "local_dir".to_string(),
        source_url: "local://rtis".to_string(),
        source_commit: None,
        attack_stix_bundle: None,
    };
    let (items, _) = parse_nuclei_template_items_from_root(
        &cfg,
        &package,
        Path::new(NUCLEI_TEMPLATE_SOURCE_ROOT),
        &snap,
    )
    .expect("read-only Nuclei projection");
    let statuses = items
        .iter()
        .fold(BTreeMap::<String, usize>::new(), |mut counts, item| {
            let status = item
                .meta
                .as_ref()
                .and_then(|m| m["nuclei_template"]["parse_status"].as_str())
                .unwrap_or("missing_status");
            *counts.entry(status.to_string()).or_insert(0) += 1;
            counts
        });
    let parsed = statuses.get("parsed").copied().unwrap_or_default();
    let mut keys = std::collections::HashSet::new();
    assert!(items.iter().all(|item| keys.insert(item.item_key.clone())));
    println!(
        "RTIS Nuclei KSE projection: total={} statuses={:?} sample_key={}",
        items.len(),
        statuses,
        items
            .first()
            .map(|item| item.item_key.as_str())
            .unwrap_or("(none)")
    );
    assert!(
        !items.is_empty(),
        "RTIS source query returned no Nuclei templates"
    );
    assert!(parsed > 0, "no template body was recovered");
}

#[test]
fn nuclei_template_parser_reads_only_official_rows_and_keeps_discovered_provenance() {
    let root = std::env::temp_dir().join(format!("rip-nuclei-ingest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let package = root.join("package");
    let templates = root.join("templates");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::create_dir_all(templates.join("cloud/test")).unwrap();
    let yaml = r#"id: cve-2025-12345
info:
  name: Example SQL Injection
  author: alice
  severity: high
  description: SQL injection detection.
  reference:
    - https://nvd.nist.gov/vuln/detail/CVE-2025-12345
  tags: cve,sqli
  classification:
    cve-id: CVE-2025-12345
    cwe-id: CWE-89
http:
  - method: GET
    path:
      - "{{BaseURL}}/item?id=1"
    matchers:
      - type: word
        words: ["sql error"]
"#;
    std::fs::write(templates.join("cloud/test/example.yaml"), yaml).unwrap();

    let db = database::rusqlite::Connection::open(package.join("knowledge.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE poc (
                id INTEGER PRIMARY KEY, code TEXT, title TEXT, description TEXT,
                usage TEXT, severity TEXT, cve TEXT, tags TEXT, path TEXT,
                category TEXT, source TEXT, source_url TEXT
             );",
    )
    .unwrap();
    db.execute(
        "INSERT INTO poc VALUES (1,'nuclei-example','upstream title','fallback description',
                'fallback usage','high','CVE-2025-12345','cve,sqli',
                '/usr/share/nuclei-templates/cloud/test/example.yaml','nuclei','nuclei',
                'https://github.com/projectdiscovery/nuclei-templates')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO poc VALUES (2,'not-nuclei','must not ingest','', '', 'low','', '',
                '/tmp/untrusted.yaml','other','self','https://example.invalid')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO poc VALUES (3,'missing-file','missing body','fallback description',
                'fallback usage','medium','','',
                '/usr/share/nuclei-templates/cloud/test/missing.yaml','nuclei','nuclei',
                'https://github.com/projectdiscovery/nuclei-templates')",
        [],
    )
    .unwrap();
    drop(db);

    let cfg = KindConfig {
        source_path: "knowledge.db".to_string(),
        parser: "nuclei_yaml".to_string(),
        license_policy: "approved_only".to_string(),
        max_entries: None,
        source_commit: Some("a346d8f00c61bf95bbd30365f12cf923be51ba3d".to_string()),
    };
    let snap = SnapshotCtx {
        license_status: "UNLICENSED".to_string(),
        source_type: "local_dir".to_string(),
        source_url: "local://rtis".to_string(),
        source_commit: Some("rtis-commit-must-not-leak".to_string()),
        attack_stix_bundle: None,
    };
    let (items, _) =
        parse_nuclei_template_items_from_root(&cfg, &package, &templates, &snap).unwrap();
    assert_eq!(
        items.len(),
        2,
        "only rows with the official source tuple are accepted"
    );
    let item = &items[0];
    assert_eq!(item.kind, "nuclei_template");
    assert_eq!(item.item_key, "cloud/test/example.yaml");
    assert_eq!(item.title, "Example SQL Injection");
    assert_eq!(
        item.description.as_deref(),
        Some("SQL injection detection.")
    );
    assert_eq!(item.body, yaml);
    assert_eq!(item.source_type, "git");
    assert_eq!(
        item.source_url,
        "https://github.com/projectdiscovery/nuclei-templates"
    );
    assert_eq!(
        item.source_commit.as_deref(),
        Some("a346d8f00c61bf95bbd30365f12cf923be51ba3d"),
        "use the pinned Nuclei revision, not the RTIS commit"
    );
    let invalid_cfg = KindConfig {
        source_commit: Some("a346d8f".to_string()),
        ..cfg.clone()
    };
    let invalid_pin =
        parse_nuclei_template_items_from_root(&invalid_cfg, &package, &templates, &snap)
            .unwrap_err();
    assert_eq!(invalid_pin.code, "nuclei_source_commit_invalid");
    assert_eq!(item.license_status, "MIT");
    assert_eq!(item.rights_policy, "approved_only");
    assert_eq!(
        item.meta.as_ref().unwrap()["nuclei_template"]["classification"]["cve-id"],
        "CVE-2025-12345"
    );
    assert_eq!(
        item.meta.as_ref().unwrap()["nuclei_template"]["severity"],
        "high"
    );
    assert_eq!(
            item.meta.as_ref().unwrap()["source_license"]["evidence_url"],
            "https://github.com/projectdiscovery/nuclei-templates/blob/a346d8f00c61bf95bbd30365f12cf923be51ba3d/LICENSE.md"
        );
    assert!(item.meta.as_ref().unwrap()["source_license"]
        .get("local_package")
        .is_none());
    assert!(item.meta.as_ref().unwrap()["nuclei_template"]
        .get("verified")
        .is_none());
    let unavailable = &items[1];
    let unavailable_meta = &unavailable.meta.as_ref().unwrap()["nuclei_template"];
    assert_eq!(unavailable.body, "fallback usage");
    assert_eq!(unavailable_meta["parse_status"], "body_unavailable");
    assert_eq!(unavailable_meta["yaml_syntax_status"], "unavailable");
    assert_eq!(
        unavailable_meta["detection_validation_status"],
        "NOT_TESTED"
    );
    assert!(unavailable_meta["template_content_sha256"].is_null());

    // Exercise the real KSE writer and migration: parsed templates remain
    // DISCOVERED until a reviewer explicitly approves them.
    let pool = database::Pool::open(database::PoolConfig {
        path: database::DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: std::time::Duration::from_secs(2),
    })
    .unwrap();
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    database::migrate(&pool, &migrations).unwrap();
    let write_counts = pool
        .with_conn(|c| {
            write_all(
                c,
                "knowledge.rtis-redteam",
                "0.2.0",
                "rtis-redteam",
                &[],
                &items,
                "2026-11-26T00:00:00Z",
            )
            .map(|(counts, _, _, _, _)| counts)
        })
        .unwrap();
    assert_eq!(write_counts.get("nuclei_template"), Some(&2));
    let stored: (String, String, String, String) = pool
        .with_conn(|c| {
            c.query_row(
                "SELECT entry_kind, review_status, body, meta_json
                     FROM knowledge_source_entry
                     WHERE plugin_id='knowledge.rtis-redteam'
                       AND item_key='cloud/test/example.yaml'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
        })
        .unwrap();
    assert_eq!(stored.0, "nuclei_template");
    assert_eq!(stored.1, "DISCOVERED");
    assert_eq!(stored.2, yaml);
    assert!(stored.3.contains("CVE-2025-12345"));

    // Metadata-only parser changes are detected, but the existing immutable
    // row is not silently overwritten under the same plugin version.
    let mut metadata_changed_items = items.clone();
    metadata_changed_items[0].meta.as_mut().unwrap()["nuclei_template"]["severity"] =
        json!("critical");
    let changed = pool
        .with_conn(|c| {
            write_all(
                c,
                "knowledge.rtis-redteam",
                "0.2.0",
                "rtis-redteam",
                &[],
                &metadata_changed_items,
                "2026-11-26T00:00:01Z",
            )
            .map(|(_, _, _, _, changed)| changed)
        })
        .unwrap();
    assert_eq!(changed, 1, "metadata hash changes must be detected");
    let persisted_severity: String = pool
        .with_conn(|c| {
            c.query_row(
                "SELECT json_extract(meta_json,'$.nuclei_template.severity')
                     FROM knowledge_source_entry WHERE plugin_id='knowledge.rtis-redteam'",
                [],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(
        persisted_severity, "high",
        "same-version re-ingest must not overwrite historical metadata"
    );

    let _ = std::fs::remove_dir_all(&root);
}

fn nuclei_test_manifest(version: &str, source_commit: &str, max_entries: Option<u64>) -> Value {
    let mut kind = json!({
        "source_path": "knowledge.db",
        "parser": "nuclei_yaml",
        "license_policy": "approved_only",
        "source_commit": source_commit,
    });
    if let Some(max_entries) = max_entries {
        kind["max_entries"] = json!(max_entries);
    }
    json!({
        "id": "knowledge.nuclei-lifecycle",
        "version": version,
        "license": "MIT",
        "permissions": {"data_access": INGEST_PERMISSION_REQUIRED},
        "capabilities": [{
            "type": "knowledge_source",
            "provides": {
                "corpus_id": "nuclei-lifecycle",
                "content_kinds": ["nuclei_template"],
                "kinds": {"nuclei_template": kind},
            }
        }]
    })
}

fn write_nuclei_test_package(package_dir: &Path, template_root: &Path, templates: &[(&str, &str)]) {
    std::fs::create_dir_all(package_dir).unwrap();
    let conn = database::rusqlite::Connection::open(package_dir.join("knowledge.db")).unwrap();
    conn.execute_batch(
        "CREATE TABLE poc (
                id INTEGER PRIMARY KEY, code TEXT, title TEXT, description TEXT,
                usage TEXT, severity TEXT, cve TEXT, tags TEXT, path TEXT,
                category TEXT, source TEXT, source_url TEXT
             );",
    )
    .unwrap();
    for (index, (relative_path, yaml)) in templates.iter().enumerate() {
        let source_path = format!("{NUCLEI_TEMPLATE_SOURCE_ROOT}/{relative_path}");
        let template_path = template_root.join(relative_path);
        std::fs::create_dir_all(template_path.parent().unwrap()).unwrap();
        std::fs::write(template_path, yaml).unwrap();
        conn.execute(
            "INSERT INTO poc VALUES (?1,?2,?3,'fixture description','fixture usage',
                    'low','','',?4,'nuclei','nuclei',
                    'https://github.com/projectdiscovery/nuclei-templates')",
            database::rusqlite::params![
                index as i64 + 1,
                relative_path,
                relative_path,
                source_path
            ],
        )
        .unwrap();
    }
}

fn activate_nuclei_test_version(pool: &Pool, manifest: &Value) {
    let plugin_id = manifest["id"].as_str().unwrap();
    let version = manifest["version"].as_str().unwrap();
    pool.with_conn(|c| -> Result<(), database::rusqlite::Error> {
        c.execute(
            "UPDATE plugin SET is_active = 0 WHERE plugin_id = ?1",
            [plugin_id],
        )?;
        c.execute(
            "INSERT INTO plugin (
                    plugin_id, version, name, kind, description, license, trust_level,
                    state, is_active, source_type, source_ref, manifest_json,
                    created_at, updated_at
                 ) VALUES (?1,?2,?3,'knowledge','Nuclei lifecycle fixture','MIT','official',
                    'ENABLED',1,'git',
                    'https://github.com/projectdiscovery/nuclei-templates',?4,
                    '2026-01-01T00:00:00Z','2026-01-01T00:00:00Z')",
            database::rusqlite::params![
                plugin_id,
                version,
                format!("Nuclei fixture {version}"),
                manifest.to_string()
            ],
        )?;
        Ok(())
    })
    .unwrap();
}

fn nuclei_test_yaml(id: &str, name: &str, description: &str) -> String {
    format!(
            "id: {id}\ninfo:\n  name: {name}\n  severity: low\n  description: {description}\nhttp:\n  - method: GET\n    path:\n      - /health\n    matchers:\n      - type: word\n        words: [ok]\n"
        )
}

#[test]
fn active_nuclei_snapshots_reconcile_removals_without_erasing_history() {
    let root = std::env::temp_dir().join(format!("rip-nuclei-lifecycle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let templates = root.join("templates");
    let pool = database::Pool::open(database::PoolConfig {
        path: database::DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: std::time::Duration::from_secs(2),
    })
    .unwrap();
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    database::migrate(&pool, &migrations).unwrap();
    let plugin_id = "knowledge.nuclei-lifecycle";
    let path_a = "http/test/template-a.yaml";
    let path_b = "http/test/template-b.yaml";
    let yaml_a = nuclei_test_yaml("template-a", "Template A", "Version one");
    let yaml_b_v1 = nuclei_test_yaml("template-b", "Template B", "Version one");
    let yaml_b_v2 = nuclei_test_yaml("template-b", "Template B", "Version two");

    let manifest_v1 = nuclei_test_manifest("1.0.0", &"1".repeat(40), None);
    let package_v1 = root.join("package-v1");
    write_nuclei_test_package(
        &package_v1,
        &templates,
        &[(path_a, &yaml_a), (path_b, &yaml_b_v1)],
    );
    activate_nuclei_test_version(&pool, &manifest_v1);
    ingest_knowledge_source_with_template_root(
        &pool,
        &manifest_v1,
        &package_v1,
        &IngestOptions::default(),
        &templates,
    )
    .unwrap();
    let audit = audit_engine::AuditEngine::new(pool.clone());
    crate::knowledge_review::set_review_status(
        &pool,
        &audit,
        plugin_id,
        "1.0.0",
        &[path_a],
        ReviewStatus::Approved,
        crate::knowledge_review::KnowledgeReviewContext {
            reviewer: "ingest-test",
            reason: "approve source fixture for snapshot reconciliation test",
        },
    )
    .unwrap();

    let manifest_v2 = nuclei_test_manifest("2.0.0", &"2".repeat(40), None);
    let package_v2 = root.join("package-v2");
    write_nuclei_test_package(&package_v2, &templates, &[(path_b, &yaml_b_v2)]);
    activate_nuclei_test_version(&pool, &manifest_v2);
    ingest_knowledge_source_with_template_root(
        &pool,
        &manifest_v2,
        &package_v2,
        &IngestOptions::default(),
        &templates,
    )
    .unwrap();

    let removed_a: (String, String, i64, String) = pool
        .with_conn(
            |c| -> Result<(String, String, i64, String), database::rusqlite::Error> {
                c.query_row(
                    "SELECT body, review_status, upstream_missing, source_commit
                     FROM knowledge_source_entry
                     WHERE plugin_id = ?1 AND plugin_version = '1.0.0' AND item_key = ?2",
                    database::rusqlite::params![plugin_id, path_a],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
            },
        )
        .unwrap();
    assert_eq!(removed_a.0, yaml_a);
    assert_eq!(removed_a.1, "APPROVED");
    assert_eq!(removed_a.2, 1);
    assert_eq!(removed_a.3, "1".repeat(40));

    let versioned_b: Vec<(String, String, i64)> = pool
        .with_conn(
            |c| -> Result<Vec<(String, String, i64)>, database::rusqlite::Error> {
                let mut stmt = c.prepare(
                    "SELECT plugin_version, body, upstream_missing
                     FROM knowledge_source_entry
                     WHERE plugin_id = ?1 AND item_key = ?2
                     ORDER BY plugin_version",
                )?;
                let rows = stmt
                    .query_map(database::rusqlite::params![plugin_id, path_b], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows)
            },
        )
        .unwrap();
    assert_eq!(
        versioned_b,
        vec![
            ("1.0.0".to_string(), yaml_b_v1, 0),
            ("2.0.0".to_string(), yaml_b_v2.clone(), 0),
        ],
        "new pinned versions retain changed bodies without overwriting prior rows"
    );

    let manifest_v3 = nuclei_test_manifest("3.0.0", &"3".repeat(40), None);
    let package_v3 = root.join("package-v3");
    write_nuclei_test_package(
        &package_v3,
        &templates,
        &[(path_a, &yaml_a), (path_b, &yaml_b_v2)],
    );
    activate_nuclei_test_version(&pool, &manifest_v3);
    ingest_knowledge_source_with_template_root(
        &pool,
        &manifest_v3,
        &package_v3,
        &IngestOptions::default(),
        &templates,
    )
    .unwrap();
    let restored_missing: i64 = pool
        .with_conn(|c| {
            c.query_row(
                "SELECT upstream_missing FROM knowledge_source_entry
                     WHERE plugin_id = ?1 AND plugin_version = '1.0.0' AND item_key = ?2",
                database::rusqlite::params![plugin_id, path_a],
                |row| row.get(0),
            )
        })
        .unwrap();
    assert_eq!(
        restored_missing, 0,
        "reappearing templates clear the removal flag"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn truncated_nuclei_snapshot_does_not_mark_omitted_rows_missing() {
    let root = std::env::temp_dir().join(format!("rip-nuclei-truncated-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let templates = root.join("templates");
    let pool = database::Pool::open(database::PoolConfig {
        path: database::DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: std::time::Duration::from_secs(2),
    })
    .unwrap();
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    database::migrate(&pool, &migrations).unwrap();
    let plugin_id = "knowledge.nuclei-lifecycle";
    let path_a = "http/test/template-a.yaml";
    let path_b = "http/test/template-b.yaml";
    let yaml_a = nuclei_test_yaml("template-a", "Template A", "Version one");
    let yaml_b = nuclei_test_yaml("template-b", "Template B", "Version one");
    let manifest_v1 = nuclei_test_manifest("1.0.0", &"1".repeat(40), None);
    let package_v1 = root.join("package-v1");
    write_nuclei_test_package(
        &package_v1,
        &templates,
        &[(path_a, &yaml_a), (path_b, &yaml_b)],
    );
    activate_nuclei_test_version(&pool, &manifest_v1);
    ingest_knowledge_source_with_template_root(
        &pool,
        &manifest_v1,
        &package_v1,
        &IngestOptions::default(),
        &templates,
    )
    .unwrap();

    let manifest_v2 = nuclei_test_manifest("2.0.0", &"2".repeat(40), Some(1));
    let package_v2 = root.join("package-v2");
    write_nuclei_test_package(
        &package_v2,
        &templates,
        &[(path_a, &yaml_a), (path_b, &yaml_b)],
    );
    activate_nuclei_test_version(&pool, &manifest_v2);
    let report = ingest_knowledge_source_with_template_root(
        &pool,
        &manifest_v2,
        &package_v2,
        &IngestOptions::default(),
        &templates,
    )
    .unwrap();
    assert_eq!(
        report.filtered.get("nuclei_template:max_entries_truncated"),
        Some(&1)
    );
    let missing: i64 = pool
        .with_conn(|c| {
            c.query_row(
                "SELECT upstream_missing FROM knowledge_source_entry
                     WHERE plugin_id = ?1 AND plugin_version = '1.0.0' AND item_key = ?2",
                database::rusqlite::params![plugin_id, path_b],
                |row| row.get(0),
            )
        })
        .unwrap();
    assert_eq!(
        missing, 0,
        "truncated input is not evidence of upstream removal"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn nuclei_template_metadata_extracts_searchable_fields_without_claiming_verification() {
    let yaml = r#"id: cve-2025-12345
info:
  name: Example Product SQL Injection
  author:
    - alice
    - bob
  severity: critical
  description: |
    A SQL injection test template.
  reference:
    - https://example.com/advisory
    - https://nvd.nist.gov/vuln/detail/CVE-2025-12345
  tags: cve,sqli,example
  classification:
    cve-id: CVE-2025-12345
    cwe-id: CWE-89
  metadata:
    max-request: 2
http:
  - method: GET
    path:
      - "{{BaseURL}}/item?id=1"
    matchers:
      - type: word
        words: ["sql error"]
    extractors:
      - type: regex
        regex: ["version"]
"#;
    let meta = nuclei_template_metadata(yaml);
    assert_eq!(meta["parse_status"], "parsed");
    assert_eq!(meta["template_id"], "cve-2025-12345");
    assert_eq!(meta["name"], "Example Product SQL Injection");
    assert_eq!(meta["severity"], "critical");
    assert_eq!(meta["author"], json!(["alice", "bob"]));
    assert_eq!(meta["tags"], json!(["cve", "example", "sqli"]));
    assert_eq!(meta["references"].as_array().unwrap().len(), 2);
    assert_eq!(meta["classification"]["cve-id"], "CVE-2025-12345");
    assert_eq!(meta["classification"]["cwe-id"], "CWE-89");
    assert_eq!(meta["protocols"], json!(["http"]));
    assert_eq!(meta["request_block_count"], 1);
    assert_eq!(meta["matcher_count"], 1);
    assert_eq!(meta["extractor_count"], 1);
    assert_eq!(
        meta["matchers"],
        json!([{"type": "word", "words": ["sql error"]}])
    );
    assert_eq!(
        meta["extractors"],
        json!([{"type": "regex", "regex": ["version"]}])
    );
    assert_eq!(meta["yaml_syntax_status"], "valid");
    assert_eq!(meta["template_shape_status"], "metadata_projected");
    assert_eq!(meta["detection_validation_status"], "NOT_TESTED");
    assert_eq!(meta["has_flow"], false);
    assert!(
        meta.get("verified").is_none(),
        "Nuclei metadata must not be interpreted as RIP verification"
    );
}

#[test]
fn nuclei_template_metadata_hashes_exact_yaml_bytes_and_separates_validation_states() {
    let yaml = "id: t\ninfo:\n  name: T\nhttp:\n  - matchers:\n      - type: word\n        words: [ok]\n    extractors:\n      - type: regex\n        regex: [v1]\n";
    let meta = nuclei_template_metadata(yaml);

    assert_eq!(
        meta["template_content_sha256"],
        "92a845058e5657343ad6330f80b58ff086d7f1d364025568bd6a10ae9bcb5ea7"
    );
    assert_eq!(meta["detection_validation_status"], "NOT_TESTED");
    assert_eq!(meta["yaml_syntax_status"], "valid");
    assert_eq!(meta["template_shape_status"], "metadata_projected");
    assert_eq!(meta["matchers"], json!([{"type": "word", "words": ["ok"]}]));
    assert_eq!(
        meta["extractors"],
        json!([{"type": "regex", "regex": ["v1"]}])
    );

    let invalid_yaml = nuclei_template_metadata("id: [broken\n");
    assert_eq!(invalid_yaml["yaml_syntax_status"], "invalid");
    assert_eq!(invalid_yaml["detection_validation_status"], "NOT_TESTED");
    let missing_info = nuclei_template_metadata("id: valid\ninfo: null\n");
    assert_eq!(missing_info["yaml_syntax_status"], "valid");
    assert_eq!(missing_info["template_shape_status"], "missing_info");
    assert_eq!(missing_info["detection_validation_status"], "NOT_TESTED");
}

#[test]
fn nuclei_template_metadata_marks_invalid_yaml_and_missing_info() {
    assert_eq!(
        nuclei_template_metadata("id: [broken\n")["parse_status"],
        "invalid_yaml"
    );
    assert_eq!(
        nuclei_template_metadata("id: valid\ninfo: null\n")["parse_status"],
        "missing_info"
    );
}

#[test]
fn nuclei_template_metadata_parses_installed_official_template_when_available() {
    let path = Path::new(NUCLEI_TEMPLATE_SOURCE_ROOT)
        .join("cloud/alibaba/ack/ack-cluster-api-public.yaml");
    let Ok(body) = std::fs::read_to_string(path) else {
        return;
    };
    let meta = nuclei_template_metadata(&body);
    assert_eq!(meta["parse_status"], "parsed");
    assert_eq!(meta["template_id"], "ack-cluster-api-public");
    assert_eq!(meta["severity"], "high");
    assert!(meta["protocols"]
        .as_array()
        .is_some_and(|items| !items.is_empty()));
}

#[test]
#[ignore = "manual full-corpus audit; requires /usr/share/nuclei-templates"]
fn audit_installed_nuclei_template_corpus() {
    fn collect_yaml_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                collect_yaml_files(&path, out);
            } else if kind.is_file()
                && matches!(
                    path.extension().and_then(|ext| ext.to_str()),
                    Some("yaml" | "yml")
                )
            {
                out.push(path);
            }
        }
    }

    let root = Path::new(NUCLEI_TEMPLATE_SOURCE_ROOT);
    if !root.is_dir() {
        return;
    }
    let mut files = Vec::new();
    collect_yaml_files(root, &mut files);
    files.sort();
    let mut statuses = BTreeMap::<String, usize>::new();
    let mut oversized = 0usize;
    let mut unreadable = 0usize;
    for path in &files {
        let Ok(metadata) = path.metadata() else {
            unreadable += 1;
            continue;
        };
        if metadata.len() > MAX_NUCLEI_TEMPLATE_BYTES {
            oversized += 1;
            println!("oversized: {}", path.display());
            continue;
        }
        let Ok(body) = std::fs::read_to_string(path) else {
            unreadable += 1;
            continue;
        };
        let status = nuclei_template_metadata(&body);
        let label = status["parse_status"]
            .as_str()
            .unwrap_or("missing_status")
            .to_string();
        if label != "parsed" && label != "not_template" {
            println!("{label}: {}", path.display());
        }
        *statuses.entry(label).or_default() += 1;
    }
    println!(
        "Nuclei YAML audit: total={} statuses={:?} oversized={} unreadable={}",
        files.len(),
        statuses,
        oversized,
        unreadable,
    );
    assert!(
        statuses.get("parsed").copied().unwrap_or_default() > 0,
        "no installed Nuclei templates parsed"
    );
}

#[test]
fn nuclei_template_reader_is_rooted_and_size_limited() {
    let root = std::env::temp_dir().join(format!("rip-nuclei-root-{}", std::process::id()));
    let outside = std::env::temp_dir().join(format!("rip-nuclei-outside-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_file(&outside);
    std::fs::create_dir_all(root.join("cloud/test")).unwrap();
    std::fs::write(root.join("cloud/test/safe.yaml"), "id: safe\ninfo: {}\n").unwrap();
    std::fs::write(&outside, "id: outside\n").unwrap();
    assert_eq!(
        read_nuclei_template_body_from_root(
            &root,
            "/usr/share/nuclei-templates/cloud/test/safe.yaml"
        )
        .as_deref(),
        Some("id: safe\ninfo: {}\n")
    );
    assert!(read_nuclei_template_body_from_root(
        &root,
        "/usr/share/nuclei-templates/../outside.yaml"
    )
    .is_none());
    assert!(read_nuclei_template_body_from_root(&root, "/etc/passwd").is_none());
    assert!(read_nuclei_template_body_from_root(
        &root,
        "/usr/share/nuclei-templates/cloud/test/safe.txt"
    )
    .is_none());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, root.join("cloud/test/escape.yaml")).unwrap();
        assert!(read_nuclei_template_body_from_root(
            &root,
            "/usr/share/nuclei-templates/cloud/test/escape.yaml"
        )
        .is_none());
    }
    std::fs::write(
        root.join("cloud/test/oversized.yaml"),
        vec![b'x'; (MAX_NUCLEI_TEMPLATE_BYTES + 1) as usize],
    )
    .unwrap();
    assert!(read_nuclei_template_body_from_root(
        &root,
        "/usr/share/nuclei-templates/cloud/test/oversized.yaml"
    )
    .is_none());
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_file(&outside);
}

#[test]
fn curation_overlay_redacts_sensitive_verified_note_only_in_projection() {
    let mut meta = json!({
        "verified_note": "password=do-not-index-this",
        "description": "safe summary",
    });
    let curated = json!({
        "redact_verified_note": true,
        "redacted_verified_note": "[REDACTED: credential-bearing source note]",
    });
    apply_curation_metadata(&mut meta, &curated);
    let serialized = serde_json::to_string(&meta).unwrap();
    assert!(!serialized.contains("do-not-index-this"));
    assert!(serialized.contains("credential-bearing source note"));
    assert_eq!(meta["description"], "safe summary");
}

#[test]
fn curation_overlay_projects_searchable_evidence_facets() {
    let mut meta = json!({
        "code": "high-poc-example",
        "description": "safe summary",
    });
    let curated = json!({
        "evidence_level": "K2",
        "lifecycle": "Researched",
        "dedup_status": "independent",
        "source_integrity": "partial",
        "verification_result": "historical_evidence_supported",
        "independent_knowledge_status": "independent",
        "missing_evidence": [],
        "source_commit": null,
        "evidence_refs": ["../runs/example/response.hdr"],
    });
    apply_curation_metadata(&mut meta, &curated);
    assert_eq!(meta["evidence_level"], "K2");
    assert_eq!(meta["lifecycle"], "Researched");
    assert_eq!(meta["dedup_status"], "independent");
    assert_eq!(meta["source_integrity"], "partial");
    assert_eq!(meta["verification_result"], "historical_evidence_supported");
    assert_eq!(meta["independent_knowledge_status"], "independent");
    assert_eq!(meta["curation"]["evidence_level"], "K2");
}

#[test]
fn cisa_kev_parser_keeps_authoritative_metadata_without_claiming_poc_or_cvss() {
    let dir = std::env::temp_dir().join(format!("cisa-kev-parser-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let feed = json!({
        "title": "CISA Catalog of Known Exploited Vulnerabilities",
        "catalogVersion": "2026.11.25",
        "dateReleased": "2026-11-25T22:59:40.0000Z",
        "count": 1,
        "vulnerabilities": [{
            "cveID": "CVE-2026-109618",
            "vendorProject": "PHP Group",
            "product": "PHP",
            "vulnerabilityName": "PHP Use After Free",
            "dateAdded": "2026-10-26",
            "shortDescription": "Use after free can lead to remote code execution.",
            "requiredAction": "Apply the vendor security update.",
            "dueDate": "2026-11-16",
            "knownRansomwareCampaignUse": "Known",
            "forensicTriage": "Yes",
            "notes": "Synthetic fixture only.",
            "cwes": ["CWE-416"]
        }]
    });
    std::fs::write(dir.join("kev.json"), serde_json::to_vec(&feed).unwrap()).unwrap();
    let cfg = KindConfig {
        source_path: "kev.json".to_string(),
        parser: "cisa_kev_json".to_string(),
        license_policy: "metadata_only".to_string(),
        max_entries: Some(100),
        source_commit: Some("51e0a777743fa06957afbaeb280f8735d292c1be".to_string()),
    };
    let snap = SnapshotCtx {
        license_status: "CC0-1.0".to_string(),
        source_type: "local_dir".to_string(),
        source_url: "target/cisa-kev-package".to_string(),
        source_commit: None,
        attack_stix_bundle: None,
    };
    let (items, stats) = parse_catalog_entry(&cfg, &dir, &snap).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, "catalog_entry");
    assert_eq!(items[0].item_key, "CVE-2026-109618");
    assert_eq!(items[0].license_status, "CC0-1.0");
    assert_eq!(items[0].rights_policy, "metadata_only");
    assert_eq!(
        items[0].source_commit.as_deref(),
        Some("51e0a777743fa06957afbaeb280f8735d292c1be")
    );
    assert_eq!(
        items[0].meta.as_ref().unwrap()["cve_record"]["known_exploited"],
        true
    );
    assert_eq!(
        items[0].meta.as_ref().unwrap()["cve_record"]["known_ransomware_campaign_use"],
        "Known"
    );
    assert_eq!(
        items[0].meta.as_ref().unwrap()["cve_record"]["cvss_score"],
        Value::Null
    );
    assert_eq!(
        items[0].meta.as_ref().unwrap()["cve_record"]["epss_score"],
        Value::Null
    );
    assert_eq!(
        items[0].meta.as_ref().unwrap()["cve_record"]["poc_status"],
        "not_assessed"
    );
    assert_eq!(
        items[0].meta.as_ref().unwrap()["cve_record"]["current_target_status"],
        "not_tested"
    );
    assert!(items[0].body.contains("CVSS: not supplied by the KEV feed"));
    assert!(items[0].body.contains("PoC status: not assessed"));
    assert_eq!(stats, kp::FilterStats::default());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pocindex_kev_parser_preserves_epss_cvss_and_source_provenance() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("pocindex-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let commit = "e9076fea96095e014fc107c02dd23ee8dc21476d";
    let files = json!({
        "kev.json": {"url":"https://pocindex.io/kev.json","etag":"\"kev\"","last_modified":"2026-11-26T06:41:10Z","sha256":"a".repeat(64),"bytes":100},
        "epss.json": {"url":"https://pocindex.io/epss.json","etag":"\"epss\"","last_modified":"2026-11-26T06:41:10Z","sha256":"b".repeat(64),"bytes":100},
        "cve_metadata.json": {"url":"https://pocindex.io/cve_metadata.json","etag":"\"cvss\"","last_modified":"2026-11-26T06:41:10Z","sha256":"c".repeat(64),"bytes":100},
        "nuclei.json": {"url":"https://pocindex.io/nuclei.json","etag":"\"nuclei\"","last_modified":"2026-11-26T06:41:10Z","sha256":"d".repeat(64),"bytes":100}
    });
    let payload = json!({
        "schema":"pocindex-kev-enrichment-v1",
        "count":1,
        "snapshot":{
            "repository":"https://github.com/0xMarcio/pocindex",
            "repository_commit":commit,
            "cdn":"https://pocindex.io",
            "retrieved_at":"2026-11-26T06:41:10Z",
            "cisa_catalog_version":"2026.11.25",
            "files":files
        },
        "records":[{
            "cve_id":"CVE-2099-12345",
            "cisa_date_added":"2099-01-01",
            "pocindex_kev_present":true,
            "pocindex_kev_value":["2099-01-01",0],
            "epss_score":0.9,
            "epss_percentile":0.99,
            "cvss_assessments":[{"version":"3.1","score":9.8,"severity":"CRITICAL","vector":"CVSS:3.1/AV:N","source":"nvd@nist.gov","assessment_type":"Primary"}],
            "advisories":[{"url":"https://example.com/advisory","tags":["Vendor Advisory"]}],
            "nuclei_metadata":{"severity":"critical","cvss":9.8,"cvss_vector":"CVSS:3.1/AV:N","cwe":"CWE-78"}
        }]
    });
    std::fs::write(
        dir.join("pocindex-kev.json"),
        serde_json::to_vec(&payload).unwrap(),
    )
    .unwrap();
    let cfg = KindConfig {
        source_path: "pocindex-kev.json".to_string(),
        parser: "pocindex_kev_json".to_string(),
        license_policy: "metadata_only".to_string(),
        max_entries: Some(2),
        source_commit: Some(commit.to_string()),
    };
    let snap = SnapshotCtx {
        source_type: "local_dir".to_string(),
        source_url: "target/pocindex-kev-package".to_string(),
        source_commit: None,
        license_status: "MIT".to_string(),
        attack_stix_bundle: None,
    };
    let (items, _) = parse_catalog_entry(&cfg, &dir, &snap).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].item_key, "CVE-2099-12345");
    assert_eq!(items[0].source_type, "http_snapshot");
    assert_eq!(items[0].source_url, "https://pocindex.io");
    assert_eq!(items[0].source_commit.as_deref(), Some(commit));
    let meta = items[0].meta.as_ref().unwrap();
    assert_eq!(meta["pocindex_record"]["epss_score"], 0.9);
    assert_eq!(
        meta["pocindex_record"]["cvss_assessments"][0]["source"],
        "nvd@nist.gov"
    );
    assert_eq!(meta["pocindex_record"]["nuclei_metadata"]["cwe"], "CWE-78");
    assert!(items[0].body.contains("EPSS score: 0.9"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pocindex_kev_parser_rejects_invalid_epss_and_duplicate_cves() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("pocindex-invalid-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let commit = "e9076fea96095e014fc107c02dd23ee8dc21476d";
    let files = json!({
        "kev.json":{"url":"https://pocindex.io/kev.json","sha256":"a".repeat(64),"bytes":1},
        "epss.json":{"url":"https://pocindex.io/epss.json","sha256":"b".repeat(64),"bytes":1},
        "cve_metadata.json":{"url":"https://pocindex.io/cve_metadata.json","sha256":"c".repeat(64),"bytes":1},
        "nuclei.json":{"url":"https://pocindex.io/nuclei.json","sha256":"d".repeat(64),"bytes":1}
    });
    let record = json!({
        "cve_id":"CVE-2099-12345","cisa_date_added":"2099-01-01",
        "pocindex_kev_present":false,"pocindex_kev_value":null,
        "epss_score":1.1,"epss_percentile":0.9,
        "cvss_assessments":[],"advisories":[],"nuclei_metadata":null
    });
    let payload = json!({"schema":"pocindex-kev-enrichment-v1","count":1,
            "snapshot":{"repository":"https://github.com/0xMarcio/pocindex","repository_commit":commit,"cdn":"https://pocindex.io","retrieved_at":"2026-11-26T06:41:10Z","files":files},
            "records":[record]});
    std::fs::write(
        dir.join("pocindex-kev.json"),
        serde_json::to_vec(&payload).unwrap(),
    )
    .unwrap();
    let cfg = KindConfig {
        source_path: "pocindex-kev.json".to_string(),
        parser: "pocindex_kev_json".to_string(),
        license_policy: "metadata_only".to_string(),
        max_entries: Some(2),
        source_commit: Some(commit.to_string()),
    };
    let snap = SnapshotCtx {
        license_status: "MIT".to_string(),
        source_type: "local_dir".to_string(),
        source_url: "target/pocindex-kev-package".to_string(),
        source_commit: None,
        attack_stix_bundle: None,
    };
    assert!(parse_catalog_entry(&cfg, &dir, &snap).is_err());
    let mut duplicate = payload.clone();
    let mut duplicate_record = payload["records"][0].clone();
    duplicate_record["epss_score"] = json!(0.9);
    duplicate_record["epss_percentile"] = json!(0.9);
    duplicate["records"] = json!([duplicate_record.clone(), duplicate_record]);
    duplicate["count"] = json!(2);
    std::fs::write(
        dir.join("pocindex-kev.json"),
        serde_json::to_vec(&duplicate).unwrap(),
    )
    .unwrap();
    assert!(parse_catalog_entry(&cfg, &dir, &snap).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cvelist_v5_parser_extracts_catalog_facts_and_rejects_drift() {
    let dir = std::env::temp_dir().join(format!("cve-v5-parser-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let record = |cve: &str, state: &str| {
        json!({
            "cveMetadata": {"cveId": cve, "state": state, "assignerShortName": "example",
                            "datePublished": "2026-01-15T00:00:00.000Z"},
            "containers": {"cna": {
                "descriptions": [{"lang": "en", "value": "Overflow in Example App."}],
                "affected": [{"vendor": "Example", "product": "App", "versions": [{"version": "1.0", "status": "affected"}]}],
                "references": [{"url": "https://example.org/advisory"}]
            }}
        })
    };
    let feed = json!({
        "dataVersion": "5.1", "count": 2,
        "cveRecords": [record("CVE-2026-1001", "PUBLISHED"), record("CVE-2026-1002", "REJECTED")]
    });
    std::fs::write(
        dir.join("cve-records.json"),
        serde_json::to_vec(&feed).unwrap(),
    )
    .unwrap();
    let cfg = KindConfig {
        source_path: "cve-records.json".to_string(),
        parser: "cvelist_v5_json".to_string(),
        license_policy: "metadata_only".to_string(),
        max_entries: Some(10_000),
        source_commit: Some("a".repeat(40)),
    };
    let snap = SnapshotCtx {
        license_status: "CVE-Terms-of-Use".to_string(),
        source_type: "local_dir".to_string(),
        source_url: "target/cve-v5-package".to_string(),
        source_commit: None,
        attack_stix_bundle: None,
    };
    let (items, stats) = parse_catalog_entry(&cfg, &dir, &snap).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].item_key, "CVE-2026-1001");
    assert_eq!(items[0].title, "CVE-2026-1001");
    assert_eq!(
        items[0].description.as_deref(),
        Some("Overflow in Example App.")
    );
    assert_eq!(items[0].category_path, vec!["CVE", "2026"]);
    assert_eq!(
        items[0].canonical_url.as_deref(),
        Some("https://www.cve.org/CVERecord?id=CVE-2026-1001")
    );
    assert_eq!(
        items[0].meta.as_ref().unwrap()["cve_record"]["state"],
        "PUBLISHED"
    );
    assert_eq!(
        items[0].meta.as_ref().unwrap()["cve_record"]["cvss_score"],
        Value::Null
    );
    assert!(items[0].body.contains("PoC status: not assessed"));
    assert_eq!(
        items[1].meta.as_ref().unwrap()["cve_record"]["state"],
        "REJECTED"
    );
    assert_eq!(stats, kp::FilterStats::default());

    // count 漂移拒绝。
    let drift = json!({"dataVersion": "5.1", "count": 3, "cveRecords": feed["cveRecords"]});
    std::fs::write(
        dir.join("cve-records.json"),
        serde_json::to_vec(&drift).unwrap(),
    )
    .unwrap();
    assert!(parse_catalog_entry(&cfg, &dir, &snap).is_err());
    // 非 5.x dataVersion 拒绝。
    let bad_version = json!({"dataVersion": "4.0", "count": 2, "cveRecords": feed["cveRecords"]});
    std::fs::write(
        dir.join("cve-records.json"),
        serde_json::to_vec(&bad_version).unwrap(),
    )
    .unwrap();
    assert!(parse_catalog_entry(&cfg, &dir, &snap).is_err());
    // 缺 commit 钉拒绝。
    let mut no_pin = cfg.clone();
    no_pin.source_commit = None;
    std::fs::write(
        dir.join("cve-records.json"),
        serde_json::to_vec(&feed).unwrap(),
    )
    .unwrap();
    assert!(parse_catalog_entry(&no_pin, &dir, &snap).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn attack_stix_parser_indexes_techniques_and_skips_revoked() {
    let dir = std::env::temp_dir().join(format!("attack-stix-parser-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let technique = |id: &str, name: &str, revoked: bool| {
        json!({
            "type": "attack-pattern", "id": format!("attack-pattern--{id}"),
            "name": name, "revoked": revoked,
            "description": "Adversary may do X via Y.",
            "external_references": [
                {"source_name": "mitre-attack", "external_id": id, "url": "https://attack.mitre.org"},
                {"source_name": "capec", "external_id": "CAPEC-1"}
            ],
            "kill_chain_phases": [{"kill_chain_name": "mitre-enterprise", "phase_name": "privilege-escalation"}],
            "x_mitre_domains": ["enterprise-attack"],
            "x_mitre_platforms": ["Linux", "Windows"],
            "x_mitre_deprecated": false
        })
    };
    let bundle = json!({
        "type": "bundle", "id": "bundle--fixture",
        "objects": [
            technique("T1548.002", "Bypass User Account Control", false),
            technique("T9999", "Deprecated Technique", false),
            {"type": "intrusion-set", "id": "intrusion-set--x", "name": "not a technique"},
            technique("T1003", "OS Credential Dumping", true)
        ]
    });
    std::fs::write(
        dir.join("enterprise-attack.json"),
        serde_json::to_vec(&bundle).unwrap(),
    )
    .unwrap();
    let cfg = KindConfig {
        source_path: "enterprise-attack.json".to_string(),
        parser: "attack_stix_json".to_string(),
        license_policy: "metadata_only".to_string(),
        max_entries: Some(10_000),
        source_commit: Some("b".repeat(40)),
    };
    let snap = SnapshotCtx {
        license_status: "CC-BY-4.0".to_string(),
        source_type: "local_dir".to_string(),
        source_url: "target/attack-stix-package".to_string(),
        source_commit: None,
        attack_stix_bundle: None,
    };
    let (items, stats) = parse_catalog_entry(&cfg, &dir, &snap).unwrap();
    // T1548.002（子技术）+ T9999 收录；T1003 revoked 排除；非 attack-pattern 跳过。
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].item_key, "T1548.002");
    assert_eq!(items[0].title, "Bypass User Account Control");
    assert_eq!(
        items[0].canonical_url.as_deref(),
        Some("https://attack.mitre.org/techniques/T1548/002/")
    );
    assert_eq!(items[0].category_path, vec!["ATT&CK", "enterprise-attack"]);
    assert_eq!(
        items[0].meta.as_ref().unwrap()["attack_technique"]["kill_chain_phase"],
        "privilege-escalation"
    );
    assert_eq!(
        items[0].meta.as_ref().unwrap()["attack_technique"]["platforms"],
        json!(["Linux", "Windows"])
    );
    assert!(items[0].body.contains("Adversary may do X"));
    // 技术 ID 进正文首行（FTS 片段取 body 前 200 字符，ID 必须可检索）。
    assert!(
        items[0]
            .body
            .starts_with("Technique T1548.002: Bypass User Account Control"),
        "body must lead with the technique id: {}",
        items[0].body
    );
    assert_eq!(items[1].item_key, "T9999");
    assert_eq!(stats, kp::FilterStats::default());

    // 空技术面拒绝（全 revoked 场景）。
    let empty = json!({"type": "bundle", "objects": [technique("T1003", "Revoked", true)]});
    std::fs::write(
        dir.join("enterprise-attack.json"),
        serde_json::to_vec(&empty).unwrap(),
    )
    .unwrap();
    assert!(parse_catalog_entry(&cfg, &dir, &snap).is_err());
    // 非 bundle 拒绝。
    std::fs::write(dir.join("enterprise-attack.json"), br#"{"type": "group"}"#).unwrap();
    assert!(parse_catalog_entry(&cfg, &dir, &snap).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cisa_kev_parser_rejects_count_mismatch_and_invalid_cve_ids() {
    let dir = std::env::temp_dir().join(format!("cisa-kev-invalid-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = KindConfig {
        source_path: "kev.json".to_string(),
        parser: "cisa_kev_json".to_string(),
        license_policy: "metadata_only".to_string(),
        max_entries: Some(100),
        source_commit: None,
    };
    let snap = SnapshotCtx {
        license_status: "CC0-1.0".to_string(),
        source_type: "git".to_string(),
        source_url: "https://github.com/cisagov/kev-data".to_string(),
        source_commit: None,
        attack_stix_bundle: None,
    };
    let mut feed = json!({
        "catalogVersion": "2026.11.25",
        "dateReleased": "2026-11-25T22:59:40Z",
        "count": 2,
        "vulnerabilities": []
    });
    std::fs::write(dir.join("kev.json"), serde_json::to_vec(&feed).unwrap()).unwrap();
    assert!(parse_catalog_entry(&cfg, &dir, &snap).is_err());
    feed["count"] = json!(1);
    feed["vulnerabilities"] = json!([{
        "cveID": "NOT-A-CVE", "vendorProject": "Vendor", "product": "Product",
        "dateAdded": "2026-11-01", "knownRansomwareCampaignUse": "Unknown"
    }]);
    std::fs::write(dir.join("kev.json"), serde_json::to_vec(&feed).unwrap()).unwrap();
    assert!(parse_catalog_entry(&cfg, &dir, &snap).is_err());
    feed["vulnerabilities"] = json!([{
        "cveID": "CVE-2099-12345", "vendorProject": "Vendor", "product": "Product",
        "vulnerabilityName": "Synthetic", "dateAdded": "2099-01-01",
        "shortDescription": "Synthetic fixture", "requiredAction": "Patch it",
        "dueDate": "2099-02-01", "knownRansomwareCampaignUse": "Unknown",
        "cwes": [416]
    }]);
    std::fs::write(dir.join("kev.json"), serde_json::to_vec(&feed).unwrap()).unwrap();
    assert!(parse_catalog_entry(&cfg, &dir, &snap).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn permission_gate_values() {
    assert_eq!(INGEST_PERMISSION_REQUIRED, "ingest_via_api");
    for k in CONTENT_KINDS {
        assert!(RTIS_CONTENT_KINDS.contains(&k) || EXTENDED_CONTENT_KINDS.contains(&k));
    }
    // RTIS / SK-1 词表互补不相交（ADR 第四节）。
    for k in RTIS_CONTENT_KINDS {
        assert!(!EXTENDED_CONTENT_KINDS.contains(&k));
    }
    // parser 配对表覆盖全部扩展类型。
    for k in EXTENDED_CONTENT_KINDS {
        assert!(KIND_PARSER.iter().any(|(kind, _)| *kind == k));
    }
}
