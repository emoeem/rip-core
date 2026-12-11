//! Deterministic completeness assessment for a stored Report IR.

use serde_json::{json, Value};

/// Assess which report-quality dimensions are supported by the persisted IR.
///
/// This deliberately emits no Accuracy or Source Quality score: citation
/// presence is not independent truth, and Report IR v1 does not carry the
/// source authority/rights/freshness inputs required by a calibrated rubric.
pub fn assess_report_ir(report_id: &str, instance: &Value) -> Value {
    let schema_error = crate::ir::validate_ir(instance).err();
    let findings = instance
        .get("findings")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let evidence_refs = instance
        .pointer("/properties/rip/evidence_refs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let finding_evidence_count = findings
        .iter()
        .filter_map(|finding| finding.get("evidence").and_then(Value::as_array))
        .map(Vec::len)
        .sum::<usize>();

    let structure_status = if schema_error.is_some() {
        "INCOMPLETE"
    } else {
        "COMPLETE"
    };

    json!({
        "report_id": report_id,
        "overall_status": "INCOMPLETE",
        "assessment_mode": "automatic_completeness",
        "human_action_required": false,
        "dimensions": {
            "report_ir_schema": {
                "status": structure_status,
                "schema_version": instance.get("schema_version").cloned().unwrap_or(Value::Null),
                "validation_error": schema_error,
                "finding_count": findings.len(),
                "evidence_reference_count": evidence_refs.len() + finding_evidence_count
            },
            "accuracy": {
                "status": "INCOMPLETE",
                "score": null,
                "ai_only_assessment": "NOT_RUN",
                "independent_ground_truth": false,
                "reason": "AI-only cross-checks may be advisory but cannot establish factual accuracy without independent ground truth."
            },
            "source_quality": {
                "status": "INCOMPLETE",
                "score": null,
                "rubric_version": null,
                "assessed_source_count": 0,
                "missing_inputs": [
                    "source_uri_and_publisher",
                    "authority_and_primary_source_proximity",
                    "license_and_storage_rights",
                    "published_version_and_freshness",
                    "independent_corroboration_and_conflict_history"
                ],
                "reason": "Artifact provenance alone does not establish source quality; no calibrated source assessment is linked."
            },
            "reproducibility": {
                "status": "INCOMPLETE",
                "sealed_manifest_linked": false,
                "replay_executed": false
            }
        },
        "policy": {
            "ai_only_accuracy_can_pass": false,
            "citation_presence_is_not_entailment": true,
            "missing_inputs_remain_unassessed": true
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_report_remains_incomplete_without_independent_assessments() {
        let report: Value =
            serde_json::from_str(include_str!("../tests/fixtures/main-report.json")).unwrap();
        let assessment = assess_report_ir("rep-20261123-001", &report);
        assert_eq!(assessment["overall_status"], "INCOMPLETE");
        assert_eq!(
            assessment["dimensions"]["report_ir_schema"]["status"],
            "COMPLETE"
        );
        assert_eq!(assessment["dimensions"]["accuracy"]["score"], Value::Null);
        assert_eq!(
            assessment["dimensions"]["accuracy"]["independent_ground_truth"],
            false
        );
        assert_eq!(
            assessment["dimensions"]["source_quality"]["score"],
            Value::Null
        );
        assert_eq!(assessment["policy"]["ai_only_accuracy_can_pass"], false);
    }

    #[test]
    fn malformed_legacy_report_is_explicitly_incomplete() {
        let invalid = json!({"title":"historical shell","findings":[]});
        let assessment = assess_report_ir("rep-legacy", &invalid);
        assert_eq!(assessment["overall_status"], "INCOMPLETE");
        assert_eq!(
            assessment["dimensions"]["report_ir_schema"]["status"],
            "INCOMPLETE"
        );
        assert!(
            assessment["dimensions"]["report_ir_schema"]["validation_error"]
                .as_str()
                .is_some()
        );
    }
}
