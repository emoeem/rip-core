//! 迁移副本幂等验收（P7-1 判据延续，P7-3 自验项）：把仓库 migrations 目录
//! 原样拷贝到临时目录，对临时文件库连续执行两次 database::migrate，第二次
//! 必须 no-op，且两次之间 schema 对象无差异（sqlite_master 全量比对）。

#![deny(missing_docs)]

use database::{DbPath, Pool, PoolConfig};
use std::path::PathBuf;
use std::time::Duration;

/// schema 快照（sqlite_master 全量：type/name/sql 排序拼接）。
fn schema_snapshot(pool: &Pool) -> String {
    pool.with_conn(|c| -> database::rusqlite::Result<String> {
        let mut stmt = c
            .prepare(
                "SELECT type, name, sql FROM sqlite_master
                 WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name",
            )
            .unwrap();
        let rows: Vec<(String, String, Option<String>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        Ok(rows
            .into_iter()
            .map(|(t, n, s)| format!("{t}|{n}|{}", s.unwrap_or_default()))
            .collect::<Vec<_>>()
            .join("\n"))
    })
    .unwrap()
}

#[test]
fn migrations_copy_is_idempotent_with_no_schema_diff() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    let tmp = std::env::temp_dir().join(format!("rip-agent-migration-copy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    for entry in std::fs::read_dir(&src).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.ends_with(".sql") {
            std::fs::copy(entry.path(), tmp.join(&*name)).unwrap();
        }
    }
    let db_path = tmp.join("idempotency-check.db");
    let pool = Pool::open(PoolConfig {
        path: DbPath::File(db_path),
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .unwrap();

    let first = database::migrate(&pool, &tmp).unwrap();
    let applied_first: Vec<i64> = first.iter().map(|m| m.version).collect();
    let snapshot_after_first = schema_snapshot(&pool);
    // 001 到 028 全量执行（013 为 P7-3 agent memory 三表，014 为 P7-4
    // 运行控制与步骤轨迹两表，015 为 P7-5 trace 关联，016 为 P8-1
    // workflow 定义版本化，017 为 P8-2 workflow 运行持久化，018 为 P8-3
    // workflow 控制面与六 ID 关联，019 为 P9-3 REST 对外访问审计表，
    // 020 为 RIP3 P5-2 研究编排域三表 research_plan/plan_item/plan_event，
    // 021 为 RIP3 P5-7 验证证据档 research_evidence，
    // 022 为 RIP3 P5-8 覆盖矩阵与自适应研究，023 为 WSW-1 wsw_body_blob CAS 表，
    // 024 为 WSW-2 wsw_intercept 拦截队列三表，025 为 WSW-3 wsw_exchange
    // 四表（exchange/tab/version/send），026 为 MA-1 caller/api_key 两表，
    // 027 为 MA-2 caller 归属四列 + caller_budget 配置表，028 为 WSW-4 fuzz 两表，
    // 031 为 Projects/Research Assets，032 为 Nuclei 模板知识类型，033 为 KSE review history，
    // 034 为来源级数据权利决策（V1 knowledge_source_rights）。
    // 链尾从 migrations/ 实际最大编号推导（与 database 导出常量互相核对），不写字面量；
    // 加新迁移只需改 database::LATEST_MIGRATION_VERSION 一处。
    let chain_tail: i64 = database::discover_migrations(&src)
        .unwrap()
        .last()
        .expect("migrations dir must not be empty")
        .version;
    assert_eq!(
        chain_tail,
        database::LATEST_MIGRATION_VERSION,
        "database::LATEST_MIGRATION_VERSION 与 migrations/ 链尾漂移"
    );
    assert_eq!(
        applied_first,
        (1..=chain_tail).collect::<Vec<_>>(),
        "all migrations 001..{chain_tail} must apply once"
    );

    let second = database::migrate(&pool, &tmp).unwrap();
    assert!(second.is_empty(), "second run must be a no-op: {second:?}");
    let snapshot_after_second = schema_snapshot(&pool);
    assert_eq!(
        snapshot_after_first, snapshot_after_second,
        "schema must not change across a repeated migration run"
    );

    let user_version: i64 = pool
        .with_conn(|c| c.query_row("PRAGMA user_version", [], |r| r.get(0)))
        .unwrap();
    assert_eq!(user_version, chain_tail);

    let _ = std::fs::remove_dir_all(&tmp);
}
