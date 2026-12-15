//! Exercise the public CLI on small private fixtures, never the operator's database.
use std::path::Path;
use std::process::Command;

fn admin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_rp-admin"))
}

#[test]
fn migration_check_never_creates_missing_database() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("missing.db");
    let out = admin()
        .args(["migrate", "--check", "--db"])
        .arg(&db)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    let help = admin().arg("--help").output().unwrap();
    assert!(help.status.success());
    let usage = String::from_utf8(help.stdout).unwrap();
    assert!(usage.contains("rp-admin migrate "));
    assert!(usage.contains("rp-admin drill-backup "));
}

#[test]
fn drill_owns_only_its_private_child() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("source.db");
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch("CREATE TABLE t(id INTEGER); PRAGMA user_version=7;")
        .unwrap();
    let work = dir.path().join("workspace");
    std::fs::create_dir(&work).unwrap();
    for name in ["marker", "primary.db", "drill-archive.tar"] {
        std::fs::write(work.join(name), name).unwrap();
    }
    for keep in [false, true] {
        let mut cmd = admin();
        cmd.args(["drill-backup", "--db"])
            .arg(&db)
            .arg("--work")
            .arg(&work);
        if keep {
            cmd.arg("--keep");
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(report["ok"], true);
        for name in ["marker", "primary.db", "drill-archive.tar"] {
            assert_eq!(std::fs::read_to_string(work.join(name)).unwrap(), name);
        }
        assert_eq!(
            std::fs::read_dir(&work).unwrap().count(),
            3 + usize::from(keep)
        );
        if keep {
            let child = Path::new(report["work_dir"].as_str().unwrap());
            assert_eq!(child.parent(), Some(work.as_path()));
            assert!(child.join("drill-archive.tar").is_file());
            assert!(child.join("primary.db").is_file());
        }
    }
}
