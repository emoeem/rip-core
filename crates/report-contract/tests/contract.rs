use report_contract::ir::IR_V1_SCHEMA;
use report_contract::{from_json, validate_ir};
use serde_json::{json, Value};

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/main-report.json")).expect("valid fixture JSON")
}

#[test]
fn published_contract_parses_the_canonical_report_fixture() {
    let value = fixture();
    let report = from_json(&value).expect("canonical report fixture validates");
    assert_eq!(report.schema_version, "1");
    assert_eq!(report.report_id, "rep-20261123-001");
    assert!(!IR_V1_SCHEMA.is_empty());
}

#[test]
fn contract_rejects_unknown_fields_and_invalid_vocabulary() {
    let mut unknown = fixture();
    unknown["unexpected"] = json!(true);
    assert!(validate_ir(&unknown).is_err());

    let mut severity = fixture();
    severity["findings"][0]["severity"] = json!("blocker");
    assert!(validate_ir(&severity)
        .expect_err("unknown severity must fail closed")
        .contains("severity"));
}

#[test]
fn contract_rejects_invalid_cross_field_and_identifier_shapes() {
    let mut line_range = fixture();
    line_range["findings"][0]["location"]["start_line"] = json!(20);
    line_range["findings"][0]["location"]["end_line"] = json!(10);
    assert!(validate_ir(&line_range)
        .expect_err("reversed line range must fail")
        .contains("start_line"));

    let mut evidence = fixture();
    evidence["findings"][0]["evidence"][0]["artifact_id"] = json!("");
    assert!(validate_ir(&evidence)
        .expect_err("empty artifact ID must fail")
        .contains("artifact_id"));

    let mut long_artifact = fixture();
    long_artifact["findings"][0]["evidence"][0]["artifact_id"] = json!("a".repeat(129));
    validate_ir(&long_artifact)
        .expect("ArtifactId contract is non-empty only, without a 128-char cap");

    let mut overlong_trace = fixture();
    overlong_trace["findings"][0]["evidence"][0]["trace_id"] = json!("t".repeat(129));
    assert!(validate_ir(&overlong_trace)
        .expect_err("overlong trace ID must fail")
        .contains("trace_id"));
}

#[test]
fn contract_round_trips_without_requiring_database_or_renderer() {
    let value = fixture();
    let report = from_json(&value).expect("fixture validates");
    let encoded = serde_json::to_value(report).expect("serialize report");
    validate_ir(&encoded).expect("round-trip remains valid");
}

/// C2：`IR_V1_SCHEMA` 的编译期内嵌源必须是 crate 内的副本（解包/发布后自足）。
/// 这里守住"副本与仓库根权威文件逐字节一致"，防止两份漂移。
#[test]
fn vendored_schema_matches_repo_authority() {
    let authority = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../schemas/report-ir/report-ir-v1.schema.json");
    if !authority.exists() {
        // 独立解包场景：仓库根的 schemas/ 不在场，此时内嵌副本就是唯一真相。
        assert!(!report_contract::IR_V1_SCHEMA.is_empty());
        return;
    }
    let on_disk = std::fs::read_to_string(&authority).expect("read authority schema");
    assert_eq!(
        report_contract::IR_V1_SCHEMA, on_disk,
        "crates/report-contract/schemas/ 下的副本与 schemas/report-ir/ 的权威文件不一致：请同步副本"
    );
}
