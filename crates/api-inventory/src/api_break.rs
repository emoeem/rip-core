//! 语义级 API 破坏检测（A3：升 stable 的前置）。
//!
//! 存在原因：`stability --check` 只回答「这个 crate 敢不敢承诺」，不回答
//! 「从上一个基线到现在，承诺的内容有没有被悄悄改坏」。签名基线是文本，
//! 于是「同名不同签名」这类改动在 diff 里看起来只是一行变化——评审很容易
//! 放过。本模块把破坏分成六类，每一类单独一个判定码，逐条能判红。
//!
//! # 输入
//!
//! 两份基线文本（`rp-api snapshot` 的产物，见 [`crate::snapshot`]）。行格式：
//!
//! ```text
//! ## <crate> version=<v> edition=<e> msrv=<m> stability=<level>
//! <crate>\t<file>\t<kind>\t<declaration>
//! ```
//!
//! 除 `pub` 项本身外，`snapshot` 还会为能承载成员的类型追加三类**成员行**
//! （这是本模块能看见「加了一个变体」的唯一途径——v1 基线里 enum 只有一行，
//! 不记录变体）：
//!
//! ```text
//! <crate>\t<file>\tvariant\t<Enum>::<Variant>
//! <crate>\t<file>\tfield\t<Struct>::<name>: <Type>
//! <crate>\t<file>\tmethod\t<Trait>::fn <name>(<params>) -> <ret>
//! <crate>\t<file>\tenum-attr\t<Enum>        # 仅 #[non_exhaustive] 枚举
//! ```
//!
//! # 判据
//!
//! | kind | 码 | 触发条件 |
//! |---|---|---|
//! | [`BreakKind::Removed`] | `API_BREAK_REMOVED` | 基线有、现在没有（且不是可见性下降） |
//! | [`BreakKind::SignatureChanged`] | `API_BREAK_SIGNATURE` | 同路径同 kind，声明文本不同 |
//! | [`BreakKind::EnumVariantAdded`] | `API_BREAK_ENUM_VARIANT` | 非 `#[non_exhaustive]` 枚举新增变体 |
//! | [`BreakKind::StructFieldAdded`] | `API_BREAK_STRUCT_FIELD` | struct 新增 `pub` 字段（下游字面量构造全破） |
//! | [`BreakKind::TraitMethodAdded`] | `API_BREAK_TRAIT_METHOD` | trait 新增方法（所有实现方必须补） |
//! | [`BreakKind::VisibilityNarrowed`] | `API_BREAK_VISIBILITY` | `pub` 降为 `pub(crate)` / `pub(super)` / … |
//!
//! # 两条结构性规则
//!
//! 1. **顺序无关**：每个（crate, file, kind, name）组内是**多重集**比较。
//!    同一个 impl 里三个同名 `pub fn validate` 是三条记录，删掉一个就是
//!    从 3 → 2；只调换成员顺序则多重集相等，零findings。
//! 2. **只对冻结的包报破坏**：[`detect_breaks`] 读两份文本头部的
//!    `stability=`（以**当前**文本为准，回退到基线），只对 `beta` / `stable`
//!    的 crate 报。`experimental` 的 crate 允许随便破——这是有意为之：
//!    分级的意义就是「实验面不设绊线」。需要无视分级看全集时用
//!    [`detect_breaks_with`] + [`BreakScope::AllCrates`]。
//!
//! 空基线（新 crate，文本里没有它的 `## ` 分节）不算破坏：没有承诺过的东西
//! 谈不上被破坏。

use std::collections::{BTreeMap, BTreeSet};

/// 六类破坏。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BreakKind {
    /// 基线里有、现在没有（删除）。
    Removed,
    /// 同名但签名不同（参数/返回类型变了）。
    SignatureChanged,
    /// enum 新增变体（非 non_exhaustive 时下游 match 全破）。
    EnumVariantAdded,
    /// struct 新增 pub 字段（下游字面量构造全破）。
    StructFieldAdded,
    /// trait 新增方法（所有实现方必须补）。
    TraitMethodAdded,
    /// 可见性从 pub 降级。
    VisibilityNarrowed,
}

impl BreakKind {
    /// 稳定判定码（脚本与 CI 按它匹配，不按 `Debug` 名）。
    pub fn code(self) -> &'static str {
        match self {
            BreakKind::Removed => "API_BREAK_REMOVED",
            BreakKind::SignatureChanged => "API_BREAK_SIGNATURE",
            BreakKind::EnumVariantAdded => "API_BREAK_ENUM_VARIANT",
            BreakKind::StructFieldAdded => "API_BREAK_STRUCT_FIELD",
            BreakKind::TraitMethodAdded => "API_BREAK_TRAIT_METHOD",
            BreakKind::VisibilityNarrowed => "API_BREAK_VISIBILITY",
        }
    }
}

/// 一条破坏。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BreakFinding {
    pub kind: BreakKind,
    pub crate_name: String,
    /// 完整路径，如 `runner_contracts::RunnerRequest::budget`。
    pub item: String,
    /// 人读的差异说明。
    pub detail: String,
}

/// 报破坏的范围。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakScope {
    /// 只对声明了 `beta` / `stable` 的 crate 报（默认，也是 CI 用的口径）。
    FrozenOnly,
    /// 对所有出现在基线里的 crate 报（用于人工审计实验面）。
    AllCrates,
}

const MEMBER_KINDS: [&str; 3] = ["variant", "field", "method"];

/// 解析后的基线模型。
#[derive(Debug, Default)]
struct Parsed {
    /// crate → 声明的 stability（缺省 `experimental`）。
    stability: BTreeMap<String, String>,
    /// 出现在 `## ` 分节里的 crate（「承诺过」的集合）。
    declared_crates: BTreeSet<String>,
    /// (crate, file, kind, item name) → 声明多重集（已排序）。
    items: BTreeMap<(String, String, String, String), Vec<String>>,
    /// (crate, member kind, parent, member name) → 成员声明。
    members: BTreeMap<(String, String, String, String), String>,
    /// `#[non_exhaustive]` 的枚举：(crate, enum name)。
    non_exhaustive: BTreeSet<(String, String)>,
}

/// 取标识符：从 token 前缀里截 `[A-Za-z0-9_]`。
fn ident_of(token: &str) -> Option<String> {
    let mut out = String::new();
    for ch in token.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            break;
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// 从一行声明里取项的名字（`pub const fn is_terminal(...)` → `is_terminal`）。
///
/// 手写而不是正则：要区分 `const` 是修饰符（`const fn`）还是关键词
/// （`pub const MAX: u32`），正则做不到这个上下文判断。
pub(crate) fn item_name(decl: &str) -> Option<String> {
    let mut tokens = decl.split_whitespace().peekable();
    while let Some(tok) = tokens.next() {
        let t = tok.trim();
        if t.is_empty() || t.starts_with("pub") || t == "unsafe" || t == "async" || t == "extern" {
            continue;
        }
        if t == "const" {
            // `const fn` 是修饰符，`const NAME` 是关键词。
            match tokens.peek() {
                Some(next) if next.trim() == "fn" => continue,
                Some(next) => return ident_of(next.trim()),
                None => return None,
            }
        }
        if matches!(
            t,
            "mod" | "struct" | "enum" | "trait" | "fn" | "static" | "type" | "union"
        ) {
            return tokens.next().and_then(|n| ident_of(n.trim()));
        }
    }
    None
}

/// 成员行声明的成员名。
fn member_name(kind: &str, decl: &str) -> String {
    let rest = decl.split_once("::").map(|(_, r)| r).unwrap_or(decl).trim();
    match kind {
        "field" => {
            // 字段声明保留 `pub` 前缀（`pub timeout_ms: u64,`），成员名要把
            // 可见性修饰拿掉——否则「同名判据」会被 `pub` 的变化误伤。
            let mut t = rest;
            while let Some(after) = t.strip_prefix("pub ") {
                t = after.trim_start();
            }
            if let Some(after) = t.strip_prefix("pub(") {
                t = after
                    .split_once(')')
                    .map(|(_, r)| r.trim_start())
                    .unwrap_or(t);
            }
            t.split(':').next().unwrap_or(t).trim().to_string()
        }
        "method" => {
            let after = rest.strip_prefix("fn ").unwrap_or(rest).trim();
            ident_of(after).unwrap_or_else(|| after.to_string())
        }
        _ => ident_of(rest).unwrap_or_else(|| rest.to_string()),
    }
}

fn parse_snapshot(text: &str) -> Parsed {
    let mut p = Parsed::default();
    for line in text.lines() {
        if let Some(head) = line.strip_prefix("## ") {
            let mut tokens = head.split_whitespace();
            let Some(name) = tokens.next() else { continue };
            let mut stability = "experimental".to_string();
            for tok in tokens {
                if let Some(v) = tok.strip_prefix("stability=") {
                    stability = v.trim().to_string();
                }
            }
            p.declared_crates.insert(name.to_string());
            p.stability.insert(name.to_string(), stability);
            continue;
        }
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 4 {
            continue;
        }
        let krate = cols[0].trim();
        let file = cols[1].trim();
        let kind = cols[2].trim();
        let decl = cols[3].trim();
        if krate.is_empty() || decl.is_empty() {
            continue;
        }
        if kind == "enum-attr" {
            p.non_exhaustive
                .insert((krate.to_string(), decl.to_string()));
            continue;
        }
        if MEMBER_KINDS.contains(&kind) {
            let Some((parent, _)) = decl.split_once("::") else {
                continue;
            };
            p.members.insert(
                (
                    krate.to_string(),
                    kind.to_string(),
                    parent.trim().to_string(),
                    member_name(kind, decl),
                ),
                decl.to_string(),
            );
            continue;
        }
        let name = item_name(decl).unwrap_or_default();
        p.items
            .entry((krate.to_string(), file.to_string(), kind.to_string(), name))
            .or_default()
            .push(decl.to_string());
    }
    for decls in p.items.values_mut() {
        decls.sort();
    }
    p
}

/// 多重集差：返回（仅出现在 old、仅出现在 new），各自按声明排序。
fn diff_multiset(old: &[String], new: &[String]) -> (Vec<String>, Vec<String>) {
    let mut old_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for d in old {
        *old_counts.entry(d.as_str()).or_default() += 1;
    }
    let mut new_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for d in new {
        *new_counts.entry(d.as_str()).or_default() += 1;
    }
    let mut removed: Vec<String> = Vec::new();
    let mut added: Vec<String> = Vec::new();
    for (decl, count) in &old_counts {
        let after = new_counts.get(decl).copied().unwrap_or(0);
        for _ in after..*count {
            removed.push((*decl).to_string());
        }
    }
    for (decl, count) in &new_counts {
        let before = old_counts.get(decl).copied().unwrap_or(0);
        for _ in before..*count {
            added.push((*decl).to_string());
        }
    }
    (removed, added)
}

/// `pub(crate)` / `pub(super)` / `pub(in …)` —— 受限可见性。
fn is_restricted(decl: &str) -> bool {
    decl.trim_start().starts_with("pub(")
}

fn is_public(decl: &str) -> bool {
    let t = decl.trim_start();
    t == "pub" || (t.starts_with("pub ") && !is_restricted(t))
}

/// 组内键：(file, kind, item name)。
type ItemKey = (String, String, String);

fn group_items(p: &Parsed, krate: &str) -> BTreeMap<ItemKey, Vec<String>> {
    let mut out: BTreeMap<ItemKey, Vec<String>> = BTreeMap::new();
    for ((crate_name, file, kind, name), decls) in &p.items {
        if crate_name != krate {
            continue;
        }
        out.entry((file.clone(), kind.clone(), name.clone()))
            .or_default()
            .extend(decls.iter().cloned());
    }
    for decls in out.values_mut() {
        decls.sort();
    }
    out
}

/// 该 crate 下的成员表：(member kind, parent, member name) → 声明。
type MemberKey = (String, String, String);

fn group_members(p: &Parsed, krate: &str) -> BTreeMap<MemberKey, String> {
    let mut out = BTreeMap::new();
    for ((crate_name, kind, parent, member), decl) in &p.members {
        if crate_name != krate {
            continue;
        }
        out.insert((kind.clone(), parent.clone(), member.clone()), decl.clone());
    }
    out
}

fn path_of(crate_name: &str, name: &str) -> String {
    format!("{}::{name}", crate_name.replace('-', "_"))
}

/// 该 crate 是否在「要报破坏」的范围内。
fn in_scope(
    parsed_old: &Parsed,
    parsed_new: &Parsed,
    stability: Option<&BTreeMap<String, String>>,
    krate: &str,
    scope: BreakScope,
) -> bool {
    if scope == BreakScope::AllCrates {
        return true;
    }
    // 优先级：调用方给的权威分级（现场 Cargo.toml）> 当前文本头 > 基线头。
    // 现场清单优先，是因为基线可能是**分级功能上线前**生成的——那种基线没有
    // `stability=` 键，只看头会把 beta 包静默当实验性放过，门禁形同虚设。
    let level = stability
        .and_then(|m| m.get(krate))
        .or_else(|| parsed_new.stability.get(krate))
        .or_else(|| parsed_old.stability.get(krate))
        .map(String::as_str)
        .unwrap_or("experimental");
    matches!(level, "beta" | "stable")
}

/// 比对两份基线文本，返回全部破坏（空 = 无语义级破坏）。
///
/// 范围取两份文本头部 `stability=` 的声明（当前文本优先）。
pub fn detect_breaks(baseline: &str, current: &str) -> Vec<BreakFinding> {
    detect_breaks_scoped(baseline, current, BreakScope::FrozenOnly, None)
}

/// 同上，显式指定范围（[`BreakScope::AllCrates`] 用于人工审计实验面）。
pub fn detect_breaks_with(baseline: &str, current: &str, scope: BreakScope) -> Vec<BreakFinding> {
    detect_breaks_scoped(baseline, current, scope, None)
}

/// 完整入口：额外接受一张**权威分级表**（crate → stability），优先于文本头。
///
/// CLI 用现场 `[package.metadata.rip] stability` 建这张表：基线可能是分级
/// 功能上线前生成的（没有 `stability=` 键），只看文本会把 beta 包当成
/// 实验性放过。
pub fn detect_breaks_scoped(
    baseline: &str,
    current: &str,
    scope: BreakScope,
    stability: Option<&BTreeMap<String, String>>,
) -> Vec<BreakFinding> {
    let old = parse_snapshot(baseline);
    let new = parse_snapshot(current);
    let mut findings: Vec<BreakFinding> = Vec::new();
    // 只比对基线里出现过的 crate：新 crate 没有承诺面，谈不上破坏。
    for krate in &old.declared_crates {
        if !in_scope(&old, &new, stability, krate, scope) {
            continue;
        }
        compare_items(&old, &new, krate, &mut findings);
        compare_members(&old, &new, krate, &mut findings);
    }
    findings.sort_by(|a, b| {
        a.crate_name
            .cmp(&b.crate_name)
            .then(a.item.cmp(&b.item))
            .then(a.kind.code().cmp(b.kind.code()))
            .then(a.detail.cmp(&b.detail))
    });
    findings.dedup();
    findings
}

fn compare_items(old: &Parsed, new: &Parsed, krate: &str, out: &mut Vec<BreakFinding>) {
    let before = group_items(old, krate);
    let after = group_items(new, krate);
    let keys: BTreeSet<&ItemKey> = before.keys().chain(after.keys()).collect();
    let empty: Vec<String> = Vec::new();
    for key in keys {
        let olds = before.get(key).unwrap_or(&empty);
        let news = after.get(key).unwrap_or(&empty);
        if olds == news {
            continue;
        }
        let (removed, added) = diff_multiset(olds, news);
        let pairs = removed.len().min(added.len());
        for i in 0..pairs {
            let kind = if is_public(&removed[i]) && is_restricted(&added[i]) {
                BreakKind::VisibilityNarrowed
            } else {
                BreakKind::SignatureChanged
            };
            out.push(BreakFinding {
                kind,
                crate_name: krate.to_string(),
                item: path_of(krate, &key.2),
                detail: format!("{} -> {}", removed[i], added[i]),
            });
        }
        // 多出来的删除 = 真的没了（或者是同名项少了一个重载/实现）。
        for decl in &removed[pairs..] {
            out.push(BreakFinding {
                kind: BreakKind::Removed,
                crate_name: krate.to_string(),
                item: path_of(krate, &key.2),
                detail: format!("基线有、现在没有：{decl}"),
            });
        }
        // 多出来的新增是「增项」（新重载/新 impl 方法），不是破坏：不报。
    }
}

fn compare_members(old: &Parsed, new: &Parsed, krate: &str, out: &mut Vec<BreakFinding>) {
    let before = group_members(old, krate);
    let after = group_members(new, krate);
    // 父项是否仍然存在：父项整个消失时，item 级 Removed 已经报过，不再重复报成员。
    let parents: BTreeSet<&String> = new
        .items
        .iter()
        .filter(|((crate_name, _, _, _), _)| crate_name == krate)
        .map(|((_, _, _, name), _)| name)
        .collect();
    let keys: BTreeSet<&MemberKey> = before.keys().chain(after.keys()).collect();
    for key in keys {
        let (member_kind, parent, member) = (&key.0, &key.1, &key.2);
        match (before.get(key), after.get(key)) {
            (Some(prev), Some(cur)) => {
                if prev != cur {
                    out.push(BreakFinding {
                        kind: BreakKind::SignatureChanged,
                        crate_name: krate.to_string(),
                        item: format!("{}::{parent}::{member}", krate.replace('-', "_")),
                        detail: format!("{prev} -> {cur}"),
                    });
                }
            }
            (Some(prev), None) => {
                if !parents.contains(parent) {
                    continue;
                }
                out.push(BreakFinding {
                    kind: BreakKind::Removed,
                    crate_name: krate.to_string(),
                    item: format!("{}::{parent}::{member}", krate.replace('-', "_")),
                    detail: format!("成员被删除：{prev}"),
                });
            }
            (None, Some(cur)) => {
                if !parents.contains(parent) {
                    continue;
                }
                let kind = match member_kind.as_str() {
                    "variant" => {
                        // non_exhaustive 枚举允许加变体（下游 match 必有通配分支）。
                        if new
                            .non_exhaustive
                            .contains(&(krate.to_string(), parent.clone()))
                        {
                            continue;
                        }
                        BreakKind::EnumVariantAdded
                    }
                    "field" => BreakKind::StructFieldAdded,
                    _ => BreakKind::TraitMethodAdded,
                };
                out.push(BreakFinding {
                    kind,
                    crate_name: krate.to_string(),
                    item: format!("{}::{parent}::{member}", krate.replace('-', "_")),
                    detail: format!("新增成员：{cur}"),
                });
            }
            (None, None) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_name_handles_const_fn_and_const_item() {
        assert_eq!(
            item_name("pub const fn is_terminal(self) -> bool").as_deref(),
            Some("is_terminal")
        );
        assert_eq!(item_name("pub const MAX: u32 = 3;").as_deref(), Some("MAX"));
        assert_eq!(
            item_name("pub fn validate(&self) -> Result<(), E>").as_deref(),
            Some("validate")
        );
        assert_eq!(item_name("pub struct Beta;").as_deref(), Some("Beta"));
    }

    #[test]
    fn member_name_splits_path_and_signature() {
        assert_eq!(member_name("field", "S::budget: RunnerBudget"), "budget");
        assert_eq!(
            member_name("method", "T::fn run(&self, a: u8) -> u8"),
            "run"
        );
        assert_eq!(member_name("variant", "E::Ok"), "Ok");
    }

    #[test]
    fn multiset_diff_counts_duplicates() {
        let old = vec!["a".to_string(), "a".to_string(), "b".to_string()];
        let new = vec!["a".to_string(), "b".to_string()];
        let (removed, added) = diff_multiset(&old, &new);
        assert_eq!(removed, vec!["a".to_string()]);
        assert!(added.is_empty());
    }
}
