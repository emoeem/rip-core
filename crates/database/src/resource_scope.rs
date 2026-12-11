//! 资源级 workspace 授权（E10 R3 方案 A）。
//!
//! 背景：`search_index_doc` 与它的真值来源 `resource` 表都没有 workspace 列
//! （见 `migrations/041_resource_scope.sql` 抬头），给索引加列只会产生恒为
//! `default` 的**假标签**。本模块改为把「哪个资源属于哪个 workspace」放进独立
//! 关系表，查询时 JOIN 过滤——资源本身不分片，分片的是可见性。
//!
//! 三条语义（fail-closed）：
//!
//! 1. **没有行 = 不可见**。新资源必须显式 `grant` 才进任何 workspace 的可见集；
//!    历史资源**不回填**（回填等于全员可见，正是本方案要避免的假隔离）。
//! 2. **多对多**。同一资源可以同时授权给多个 workspace（`PRIMARY KEY` 保证同一
//!    workspace 内不重复）。
//! 3. **空标识即拒绝**。`resource_id` / `workspace_id` 为空白时返回
//!    [`DbError::Validation`]，避免「空字符串 = 全部」这种反向默认。
//!
//! 与 `context_manifest.workspace_id`（`migrations/038_*.sql`）同一口径：
//! workspace 只是文本标识，真正的边界由调用方每次显式传入。

use crate::error::{DbError, DbResult};
use crate::pool::Pool;

/// 一条授权记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceScopeEntry {
    /// 资源 ID（`gh:owner/repo`、`url:hash16` 等稳定 ID，见 `resource.resource_id`）。
    pub resource_id: String,
    /// 授权到的 workspace。
    pub workspace_id: String,
    /// 授权时间（UTC，`YYYY-MM-DDTHH:MM:SSZ`）。
    pub granted_at: String,
    /// 授权人/来源（迁移或调用方标识）。
    pub granted_by: String,
}

impl ResourceScopeEntry {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            resource_id: row.get(0)?,
            workspace_id: row.get(1)?,
            granted_at: row.get(2)?,
            granted_by: row.get(3)?,
        })
    }
}

/// 校验标识：非空且不全空白。
fn require_id(field: &str, value: &str) -> DbResult<()> {
    if value.trim().is_empty() {
        return Err(DbError::Validation(format!(
            "{field} must not be empty (empty identifier would mean 'match everything')"
        )));
    }
    Ok(())
}

/// 授权：把资源放进 workspace 的可见集。
///
/// 返回 `true` 表示本次新建了授权行，`false` 表示已存在（幂等，不覆盖原
/// `granted_at`/`granted_by`——谁先授权的记录不被后来的重复调用改写）。
pub fn grant(
    pool: &Pool,
    resource_id: &str,
    workspace_id: &str,
    granted_by: &str,
) -> DbResult<bool> {
    require_id("resource_id", resource_id)?;
    require_id("workspace_id", workspace_id)?;
    require_id("granted_by", granted_by)?;
    pool.with_tx(|tx| {
        let changed = tx.execute(
            "INSERT OR IGNORE INTO resource_scope(resource_id, workspace_id, granted_by)
             VALUES (?1, ?2, ?3)",
            rusqlite::params![resource_id, workspace_id, granted_by],
        )?;
        Ok::<_, rusqlite::Error>(changed == 1)
    })
}

/// 撤销：从 workspace 的可见集移除。返回 `true` 表示确实删掉了行。
pub fn revoke(pool: &Pool, resource_id: &str, workspace_id: &str) -> DbResult<bool> {
    require_id("resource_id", resource_id)?;
    require_id("workspace_id", workspace_id)?;
    pool.with_tx(|tx| {
        let changed = tx.execute(
            "DELETE FROM resource_scope WHERE resource_id = ?1 AND workspace_id = ?2",
            rusqlite::params![resource_id, workspace_id],
        )?;
        Ok::<_, rusqlite::Error>(changed == 1)
    })
}

/// 可见性判定：该资源是否授权给了该 workspace。
pub fn is_visible(pool: &Pool, resource_id: &str, workspace_id: &str) -> DbResult<bool> {
    require_id("resource_id", resource_id)?;
    require_id("workspace_id", workspace_id)?;
    pool.with_conn(|conn| {
        let n: i64 = conn.query_row(
            "SELECT count(*) FROM resource_scope WHERE resource_id = ?1 AND workspace_id = ?2",
            rusqlite::params![resource_id, workspace_id],
            |row| row.get(0),
        )?;
        Ok::<_, rusqlite::Error>(n > 0)
    })
}

/// 某资源的全部授权 workspace（按授权时间排序，稳定）。
pub fn workspaces_of(pool: &Pool, resource_id: &str) -> DbResult<Vec<ResourceScopeEntry>> {
    require_id("resource_id", resource_id)?;
    pool.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT resource_id, workspace_id, granted_at, granted_by
               FROM resource_scope WHERE resource_id = ?1
              ORDER BY granted_at ASC, workspace_id ASC",
        )?;
        let rows = stmt.query_map([resource_id], ResourceScopeEntry::from_row)?;
        rows.collect::<Result<Vec<_>, _>>()
    })
}

/// 某 workspace 的可见资源（分页；`limit` 上限 500，越界按 500 处理）。
pub fn resources_in(
    pool: &Pool,
    workspace_id: &str,
    limit: usize,
    offset: usize,
) -> DbResult<Vec<ResourceScopeEntry>> {
    require_id("workspace_id", workspace_id)?;
    let limit = limit.clamp(1, 500) as i64;
    let offset = offset as i64;
    pool.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT resource_id, workspace_id, granted_at, granted_by
               FROM resource_scope WHERE workspace_id = ?1
              ORDER BY granted_at ASC, resource_id ASC
              LIMIT ?2 OFFSET ?3",
        )?;
        let rows = stmt.query_map(
            rusqlite::params![workspace_id, limit, offset],
            ResourceScopeEntry::from_row,
        )?;
        rows.collect::<Result<Vec<_>, _>>()
    })
}

/// 某 workspace 的可见资源数。
pub fn visible_count(pool: &Pool, workspace_id: &str) -> DbResult<i64> {
    require_id("workspace_id", workspace_id)?;
    pool.with_conn(|conn| {
        conn.query_row(
            "SELECT count(*) FROM resource_scope WHERE workspace_id = ?1",
            [workspace_id],
            |row| row.get(0),
        )
    })
}

/// 检索侧过滤片段：拼进 `WHERE` 即「只看本 workspace 可见的资源」。
///
/// `column` 是资源 ID 列（例如 `search_index_doc.resource_id` 或别名
/// `d.resource_id`）；参数用 `?` 占位，调用方按顺序绑定 workspace 值。
/// 刻意只给片段而不给拼好的 SQL：绑定顺序由调用方掌握，避免这里偷偷改语义。
pub fn visible_filter_sql(column: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM resource_scope rs WHERE rs.resource_id = {column} AND rs.workspace_id = ?)"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrate::migrate;
    use crate::pool::{DbPath, Pool, PoolConfig};
    use std::path::Path;
    use std::time::Duration;

    fn mem_pool() -> Pool {
        let pool = Pool::open(PoolConfig {
            path: DbPath::Memory,
            readonly: false,
            max_connections: 1,
            busy_timeout: Duration::from_secs(2),
        })
        .expect("memory pool");
        let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../migrations"));
        migrate(&pool, dir).expect("migrate real chain");
        pool
    }

    #[test]
    fn grant_is_fail_closed_and_idempotent() {
        let pool = mem_pool();
        assert!(
            !is_visible(&pool, "gh:o/r", "ws-a").unwrap(),
            "未授权即不可见"
        );
        assert!(grant(&pool, "gh:o/r", "ws-a", "test").unwrap(), "首次授权");
        assert!(
            !grant(&pool, "gh:o/r", "ws-a", "other").unwrap(),
            "重复授权幂等"
        );
        assert!(is_visible(&pool, "gh:o/r", "ws-a").unwrap());
        assert!(
            !is_visible(&pool, "gh:o/r", "ws-b").unwrap(),
            "跨 workspace 不可见"
        );
        let entries = workspaces_of(&pool, "gh:o/r").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].granted_by, "test", "重复授权不得改写首个授权人");
    }

    #[test]
    fn multi_workspace_membership_and_paging() {
        let pool = mem_pool();
        for i in 0..3 {
            grant(&pool, &format!("gh:o/r{i}"), "ws-a", "test").unwrap();
        }
        grant(&pool, "gh:o/r0", "ws-b", "test").unwrap();
        assert_eq!(visible_count(&pool, "ws-a").unwrap(), 3);
        assert_eq!(visible_count(&pool, "ws-b").unwrap(), 1);
        let page = resources_in(&pool, "ws-a", 2, 1).unwrap();
        assert_eq!(page.len(), 2, "分页");
        assert_eq!(resources_in(&pool, "ws-a", 10_000, 0).unwrap().len(), 3);
    }

    #[test]
    fn revoke_removes_visibility() {
        let pool = mem_pool();
        grant(&pool, "gh:o/r", "ws-a", "test").unwrap();
        assert!(revoke(&pool, "gh:o/r", "ws-a").unwrap());
        assert!(!revoke(&pool, "gh:o/r", "ws-a").unwrap(), "重复撤销非致命");
        assert!(!is_visible(&pool, "gh:o/r", "ws-a").unwrap());
    }

    #[test]
    fn blank_identifiers_are_rejected() {
        let pool = mem_pool();
        for (r, w) in [("", "ws"), ("  ", "ws"), ("gh:o/r", ""), ("gh:o/r", "\t")] {
            assert!(
                grant(&pool, r, w, "test").is_err(),
                "空标识必须被拒: {r:?}/{w:?}"
            );
        }
        assert!(is_visible(&pool, "", "ws").is_err());
        assert!(visible_count(&pool, "   ").is_err());
    }

    #[test]
    fn filter_sql_executes_against_index_table() {
        let pool = mem_pool();
        grant(&pool, "gh:o/visible", "ws-a", "test").unwrap();
        grant(&pool, "gh:o/other", "ws-b", "test").unwrap();
        let sql = format!(
            "SELECT count(*) FROM (SELECT 'gh:o/visible' AS resource_id
                                    UNION ALL SELECT 'gh:o/other') d
              WHERE {}",
            visible_filter_sql("d.resource_id")
        );
        let n: i64 = pool
            .with_conn(|conn| conn.query_row(&sql, ["ws-a"], |row| row.get(0)))
            .unwrap();
        assert_eq!(n, 1, "过滤片段必须只放行本 workspace 的资源");
    }
}
