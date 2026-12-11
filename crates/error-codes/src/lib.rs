//! 跨 crate 统一错误码表（A3 缺口收口）。
//!
//! 现状问题：全仓 30+ 个 crate 各自定义 `XxxError` 枚举，语义相同时（`NotFound`、
//! `InvalidX`、`Io`）对外叫法不一，调用方无法按类别做统一处理（重试 / 转 HTTP 状态 /
//! 告警分级）。`docs/api/CONTRACT-MATRIX.md` 明确记着「无跨 crate 统一错误码表」。
//!
//! 本 crate 提供三样东西，**不改任何既有 crate 的错误类型**（那些改动面太大且要
//! 一个个改 `thiserror` 的 Display，收益不成比例）：
//!
//! 1. **稳定码空间** `rip.<域>.<枚举>.<变体>` —— 一个变体一个码，永不复用、永不改义；
//!    新增变体 = 新增码，删除变体 = 该码标记为 `retired`（表里留痕，不回收）。
//! 2. **类别**（`Class`）—— 把几十种叫法归一成 8 类，给「该怎么处理」提供判据：
//!    `Validation`（4xx，调用方改请求）/ `NotFound`（404）/ `Conflict`（409，可重放）/
//!    `Permission`（403）/ `Timeout`（可重试）/ `Cancelled`（不重试）/ `Unavailable`
//!    （503，可退避重试）/ `Internal`（500，不可重试）。
//! 3. **码表本身是生成物**：真源是源码里的 `pub enum *Error`，由
//!    `scripts/generate_error_catalog.py` 抽取，`--check` 模式下与源码不一致即失败
//!    ——码表不许手工漂移。
//!
//! 用法：
//! ```ignore
//! use error_codes::{lookup, Class};
//! // 从 crate 自己的错误变体名查到统一码与处理类别
//! let e = lookup("context", "context_broker_error", "workspace").expect("已登记");
//! assert_eq!(e.class, Class::Validation);
//! assert_eq!(e.code, "rip.context.context_broker_error.workspace");
//! ```

#![forbid(unsafe_code)]

use std::fmt;

/// 八个处理类别。映射到 HTTP 状态与重试策略见 [`Class::http_status`] /
/// [`Class::retryable`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    /// 请求本身不合法（缺字段、类型错、超限）：调用方改请求，重试无意义。
    Validation,
    /// 目标不存在：多半是 id 写错或已被删。
    NotFound,
    /// 与当前状态冲突（重复创建、版本漂移、非法状态迁移）：重放前要重新读状态。
    Conflict,
    /// 鉴权/授权/预算不足：不是重试能解决的。
    Permission,
    /// 超时或限流：退避后可重试。
    Timeout,
    /// 被取消：调用方自己放弃的，不重试。
    Cancelled,
    /// 依赖不可用（IO/DB/网络/上游未就绪）：退避后可重试，属于**故障**。
    Unavailable,
    /// 实现缺陷或不变量被破坏：不可重试，要报警。
    Internal,
}

impl Class {
    /// 全部类别（供遍历/自检）。
    pub const ALL: [Class; 8] = [
        Class::Validation,
        Class::NotFound,
        Class::Conflict,
        Class::Permission,
        Class::Timeout,
        Class::Cancelled,
        Class::Unavailable,
        Class::Internal,
    ];

    /// 码表里的稳定写法（小写，与 JSON 的 `class` 字段一致）。
    pub fn as_str(self) -> &'static str {
        match self {
            Class::Validation => "validation",
            Class::NotFound => "not_found",
            Class::Conflict => "conflict",
            Class::Permission => "permission",
            Class::Timeout => "timeout",
            Class::Cancelled => "cancelled",
            Class::Unavailable => "unavailable",
            Class::Internal => "internal",
        }
    }

    /// 建议对外的 HTTP 状态（网关/HTTP 壳层用它，不用每个 crate 各猜一套）。
    pub fn http_status(self) -> u16 {
        match self {
            Class::Validation => 400,
            Class::NotFound => 404,
            Class::Conflict => 409,
            Class::Permission => 403,
            Class::Timeout => 504,
            Class::Cancelled => 499,
            Class::Unavailable => 503,
            Class::Internal => 500,
        }
    }

    /// 同一请求原样重放是否**可能**成功。注意：这只看类别，
    /// 真正的重试还要看具体调用是否幂等。
    pub fn retryable(self) -> bool {
        matches!(self, Class::Timeout | Class::Unavailable)
    }
}

impl fmt::Display for Class {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 一条码表记录。字段全是 `&'static str`：码表编译进二进制，查表零分配。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatalogEntry {
    /// `rip.<域>.<枚举>.<变体>`。稳定标识，勿改。
    pub code: &'static str,
    /// 码空间里的域（≈ crate 的短名）。
    pub area: &'static str,
    /// 源枚举名（snake_case）。
    pub enum_name: &'static str,
    /// 源变体名（snake_case）。
    pub variant: &'static str,
    /// 处理类别。
    pub class: Class,
    /// 定义该枚举的 crate 目录名（溯源用）。
    pub crate_name: &'static str,
}

impl fmt::Display for CatalogEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({}, {})", self.code, self.class, self.crate_name)
    }
}

include!("generated_catalog.rs");

/// 全表（只读）。
pub fn all() -> &'static [CatalogEntry] {
    CATALOG
}

/// 按码精确查。
pub fn by_code(code: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.code == code)
}

/// 按 `(域, 枚举, 变体)` 查——从 crate 自己的错误变体反查统一码时用这个。
pub fn lookup(area: &str, enum_name: &str, variant: &str) -> Option<&'static CatalogEntry> {
    CATALOG
        .iter()
        .find(|e| e.area == area && e.enum_name == enum_name && e.variant == variant)
}

/// 某域下的全部码（排好序，码空间本身有序）。
pub fn by_area(area: &str) -> impl Iterator<Item = &'static CatalogEntry> + '_ {
    CATALOG.iter().filter(move |e| e.area == area)
}

/// 某类别下的全部码。
pub fn by_class(class: Class) -> impl Iterator<Item = &'static CatalogEntry> {
    CATALOG.iter().filter(move |e| e.class == class)
}

/// 码表规模（条数）。
pub fn len() -> usize {
    CATALOG.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn catalog_is_not_empty() {
        assert!(len() > 200, "码表条数 {} 明显偏少，生成物可能没写全", len());
    }

    #[test]
    fn codes_are_unique_and_sorted() {
        let codes: Vec<&str> = CATALOG.iter().map(|e| e.code).collect();
        let uniq: BTreeSet<&str> = codes.iter().copied().collect();
        assert_eq!(codes.len(), uniq.len(), "存在重复码");
        let mut sorted = codes.clone();
        sorted.sort_unstable();
        assert_eq!(codes, sorted, "码表必须按码字典序，便于 diff 与二分查找");
    }

    #[test]
    fn code_matches_fields() {
        // 码是字段拼出来的——拼错就是查不到，必须在生成期就一致。
        for e in CATALOG {
            assert_eq!(
                e.code,
                format!("rip.{}.{}.{}", e.area, e.enum_name, e.variant),
                "码与字段不一致"
            );
        }
    }

    #[test]
    fn code_shape_is_lower_snake_dotted() {
        for e in CATALOG {
            for (i, part) in e.code.split('.').enumerate() {
                assert!(!part.is_empty(), "{} 有空段", e.code);
                if i == 0 {
                    assert_eq!(part, "rip", "{} 必须以 rip. 开头", e.code);
                    continue;
                }
                assert!(
                    part.chars().all(|c| c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || c == '_'
                        || c == '-'),
                    "{} 的段 `{}` 含非法字符",
                    e.code,
                    part
                );
                assert!(
                    part.chars().next().unwrap().is_ascii_alphanumeric(),
                    "{} 段以非字母数字开头",
                    e.code
                );
            }
        }
    }

    #[test]
    fn lookup_roundtrip() {
        for e in CATALOG {
            let got = lookup(e.area, e.enum_name, e.variant).expect("自反查失败");
            assert_eq!(got.code, e.code);
            assert_eq!(by_code(e.code).map(|x| x.code), Some(e.code));
        }
    }

    #[test]
    fn unknown_lookups_are_none() {
        assert!(by_code("rip.nope.nope.nope").is_none());
        assert!(lookup("nope", "nope", "nope").is_none());
        // 大小写、少一段都不能命中：码是精确契约，不做模糊匹配。
        assert!(by_code("RIP.Domain.Domain_Error.NotFound").is_none());
        assert!(by_code("rip.domain.domain_error").is_none());
    }

    #[test]
    fn every_area_has_entries_and_unknown_area_is_empty() {
        let areas: BTreeSet<&str> = CATALOG.iter().map(|e| e.area).collect();
        assert!(areas.len() >= 20, "域数量 {} 偏少", areas.len());
        for a in &areas {
            assert!(by_area(a).count() > 0);
        }
        assert_eq!(by_area("no-such-area").count(), 0);
    }

    #[test]
    fn classes_partition_the_catalog() {
        let total: usize = Class::ALL.iter().map(|c| by_class(*c).count()).sum();
        assert_eq!(total, len(), "有记录的类别不在 Class::ALL 里");
        for c in Class::ALL {
            assert!(
                by_class(c).count() > 0,
                "类别 {} 没有任何记录，说明分类规则退化了",
                c
            );
        }
    }

    #[test]
    fn class_semantics_are_stable() {
        // 这几个是契约：改了就断了下游的重试/状态码逻辑。
        assert_eq!(Class::Validation.http_status(), 400);
        assert_eq!(Class::NotFound.http_status(), 404);
        assert_eq!(Class::Conflict.http_status(), 409);
        assert_eq!(Class::Permission.http_status(), 403);
        assert_eq!(Class::Unavailable.http_status(), 503);
        assert_eq!(Class::Internal.http_status(), 500);
        assert!(Class::Timeout.retryable());
        assert!(Class::Unavailable.retryable());
        assert!(!Class::Validation.retryable());
        assert!(
            !Class::Conflict.retryable(),
            "冲突要先重读状态，原样重放不算可重试"
        );
        assert!(!Class::Cancelled.retryable());
        assert!(!Class::Internal.retryable());
        assert_eq!(Class::NotFound.to_string(), "not_found");
    }

    #[test]
    fn known_anchors_present() {
        // 三个跨 crate 都出现过的语义，必须在统一码表里有稳定位置。
        assert_eq!(
            by_code("rip.domain.domain_error.unknown_context_variant").map(|e| e.class),
            Some(Class::NotFound)
        );
        assert_eq!(
            by_code("rip.context.context_broker_error.workspace").map(|e| e.class),
            Some(Class::Validation)
        );
        assert_eq!(
            by_code("rip.tool.engine_error.not_startable").map(|e| e.class),
            Some(Class::Unavailable)
        );
    }

    #[test]
    fn display_is_readable() {
        let e = by_code("rip.workflow.workflow_error.not_found").expect("锚点存在");
        assert_eq!(
            e.to_string(),
            "rip.workflow.workflow_error.not_found (not_found, workflow-engine)"
        );
    }
}
