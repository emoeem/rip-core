//! `wsw_runtime::token_bucket`：稳态速率上限（R8 生产就绪矩阵最后一项）。
//!
//! 与 [`crate::fuzz::backoff`] 分工：
//! - `BackoffGate` 是**失败反应**——听到 429/5xx 才退避，安静时零等待；
//! - `TokenBucket` 是**主动稳态上限**——按 `rate_per_sec` 匀速发令牌，
//!   正常路径上也不会超过「每秒 N 个请求」，突发量由 `burst` 封顶。
//!
//! 实现约束（R8 D 面）：
//! - **零外部依赖**：只用 `std`；状态由 `std::sync::Mutex` 保护，接口全
//!   `&self`，可 `Arc<TokenBucket>` 共享给并发派发任务。
//! - **单调时钟差分**：补算走 `Instant::now().duration_since(last)`，不是
//!   sleep 循环，也不读系统墙钟（不受 NTP 回拨影响）。
//! - **令牌上限 = burst**：桶满之后不再累积，避免长空闲后一次性爆发。
//! - **浮点精度**：令牌存 `f64`，`elapsed.as_secs_f64() * rate` 直接累加；
//!   比较时有 `EPS` 容差，抵消 sleep 轻微欠睡（提前几微秒醒来）导致的
//!   「算够但取不到」。
//! - **不阻塞**：`try_acquire` / `available` 只拿一次锁、立即返回；等待由
//!   调用方自己决定（派发循环用可取消的分片睡眠）。

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 浮点比较容差（token 数）。远小于一个 token，但足以吸收 sleep 欠睡与
/// 浮点舍入带来的亚微秒级差额。
const EPS: f64 = 1e-9;

/// 桶内可变状态（一次锁内读写）。
#[derive(Debug)]
struct BucketState {
    /// 当前令牌数（浮点，0..=burst）。
    tokens: f64,
    /// 上次补算时刻（单调时钟）。
    last: Instant,
}

/// 令牌桶（线程安全；`&self` 接口）。
#[derive(Debug)]
pub struct TokenBucket {
    /// 每秒补充的令牌数（> 0）。
    rate_per_sec: f64,
    /// 容量/突发上限（>= 1）。
    burst: f64,
    /// 可变状态。
    state: Mutex<BucketState>,
}

impl TokenBucket {
    /// 构造；`rate_per_sec` 必须为有限正数、`burst` 必须 >= 1，否则返回 `None`。
    ///
    /// 初始状态为**满桶**（允许开局一个完整突发），这是限速器的常规语义：
    /// 稳态仍由 `rate_per_sec` 约束。
    pub fn new(rate_per_sec: f64, burst: u32) -> Option<Self> {
        if !rate_per_sec.is_finite() || rate_per_sec <= 0.0 {
            return None;
        }
        if burst == 0 {
            return None;
        }
        Some(Self {
            rate_per_sec,
            burst: burst as f64,
            state: Mutex::new(BucketState {
                tokens: burst as f64,
                last: Instant::now(),
            }),
        })
    }

    /// 每秒补充速率。
    pub fn rate_per_sec(&self) -> f64 {
        self.rate_per_sec
    }

    /// 桶容量（突发上限）。
    pub fn burst(&self) -> u32 {
        self.burst as u32
    }

    /// 按单调时钟差分补算令牌（锁内调用；不睡眠）。
    fn refill_locked(&self, st: &mut BucketState) {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(st.last);
        if !elapsed.is_zero() {
            let added = elapsed.as_secs_f64() * self.rate_per_sec;
            st.tokens = (st.tokens + added).min(self.burst);
            st.last = now;
        }
    }

    /// 立即尝试取 `n` 个令牌；不足返回 false（不阻塞、不等待）。
    ///
    /// `n == 0` 恒成功；`n > burst` 永远失败（桶最大就这么多）。
    pub fn try_acquire(&self, n: u32) -> bool {
        if n == 0 {
            return true;
        }
        if (n as f64) > self.burst {
            return false;
        }
        let need = n as f64;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.refill_locked(&mut st);
        if st.tokens + EPS >= need {
            st.tokens = (st.tokens - need).max(0.0);
            true
        } else {
            false
        }
    }

    /// 还要等多久才能取到 `n` 个；够用返回 `None`。
    ///
    /// `n > burst` 时永远取不到，返回 `Some(Duration::MAX)`（不是 `None`，
    /// 免得调用方误以为可以立刻取）。
    pub fn wait_time(&self, n: u32) -> Option<Duration> {
        if n == 0 {
            return None;
        }
        if (n as f64) > self.burst {
            return Some(Duration::MAX);
        }
        let need = n as f64;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.refill_locked(&mut st);
        let missing = need - st.tokens;
        if missing <= EPS {
            return None;
        }
        let secs = missing / self.rate_per_sec;
        if !secs.is_finite() || secs <= 0.0 {
            return None;
        }
        Some(Duration::from_secs_f64(secs))
    }

    /// 立即取 1 个（`try_acquire(1)` 的糖）。
    pub fn try_acquire_one(&self) -> bool {
        self.try_acquire(1)
    }

    /// 当前可用令牌数（补算后；不阻塞，仅供观测/测试）。
    pub fn available(&self) -> f64 {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.refill_locked(&mut st);
        st.tokens
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_params_rejected() {
        assert!(TokenBucket::new(0.0, 10).is_none());
        assert!(TokenBucket::new(-1.0, 10).is_none());
        assert!(TokenBucket::new(f64::NAN, 10).is_none());
        assert!(TokenBucket::new(f64::INFINITY, 10).is_none());
        assert!(TokenBucket::new(1.0, 0).is_none());
        assert!(TokenBucket::new(1.0, 1).is_some());
    }

    #[test]
    fn burst_caps_tokens() {
        let b = TokenBucket::new(100.0, 5).unwrap();
        std::thread::sleep(Duration::from_millis(60));
        // 60ms × 100/s = 6 个，但容量 5 → 封顶。
        assert!((b.available() - 5.0).abs() < 1e-6, "{}", b.available());
    }

    #[test]
    fn try_acquire_drains_and_blocks_at_zero() {
        let b = TokenBucket::new(0.5, 4).unwrap();
        assert!(b.try_acquire(4));
        assert!(!b.try_acquire(1), "空桶必须拒绝");
        assert!(b.available() < 0.05);
        assert!(b.try_acquire(0), "n=0 恒成功");
        assert!(!b.try_acquire(5), "n > burst 永远失败");
    }

    #[test]
    fn wait_time_is_none_when_full_some_when_empty() {
        let b = TokenBucket::new(1.0, 2).unwrap();
        assert!(b.wait_time(1).is_none());
        assert!(b.wait_time(2).is_none());
        assert!(b.try_acquire(2));
        let d = b.wait_time(1).expect("空桶必须给出等待时长");
        assert!(d > Duration::ZERO && d <= Duration::from_secs(2), "{d:?}");
        assert_eq!(b.wait_time(3), Some(Duration::MAX), "n > burst 不可满足");
    }
}
