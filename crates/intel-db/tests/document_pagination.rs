//! Run against RP_TEST_PG_DSN. One session owns the real V0002 tables in pg_temp,
//! independent of any existing data, search extensions or other test sessions.
use intel_db::document_repo;
use intel_db::{open_pool, PgConfig, PgPool};

fn documents() -> Option<PgPool> {
    let Ok(dsn) = std::env::var("RP_TEST_PG_DSN") else {
        assert!(
            std::env::var_os("RP_REQUIRE_PG_TESTS").is_none(),
            "RP_TEST_PG_DSN is required"
        );
        eprintln!("SKIP: RP_TEST_PG_DSN not configured");
        return None;
    };
    let pool = open_pool(&PgConfig {
        dsn,
        max_connections: 1,
    })
    .unwrap();
    let mut conn = pool.get().unwrap();
    conn.batch_execute("SET search_path TO pg_temp").unwrap();
    conn.batch_execute(include_str!(
        "../../../migrations_pg/V0002__document_domain.sql"
    ))
    .unwrap();
    conn.batch_execute(include_str!(
        "../../../migrations_pg/V0026__document_pagination.sql"
    ))
    .unwrap();
    conn.batch_execute(
        "INSERT INTO content_objects (content_hash, size_bytes, mime_type, storage_uri)
         VALUES ('shared', 1, 'text/plain', 'cas://shared');
         INSERT INTO source_records (source_id, content_hash, source_type, workspace_id)
         VALUES ('src-a', 'shared', 'upload', 'a'), ('src-b', 'shared', 'upload', 'b');
         INSERT INTO documents (document_id, workspace_id, lifecycle_status, created_at,
                                title, document_type, original_filename, mime_type, file_size, storage_uri, sha256)
         SELECT id, ws, status, timestamp '2026-01-01' + us * interval '1 microsecond',
                id, 'other', 'doc.txt', 'text/plain', 1, 'cas://shared', 'shared'
         FROM (VALUES ('doc-x', 'b', 'ACTIVE', 19), ('doc-d', 'a', 'DELETED', 18),
                      ('doc-a', 'a', 'ACTIVE', 17), ('doc-b', 'a', 'ACTIVE', 17),
                      ('doc-c', 'a', 'ACTIVE', 17), ('doc-z', 'a', 'ACTIVE', 16))
              AS docs(id, ws, status, us);",
    )
    .unwrap();
    drop(conn);
    Some(pool)
}

#[test]
fn shared_content_source_counts_are_local_to_each_workspace() {
    let Some(pool) = documents() else { return };
    let items = document_repo::list_documents(&pool, "b", false).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].source_count, 1);
}

#[test]
fn page_by_timestamp_and_id_survives_newer_insert_and_deleted_anchor() {
    let Some(pool) = documents() else { return };
    use document_repo::list_documents_page as page;
    let first = page(&pool, "a", false, 2, None).unwrap();
    let ids = |p: &document_repo::DocumentPage| {
        p.items
            .iter()
            .map(|d| d.document_id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&first), ["doc-c", "doc-b"]);
    assert!(first.has_more);
    let cursor = first.next_cursor.as_deref();
    assert!(cursor.is_some());
    pool.get().unwrap().batch_execute(
        "DELETE FROM documents WHERE document_id='doc-b';
         INSERT INTO documents (document_id, workspace_id, title, document_type, original_filename, mime_type, file_size, storage_uri, sha256, created_at)
         VALUES ('doc-new','a','new','other','doc.txt','text/plain',1,'cas://shared','shared','2026-02-01')"
    ).unwrap();
    let second = page(&pool, "a", false, 2, cursor).unwrap();
    assert_eq!(ids(&second), ["doc-a", "doc-z"]);
    assert!(!second.has_more);
    assert_eq!(second.next_cursor, None);
    assert!(page(&pool, "b", false, 2, cursor).is_err());
    assert!(page(&pool, "a", true, 2, cursor).is_err());
    assert!(page(&pool, "a", false, 2, Some("broken")).is_err());
    assert!(page(&pool, "a", false, 0, None).is_err());
    assert!(page(&pool, "a", false, 101, None).is_err());
    assert_eq!(
        ids(&page(&pool, "a", true, 2, None).unwrap()),
        ["doc-new", "doc-d"]
    );
    let empty = page(&pool, "empty", false, 100, None).unwrap();
    assert!(empty.items.is_empty() && !empty.has_more && empty.next_cursor.is_none());
}
