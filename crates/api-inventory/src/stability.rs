//! A3 稳定性分级：把 `stability` 从「一列装饰」变成**可判红的承诺**。
//!
//! 背景：`stability` 字段此前全仓都是 `experimental`——不是因为每个 crate 都
//! 真的实验性，而是因为**没人写过这个键**，清单就给个默认值。一个永远取默认值
//! 的字段等于没有字段：它无法区分「我承诺这个面不会破坏」和「我还没想清楚」。
//!
//! 本模块给出三级语义，并把「承诺」与「绊线」绑在一起：
//!
//! | 级别 | 含义 | 机器要求 |
//! |---|---|---|
//! | `experimental` | 面可以随时改，不通知 | 无 |
//! | `beta` | 面**已冻结**，破坏必须先被绊线抓到 | 必须在公共 API 签名基线覆盖集（`snapshot::DEFAULT_CRATES`）里 |
//! | `stable` | 面上 SemVer 承诺 | 同 `beta`，且版本 major ≥ 1（0.x 不能对外承诺稳定） |
//!
//! 判据（任一不满足即红）：
//! - `STABILITY_UNKNOWN`：级别不在三级枚举里（拼错 `stabel` 不能被当实验性放过）；
//! - `STABILITY_UNGUARDED`：声明 `beta`/`stable` 但不在签名基线覆盖集 → 承诺了却
//!   没有绊线，等价于「说了不算」；
//! - `STABILITY_SEMVER_CONFLICT`：声明 `stable` 但版本 major = 0 → SemVer 里
//!   0.x 的每一次改动都可以是破坏性的，这跟「稳定」自相矛盾。
//!
//! 这个门禁是**单向**的：它不会强迫任何人把包改成 beta/stable（那需要评审），
//! 它只保证「一旦写了 beta/stable，背面必须有对应的绊线」。

use crate::inventory::Inventory;
use crate::snapshot::DEFAULT_CRATES;

/// 合法级别（按承诺强度升序）。
pub const LEVELS: [&str; 3] = ["experimental", "beta", "stable"];

/// 一条分级问题。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// 稳定码，用于脚本与门禁匹配。
    pub code: &'static str,
    /// 出问题的 crate。
    pub crate_name: String,
    /// 人读说明。
    pub message: String,
}

impl Finding {
    fn new(code: &'static str, crate_name: &str, message: String) -> Self {
        Self {
            code,
            crate_name: crate_name.to_string(),
            message,
        }
    }
}

/// 版本 major（解析不出时返回 `None`）。
fn major_of(version: &str) -> Option<u64> {
    version.trim().split('.').next()?.parse().ok()
}

/// 该级别是否要求签名基线覆盖。
fn requires_baseline(level: &str) -> bool {
    matches!(level, "beta" | "stable")
}

/// 审计全仓分级声明，按 crate 名排序返回问题列表（空 = 通过）。
pub fn audit(inv: &Inventory) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::new();
    for c in &inv.crates {
        let level = c.stability.trim();
        if !LEVELS.contains(&level) {
            out.push(Finding::new(
                "STABILITY_UNKNOWN",
                &c.name,
                format!(
                    "stability={level:?} 不在合法级别 {:?} 内（拼错的级别不能被当成 experimental 放过）",
                    LEVELS
                ),
            ));
            continue;
        }
        let covered = DEFAULT_CRATES.contains(&c.name.as_str());
        if requires_baseline(level) && !covered {
            out.push(Finding::new(
                "STABILITY_UNGUARDED",
                &c.name,
                format!(
                    "声明 stability={level} 但不在公共 API 签名基线覆盖集 {:?} 内——承诺了冻结却没有绊线，等价于没承诺",
                    DEFAULT_CRATES
                ),
            ));
        }
        if level == "stable" && major_of(&c.version).unwrap_or(0) < 1 {
            out.push(Finding::new(
                "STABILITY_SEMVER_CONFLICT",
                &c.name,
                format!(
                    "声明 stability=stable 但 version={} 的 major < 1——SemVer 里 0.x 的每次改动都可以是破坏性的，与「稳定」自相矛盾",
                    c.version
                ),
            ));
        }
    }
    out.sort_by(|a, b| a.crate_name.cmp(&b.crate_name).then(a.code.cmp(b.code)));
    out.dedup();
    out
}

/// 人读表格（`docs/api/STABILITY.md` 的正文，CI 用 `diff` 守同源）。
pub fn render_markdown(inv: &Inventory) -> String {
    let mut out = String::new();
    out.push_str("# 稳定性分级（A3）\n\n");
    out.push_str(
        "> 生成物：`cargo run -p api-inventory --bin rp-api -- stability --markdown PATH`。\n",
    );
    out.push_str("> 手改本文档而不重跑生成器 = 文档在撒谎，CI 会 diff 出来。\n\n");
    out.push_str("## 级别语义\n\n");
    out.push_str("| 级别 | 含义 | 机器要求 |\n|---|---|---|\n");
    out.push_str("| `experimental` | 面可以随时改，不通知 | 无 |\n");
    out.push_str("| `beta` | 面已冻结，破坏必须先被绊线抓到 | 在公共 API 签名基线覆盖集内 |\n");
    out.push_str("| `stable` | 面上 SemVer 承诺 | 同上，且版本 major ≥ 1 |\n\n");
    out.push_str(
        "判定码：`STABILITY_UNKNOWN` / `STABILITY_UNGUARDED` / `STABILITY_SEMVER_CONFLICT`。\n\n",
    );
    out.push_str("## 当前分布\n\n");
    out.push_str("| crate | version | stability | 签名基线覆盖 |\n|---|---|---|---|\n");
    for c in &inv.crates {
        if c.stability == "experimental" {
            continue;
        }
        out.push_str(&format!(
            "| `{}` | {} | {} | {} |\n",
            c.name,
            c.version,
            c.stability,
            if DEFAULT_CRATES.contains(&c.name.as_str()) {
                "是"
            } else {
                "否"
            }
        ));
    }
    let mut rest: Vec<&str> = inv
        .crates
        .iter()
        .filter(|c| c.stability == "experimental")
        .map(|c| c.name.as_str())
        .collect();
    rest.sort();
    out.push_str(&format!(
        "\n其余 {} 个 crate 未声明（默认 `experimental`）：{}\n",
        rest.len(),
        rest.join("、")
    ));
    let findings = audit(inv);
    out.push_str("\n## 门禁结论\n\n");
    if findings.is_empty() {
        out.push_str("全部声明自洽（`rp-api stability --check` → exit 0）。\n");
    } else {
        for f in &findings {
            out.push_str(&format!("- `{}` {}：{}\n", f.code, f.crate_name, f.message));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::{CrateInfo, Inventory};
    use std::collections::BTreeMap;

    fn inv(items: &[(&str, &str, &str)]) -> Inventory {
        Inventory {
            schema: "rip-public-api-inventory/1".to_string(),
            crate_count: items.len(),
            total_public_items: 0,
            crates: items
                .iter()
                .map(|(name, version, stability)| CrateInfo {
                    name: (*name).to_string(),
                    version: (*version).to_string(),
                    edition: "2021".to_string(),
                    msrv: Some("1.99".to_string()),
                    license: Some("UNLICENSED".to_string()),
                    publish: "false".to_string(),
                    stability: (*stability).to_string(),
                    features: Vec::new(),
                    default_features: String::new(),
                    runtime_dependencies: Vec::new(),
                    dependency_count: 0,
                    source_files: 0,
                    public_items: BTreeMap::new(),
                    public_item_count: 0,
                    error_types: Vec::new(),
                })
                .collect(),
        }
    }

    #[test]
    fn experimental_never_red() {
        assert!(audit(&inv(&[("anything", "0.3.0", "experimental")])).is_empty());
    }

    #[test]
    fn unknown_level_is_red() {
        let f = audit(&inv(&[("runner-contracts", "0.1.0", "stabel")]));
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].code, "STABILITY_UNKNOWN");
    }

    #[test]
    fn beta_requires_baseline_coverage() {
        let f = audit(&inv(&[
            ("runner-contracts", "0.1.0", "beta"),
            ("tool-engine", "0.2.0", "beta"),
        ]));
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].code, "STABILITY_UNGUARDED");
        assert_eq!(f[0].crate_name, "tool-engine");
    }

    #[test]
    fn stable_rejects_zero_major() {
        let f = audit(&inv(&[("report-contract", "0.1.0", "stable")]));
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].code, "STABILITY_SEMVER_CONFLICT");
    }

    #[test]
    fn stable_with_major_one_passes() {
        assert!(audit(&inv(&[("report-contract", "1.0.0", "stable")])).is_empty());
    }

    #[test]
    fn markdown_lists_only_declared_crates() {
        let text = render_markdown(&inv(&[
            ("runner-contracts", "0.1.0", "beta"),
            ("tool-engine", "0.2.0", "experimental"),
        ]));
        assert!(text.contains("| `runner-contracts` | 0.1.0 | beta | 是 |"));
        assert!(!text.contains("| `tool-engine` |"));
        assert!(text.contains("其余 1 个 crate 未声明"));
    }

    #[test]
    fn findings_are_sorted_and_deduped() {
        let f = audit(&inv(&[
            ("zeta", "0.1.0", "beta"),
            ("alpha", "0.1.0", "beta"),
        ]));
        assert_eq!(
            f.iter().map(|x| x.crate_name.as_str()).collect::<Vec<_>>(),
            vec!["alpha", "zeta"]
        );
    }
}
