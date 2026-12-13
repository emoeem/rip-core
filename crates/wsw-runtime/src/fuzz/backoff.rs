//! `wsw_runtime::fuzz::backoff`：429/5xx 主动退避闸（R8 剩余项补齐）。
//!
//! 为什么要有这一层：`analyzer::classify_status` 早就把 429 分类成
//! `fuzz_rate_limited`、把 5xx 分类成 `fuzz_server_error`，但**分类完就结束**
//! ——后续 case 照原速率继续打，等于对已经喊"慢点"的靶机加倍施压。本模块补
//! 上「听到 Retry-After 就停」的那一半：收到限流/服务端错误 → 记一个
//! `not_before` 截止时间 → 派发循环在发送前等它过期。
//!
//! 纪律：
//! - **不新建词表**：错误码仍走 analyzer 的 `fuzz_rate_limited` /
//!   `fuzz_server_error`；本模块只产出等待时长与计数。
//! - **可关**：`retry_backoff_max_ms = 0` 时整层短路（零额外等待、零锁），
//!   与既有 spec（不含新字段）行为完全一致。
//! - **可中断**：等待以 25ms 切片轮询 `cancel` watch（与暂停循环同粒度），
//!   SIGTERM 不会卡在退避里。
//! - **有上限**：单次等待不超过 `retry_backoff_max_ms`；连续限流按
//!   `base * 2^(streak-1)` 指数增长到上限（指数退避，不是固定重试）。

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 退避闸（job 内共享；发送任务在 finalize 时写入，派发循环读取）。
///
/// `max_delay_ms == 0` 表示关闭：`wait_ready` 立刻返回、`on_limited` 不记账。
#[derive(Debug)]
pub struct BackoffGate {
    /// 指数退避的起点（毫秒）。
    base_delay_ms: u64,
    /// 单次等待上限（毫秒；0 = 关闭整层）。
    max_delay_ms: u64,
    /// 下次允许发送的时刻（None = 不限）。
    not_before: Mutex<Option<Instant>>,
    /// 连续限流次数（0 = 未被限流过 / 已被成功响应重置）。
    streak: std::sync::atomic::AtomicU32,
}

impl BackoffGate {
    /// 构造；`max_delay_ms = 0` 即关闭态。
    pub fn new(base_delay_ms: u64, max_delay_ms: u64) -> Self {
        Self {
            base_delay_ms,
            max_delay_ms,
            not_before: Mutex::new(None),
            streak: std::sync::atomic::AtomicU32::new(0),
        }
    }

    /// 是否关闭（关闭态下派发循环跳过一切等待）。
    pub fn is_disabled(&self) -> bool {
        self.max_delay_ms == 0
    }

    /// 本闸算出的一次等待时长（纯函数，便于单测；不含"上次 streak"之外的状态）。
    pub fn delay_for(&self, streak: u32, retry_after: Option<Duration>) -> Duration {
        if self.max_delay_ms == 0 {
            return Duration::ZERO;
        }
        let cap = Duration::from_millis(self.max_delay_ms);
        match retry_after {
            // 靶机自己说了等多久 → 听它的（仍受上限约束，防被一个荒谬的
            // Retry-After 拖死整个 job）。
            Some(d) => d.min(cap),
            // 没说 → 指数退避：base * 2^(streak-1)。
            None => {
                let shift = streak.saturating_sub(1).min(16);
                let factor: u64 = 1u64 << shift;
                let ms = self.base_delay_ms.saturating_mul(factor);
                Duration::from_millis(ms).min(cap)
            }
        }
    }

    /// 收到限流/5xx：记账并推后下一次发送时刻。返回本次等待时长。
    pub fn on_limited(&self, retry_after: Option<Duration>) -> Duration {
        if self.max_delay_ms == 0 {
            return Duration::ZERO;
        }
        let streak = self
            .streak
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        let delay = self.delay_for(streak, retry_after);
        if !delay.is_zero() {
            let mut slot = self.not_before.lock().unwrap_or_else(|e| e.into_inner());
            let candidate = Instant::now() + delay;
            // 只推后不提前：并发在途的多个 429 取最保守的那个。
            let merged = match *slot {
                Some(existing) if existing > candidate => existing,
                _ => candidate,
            };
            *slot = Some(merged);
        }
        delay
    }

    /// 当前连续限流次数（0 = 干净；派发侧据此决定要不要调 on_success）。
    pub fn streak(&self) -> u32 {
        self.streak.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// 收到正常响应：清掉连续计数（下一个 429 从 base 重新起算）。
    pub fn on_success(&self) {
        self.streak.store(0, std::sync::atomic::Ordering::SeqCst);
    }

    /// 当前还需要等多久（None/已过期 = 0）。
    pub fn remaining(&self) -> Duration {
        if self.max_delay_ms == 0 {
            return Duration::ZERO;
        }
        let slot = self.not_before.lock().unwrap_or_else(|e| e.into_inner());
        match *slot {
            Some(at) => at.saturating_duration_since(Instant::now()),
            None => Duration::ZERO,
        }
    }

    /// 等到允许发送为止；返回 false 表示等待途中被取消。
    ///
    /// 25ms 切片轮询（与暂停循环同粒度）——取消响应延迟可预期，且不需要
    /// 在这里引入新的异步原语。
    pub async fn wait_ready(&self, cancel: &tokio::sync::watch::Receiver<bool>) -> bool {
        loop {
            let remaining = self.remaining();
            if remaining.is_zero() {
                return true;
            }
            if *cancel.borrow() {
                return false;
            }
            let slice = remaining.min(Duration::from_millis(25));
            tokio::time::sleep(slice).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_gate_never_waits() {
        let g = BackoffGate::new(100, 0);
        assert!(g.is_disabled());
        assert_eq!(g.on_limited(Some(Duration::from_secs(30))), Duration::ZERO);
        assert!(g.remaining().is_zero());
    }

    #[test]
    fn exponential_growth_then_cap() {
        let g = BackoffGate::new(100, 500);
        assert_eq!(g.delay_for(1, None), Duration::from_millis(100));
        assert_eq!(g.delay_for(2, None), Duration::from_millis(200));
        assert_eq!(g.delay_for(3, None), Duration::from_millis(400));
        // 第 4 次名义 800ms → 被 500ms 上限裁掉。
        assert_eq!(g.delay_for(4, None), Duration::from_millis(500));
        // 极端 streak 不溢出（shift 封顶 16）。
        assert_eq!(g.delay_for(9_999, None), Duration::from_millis(500));
    }

    #[test]
    fn retry_after_overrides_and_is_capped() {
        let g = BackoffGate::new(100, 5_000);
        assert_eq!(
            g.delay_for(1, Some(Duration::from_millis(1_200))),
            Duration::from_millis(1_200),
            "靶机说的优先于 base"
        );
        assert_eq!(
            g.delay_for(1, Some(Duration::from_secs(3_600))),
            Duration::from_millis(5_000),
            "荒谬的 Retry-After 仍受上限约束"
        );
    }

    #[test]
    fn streak_resets_on_success() {
        let g = BackoffGate::new(100, 10_000);
        g.on_limited(None);
        g.on_limited(None);
        assert_eq!(
            g.streak.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "两次限流累计"
        );
        g.on_success();
        assert_eq!(
            g.streak.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "成功响应清零"
        );
        assert_eq!(
            g.on_limited(None),
            Duration::from_millis(100),
            "从 base 重起"
        );
    }

    #[test]
    fn remaining_only_moves_forward() {
        let g = BackoffGate::new(300, 10_000);
        g.on_limited(None);
        let first = g.remaining();
        assert!(first > Duration::from_millis(100), "刚记账时应接近 300ms");
        // 更短的第二次限流不能把截止时间拉回现在。
        g.on_limited(Some(Duration::from_millis(1)));
        assert!(g.remaining() > Duration::from_millis(100), "只推后不提前");
    }
}
