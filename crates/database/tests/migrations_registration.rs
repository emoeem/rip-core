//! 迁移链的**登记行**完整性：每个 `migrations/NNN_*.sql` 落库后，`schema_version`
//! 里必须有它那一行，且 `name` / `applied_by` 都不能是空。
//!
//! 为什么单独一个测试文件：
//!   执行器只校验 `PRAGMA user_version`（`migrate.rs:123-140`），**完全不看
//!   `schema_version`**。于是「DDL 生效 + user_version 推进 + 登记行缺失」这种
//!   半成功状态在链上完全静默。2026-12-11 实测到过：042/043 两个文件写的是
//!   `INSERT OR IGNORE INTO schema_version (version, description, applied_at)`，
//!   漏了 `name`——该列 `NOT NULL` 且无默认值，`INSERT OR IGNORE` 把冲突/约束
//!   失败**静默吞掉**，结果是 87 张表建好、`user_version = 43`、`schema_version`
//!   里最大只有 41。任何按 `schema_version` 核对迁移链的地方（`verify.py`、
//!   备份恢复的版本对账、运维排查）都会看到「卡在 41」。
//!
//! 判据（三条，缺一条都可能漏掉上面那种行）：
//!   1. 每个迁移版本在 `schema_version` 里**恰好一行**；
//!   2. `name` 与 `applied_by` 都非空（`applied_by` 是文件名，便于定位坏脚本）；
//!   3. 空库上第一次迁移**不做静默跳过**：本次 `applied` 的版本集合必须等于
//!      `schema_version` 里出现的版本集合——真发生 `OR IGNORE` 吞行时这条先红。
//!
//! 用内存库（`DbPath::Memory`）跑，不动任何 `migrations/*.db` 副本，可并行。

use database::{discover_migrations, migrate, DbPath, Pool, PoolConfig};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn repo_migrations_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../migrations")
        .canonicalize()
        .expect("migrations dir must exist")
}

fn memory_pool() -> Pool {
    Pool::open(PoolConfig {
        path: DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .expect("open in-memory pool")
}

#[test]
fn every_migration_leaves_a_registration_row() {
    let dir = repo_migrations_dir();
    let expected: Vec<i64> = discover_migrations(&dir)
        .expect("discover migrations")
        .into_iter()
        .map(|m| m.version)
        .collect();
    assert!(!expected.is_empty(), "migrations dir must not be empty");

    let pool = memory_pool();
    let applied = migrate(&pool, &dir).expect("migrate on empty in-memory db");
    let applied_versions: Vec<i64> = applied.iter().map(|m| m.version).collect();
    assert_eq!(
        applied_versions, expected,
        "a fresh db must apply every migration exactly once, in order"
    );

    // 判据 1+2：登记行数、name/applied_by 非空。
    let rows: Vec<(i64, String, String, String)> = pool
        .with_conn(|c| {
            let mut stmt = c
                .prepare(
                    "SELECT version, name, coalesce(description, ''), applied_by
                       FROM schema_version ORDER BY version",
                )
                .unwrap();
            let it = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })
                .unwrap();
            it.collect::<Result<Vec<_>, _>>()
        })
        .expect("read schema_version");

    let registered: Vec<i64> = rows.iter().map(|r| r.0).collect();
    let missing: Vec<i64> = expected
        .iter()
        .copied()
        .filter(|v| !registered.contains(v))
        .collect();
    assert!(
        missing.is_empty(),
        "migrations applied but absent from schema_version (INSERT silently dropped?): {missing:?}"
    );
    assert_eq!(
        registered, expected,
        "schema_version must have exactly one row per migration, no extras"
    );

    for (version, name, description, applied_by) in &rows {
        assert!(
            !name.trim().is_empty(),
            "schema_version.name is empty for version {version} (column is NOT NULL)"
        );
        assert!(
            !applied_by.trim().is_empty(),
            "schema_version.applied_by is empty for version {version}; \
             the migration file must pass its own filename"
        );
        if *version >= 41 {
            // 041 起新文件统一带描述；留下这条是为了让「复制粘贴忘改描述」
            // 在链尾立刻可见，而不是等文档对账。
            assert!(
                !description.trim().is_empty(),
                "schema_version.description is empty for version {version}"
            );
        }
        assert!(
            applied_by.ends_with(".sql"),
            "applied_by for version {version} should be a migration filename, got {applied_by:?}"
        );
    }

    // 判据 3：登记行集合 == 本次 applied 集合（在空库上两者必须等价）。
    assert_eq!(
        registered, applied_versions,
        "applied set and registered set diverged on a fresh db: \
         a migration's schema_version INSERT was silently dropped"
    );
}
