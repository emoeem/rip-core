//! JSON Schema draft 2020-12 校验门面（基础设施通用能力）。
//!
//! 用途：校验 JSON Schema 文档结构合法（draft 2020-12 官方 meta-schema），
//! 并用一份 schema 对实例做全量校验。承载方包括 Manifest 的 input_schema /
//! output_schema 校验（tool-registry / plugin-registry / tool-engine）、
//! Report IR v1 与 Document IR v1 的 schema 门（report-engine / intel-db）、
//! SARIF 导出质检（report-engine）。
//!
//! 复用优先裁决：本模块原为手写声明子集校验器（type/enum/oneOf 等有限关键字，
//! pattern 等强制型关键字出现即拒绝）。按工作区复用优先纪律（JSON Schema 校验
//! 属通用逻辑，不手写造轮子）替换为维护中的 `jsonschema` crate（default-features
//! 关闭：各 Schema 均为内联文档，远程/文件 $ref 解析关闭后外部引用在编译期即
//! 拒绝，fail-closed）。
//!
//! 模块名保留 `jsonschema_lite`：历史调用点按既有路径引用本模块（下沉前位于
//! tool-registry，现经 `tool_registry::jsonschema_lite` 重导出保持兼容），
//! 改名属跨 crate 重命名，留待后续批次统一处理。
//!
//! 语义边界（与原实现一致的部分）：
//! - [`check_schema_document`] 按官方 2020-12 meta-schema 校验文档结构；
//! - [`validate_instance`] 编译 schema 后对实例做全量校验。
//! - [`apply_defaults`] 补 `properties.*.default`（`default` 是注解不是断言，
//!   `validate_instance` 按规范不会写回实例，需要缺省值生效的调用面必须显式
//!   调用一次）。

use serde_json::Value;

/// 用 schema 校验实例。Err 携带首个失败的说明。
pub fn validate_instance(schema: &Value, instance: &Value) -> Result<(), String> {
    let validator =
        jsonschema::validator_for(schema).map_err(|e| format!("schema compile failed: {e}"))?;
    validator.validate(instance).map_err(|e| e.to_string())
}

/// 按 schema 的 `properties.*.default` 为缺失字段补默认值。
///
/// draft 2020-12 的 `default` 是**注解**而非断言，`validate_instance` 按规范
/// 不会写回实例；需要「schema 写了 default，派发侧就真拿到值」的调用面必须
/// 显式调用本函数，否则就是静默失配（manifest 声明了默认值，实际跑到工具
/// 手上的却是缺席）。
///
/// 语义刻意收窄，只覆盖本仓实际用到的形态：
/// * 只处理顶层 `properties` 里直接声明的 `default`；
/// * 只补**完全缺失**的键，已有值（含 `null`）一律不改写 —— 显式传 null 与
///   没传是两件事，静默改写会把调用方的意图抹掉；
/// * 嵌套对象、`items.default`、`$ref`、`allOf/anyOf/oneOf` 下的 default 一概
///   不展开：展开它们需要完整 resolver，且隐式深填充会让「调用方到底传了
///   什么」不可追。
///
/// 返回补进去的键名（已排序，供日志/审计说明「这一步确实动过手」）；`instance`
/// 不是 object 或 schema 无 `properties` 时原样不动、返回空列表。
pub fn apply_defaults(schema: &Value, instance: &mut Value) -> Vec<String> {
    let mut filled = Vec::new();
    let (Some(props), Some(obj)) = (
        schema.get("properties").and_then(Value::as_object),
        instance.as_object_mut(),
    ) else {
        return filled;
    };
    for (key, prop_schema) in props {
        if obj.contains_key(key) {
            continue;
        }
        let Some(default) = prop_schema.get("default") else {
            continue;
        };
        obj.insert(key.clone(), default.clone());
        filled.push(key.clone());
    }
    filled.sort();
    filled
}

/// 校验一个 schema 文档本身的结构合法性：按 draft 2020-12 官方 meta-schema
/// 校验（未知 type 值、properties 非对象等一律拒绝）。
pub fn check_schema_document(schema: &Value) -> Result<(), String> {
    let meta = jsonschema::meta::validator_for(schema)
        .map_err(|e| format!("not a valid JSON Schema document: {e}"))?;
    meta.validate(schema)
        .map_err(|e| format!("not a valid JSON Schema document: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn object_required_and_additional_properties() {
        let schema = json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["a"],
            "properties": {"a": {"type": "string"}}
        });
        assert!(validate_instance(&schema, &json!({"a": "x"})).is_ok());
        assert!(validate_instance(&schema, &json!({})).is_err());
        assert!(validate_instance(&schema, &json!({"a": "x", "b": 1})).is_err());
    }

    #[test]
    fn one_of_exactly_one() {
        let schema = json!({"oneOf": [{"required": ["a"]}, {"required": ["b"]}]});
        assert!(validate_instance(&schema, &json!({"a": 1})).is_ok());
        assert!(validate_instance(&schema, &json!({"a": 1, "b": 2})).is_err());
        assert!(validate_instance(&schema, &json!({})).is_err());
    }

    #[test]
    fn integer_and_bounds() {
        let schema = json!({"type": "integer", "minimum": 1, "maximum": 10});
        assert!(validate_instance(&schema, &json!(5)).is_ok());
        assert!(validate_instance(&schema, &json!(0)).is_err());
        assert!(validate_instance(&schema, &json!(11)).is_err());
        assert!(validate_instance(&schema, &json!(1.5)).is_err());
    }

    #[test]
    fn pattern_keyword_enforced_by_real_validator() {
        // 原子集校验器对 pattern 出现即拒绝；真库按语义实施。
        let schema = json!({"type": "string", "pattern": "^a+$"});
        assert!(validate_instance(&schema, &json!("aaa")).is_ok());
        assert!(validate_instance(&schema, &json!("bbb")).is_err());
    }

    #[test]
    fn schema_document_checks() {
        assert!(check_schema_document(&json!({"type": "object"})).is_ok());
        assert!(check_schema_document(&json!({"type": "nosuchtype"})).is_err());
        assert!(check_schema_document(&json!({"properties": 1})).is_err());
        assert!(check_schema_document(&json!(true)).is_ok());
    }

    #[test]
    fn apply_defaults_fills_missing_keys_only() {
        let schema = json!({
            "type": "object",
            "properties": {
                "template_dir": {"type": "string", "default": "http/misconfiguration"},
                "target": {"type": "string"}
            }
        });
        // 缺 template_dir → 补上。
        let mut input = json!({"target": "https://example.com"});
        assert_eq!(apply_defaults(&schema, &mut input), vec!["template_dir"]);
        assert_eq!(input["template_dir"], json!("http/misconfiguration"));
        // 已有值 → 不改写、返回空。
        let mut input = json!({"target": "x", "template_dir": "http/cves"});
        assert!(apply_defaults(&schema, &mut input).is_empty());
        assert_eq!(input["template_dir"], json!("http/cves"));
        // 无 default 的键不补。
        let mut input = json!({});
        assert_eq!(apply_defaults(&schema, &mut input), vec!["template_dir"]);
        assert!(input.get("target").is_none());
    }

    #[test]
    fn apply_defaults_does_not_rewrite_explicit_null() {
        // 显式 null 与缺席是两件事：补默认值不能把调用方写下的 null 抹掉。
        let schema = json!({
            "properties": {"a": {"type": ["string", "null"], "default": "x"}}
        });
        let mut input = json!({"a": null});
        assert!(apply_defaults(&schema, &mut input).is_empty());
        assert_eq!(input["a"], Value::Null);
    }

    #[test]
    fn apply_defaults_noop_on_non_object_or_schema_without_properties() {
        let schema = json!({"type": "object"});
        let mut input = json!({"a": 1});
        assert!(apply_defaults(&schema, &mut input).is_empty());
        assert_eq!(input, json!({"a": 1}));
        // 实例不是 object：原样不动（不能把标量变成对象）。
        let schema = json!({"properties": {"a": {"default": 1}}});
        let mut input = json!("scalar");
        assert!(apply_defaults(&schema, &mut input).is_empty());
        assert_eq!(input, json!("scalar"));
    }
}
