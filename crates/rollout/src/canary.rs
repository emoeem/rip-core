//! 按比例放量（canary）：把「切多少流量给新版」变成可穷举测试的阶梯 + 分桶判定。
//!
//! 矩阵 R11 的另一半缺口是「canary 按比例放量未实现（只做全量切/全量回）」。
//! 真难点不是往反代里写个权重数字，而是三条必须成立的性质：
//!
//! 1. **单调**：同一个请求 key 在同一批之后只能从旧版迁到新版，**不许来回跳**。
//!    来回跳意味着同一用户的会话在两代实现之间反复穿越，缓存/会话/幂等键全乱。
//! 2. **粘性**：同一批内同一 key 永远落同一侧。否则"这批放了 10%"实际是
//!    "每个请求 10% 的概率"，客户端会看到随机的 200/500 交替——那不是灰度，
//!    那是掷骰子。
//! 3. **可复现**：给定 key 与百分比，判定只由这两者决定，不依赖进程状态、
//!    不依赖调用顺序、不依赖时钟。反代和工作流两条链路因此能得出同一结论。
//!
//! 实现选择：FNV-1a 64 位分桶到 0..100。不用 `std::hash::RandomState`——
//! 它每次进程启动都换种子，直接违反性质 3（同一 key 重启后落另一侧）。
//! 也不用 sha2 之类的依赖：这不是密码学场景，要的只是"分布够平、永远一样"。

/// 一次请求该走哪一侧。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// 旧版（当前稳定版）。
    Old,
    /// 新版（被灰度的那一版）。
    New,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Old => "old",
            Side::New => "new",
        }
    }
}

/// 分桶：`key` → `[0, 100)`。同一 key 永远同一桶（FNV-1a 64，无随机种子）。
pub fn bucket(key: &str) -> u32 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    // 取模用 100 而不是 2 的幂取位：100 个桶正好对上"百分比"这个人类单位，
    // 少一层"百分比 → 桶"的换算，也就少一处能算错的地方。
    (hash % 100) as u32
}

/// 在 `percent` 的放量下，`key` 走哪一侧。
///
/// `percent = 0` → 全旧；`percent = 100` → 全新。区间取 `bucket < percent`，
/// 因此百分比是**闭区间的下界语义**：放 1% 就真的正好是 bucket==0 那一成。
pub fn side_for(key: &str, percent: u32) -> Side {
    if percent == 0 {
        return Side::Old;
    }
    if percent >= 100 {
        return Side::New;
    }
    if bucket(key) < percent {
        Side::New
    } else {
        Side::Old
    }
}

/// 一批放量的计划。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    batches: Vec<u32>,
}

/// 计划不合法。带原因，因为"5,25,20"和"5,25,120"错的地方不一样。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanError(pub String);

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PlanError {}

impl Plan {
    /// 显式给批次。三条硬规则：必须递增、每批 1..=100、**末批必须是 100**。
    ///
    /// 为什么末批必须 100：不写 100 的"计划"永远停在新旧并存的状态，
    /// 而新旧并存意味着两套实现的 bug 面同时在线。灰度要么走完，要么回滚，
    /// 不存在"灰度到 60% 就长期住下"这种第三态。
    pub fn explicit(percentages: &[u32]) -> Result<Plan, PlanError> {
        if percentages.is_empty() {
            return Err(PlanError("批次不能为空".to_string()));
        }
        let mut prev = 0u32;
        for (i, &p) in percentages.iter().enumerate() {
            if p == 0 {
                return Err(PlanError(format!(
                    "第 {} 批是 0%：0% 等于「没放」，不占批次",
                    i + 1
                )));
            }
            if p > 100 {
                return Err(PlanError(format!("第 {} 批 {}% 超过 100%", i + 1, p)));
            }
            if p <= prev {
                return Err(PlanError(format!(
                    "第 {} 批 {}% 没有比上一批 {}% 更大：批次必须严格递增（回退走 rollback，不走批次）",
                    i + 1,
                    p,
                    prev
                )));
            }
            prev = p;
        }
        if prev != 100 {
            return Err(PlanError(format!(
                "末批是 {prev}% 而不是 100%：灰度必须走完（长期停在中间态 = 两套 bug 面同时在线）"
            )));
        }
        Ok(Plan {
            batches: percentages.to_vec(),
        })
    }

    /// 按台阶切：`steps` 批从 `peak` 一路走到 100。
    ///
    /// 形态是"先小步、后大步"的前置陡峭阶梯：第 1 批最小（先漏一点点），
    /// 中间均匀铺开，末批 100。`steps=1` 就是直接全量。
    pub fn staircase(peak: u32, steps: usize) -> Result<Plan, PlanError> {
        if steps == 0 {
            return Err(PlanError("steps 至少为 1".to_string()));
        }
        if peak == 0 || peak > 100 {
            return Err(PlanError(format!("peak 取值区间 1..=100，拿到 {peak}")));
        }
        if steps == 1 {
            return Plan::explicit(&[100]);
        }
        let mut out = Vec::with_capacity(steps);
        for i in 0..steps - 1 {
            // 第 i 批 = peak + (100-peak) * i/(steps-1)，向下取整后至少 1。
            let span = 100 - peak;
            let p = peak + (span * i as u32) / (steps as u32 - 1);
            out.push(p.max(1));
        }
        out.push(100);
        out.dedup();
        // 台阶可能因为取整塌陷成重复值（peak 接近 100 且 steps 很多），
        // dedup 之后如果只剩 [100] 就退回全量——这仍然是合法计划。
        Plan::explicit(&out)
    }

    pub fn batches(&self) -> &[u32] {
        &self.batches
    }

    /// 这一批里有多少 key（从 `keys` 里数）会走新版。判定走 `side_for`，
    /// 不另立一套算法——否则统计口径和实际路由会是两份代码。
    pub fn count_new(&self, keys: &[&str], batch_index: usize) -> Option<usize> {
        let p = *self.batches.get(batch_index)?;
        Some(keys.iter().filter(|k| side_for(k, p) == Side::New).count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_is_stable_across_calls_and_values_in_range() {
        for key in ["u-1", "u-2", "session-abc", "", "非常长的中文键-🎯"] {
            let a = bucket(key);
            let b = bucket(key);
            assert_eq!(a, b, "同一 key 两次分桶必须相同: {key:?}");
            assert!(a < 100, "桶必须落在 [0,100): {key:?} -> {a}");
        }
    }

    #[test]
    fn bucket_is_not_degenerate() {
        // 1000 个 key 落到 100 个桶：至少要有 60 个桶被用到，
        // 否则分布退化，"放 10%"实际会变成 0% 或 50%。
        let mut seen = std::collections::BTreeSet::new();
        for i in 0..1000 {
            seen.insert(bucket(&format!("session-{i}")));
        }
        assert!(seen.len() >= 60, "只用到 {} 个桶", seen.len());
    }

    #[test]
    fn zero_and_hundred_are_total() {
        for key in ["a", "b", "c", "d", "e"] {
            assert_eq!(side_for(key, 0), Side::Old);
            assert_eq!(side_for(key, 100), Side::New);
        }
    }

    #[test]
    fn never_flaps_when_percent_only_grows() {
        // 性质 1（单调）：同一 key 随百分比增长只允许 Old → New 一次，
        // 绝不允许 New → Old 再回 New。
        let mut flips = 0;
        for i in 0..300 {
            let key = format!("user-{i}");
            let mut prev = Side::Old;
            for p in 1..=100 {
                let cur = side_for(&key, p);
                if prev == Side::New && cur == Side::Old {
                    flips += 1;
                }
                prev = cur;
            }
        }
        assert_eq!(flips, 0, "出现 {flips} 次来回跳");
    }

    #[test]
    fn sticky_within_a_batch() {
        // 性质 2（粘性）：同一批内重复判定必须同一侧。
        for i in 0..50 {
            let key = format!("order-{i}");
            let first = side_for(&key, 30);
            for _ in 0..20 {
                assert_eq!(side_for(&key, 30), first, "key={key}");
            }
        }
    }

    #[test]
    fn percentage_is_monotone_in_population() {
        // 放得越多，走新版的人只会更多（不会因为重新分桶而变少）。
        let keys: Vec<String> = (0..500).map(|i| format!("k{i}")).collect();
        let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
        let plan = Plan::explicit(&[5, 25, 50, 100]).expect("plan");
        let counts: Vec<usize> = (0..plan.batches().len())
            .map(|i| plan.count_new(&refs, i).expect("idx"))
            .collect();
        for w in counts.windows(2) {
            assert!(w[0] <= w[1], "计数不单调: {counts:?}");
        }
        assert_eq!(counts.last().copied(), Some(refs.len()), "100% 必须全覆盖");
    }

    #[test]
    fn explicit_rejects_bad_plans() {
        assert!(Plan::explicit(&[]).is_err(), "空批次");
        assert!(Plan::explicit(&[0, 100]).is_err(), "0%");
        assert!(Plan::explicit(&[5, 120]).is_err(), "超 100%");
        assert!(Plan::explicit(&[10, 5, 100]).is_err(), "非递增");
        assert!(Plan::explicit(&[10, 10, 100]).is_err(), "重复批次");
        assert!(Plan::explicit(&[5, 50]).is_err(), "末批不是 100");
        assert!(Plan::explicit(&[100]).is_ok(), "直接全量是合法计划");
    }

    #[test]
    fn staircase_shape_and_last_batch() {
        let p = Plan::staircase(5, 4).expect("plan");
        assert_eq!(p.batches(), &[5, 36, 68, 100], "实际 {:?}", p.batches());
        assert_eq!(Plan::staircase(50, 1).expect("plan").batches(), &[100]);
        assert!(Plan::staircase(0, 3).is_err());
        assert!(Plan::staircase(101, 3).is_err());
        assert!(Plan::staircase(5, 0).is_err());
        // 台阶塌陷也不能产出非法计划（重复值被 dedup）。
        let tight = Plan::staircase(99, 8).expect("plan");
        assert_eq!(tight.batches().last().copied(), Some(100));
    }
}
