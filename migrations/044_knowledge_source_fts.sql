-- ============================================================================
-- 044: knowledge_source_entry 全文预筛索引（E10 R8「插件知识源装配 3.24s」缺口）
-- ============================================================================
-- 为什么需要它：
--   `crates/context-broker/src/sources/plugin.rs` 的 `approved_entries()` 用
--   逐列 `instr()` 在 SQL 里预筛候选行。dev-p6.db 里 `knowledge.cve-v5` 单版本
--   就有 144 449 条 APPROVED 条目，一次装配要扫全表 4 列 × N 词，实测：
--     kingdee        249 ms   -> FTS 3.6 ms
--     sql + injection 464 ms  -> FTS 57 ms
--     rce            266 ms   -> FTS 50 ms
--   高频词（cve）两者同量级（486 vs 367 ms），因为两者的代价都在「搬 500 行」。
--
-- 为什么是 trigram + contentless：
--   * trigram 分词器支持**任意子串**匹配（含中文），与 Rust 侧
--     `score::relevance_score` 的「词是 haystack 子串」口径天然一致，
--     所以 FTS 命中集是 relevance 命中集的**超集**，下沉预筛不丢召回；
--   * contentless（`content=''`）不复制正文，只存索引，避免 29 MB body 双写；
--   * 索引列恰好等于打分用到的 haystack 四段：item_key / title / description /
--     body 前 200 字符（= `SUMMARY_SNIPPET_CHARS`），不索引打分看不到的正文。
--
-- 维护方式（增量，不依赖全量 rebuild）：
--   三触发器把 INSERT/UPDATE/DELETE 同步到索引；`contentless_delete=1` 让
--   DELETE 语句可以按 rowid 删行（**不能用** `INSERT INTO fts(fts,rowid)
--   VALUES('delete',rowid)`——contentless_delete 表明确拒绝该形式，
--   实测报 `'delete' may not be used with a contentless_delete=1 table`）。
--
-- 幂等：CREATE ... IF NOT EXISTS + 回填带 `WHERE 空表` 守卫 + INSERT OR IGNORE
-- 登记行 + PRAGMA user_version = 44，可重复执行。
--
-- 红线（ROADMAP §13）：本迁移只在开发库副本与测试内存库执行，
-- migrations/platform.db 与 migrations/platform-dryrun.db 一律不写。
-- ============================================================================

CREATE VIRTUAL TABLE IF NOT EXISTS knowledge_source_entry_fts USING fts5(
  item_key,
  title,
  description,
  body_prefix,
  content='',
  contentless_delete=1,
  tokenize='trigram'
);

CREATE TRIGGER IF NOT EXISTS knowledge_source_entry_fts_ai
AFTER INSERT ON knowledge_source_entry BEGIN
  INSERT INTO knowledge_source_entry_fts(rowid, item_key, title, description, body_prefix)
  VALUES (new.entry_id, new.item_key, new.title, ifnull(new.description, ''),
          substr(ifnull(new.body, ''), 1, 200));
END;

CREATE TRIGGER IF NOT EXISTS knowledge_source_entry_fts_au
AFTER UPDATE OF item_key, title, description, body ON knowledge_source_entry BEGIN
  DELETE FROM knowledge_source_entry_fts WHERE rowid = old.entry_id;
  INSERT INTO knowledge_source_entry_fts(rowid, item_key, title, description, body_prefix)
  VALUES (new.entry_id, new.item_key, new.title, ifnull(new.description, ''),
          substr(ifnull(new.body, ''), 1, 200));
END;

CREATE TRIGGER IF NOT EXISTS knowledge_source_entry_fts_ad
AFTER DELETE ON knowledge_source_entry BEGIN
  DELETE FROM knowledge_source_entry_fts WHERE rowid = old.entry_id;
END;

-- 回填历史行（只在索引为空时执行一次；重放不会重复插入）。
INSERT INTO knowledge_source_entry_fts(rowid, item_key, title, description, body_prefix)
SELECT entry_id, item_key, title, ifnull(description, ''), substr(ifnull(body, ''), 1, 200)
FROM knowledge_source_entry
WHERE (SELECT count(*) FROM knowledge_source_entry_fts) = 0;

INSERT OR IGNORE INTO schema_version (version, name, description, applied_at, applied_by) VALUES
  (44, 'V44 knowledge_source_entry FTS5 prefilter (trigram, contentless)',
   'E10 R8：为 knowledge_source_entry 建立 contentless trigram FTS5 索引 + 三触发器增量维护；context-broker 插件源用它把「任一查询词命中」预筛下沉到索引（命中集是 relevance_score 的超集，不丢召回），高频词保持 instr 回退路径',
   strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '044_knowledge_source_fts.sql');

PRAGMA user_version = 44;
