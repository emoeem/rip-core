//! `rp-context-econ`：折叠账本经济学报表（只读；Rust 实现，替代原 Python 脚本）。
//!
//! 为什么是 Rust：这是仓库里唯一需要长期跟随 schema 变化的运维小工具，
//! 写成 Python 就得在两处维护「`context_fold` 有哪些列」这一事实。这里直接
//! 用 `database::Pool` 以只读方式打开，列名跟着迁移走。
//!
//! 口径（与 `crates/context-broker/src/fold.rs` 的 `FoldStatus` 一致）：
//! - `saved` = Σ `context_fold.saved_tokens`（区间原文 − 摘要）
//! - `repay` = Σ `context_fold.repay_tokens`（再读一次摘要的成本）
//! - `restored_cost` = Σ（该折叠的 `repay_tokens` × 还原次数）
//! - `net_saved` = `saved − restored_cost`
//! - `breakeven_turns` = `ceil(repay / saved)`，`saved = 0` 时无意义（JSON 里为 null）
//!
//! 用法：
//! ```text
//! rp-context-econ --db path/to/platform.db
//! rp-context-econ --db path/to/platform.db --json
//! rp-context-econ --self-test          # 内存库 + 全链迁移自证算术
//! ```
//!
//! 退出码：0 正常；2 参数/库错误；3 自证失败。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use database::{DbPath, Pool, PoolConfig};

#[derive(Debug, Clone)]
struct FoldRow {
    workspace_id: String,
    manifest_id: String,
    saved_tokens: i64,
    repay_tokens: i64,
    restored: i64,
}

#[derive(Debug, Default)]
struct EconReport {
    folds: Vec<FoldRow>,
}

impl EconReport {
    fn total_saved(&self) -> i64 {
        self.folds.iter().map(|f| f.saved_tokens).sum()
    }
    fn total_repay(&self) -> i64 {
        self.folds.iter().map(|f| f.repay_tokens).sum()
    }
    fn restored_cost(&self) -> i64 {
        self.folds.iter().map(|f| f.repay_tokens * f.restored).sum()
    }
    fn restored_rows(&self) -> i64 {
        self.folds.iter().map(|f| f.restored).sum()
    }
    fn net_saved(&self) -> i64 {
        self.total_saved() - self.restored_cost()
    }
    /// `None` = 分母为 0（没有省下任何东西，回本无意义而不是「无穷」）。
    fn breakeven_turns(&self) -> Option<i64> {
        let saved = self.total_saved();
        if saved == 0 {
            return None;
        }
        let repay = self.total_repay();
        Some(((repay + saved - 1) / saved).max(1))
    }

    fn by_manifest(&self) -> Vec<ManifestEcon> {
        let mut bucket: BTreeMap<(String, String), ManifestEcon> = BTreeMap::new();
        for f in &self.folds {
            let slot = bucket
                .entry((f.workspace_id.clone(), f.manifest_id.clone()))
                .or_insert_with(|| ManifestEcon {
                    workspace_id: f.workspace_id.clone(),
                    manifest_id: f.manifest_id.clone(),
                    ..Default::default()
                });
            slot.folds += 1;
            slot.saved_tokens += f.saved_tokens;
            slot.repay_tokens += f.repay_tokens;
            slot.restored += f.restored;
        }
        let mut out: Vec<ManifestEcon> = bucket.into_values().collect();
        out.sort_by(|a, b| {
            b.saved_tokens
                .cmp(&a.saved_tokens)
                .then_with(|| a.workspace_id.cmp(&b.workspace_id))
                .then_with(|| a.manifest_id.cmp(&b.manifest_id))
        });
        out
    }
}

#[derive(Debug, Default, Clone)]
struct ManifestEcon {
    workspace_id: String,
    manifest_id: String,
    folds: i64,
    saved_tokens: i64,
    repay_tokens: i64,
    restored: i64,
}

impl ManifestEcon {
    fn breakeven_turns(&self) -> Option<i64> {
        if self.saved_tokens == 0 {
            return None;
        }
        Some(((self.repay_tokens + self.saved_tokens - 1) / self.saved_tokens).max(1))
    }
}

fn table_exists(pool: &Pool, name: &str) -> bool {
    pool.with_conn(|c| {
        c.query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1",
            [name],
            |_| Ok(()),
        )
    })
    .is_ok()
}

fn load_report(pool: &Pool) -> Result<EconReport, String> {
    if !table_exists(pool, "context_fold") {
        return Ok(EconReport::default());
    }
    let has_restore = table_exists(pool, "context_fold_restore");
    let mut restored: BTreeMap<String, i64> = BTreeMap::new();
    if has_restore {
        pool.with_conn(|c| -> database::DbResult<()> {
            let mut stmt =
                c.prepare("SELECT fold_id, COUNT(*) FROM context_fold_restore GROUP BY fold_id")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
            for row in rows {
                let (fold_id, count) = row?;
                restored.insert(fold_id, count);
            }
            Ok(())
        })
        .map_err(|e| format!("read context_fold_restore: {e}"))?;
    }
    let folds = pool
        .with_conn(|c| -> database::DbResult<Vec<FoldRow>> {
            let mut stmt = c.prepare(
                "SELECT fold_id, workspace_id, manifest_id, saved_tokens, repay_tokens
                 FROM context_fold ORDER BY workspace_id, from_seq",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (fold_id, workspace_id, manifest_id, saved, repay) = row?;
                out.push(FoldRow {
                    workspace_id,
                    manifest_id,
                    saved_tokens: saved,
                    repay_tokens: repay,
                    restored: restored.get(&fold_id).copied().unwrap_or(0),
                });
            }
            Ok(out)
        })
        .map_err(|e| format!("read context_fold: {e}"))?;
    Ok(EconReport { folds })
}

fn render_text(report: &EconReport) -> String {
    if report.folds.is_empty() {
        return "no folds recorded (context_fold empty or absent)".to_string();
    }
    let breakeven = match report.breakeven_turns() {
        Some(v) => v.to_string(),
        None => "n/a (nothing saved)".to_string(),
    };
    let mut out = format!(
        "context fold economics\n  folds             {}\n  saved tokens      {}\n  repay tokens      {}\n  restored rows     {} (repay {})\n  net saved         {}\n  breakeven (turns) {}\n\n  per manifest:\n",
        report.folds.len(),
        report.total_saved(),
        report.total_repay(),
        report.restored_rows(),
        report.restored_cost(),
        report.net_saved(),
        breakeven
    );
    for slot in report.by_manifest() {
        let be = match slot.breakeven_turns() {
            Some(v) => v.to_string(),
            None => "n/a".to_string(),
        };
        out.push_str(&format!(
            "    {}/{}: folds={} saved={} repay={} restored={} breakeven={}\n",
            slot.workspace_id,
            slot.manifest_id,
            slot.folds,
            slot.saved_tokens,
            slot.repay_tokens,
            slot.restored,
            be
        ));
    }
    out
}

fn render_json(report: &EconReport) -> String {
    let per_manifest: Vec<serde_json::Value> = report
        .by_manifest()
        .into_iter()
        .map(|s| {
            serde_json::json!({
                "workspace_id": s.workspace_id,
                "manifest_id": s.manifest_id,
                "folds": s.folds,
                "saved_tokens": s.saved_tokens,
                "repay_tokens": s.repay_tokens,
                "restored": s.restored,
                "breakeven_turns": s.breakeven_turns(),
            })
        })
        .collect();
    let payload = serde_json::json!({
        "folds": report.folds.len(),
        "saved_tokens": report.total_saved(),
        "repay_tokens": report.total_repay(),
        "restored_rows": report.restored_rows(),
        "restored_cost": report.restored_cost(),
        "net_saved": report.net_saved(),
        "breakeven_turns": report.breakeven_turns(),
        "by_manifest": per_manifest,
    });
    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string())
}

fn repo_root() -> Option<PathBuf> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .ok()
}

fn open_pool(db: &Path, readonly: bool) -> Result<Pool, String> {
    Pool::open(PoolConfig {
        path: DbPath::File(db.to_path_buf()),
        readonly,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .map_err(|e| format!("open {}: {e}", db.display()))
}

/// 自证：内存库 + 全链迁移 → 喂两条折叠 + 一条还原 → 断言六个数。
fn self_test() -> ExitCode {
    let Some(root) = repo_root() else {
        eprintln!("self-test: cannot resolve repo root");
        return ExitCode::from(3);
    };
    let pool = match Pool::open(PoolConfig {
        path: DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    }) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("self-test: open memory pool: {e}");
            return ExitCode::from(3);
        }
    };
    if let Err(e) = database::migrate(&pool, &root.join("migrations")) {
        eprintln!("self-test: migrate: {e}");
        return ExitCode::from(3);
    }
    let seeded = pool.with_conn(|c| -> database::DbResult<()> {
        c.execute(
            "INSERT INTO context_fold (fold_id, workspace_id, manifest_id, from_seq, to_seq,
             summary_json, saved_tokens, repay_tokens, created_at)
             VALUES ('fold-a','ws-a','ctxm-1',0,40,'{}',3000,400,'t')",
            [],
        )?;
        c.execute(
            "INSERT INTO context_fold (fold_id, workspace_id, manifest_id, from_seq, to_seq,
             summary_json, saved_tokens, repay_tokens, created_at)
             VALUES ('fold-b','ws-a','ctxm-1',40,80,'{}',1000,250,'t')",
            [],
        )?;
        c.execute(
            "INSERT INTO context_fold_restore (fold_id, workspace_id, restored_at)
             VALUES ('fold-a','ws-a','t')",
            [],
        )?;
        Ok(())
    });
    if let Err(e) = seeded {
        eprintln!("self-test: seed: {e}");
        return ExitCode::from(3);
    }
    let report = match load_report(&pool) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("self-test: load: {e}");
            return ExitCode::from(3);
        }
    };
    let checks: Vec<(&str, bool)> = vec![
        ("folds", report.folds.len() == 2),
        ("saved", report.total_saved() == 4000),
        ("repay", report.total_repay() == 650),
        ("restored_cost", report.restored_cost() == 400),
        ("net_saved", report.net_saved() == 3600),
        ("breakeven", report.breakeven_turns() == Some(1)),
        (
            "manifest_folds",
            report.by_manifest().first().map(|m| m.folds) == Some(2),
        ),
    ];
    let failed: Vec<&str> = checks
        .iter()
        .filter(|(_, ok)| !ok)
        .map(|(name, _)| *name)
        .collect();
    if !failed.is_empty() {
        eprintln!("self-test FAILED: {failed:?}\n{}", render_text(&report));
        return ExitCode::from(3);
    }
    println!(
        "self-test ok: {}",
        checks
            .iter()
            .map(|(n, _)| *n)
            .collect::<Vec<_>>()
            .join(", ")
    );
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let mut db: Option<PathBuf> = None;
    let mut json = false;
    let mut self_test_flag = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--db" => match args.next() {
                Some(v) => db = Some(PathBuf::from(v)),
                None => {
                    eprintln!("--db requires a path");
                    return ExitCode::from(2);
                }
            },
            "--json" => json = true,
            "--self-test" => self_test_flag = true,
            "-h" | "--help" => {
                println!(
                    "rp-context-econ --db <sqlite> [--json] | --self-test\n\
                     只读统计 context_fold / context_fold_restore 的 saved / repay / 回本。"
                );
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unknown argument: {other}");
                return ExitCode::from(2);
            }
        }
    }
    if self_test_flag {
        return self_test();
    }
    let Some(db) = db else {
        eprintln!("missing --db <sqlite> (or use --self-test)");
        return ExitCode::from(2);
    };
    if !db.exists() {
        eprintln!("db not found: {}", db.display());
        return ExitCode::from(2);
    }
    let pool = match open_pool(&db, true) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    match load_report(&pool) {
        Ok(report) => {
            println!(
                "{}",
                if json {
                    render_json(&report)
                } else {
                    render_text(&report)
                }
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breakeven_is_none_without_savings() {
        let report = EconReport::default();
        assert_eq!(report.breakeven_turns(), None);
    }

    #[test]
    fn breakeven_rounds_up_to_at_least_one() {
        let report = EconReport {
            folds: vec![FoldRow {
                workspace_id: "ws".into(),
                manifest_id: "m".into(),
                saved_tokens: 4000,
                repay_tokens: 650,
                restored: 0,
            }],
        };
        assert_eq!(report.breakeven_turns(), Some(1));
        assert_eq!(report.net_saved(), 4000);
    }

    #[test]
    fn restore_cost_is_repay_times_restores() {
        let report = EconReport {
            folds: vec![
                FoldRow {
                    workspace_id: "ws".into(),
                    manifest_id: "m".into(),
                    saved_tokens: 1000,
                    repay_tokens: 100,
                    restored: 3,
                },
                FoldRow {
                    workspace_id: "ws".into(),
                    manifest_id: "m".into(),
                    saved_tokens: 500,
                    repay_tokens: 50,
                    restored: 0,
                },
            ],
        };
        assert_eq!(report.restored_cost(), 300);
        assert_eq!(report.net_saved(), 1200);
        assert_eq!(report.by_manifest().len(), 1);
        assert_eq!(report.by_manifest()[0].folds, 2);
    }
}
