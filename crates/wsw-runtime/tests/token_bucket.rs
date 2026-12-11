//! `token_bucket` 集成面测试（R8 稳态限速）：
//!
//! - 满桶可一次取走 burst，再多 1 个失败；
//! - 取走之后 `available` 相应减少；
//! - 真实时钟补充（容差 ±30%，避免 CI 抖动假红）；
//! - 非法参数返回 `None`；
//! - `wait_time` 够用 `None` / 不足 `Some`；
//! - 多线程并发不超发（宽松上界 = burst + 实测补充量）；
//! - **负控**：改小 burst / 改小速率后断言结果不同，证明断言有辨别力。

use std::sync::Arc;
use std::time::{Duration, Instant};
use wsw_runtime::token_bucket::TokenBucket;

#[test]
fn full_bucket_allows_exact_burst_then_fails() {
    let b = TokenBucket::new(1.0, 8).expect("valid params");
    assert!(b.try_acquire(8), "满桶必须能一次取走 burst 个");
    assert!(!b.try_acquire(1), "burst 之后第 1 个必须失败");
    assert!(!b.try_acquire(8), "burst 之后也不能再取整桶");
}

#[test]
fn available_decreases_after_acquire() {
    let b = TokenBucket::new(1.0, 10).expect("valid params");
    let before = b.available();
    assert!(before >= 9.9, "初始近似满桶，实测 {before}");
    assert!(b.try_acquire(4));
    let after = b.available();
    assert!(after <= before - 4.0 + 1e-6, "{before} → {after} 应减少 4");
    assert!(b.try_acquire_one());
    assert!(b.available() <= after - 1.0 + 1e-6);
}

#[test]
fn refills_over_real_time_with_tolerance() {
    // rate = 20/s → 每个令牌 50ms。取空后睡 200ms，理论上补 4 个（±30%）。
    let b = TokenBucket::new(20.0, 20).expect("valid params");
    assert!(b.try_acquire(20));
    assert!(!b.try_acquire(1), "取空后立刻取必须失败");
    std::thread::sleep(Duration::from_millis(200));
    let avail = b.available();
    let expected = 4.0;
    let lo = expected * 0.7;
    let hi = expected * 1.3;
    assert!(
        avail >= lo && avail <= hi,
        "200ms @20/s 应补 ~4 个（±30%），实测 {avail}"
    );
    // 真能取：补到的量足够取 3 个（保守下界），但取不到 6 个。
    assert!(b.try_acquire(3), "补到的令牌必须真的可取");
    assert!(!b.try_acquire(6), "200ms 内不可能攒到 6 个");
}

#[test]
fn invalid_params_return_none() {
    assert!(TokenBucket::new(0.0, 10).is_none(), "rate=0 非法");
    assert!(TokenBucket::new(-5.0, 10).is_none(), "负速率非法");
    assert!(TokenBucket::new(f64::NAN, 10).is_none(), "NaN 非法");
    assert!(TokenBucket::new(1.0, 0).is_none(), "burst=0 非法");
    assert!(TokenBucket::new(0.5, 1).is_some(), "边界合法值必须构造成功");
}

#[test]
fn wait_time_none_when_enough_some_when_short() {
    let b = TokenBucket::new(2.0, 3).expect("valid params");
    assert!(b.wait_time(1).is_none());
    assert!(b.wait_time(3).is_none());
    assert!(b.try_acquire(3));
    let d = b.wait_time(1).expect("空桶 → Some");
    // 2/s → 1 个令牌 500ms；留出补充误差。
    assert!(
        d > Duration::ZERO && d <= Duration::from_millis(600),
        "{d:?}"
    );
    let d3 = b.wait_time(3).expect("空桶取 3 个 → Some");
    assert!(d3 > d, "取更多令牌要等更久：{d3:?} vs {d:?}");
    assert_eq!(b.wait_time(4), Some(Duration::MAX), "n > burst 永远取不到");
    // 取到该时长之后必须真的可取（wait_time 与 try_acquire 自洽）。
    std::thread::sleep(d3);
    assert!(b.try_acquire(3), "按 wait_time 等完之后必须能取到");
}

#[test]
fn concurrent_acquires_never_exceed_burst_plus_refill() {
    // rate 很低（1/s）→ 测试窗口内补充量小，上界紧；
    // burst = 25，4 线程 × 每线程 100 次尝试。
    let b = Arc::new(TokenBucket::new(1.0, 25).expect("valid params"));
    let started = Instant::now();
    let mut handles = Vec::new();
    for _ in 0..4 {
        let b = Arc::clone(&b);
        handles.push(std::thread::spawn(move || {
            let mut got = 0u32;
            for _ in 0..100 {
                if b.try_acquire_one() {
                    got += 1;
                }
            }
            got
        }));
    }
    let total: u32 = handles.into_iter().map(|h| h.join().unwrap()).sum();
    let elapsed = started.elapsed();
    // 宽松上界：burst + 窗口内理论补充量 + 1 个容差。
    let refill = (elapsed.as_secs_f64() * 1.0).ceil() as u32 + 1;
    let upper = 25 + refill;
    assert!(
        total <= upper,
        "并发超发：拿到 {total} 个，上界 {upper}（burst 25 + 补充 {refill}，耗时 {elapsed:?}）"
    );
    assert!(total >= 20, "并发下不该几乎取不到（实测 {total}）");
    // 负控：burst=25 与 burst=6 在同一并发压力下结果必须不同。
    let small = Arc::new(TokenBucket::new(1.0, 6).expect("valid params"));
    let mut handles = Vec::new();
    for _ in 0..4 {
        let b = Arc::clone(&small);
        handles.push(std::thread::spawn(move || {
            let mut got = 0u32;
            for _ in 0..100 {
                if b.try_acquire_one() {
                    got += 1;
                }
            }
            got
        }));
    }
    let small_total: u32 = handles.into_iter().map(|h| h.join().unwrap()).sum();
    assert!(
        small_total < total,
        "负控失败：burst=6 拿到 {small_total}，burst=25 拿到 {total}，应严格更少"
    );
    assert!(small_total <= 6 + 2, "小桶也不得超发，实测 {small_total}");
}

#[test]
fn negative_control_rate_change_changes_wait() {
    // 同一取空状态，速率 1/s vs 10/s 的 wait_time 必须差一个量级。
    let slow = TokenBucket::new(1.0, 1).expect("valid");
    let fast = TokenBucket::new(10.0, 1).expect("valid");
    assert!(slow.try_acquire(1));
    assert!(fast.try_acquire(1));
    let d_slow = slow.wait_time(1).expect("some");
    let d_fast = fast.wait_time(1).expect("some");
    assert!(
        d_slow >= d_fast * 5,
        "负控失败：1/s 等 {d_slow:?}，10/s 等 {d_fast:?}，应相差约 10 倍"
    );
}
