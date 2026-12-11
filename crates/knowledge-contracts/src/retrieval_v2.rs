//! 检索契约 v2：typed request/response。
//!
//! 存在原因：v1 [`crate::retrieval::Retrieval`] 收发 `serde_json::Value`，
//! 字段名与类型全靠运行期反序列化兜底——crate 间契约的演进没有任何编译期
//! 约束，改名/改类型只会等到某次调用才炸。v2 把这条边界的形状固定下来。
//!
//! v1 **保留不动**：`Retrieval::search(&Value) -> Vec<Value>` 继续可用（兼容
//! 适配见 `search-engine` 的 `RetrievalV2` 实现），新消费者应只依赖 v2。
//!
//! 边界声明：本 crate 不依赖任何检索实现 crate（`knowledge-contracts` ->
//! `search-engine` 是反向依赖），因此 v2 的 DTO 定义在此处，由实现方在
//! 自己的 crate 内做 v2 -> 内部查询模型的映射。

use crate::error::ContractError;

/// v2 检索返回条数的硬上限。
///
/// 选 1000 的原因：单次检索要一次性在内存里构造有序结果集并序列化回调用方，
/// 无上限的 `limit` 就是一个请求打出无界内存/CPU 的 DoS 面；1000 条
/// 对交互式检索与一次批处理页都够用，超出应改成分页。
pub const MAX_LIMIT: u32 = 1000;

/// v2 分页偏移的硬上限。
///
/// 选 100_000 的原因：偏移在底层是 `SKIP n` 语义，深偏移会把整段排序结果集
/// 扫一遍；限制上界防止「offset 极大 + 小 limit」把查询退化成全表扫描。
/// 需要更深的遍历应改用游标/键集分页，而不是加大 offset。
pub const MAX_OFFSET: u32 = 100_000;

/// 单个关键词的字节上限。
///
/// 选 256 的原因：关键词最终会进 FTS 匹配串与参数化查询，超长词只增加
/// 转义/分词成本而没有召回价值；同时它把「借关键词把巨型载荷塞进检索
/// 通道」的注入面压到可审计的量级。
pub const MAX_KEYWORD_BYTES: usize = 256;

/// `workspace_id` 的字节上限。
///
/// 与 `knowledge_store_v2::WorkspaceId` 的 128 字节上界保持一致：同一条
/// 租户标识在两张契约面上必须能被同一个实现接受，否则跨模块边界会出现
/// 「建得进知识库、查不了检索」的不一致。
pub const MAX_WORKSPACE_ID_BYTES: usize = 128;

/// v2 检索请求。字段是 v1 `SearchQuery` 的 typed 版，语义一一对应。
#[derive(Debug, Clone, PartialEq)]
pub struct RetrievalRequestV2 {
    /// 检索关键词（已分词或待分词由实现方决定）。
    pub keywords: Vec<String>,
    /// 过滤条件。
    pub filters: RetrievalFiltersV2,
    /// 返回条数上限（1..=MAX_LIMIT）。
    pub limit: u32,
    /// 偏移量。
    pub offset: u32,
    /// 租户边界：空表示 legacy 默认 workspace。
    pub workspace_id: String,
}

/// v2 过滤条件。
///
/// 只放 v1 过滤面能如实表达的字段：`resource_type` / `license_status` 是
/// 精确等值列；`governance` 落到 v1 的 ACTIVE/CANDIDATE 可见性开关；
/// `min_quality` 落到质量等级下界（v1 没有数值阈值过滤，只能按等级带语义
/// 投影）；`lifecycle` 是索引生命周期（INDEXED/DISCOVERED/CURATED），v1 的
/// `SearchFilters` 没有对应列，实现方遇到非空值必须显式拒绝而不是静默忽略。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RetrievalFiltersV2 {
    /// 资源类型（精确等值，例如 `github_repo` / `rtis_poc`）。
    pub resource_type: Option<String>,
    /// 索引生命周期（INDEXED / DISCOVERED / CURATED）。
    pub lifecycle: Option<String>,
    /// 治理状态（ACTIVE / CANDIDATE）。
    pub governance: Option<String>,
    /// license 状态（IDENTIFIED / NO_LICENSE_FILE / FILE_UNIDENTIFIED / UNKNOWN）。
    pub license_status: Option<String>,
    /// 质量下界（0.0..=1.0），按等级带投影成质量等级过滤。
    pub min_quality: Option<f64>,
}

/// v2 单条命中。
#[derive(Debug, Clone, PartialEq)]
pub struct RetrievalHitV2 {
    /// 资源稳定 ID。
    pub resource_id: String,
    /// 名称。
    pub name: String,
    /// 描述（可空）。
    pub description: Option<String>,
    /// 规范化 URL。
    pub canonical_url: String,
    /// 资源类型。
    pub resource_type: String,
    /// 相关度总分。
    pub score: f64,
    /// 可解释的来源标注（如 "fts" / "rrf" / "quality"）。
    pub source_annotations: Vec<String>,
}

/// v2 响应。
#[derive(Debug, Clone, PartialEq)]
pub struct RetrievalResponseV2 {
    /// 本页命中。
    pub hits: Vec<RetrievalHitV2>,
    /// 命中总数（可能大于 `hits.len()`，用于分页）。
    pub total: u64,
}

/// 检索契约 v2。
pub trait RetrievalV2: Send + Sync {
    /// 执行 typed 检索；实现方必须先校验请求再触碰索引。
    fn search_v2(&self, request: &RetrievalRequestV2)
        -> Result<RetrievalResponseV2, ContractError>;
}

fn invalid(reason: impl Into<String>) -> ContractError {
    ContractError::Invalid {
        module: "retrieval",
        reason: reason.into(),
    }
}

impl RetrievalRequestV2 {
    /// 校验范围；任何越界都 `ContractError::Invalid{module:"retrieval", ..}`。
    ///
    /// 判据全部 fail-closed：空关键词、超长关键词、`limit` 越界、`offset`
    /// 越界、质量下界越界/NaN、`workspace_id` 超长或含控制字符、关键词含
    /// NUL 一律拒绝。这些上界不是口味问题：它们是检索通道上的 DoS 面、
    /// 注入面与跨租户边界的唯一编译期锚点。
    pub fn validate(&self) -> Result<(), ContractError> {
        if self.keywords.is_empty() {
            return Err(invalid("keywords must not be empty"));
        }
        if self.keywords.iter().all(|k| k.trim().is_empty()) {
            return Err(invalid("keywords must not be all blank"));
        }
        for keyword in &self.keywords {
            if keyword.contains('\u{0}') {
                return Err(invalid("keyword must not contain NUL"));
            }
            if keyword.len() > MAX_KEYWORD_BYTES {
                return Err(invalid(format!(
                    "keyword exceeds {} bytes (got {})",
                    MAX_KEYWORD_BYTES,
                    keyword.len()
                )));
            }
        }
        if self.limit == 0 {
            return Err(invalid("limit must be > 0 (use offset for paging)"));
        }
        if self.limit > MAX_LIMIT {
            return Err(invalid(format!("limit exceeds MAX_LIMIT ({MAX_LIMIT})")));
        }
        if self.offset > MAX_OFFSET {
            return Err(invalid(format!("offset exceeds MAX_OFFSET ({MAX_OFFSET})")));
        }
        if let Some(min_quality) = self.filters.min_quality {
            if !min_quality.is_finite() || !(0.0..=1.0).contains(&min_quality) {
                return Err(invalid("min_quality must be within [0.0, 1.0]"));
            }
        }
        if self.workspace_id.len() > MAX_WORKSPACE_ID_BYTES {
            return Err(invalid(format!(
                "workspace_id exceeds {MAX_WORKSPACE_ID_BYTES} bytes"
            )));
        }
        if self.workspace_id.chars().any(|c| c.is_control()) {
            return Err(invalid("workspace_id must not contain control characters"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> RetrievalRequestV2 {
        RetrievalRequestV2 {
            keywords: vec!["fuzzing".to_string()],
            filters: RetrievalFiltersV2::default(),
            limit: 10,
            offset: 0,
            workspace_id: "default".to_string(),
        }
    }

    #[test]
    fn valid_request_and_bounds_are_accepted() {
        request().validate().unwrap();
        let mut edge = request();
        edge.limit = MAX_LIMIT;
        edge.offset = MAX_OFFSET;
        edge.filters.min_quality = Some(1.0);
        edge.workspace_id = "w".repeat(MAX_WORKSPACE_ID_BYTES);
        edge.validate().unwrap();
    }

    #[test]
    fn rejections_carry_retrieval_module() {
        let mut zero = request();
        zero.limit = 0;
        let cases: Vec<RetrievalRequestV2> = vec![
            zero,
            {
                let mut r = request();
                r.keywords.clear();
                r
            },
            {
                let mut r = request();
                r.filters.min_quality = Some(f64::NAN);
                r
            },
        ];
        for case in cases {
            match case.validate() {
                Err(ContractError::Invalid { module, .. }) => {
                    assert_eq!(module, "retrieval");
                }
                other => panic!("expected Invalid, got {other:?}"),
            }
        }
    }
}
