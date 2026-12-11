//! 决策表：四个局面，三个动作。

/// 一次闸门判定的结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// 新版健康且旧版健康 → 放量（把流量全给新版）。
    Promote,
    /// 新版不健康 → 回退到旧版（并保留旧版继续服务）。
    Rollback,
    /// 两侧都不健康 → 别动：既不放量也不回退（回退也救不了，动只会放大）。
    Abort,
    /// 旧版不健康、新版健康 → 前进（这里选前进而不是"等旧版恢复"：
    /// 旧版已经在报错，留在旧版就是持续故障）。
    Advance,
}

impl Action {
    pub fn as_str(self) -> &'static str {
        match self {
            Action::Promote => "promote",
            Action::Rollback => "rollback",
            Action::Abort => "abort",
            Action::Advance => "advance",
        }
    }

    /// 这个动作要不要人去点一下。`Promote`/`Rollback`/`Advance` 都可自动执行；
    /// `Abort` 必须留给人——因为它意味着"这次演练暴露了比我预期更糟的情况"。
    pub fn needs_human(self) -> bool {
        matches!(self, Action::Abort)
    }
}

impl Verdict {
    /// 这个结论要不要人去点一下（= `action.needs_human()`）。
    pub fn needs_human(&self) -> bool {
        self.action.needs_human()
    }
}

/// 判定 + 为什么。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub action: Action,
    pub reason: &'static str,
}

/// 纯函数决策表。
///
/// `old_healthy` / `new_healthy` 来自探活；`dry_run` 只是把结论措辞改掉，不动判定。
pub fn decide(old_healthy: bool, new_healthy: bool) -> Verdict {
    match (old_healthy, new_healthy) {
        (true, true) => Verdict {
            action: Action::Promote,
            reason: "新旧两侧都健康：放量到新版",
        },
        (true, false) => Verdict {
            action: Action::Rollback,
            reason: "新版不健康、旧版健康：回退，旧版继续服务",
        },
        (false, true) => Verdict {
            action: Action::Advance,
            reason: "旧版已在报错、新版健康：前进到新版（留在旧版是持续故障）",
        },
        (false, false) => Verdict {
            action: Action::Abort,
            reason: "两侧都不健康：停止动作，人来看（此时切换只会放大故障）",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_states_are_exhaustive_and_stable() {
        let table = [
            (true, true, Action::Promote),
            (true, false, Action::Rollback),
            (false, true, Action::Advance),
            (false, false, Action::Abort),
        ];
        for (old, new, want) in table {
            let got = decide(old, new);
            assert_eq!(got.action, want, "state=({old},{new})");
            assert!(!got.reason.is_empty(), "每个结论都要带理由");
        }
    }

    #[test]
    fn only_abort_needs_a_human() {
        assert!(decide(false, false).needs_human());
        for (o, n) in [(true, true), (true, false), (false, true)] {
            assert!(!decide(o, n).needs_human(), "state=({o},{n})");
        }
    }

    #[test]
    fn never_promotes_when_new_side_is_down() {
        // 反向断言：新版不健康时，任何动作都不能是 promote。
        for old in [true, false] {
            assert_ne!(decide(old, false).action, Action::Promote);
        }
    }
}
