//! 拿**仓库里真实的三份文档**做一次解析：这是「文档格式漂移」的探针。
//!
//! 单元测试用手写样本证明解析逻辑；这里证明「脚本真的写成了那个格式」。
//! 两个脚本的 grep 断言（`grep -q '^PERCENTILE …'`）只能保证它们自己那一刻
//! 写对了，改格式的人往往先改文档再改脚本——所以判据必须钉在消费者的解析器上。
//!
//! 断言刻意宽松（只要求「至少一条、且分位单调」）：证据文档会随复跑更新数字，
//! 钉死具体数字会让每次复跑都要改测试，那是假红。

use std::path::Path;

use observability::ledger::LedgerSnapshot;
use observability::markdown::{Percentiles, SoakSnapshot};

fn repo_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

#[test]
fn real_ledger_parses_and_has_runs() {
    let path = repo_root().join("docs/phase10/perf-baseline/log.jsonl");
    let snap = LedgerSnapshot::load(&path)
        .expect("load ledger")
        .expect("ledger must exist in repo");
    assert!(!snap.runs.is_empty(), "账本里至少要有一条 run");
    let latest = snap.latest().expect("latest run");
    assert!(
        latest.assemble_ms.is_some() || latest.dispatch_ms.is_some(),
        "最近一条 run 至少要带一个数值指标：{latest:?}"
    );
}

#[test]
fn real_percentiles_doc_parses() {
    let path = repo_root().join("docs/phase10/PERF-PERCENTILES.md");
    let doc = Percentiles::load(&path)
        .expect("load percentiles")
        .expect("PERF-PERCENTILES.md 必须存在（scripts/perf_percentiles.sh 生成）");
    assert!(
        doc.metrics.len() >= 2,
        "至少要解析出 assemble_ms 与 dispatch_ms 两条：{:?}",
        doc.metrics
    );
    for metric in &doc.metrics {
        assert!(
            !metric.guard_samples().is_empty(),
            "分位必须单调（p50<=p95<=p99），实际坏了：{metric:?}"
        );
        assert!(metric.n > 0, "n 不能是 0：{metric:?}");
    }
}

#[test]
fn real_soak_doc_parses() {
    let path = repo_root().join("docs/phase10/SOAK-EVIDENCE.md");
    let soak = SoakSnapshot::load(&path)
        .expect("load soak")
        .expect("SOAK-EVIDENCE.md 必须存在（scripts/soak_dispatch.sh 生成）");
    assert!(soak.iterations.is_some(), "soak 文档里必须有 n=：{soak:?}");
    assert!(
        soak.mean_ms.is_some(),
        "soak 文档里必须有 mean_ms=：{soak:?}"
    );
}
