//! RIP Architecture 3.0 · L1 Knowledge Plane 接口契约（Knowledge Contracts）。
//!
//! 本 crate 是「通用知识核心」的**契约层**：定义十个 L1 模块的版本化 trait
//! 边界，不含任何实现、不含任何上层引擎依赖。契约以 JSON 载荷
//! （[`serde_json::Value`]）+ 基本类型为边界，实现方（未来的 `knowledge-store` /
//! `knowledge-orchestrator` 等）各自持有存储与编排，只面向本 crate 的 trait
//! 编程——这正是 F2 验收 a2「不引入安全业务代码即可调用与测试」的保证。
//!
//! 依赖面红线：本 crate 只依赖 `domain`（纯类型）+ `serde`/`serde_json`
//! （可序列化契约载荷）。禁止依赖 `database` / `tool-engine` / `tool-registry` /
//! `runtime-gateway` / `document-router` / `report-engine` / `research-engine` /
//! `verification-engine` / `context-broker` / `agent-engine` 任何上层 crate。
//!
//! 十个模块（各子模块自带契约文档与 [`ContractSpec`]）：
//! [`knowledge_store`] / [`ingestion`] / [`entity_relation`] / [`evidence`] /
//! [`knowledge_graph`] / [`retrieval`] / [`context`] / [`memory`] /
//! [`version`] / [`evaluation`]。

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod changelog;
pub mod context;
pub mod entity_relation;
pub mod error;
pub mod evaluation;
pub mod evidence;
pub mod ingestion;
pub mod ingestion_v2;
pub mod knowledge_graph;
pub mod knowledge_store;
pub mod knowledge_store_v2;
pub mod memory;
pub mod retrieval;
pub mod retrieval_v2;
pub mod store_conformance;
pub mod version;

pub use error::ContractError;

/// 单个 L1 模块的机器可校验契约元数据。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContractSpec {
    /// 模块名（kebab-case，对应 `contracts/<module>.md` 与同名源码模块）。
    pub module: &'static str,
    /// 契约版本（semver，与契约文档头部 `**契约版本**` 一致）。
    pub version: &'static str,
    /// trait 声明的方法名（按序；`check_contracts` 与契约文档交叉核对）。
    pub methods: &'static [&'static str],
}

/// 十个 L1 模块契约的聚合清单（`check_contracts` 二进制与文档一致性检查的
/// 单一事实源）。
pub const CONTRACTS: &[ContractSpec] = &[
    knowledge_store::CONTRACT,
    ingestion::CONTRACT,
    entity_relation::CONTRACT,
    evidence::CONTRACT,
    knowledge_graph::CONTRACT,
    retrieval::CONTRACT,
    context::CONTRACT,
    memory::CONTRACT,
    version::CONTRACT,
    evaluation::CONTRACT,
];

/// L1 契约面整体版本（十模块契约同批发布，当前 1.0.0）。
pub const CONTRACT_PLANE_VERSION: &str = "1.0.0";

/// 契约文档全文（`(模块名, 文档正文)`；`include_str!` 保证离线可构建）。
///
/// checker 以此与 [`CONTRACTS`] 交叉核对：文档版本 == 代码版本、必需章节齐全、
/// 每个 trait 方法都在文档里出现。
pub fn contract_docs() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "knowledge-store",
            include_str!("../contracts/knowledge-store.md"),
        ),
        ("ingestion", include_str!("../contracts/ingestion.md")),
        (
            "entity-relation",
            include_str!("../contracts/entity-relation.md"),
        ),
        ("evidence", include_str!("../contracts/evidence.md")),
        (
            "knowledge-graph",
            include_str!("../contracts/knowledge-graph.md"),
        ),
        ("retrieval", include_str!("../contracts/retrieval.md")),
        ("context", include_str!("../contracts/context.md")),
        ("memory", include_str!("../contracts/memory.md")),
        ("version", include_str!("../contracts/version.md")),
        ("evaluation", include_str!("../contracts/evaluation.md")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_modules_all_declared_with_docs() {
        assert_eq!(CONTRACTS.len(), 10, "十个 L1 模块一个不少");
        let docs = contract_docs();
        assert_eq!(docs.len(), 10, "十份契约文档一个不少");
        for spec in CONTRACTS {
            let doc = docs
                .iter()
                .find(|(m, _)| *m == spec.module)
                .map(|(_, d)| *d);
            assert!(doc.is_some(), "契约文档缺失：{}", spec.module);
            assert!(!spec.methods.is_empty(), "{} 未声明任何方法", spec.module);
        }
    }

    #[test]
    fn module_names_are_unique() {
        let mut names: Vec<&str> = CONTRACTS.iter().map(|s| s.module).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 10, "模块名必须唯一");
    }
}
