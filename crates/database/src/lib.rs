//! RIP 数据库基础设施（MODULE_BOUNDARIES §8.1 database 行）。
//!
//! - [`pool`]：rusqlite Connection 连接池（同步，Mutex+Condvar，`with_conn` / `with_tx`）
//! - [`migrate`]：迁移执行器（按 `NNN_name.sql` 版本号顺序执行，user_version 幂等）
//! - [`backup`]：备份/恢复（Online Backup API 快照 + tar 归档 + sha256 manifest，
//!   ROADMAP §11.3 P10-5 / SESSION-HANDOFF §十）
//! - [`retention`]：数据保留归档（策略驱动旧行入档 + 行数对账，SESSION-HANDOFF §十）
//!
//! 不含 SQL 方言与业务表知识：表结构归各 engine 与 migrations/ 拥有。
#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[allow(missing_docs)] // 命令行参数面：模式变体与字段名即文档，逐条 doc 反而噪声
pub mod admin_cli;
pub mod backup;
pub mod error;
pub mod hash;
pub mod jsonschema_lite;
pub mod key_usage;
pub mod migrate;
pub mod pool;
pub mod resource_scope;
pub mod retention;

pub use backup::{
    backup_to_archive, restore_from_archive, verify_archive, BackupManifest, BackupReport,
    RestoreReport, ARCHIVE_FORMAT_VERSION, DB_MEMBER, MANIFEST_MEMBER,
};
pub use error::{DbError, DbResult};
pub use hash::sha256_hex;
pub use key_usage::{classify, usage_report, CallerUsage, KeyState, KeyUsageRow};
pub use migrate::{discover_migrations, migrate, AppliedMigration, Migration};
pub use pool::{DbPath, Pool, PoolConfig, PooledConn};
pub use retention::{
    builtin_policies, run_retention, RetentionOutcome, RetentionPolicy, RetentionReport,
};

/// 重导出 rusqlite：下游 engine 只依赖本 crate，不直接声明 rusqlite。
pub use rusqlite;

/// 当前迁移链尾（`migrations/NNN_*.sql` 的最大版本号）。
///
/// 加新迁移时只改这一处：测试与运行期的链尾断言一律引用本常量，不再写字面量。
/// `chain_tail_matches_migrations_dir` 单测会扫真实 `migrations/` 目录核对，
/// 加了迁移忘记改这里会立刻失败。
pub const LATEST_MIGRATION_VERSION: i64 = 45;

#[cfg(test)]
mod chain_tail_tests {
    use super::*;
    use std::path::Path;

    /// 常量必须等于 `migrations/` 里实际存在的最大版本号（链尾守卫）。
    #[test]
    fn chain_tail_matches_migrations_dir() {
        let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../migrations"));
        let migrations = discover_migrations(dir).expect("scan migrations dir");
        let max = migrations
            .last()
            .map(|m| m.version)
            .expect("migrations dir must not be empty");
        assert_eq!(
            LATEST_MIGRATION_VERSION, max,
            "LATEST_MIGRATION_VERSION drifted from migrations/ chain tail"
        );
    }
}
