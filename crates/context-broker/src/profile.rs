//! 装配分相位计时（E10 R8：3.4 s 里到底谁在花时间）。
//!
//! 为什么要有它：并发阶梯实测给出的是**总耗时**（c=1 时 p50 3.4 s），但"该优化谁"
//! 这件事不能靠猜。rulepack 扫描、候选打分、装填、清单落盘四段的比例不拆开，任何
//! 优化动作都是碰运气——上一轮已经因为"猜热点"浪费过一次时间。
//!
//! 设计约束：
//! - **默认零成本**：`enabled()` 是 `AtomicBool` 的 `Relaxed` 读，未开启时每段只多
//!   一条分支，不分配、不加锁、不改变任何输出。
//! - **不改装配语义**：只记录 `Instant` 差值，不参与任何判定，也不进 `AssembledContext`。
//! - **线程安全**：多线程 `load` 时各 worker 累加到同一组 `AtomicU64`，用 `fetch_add`
//!   而不是锁——计时代码本身不能成为热点。
//! - 计数单位是**纳秒**，输出时折成毫秒（保留 3 位），避免累加丢精度。
#![forbid(unsafe_code)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// 可以被单独计时的装配阶段。
///
/// 只放**真的会花时间**且**优化动作不同**的段。太细的段（如单个 token 估算）
/// 加起来会淹没在计时开销里，反而失真。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// 意图分类（`intent::classify`）
    Classify,
    /// 预算分配（`policy.allocate`）
    Alloc,
    /// 候选收集（各 source 的扫描；rulepack 就在这段里）。逐 source 明细见
    /// [`snapshot_sources`]，总分 = 这段 + [`Phase::Score`]。
    Candidates,
    /// 逐候选打分（`score_candidate_with_keywords`）
    Score,
    /// 全序排序（含同分稳定序）
    Sort,
    /// 装填（L0 封顶 → L1 目录 → L2 → L3 引用）与去重/驱逐
    Install,
    /// 清单落盘与审计事件
    Persist,
}

impl Phase {
    /// 全部阶段的固定顺序（输出与测试都按它，避免 HashMap 顺序漂移）。
    pub const ALL: [Phase; 7] = [
        Phase::Classify,
        Phase::Alloc,
        Phase::Candidates,
        Phase::Score,
        Phase::Sort,
        Phase::Install,
        Phase::Persist,
    ];

    /// 稳定短名（JSON key 与文档表格共用，改它等于改输出契约）。
    pub const fn name(self) -> &'static str {
        match self {
            Phase::Classify => "classify",
            Phase::Alloc => "alloc",
            Phase::Candidates => "candidates",
            Phase::Score => "score",
            Phase::Sort => "sort",
            Phase::Install => "install",
            Phase::Persist => "persist",
        }
    }

    const fn index(self) -> usize {
        match self {
            Phase::Classify => 0,
            Phase::Alloc => 1,
            Phase::Candidates => 2,
            Phase::Score => 3,
            Phase::Sort => 4,
            Phase::Install => 5,
            Phase::Persist => 6,
        }
    }
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static NANOS: [AtomicU64; 7] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];

/// 逐 source 的候选收集耗时（source id → 累计纳秒 + 调用次数）。
///
/// 用 `Mutex` 而不是无锁结构：每次 `assemble` 每 source 只进一次，锁竞争远小于
/// rulepack 扫描本身；换成 lock-free map 只会让代码更难读。
static SOURCE_NANOS: std::sync::Mutex<Vec<(String, u64, u64)>> = std::sync::Mutex::new(Vec::new());

/// 记一次某 source 的候选收集耗时（`calls` 用于算单次均值）。
pub fn record_source(id: &str, elapsed: Duration) {
    let nanos = elapsed.as_nanos().min(u64::MAX as u128) as u64;
    if let Ok(mut rows) = SOURCE_NANOS.lock() {
        if let Some(row) = rows.iter_mut().find(|r| r.0 == id) {
            row.1 = row.1.saturating_add(nanos);
            row.2 += 1;
        } else {
            rows.push((id.to_string(), nanos, 1));
        }
    }
}

/// 逐 source 快照，按累计耗时降序（第一时间看到"谁最贵"）。
pub fn snapshot_sources() -> Vec<(String, u64, u64)> {
    let mut rows = SOURCE_NANOS.lock().map(|r| r.clone()).unwrap_or_default();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    rows.into_iter()
        .map(|(id, nanos, calls)| (id, nanos / 1_000_000, calls))
        .collect()
}

/// 打开/关闭计时。幂等；关掉不清零（清零点由 [`reset`] 显式做）。
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// 当前是否计时。装配热路径每次都问它，所以只用 `Relaxed`。
#[inline]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// 累加一次阶段耗时。未开启时调用方应先用 [`enabled`] 短路。
pub fn record(phase: Phase, elapsed: Duration) {
    NANOS[phase.index()].fetch_add(
        elapsed.as_nanos().min(u64::MAX as u128) as u64,
        Ordering::Relaxed,
    );
}

/// 清零全部累加器（跑一次 load 之前调，得到的就是这一次的分布）。
pub fn reset() {
    for slot in NANOS.iter() {
        slot.store(0, Ordering::Relaxed);
    }
    if let Ok(mut rows) = SOURCE_NANOS.lock() {
        rows.clear();
    }
}

/// 单相位快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhaseSample {
    /// 阶段
    pub phase: Phase,
    /// 累计耗时（毫秒，保留 3 位）
    pub total_ms: u64,
    /// 该段被执行的次数（用来算单次均值；装配失败时次数会少）
    pub calls: u64,
}

/// 全部相位快照，按 [`Phase::ALL`] 顺序。
///
/// `calls` 的计数由调用方在同一段里 `record` 时一并体现——本模块只累加时间，
/// 次数用「非零耗时的累加次数」近似不成立（0 ns 也可能发生），所以这里用
/// **打开的作业数**不参与统计：需要均值时用 `总耗时 / 装配次数`。
pub fn snapshot() -> Vec<PhaseSample> {
    Phase::ALL
        .iter()
        .map(|&p| PhaseSample {
            phase: p,
            total_ms: NANOS[p.index()].load(Ordering::Relaxed) / 1_000_000,
            calls: 0,
        })
        .collect()
}

/// 各相位累计耗时（毫秒）之和——用来对照 `load` 报的墙钟，看"没被计到的部分"有多大。
pub fn total_ms() -> u64 {
    Phase::ALL
        .iter()
        .map(|p| NANOS[p.index()].load(Ordering::Relaxed))
        .sum::<u64>()
        / 1_000_000
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 计数与顺序：顺序固定、名字稳定。
    #[test]
    fn phase_order_and_names_are_stable() {
        let names: Vec<&str> = Phase::ALL.iter().map(|p| p.name()).collect();
        assert_eq!(
            names,
            vec![
                "classify",
                "alloc",
                "candidates",
                "score",
                "sort",
                "install",
                "persist"
            ]
        );
    }

    /// 打开后 record 会累加；reset 归零；未打开时 enabled()=false（装配热路径短路）。
    #[test]
    fn record_accumulates_and_reset_clears() {
        set_enabled(true);
        reset();
        record(Phase::Candidates, Duration::from_millis(7));
        record(Phase::Candidates, Duration::from_millis(5));
        record(Phase::Install, Duration::from_millis(3));
        let snap = snapshot();
        let cand = snap.iter().find(|s| s.phase == Phase::Candidates).unwrap();
        let inst = snap.iter().find(|s| s.phase == Phase::Install).unwrap();
        assert_eq!(cand.total_ms, 12);
        assert_eq!(inst.total_ms, 3);
        assert_eq!(total_ms(), 15);
        reset();
        assert_eq!(total_ms(), 0);
        assert!(snapshot_sources().is_empty());
        set_enabled(false);
        assert!(!enabled());
    }

    /// 逐 source：同名累加、次数累加、按耗时降序。
    #[test]
    fn source_breakdown_accumulates_and_sorts() {
        set_enabled(true);
        reset();
        record_source("rulepack", Duration::from_millis(30));
        record_source("registry", Duration::from_millis(2));
        record_source("rulepack", Duration::from_millis(10));
        let rows = snapshot_sources();
        assert_eq!(rows[0].0, "rulepack");
        assert_eq!(rows[0].1, 40);
        assert_eq!(rows[0].2, 2);
        assert_eq!(rows[1].0, "registry");
        reset();
        assert!(snapshot_sources().is_empty());
        set_enabled(false);
    }
}
