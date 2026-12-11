-- 042: api_key 过期面（R5 密钥轮换宽限期）
--
-- 为什么是加列而不是新建「轮换表」：轮换的语义是「同一 caller 的新旧两条
-- key 在规定窗口内并存」，旧 key 唯一需要的额外状态就是「它什么时候失效」。
-- 单独建表要把 revoked_at / last_used_at 复制一份，读路径还得 join 两张表
-- 才能判「这条 key 还有效吗」，得不偿失。
--
-- 语义约定（与 revoked_at 分工）：
--   * revoked_at IS NOT NULL —— 立即失效，人为吊销，不可撤销；
--   * expires_at <= now     —— 到期失效，由 key-rotate 写入，过期后不可复活；
--   * 两者都为 NULL         —— 长期有效（key-gen 的默认）。
-- 校验路径必须**同时**判两者（少判一个就是「轮换后旧 key 永久有效」）。
-- 时间形状与 created_at 一致（strftime('%Y-%m-%dT%H:%M:%fZ','now')），
-- 因此过期判定可以直接用字符串比较，不需要在 SQL 里做时间换算。

ALTER TABLE api_key ADD COLUMN expires_at TEXT;

CREATE INDEX IF NOT EXISTS ix_api_key_expires ON api_key(expires_at);

INSERT OR IGNORE INTO schema_version (version, name, description, applied_at, applied_by) VALUES
  (42, 'V42 api key expires',
   'R5 密钥轮换宽限期：api_key 增 expires_at（revoked_at 管人为吊销，expires_at 管到期，两者都为 NULL 即长期有效；校验路径必须同时判两者）',
   strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '042_api_key_expires.sql');

PRAGMA user_version = 42;
