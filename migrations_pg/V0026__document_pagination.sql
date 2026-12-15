-- Support stable keyset paging and workspace-local counts on each page.
CREATE INDEX IF NOT EXISTS idx_documents_workspace_page
    ON documents (workspace_id, created_at DESC, document_id DESC);
CREATE INDEX IF NOT EXISTS idx_source_records_workspace_hash
    ON source_records (workspace_id, content_hash);
