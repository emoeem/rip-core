//! P3：折叠账本的判据面（保真清单硬门、经济学、可逆、workspace 隔离）。

use context_broker::{FactKind, FoldFact, FoldLedger, FoldOpts, FoldSummary, WorkspaceId};
use database::{DbPath, Pool, PoolConfig};
use std::path::PathBuf;
use std::time::Duration;

fn migrated_pool() -> Pool {
    let pool = Pool::open(PoolConfig {
        path: DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .expect("memory pool");
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    database::migrate(&pool, &dir).expect("migrate");
    pool
}

fn summary() -> FoldSummary {
    FoldSummary::checked(
        "读了 context-broker 的装配链路，确认 workspace 过滤落在 SQL 层。",
        vec![
            FoldFact::new(FactKind::Path, "crates/context-broker/src/manifest.rs:235"),
            FoldFact::new(
                FactKind::Signature,
                "pub fn manifest_in(&self, workspace: &WorkspaceId, manifest_id: &str) -> Result<ManifestView, ContextBrokerError>",
            ),
            FoldFact::new(
                FactKind::Error,
                "workspace scope rejected: workspace id 不能为空",
            ),
            FoldFact::new(FactKind::Value, "LATEST_MIGRATION_VERSION = 40"),
            FoldFact::new(FactKind::Decision, "选了 SQL 过滤而不是读后判断，因为后者会泄漏存在性")
                .with_note("安全边界"),
        ],
    )
    .expect("valid summary")
}

fn opts() -> FoldOpts {
    FoldOpts {
        range_tokens: 4096,
        min_fold_tokens: 512,
    }
}

#[test]
fn compress_then_search_finds_retained_fact() {
    let ledger = FoldLedger::new(migrated_pool());
    let ws = WorkspaceId::new("ws-a").unwrap();
    let receipt = ledger
        .compress(&ws, "ctxm-1", 0, 40, &summary(), &opts())
        .expect("compress");
    assert_eq!(receipt.facts_kept, 5);

    let hits = ledger
        .search_context(&ws, "ctxm-1", "manifest.rs:235")
        .expect("search");
    assert_eq!(hits.len(), 1, "path fact should be searchable");
    assert!(hits[0]
        .matched_facts
        .iter()
        .any(|f| f.text.contains("manifest.rs:235")));

    let by_value = ledger
        .search_context(&ws, "ctxm-1", "LATEST_MIGRATION_VERSION")
        .expect("search value");
    assert_eq!(by_value.len(), 1);
    assert_eq!(by_value[0].fold_id, receipt.fold_id);
}

#[test]
fn decompress_returns_byte_identical_summary() {
    let ledger = FoldLedger::new(migrated_pool());
    let ws = WorkspaceId::new("ws-a").unwrap();
    let src = summary();
    let receipt = ledger
        .compress(&ws, "ctxm-1", 0, 40, &src, &opts())
        .expect("compress");
    let restored = ledger
        .decompress(&ws, &receipt.fold_id)
        .expect("decompress");
    assert_eq!(restored.summary, src, "还原必须逐字段一致");
    let status = ledger.status(&ws, "ctxm-1").expect("status");
    assert_eq!(status.restored, 1);
}

#[test]
fn economics_numbers_match_constructed_input() {
    let ledger = FoldLedger::new(migrated_pool());
    let ws = WorkspaceId::new("ws-a").unwrap();
    let src = summary();
    let expected_repay = src.est_tokens();
    let receipt = ledger
        .compress(&ws, "ctxm-1", 0, 40, &src, &opts())
        .expect("compress");
    assert_eq!(receipt.repay_tokens, expected_repay);
    assert_eq!(receipt.saved_tokens, 4096 - expected_repay);
    assert_eq!(
        receipt.breakeven_turns,
        expected_repay.div_ceil(4096 - expected_repay).max(1)
    );
    let status = ledger.status(&ws, "ctxm-1").expect("status");
    assert_eq!(status.saved_tokens, receipt.saved_tokens);
    assert_eq!(status.repay_tokens, receipt.repay_tokens);
    assert_eq!(status.folds, 1);
}

#[test]
fn empty_facts_are_rejected() {
    let ledger = FoldLedger::new(migrated_pool());
    let ws = WorkspaceId::new("ws-a").unwrap();
    let empty = FoldSummary {
        narrative: "没有事实".to_string(),
        facts: Vec::new(),
    };
    let err = ledger
        .compress(&ws, "ctxm-1", 0, 40, &empty, &opts())
        .expect_err("empty facts must be rejected");
    assert!(err.to_string().contains("facts"), "got: {err}");
}

#[test]
fn path_fact_without_line_number_is_rejected() {
    let invalid = FoldSummary {
        narrative: "路径没行号".to_string(),
        facts: vec![FoldFact::new(
            FactKind::Path,
            "crates/context-broker/src/fold.rs",
        )],
    };
    let err = invalid.validate().expect_err("path without line must fail");
    assert!(err.to_string().contains("行号"), "got: {err}");
}

#[test]
fn tiny_range_is_rejected() {
    let ledger = FoldLedger::new(migrated_pool());
    let ws = WorkspaceId::new("ws-a").unwrap();
    let err = ledger
        .compress(
            &ws,
            "ctxm-1",
            0,
            4,
            &summary(),
            &FoldOpts {
                range_tokens: 100,
                min_fold_tokens: 512,
            },
        )
        .expect_err("tiny range must be rejected");
    assert!(err.to_string().contains("阈值"), "got: {err}");
}

#[test]
fn folding_without_saving_is_rejected() {
    let ledger = FoldLedger::new(migrated_pool());
    let ws = WorkspaceId::new("ws-a").unwrap();
    let src = summary();
    let err = ledger
        .compress(
            &ws,
            "ctxm-1",
            0,
            4,
            &src,
            &FoldOpts {
                range_tokens: src.est_tokens(),
                min_fold_tokens: 0,
            },
        )
        .expect_err("no-savings fold must be rejected");
    assert!(err.to_string().contains("无收益"), "got: {err}");
}

#[test]
fn cross_workspace_cannot_read_or_restore() {
    let ledger = FoldLedger::new(migrated_pool());
    let a = WorkspaceId::new("ws-a").unwrap();
    let b = WorkspaceId::new("ws-b").unwrap();
    let receipt = ledger
        .compress(&a, "ctxm-1", 0, 40, &summary(), &opts())
        .expect("compress");
    assert!(
        ledger
            .search_context(&b, "ctxm-1", "manifest.rs")
            .unwrap()
            .is_empty(),
        "other workspace must see no folds"
    );
    let err = ledger
        .decompress(&b, &receipt.fold_id)
        .expect_err("cross-workspace restore must fail");
    assert!(err.to_string().contains("not found"), "got: {err}");
    assert_eq!(ledger.status(&b, "ctxm-1").unwrap().folds, 0);
}
