//! BL-01（DEV-002 / A-02）：`reconcile_manifests` 的 **dry-run 默认**与
//! **apply 显式落库**两态判据。
//!
//! 背景：启动期对账以前直接写 `tool` 表，于是「起一次服务」「跑一次 e2e」
//! 就会把生产库改一遍（实测库指纹 `3dbd60da` → `42266f36`）。改造后：
//!
//! - `apply=false`（默认，启动期走这条）：只出报告，**一行不写**；
//! - `apply=true`（仅 `rp-tool reconcile --apply`）：孤儿 →
//!   `install_state='ORPHANED'` + `lifecycle='DISABLED'`；复原 → 只清
//!   `install_state`，`lifecycle` 留给显式 `rp-tool register`。
//!
//! 本文件守三条：①dry-run 报告与 apply 结果**逐格一致**（少报一格就是
//! 「说没事、apply 却动了两处」）；②dry-run 之后库逐列不变；③apply 幂等
//! （第二次不再重复报同一行）。夹具库建在 `temp_dir()`，不碰仓库内任何
//! `migrations/*.db`。

use database::{migrate, DbPath, Pool, PoolConfig};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tool_registry::store::reconcile_manifests;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

static TMP_SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// 夹具：临时库（全量 migrations）+ 一个 manifest 目录。
struct Fixture {
    _dir: PathBuf,
    pool: Pool,
    manifest_dir: PathBuf,
}

fn fixture(tag: &str) -> Fixture {
    let dir = std::env::temp_dir().join(format!(
        "rp-tool-reconcile-{}-{}-{}",
        tag,
        std::process::id(),
        TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).expect("fixture dir");
    let manifest_dir = dir.join("manifests");
    std::fs::create_dir_all(&manifest_dir).expect("manifest dir");
    let pool = Pool::open(PoolConfig {
        path: DbPath::File(dir.join("reconcile.db")),
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .expect("pool");
    migrate(&pool, &repo_root().join("migrations")).expect("migrations");
    Fixture {
        _dir: dir,
        pool,
        manifest_dir,
    }
}

impl Fixture {
    fn write_manifest(&self, id: &str) {
        let body = serde_json::json!({ "id": id, "name": id }).to_string();
        std::fs::write(self.manifest_dir.join(format!("{id}.json")), body).expect("write manifest");
    }

    /// 直接插一行 tool（不经 Registry：这里要的是「行处于某个状态」这个前提，
    /// 不是登记链路本身；登记链路由 first_batch_* 系列守）。
    fn insert_tool(&self, id: &str, lifecycle: &str, install_state: Option<&str>) {
        self.pool
            .with_conn(|c| {
                c.execute(
                    "INSERT INTO tool (tool_id, name, lifecycle, install_state, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                    database::rusqlite::params![id, id, lifecycle, install_state],
                )
            })
            .unwrap_or_else(|e| panic!("insert {id}: {e}"));
    }

    fn state(&self, id: &str) -> (Option<String>, Option<String>) {
        self.pool
            .with_conn(|c| {
                c.query_row(
                    "SELECT install_state, lifecycle FROM tool WHERE tool_id = ?1",
                    [id],
                    |r| {
                        Ok((
                            r.get::<_, Option<String>>(0)?,
                            r.get::<_, Option<String>>(1)?,
                        ))
                    },
                )
            })
            .unwrap_or_else(|e| panic!("state {id}: {e}"))
    }
}

/// 三条同时成立才算夹具有效：一个孤儿、一个待复原、一个未登记。
fn seed(fix: &Fixture) {
    // 孤儿：DB 有行、磁盘无 manifest。
    fix.insert_tool("rip.test.gone", "VALIDATED", None);
    // 待复原：DB 是 ORPHANED，manifest 回到磁盘。
    fix.insert_tool("rip.test.back", "DISABLED", Some("ORPHANED"));
    fix.write_manifest("rip.test.back");
    // 未登记：只在磁盘上。
    fix.write_manifest("rip.test.new");
}

#[test]
fn dry_run_reports_every_cell_and_writes_nothing() {
    let fix = fixture("dry");
    seed(&fix);

    let out = reconcile_manifests(&fix.pool, std::slice::from_ref(&fix.manifest_dir), false)
        .expect("reconcile");

    assert!(!out.applied, "默认必须是 dry-run");
    assert_eq!(out.manifest_dirs, 1);
    assert_eq!(out.orphaned, vec!["rip.test.gone".to_string()]);
    assert_eq!(out.restored, vec!["rip.test.back".to_string()]);
    assert_eq!(out.unregistered, vec!["rip.test.new".to_string()]);

    // 零写入：两个方向的行都停在原状态。
    assert_eq!(
        fix.state("rip.test.gone"),
        (None, Some("VALIDATED".to_string())),
        "dry-run 不得把孤儿标成 ORPHANED"
    );
    assert_eq!(
        fix.state("rip.test.back"),
        (Some("ORPHANED".to_string()), Some("DISABLED".to_string())),
        "dry-run 不得清掉孤儿标记"
    );
}

#[test]
fn apply_writes_exactly_what_dry_run_reported() {
    let fix = fixture("apply");
    seed(&fix);

    let dry = reconcile_manifests(&fix.pool, std::slice::from_ref(&fix.manifest_dir), false)
        .expect("dry");
    let wet = reconcile_manifests(&fix.pool, std::slice::from_ref(&fix.manifest_dir), true)
        .expect("apply");

    // ① 报告逐格一致（applied 位除外）。
    assert!(wet.applied);
    assert_eq!(dry.orphaned, wet.orphaned);
    assert_eq!(dry.restored, wet.restored);
    assert_eq!(dry.unregistered, wet.unregistered);

    // ② 孤儿：install_state + lifecycle 一起变（只标 ORPHANED 会让目录照旧
    //    以 VALIDATED 卖出去）。
    assert_eq!(
        fix.state("rip.test.gone"),
        (Some("ORPHANED".to_string()), Some("DISABLED".to_string()))
    );
    // ③ 复原：只清 install_state，lifecycle 留在 DISABLED（不能替健康探针解封）。
    assert_eq!(
        fix.state("rip.test.back"),
        (None, Some("DISABLED".to_string())),
        "复原不得顺手把 lifecycle 拉回 VALIDATED"
    );
}

#[test]
fn apply_is_idempotent() {
    let fix = fixture("idem");
    seed(&fix);

    let first = reconcile_manifests(&fix.pool, std::slice::from_ref(&fix.manifest_dir), true)
        .expect("first");
    assert_eq!(first.orphaned.len(), 1);
    assert_eq!(first.restored.len(), 1);

    let second = reconcile_manifests(&fix.pool, std::slice::from_ref(&fix.manifest_dir), true)
        .expect("second");
    assert!(
        second.orphaned.is_empty(),
        "已 ORPHANED+DISABLED 的行不重复计：{:?}",
        second.orphaned
    );
    assert!(
        second.restored.is_empty(),
        "install_state 已清的行不重复计：{:?}",
        second.restored
    );
    // 未登记不是写动作，两次都照报（它只提示「磁盘有、库里没有」）。
    assert_eq!(second.unregistered, vec!["rip.test.new".to_string()]);
}

#[test]
fn deprecated_rows_are_terminal() {
    let fix = fixture("deprecated");
    // DEPRECATED 是终态：即使磁盘无 manifest 也不覆盖。
    fix.insert_tool("rip.test.old", "DEPRECATED", None);
    fix.write_manifest("rip.test.old");

    let out = reconcile_manifests(&fix.pool, std::slice::from_ref(&fix.manifest_dir), true)
        .expect("reconcile");
    assert!(
        out.orphaned.is_empty(),
        "DEPRECATED 行不该被判成孤儿：{:?}",
        out.orphaned
    );
    assert_eq!(
        fix.state("rip.test.old"),
        (None, Some("DEPRECATED".to_string())),
        "DEPRECATED 行不得被对账改写"
    );
}
