//! JSON Schema draft 2020-12 校验门面的兼容重导出。
//!
//! 本模块原为 tool-registry 内联实现的轻量子集校验器，后按工作区复用优先
//! 纪律替换为 `jsonschema` crate 门面，现进一步下沉到深度 0 的
//! [`database::jsonschema_lite`]（通用能力归基础设施，与 tool-registry 的
//! 工具清单校验业务解耦）。
//!
//! 本模块仅做重导出，保留 `tool_registry::jsonschema_lite::` 既有路径出口，
//! 使 tool-engine / plugin-registry 等历史调用点零改名。

pub use database::jsonschema_lite::{apply_defaults, check_schema_document, validate_instance};
