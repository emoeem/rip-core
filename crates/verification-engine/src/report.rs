//! Project completed verification plans into the frozen Report IR v1.

use crate::store::{EvidenceRecord, PlanItemRecord, PlanRecord};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Artifact identity assigned by Tool Engine to a P5 Evidence payload.
#[derive(Debug, Clone, Serialize)]
pub struct EvidenceArtifactRef {
    /// P5 Evidence ID.
    pub evidence_id: String,
    /// Tool Engine Artifact ID.
    pub artifact_id: String,
    /// ToolRun identity.
    pub tool_run_id: String,
    /// Trace identity.
    pub trace_id: String,
    /// Canonical artifact URI.
    pub uri: String,
    /// SHA-256 of exact stored payload bytes.
    pub content_hash: String,
    /// P5 evidence type.
    pub evidence_type: String,
    /// Plan item owning the evidence.
    pub item_id: String,
}

/// Build and validate a Report IR v1 projection of a completed P5 plan.
///
/// Verification outcomes remain plan observations, not vulnerability Findings:
/// RTIS remains the only source of Finding facts. Evidence citations are rendered
/// in the appendix and retained as structured metadata under `properties.rip`.
pub fn build_plan_report(
    report_id: &str,
    generated_at: &str,
    task_id: &str,
    plan: &PlanRecord,
    items: &[PlanItemRecord],
    evidence: &[EvidenceRecord],
    artifact_refs: &[EvidenceArtifactRef],
) -> Result<Value, String> {
    if plan.status != "completed" {
        return Err(format!(
            "plan {} must be completed before report generation (status: {})",
            plan.plan_id, plan.status
        ));
    }
    if plan.task_ref.as_deref() != Some(task_id) {
        return Err(format!(
            "plan {} task_ref does not match report task_id",
            plan.plan_id
        ));
    }
    if items.is_empty() {
        return Err(format!("plan {} has no items", plan.plan_id));
    }
    if evidence.is_empty() {
        return Err(format!("plan {} has no Evidence records", plan.plan_id));
    }
    if evidence.len() != artifact_refs.len() {
        return Err("every P5 Evidence record must have a materialized Artifact".to_owned());
    }

    let evidence_by_id: BTreeMap<_, _> = evidence
        .iter()
        .map(|record| (record.evidence_id.as_str(), record))
        .collect();
    if evidence_by_id.len() != evidence.len()
        || artifact_refs
            .iter()
            .map(|artifact| artifact.evidence_id.as_str())
            .collect::<BTreeSet<_>>()
            != evidence_by_id.keys().copied().collect()
    {
        return Err("Evidence and Artifact references must be one-to-one".to_owned());
    }
    let item_ids: BTreeSet<_> = items.iter().map(|item| item.item_id.as_str()).collect();
    let mut citations_by_item: BTreeMap<&str, Vec<&EvidenceArtifactRef>> = BTreeMap::new();
    for artifact in artifact_refs {
        let record = evidence_by_id
            .get(artifact.evidence_id.as_str())
            .ok_or_else(|| {
                format!(
                    "Artifact references unknown Evidence {}",
                    artifact.evidence_id
                )
            })?;
        if record.plan_id != plan.plan_id
            || record.item_id != artifact.item_id
            || record.content_hash != artifact.content_hash
            || !item_ids.contains(artifact.item_id.as_str())
            || record.tool_run_id.as_deref() != Some(artifact.tool_run_id.as_str())
            || record.trace_id.as_deref() != Some(artifact.trace_id.as_str())
        {
            return Err(format!(
                "Evidence/Artifact provenance mismatch for {}",
                artifact.evidence_id
            ));
        }
        citations_by_item
            .entry(artifact.item_id.as_str())
            .or_default()
            .push(artifact);
    }

    let mut result_counts = BTreeMap::<String, u64>::new();
    let mut dimensions = BTreeMap::<String, (u64, u64, u64)>::new();
    let mut item_lines = Vec::with_capacity(items.len());
    for item in items {
        let result = item
            .result_status
            .as_deref()
            .unwrap_or("NOT_TESTED")
            .to_ascii_uppercase();
        let state = match result.as_str() {
            "CONFIRMED" => "confirmed",
            "FALSE_POSITIVE" => "false_positive",
            "NOT_REPRODUCED" => "not_reproduced",
            "NOT_TESTED" => "not_tested",
            "INCONCLUSIVE" => "inconclusive",
            _ => {
                return Err(format!(
                    "unknown result status {result:?} for {}",
                    item.item_id
                ));
            }
        };
        *result_counts.entry(state.to_owned()).or_default() += 1;
        let dimension = dimensions
            .entry(item.dimension.clone())
            .or_insert((0, 0, 0));
        dimension.0 += 1;
        if state != "not_tested" {
            dimension.1 += 1;
        }
        if state == "confirmed" {
            dimension.2 += 1;
        }

        let refs = citations_by_item
            .get(item.item_id.as_str())
            .into_iter()
            .flatten()
            .map(|record| format!("[{}](evidence:{})", record.evidence_id, record.evidence_id))
            .collect::<Vec<_>>();
        let reason = item
            .result_reason
            .as_deref()
            .map(markdown_cell)
            .unwrap_or_else(|| "—".to_owned());
        item_lines.push(format!(
            "| {} | {} | {} | {} | {} |",
            markdown_cell(&item.item_id),
            markdown_cell(&item.provider_id),
            state,
            reason,
            if refs.is_empty() {
                "—".to_owned()
            } else {
                refs.join(", ")
            },
        ));
    }

    let dimensions = dimensions
        .into_iter()
        .map(|(dimension, (total, tested, confirmed))| {
            json!({"dimension": dimension, "total": total, "tested": tested, "confirmed": confirmed})
        })
        .collect::<Vec<_>>();
    let evidence_index = artifact_refs
        .iter()
        .map(|artifact| {
            json!({
                "evidence_id": artifact.evidence_id,
                "artifact_id": artifact.artifact_id,
                "tool_run_id": artifact.tool_run_id,
                "trace_id": artifact.trace_id,
                "uri": artifact.uri,
                "content_hash": artifact.content_hash,
                "evidence_type": artifact.evidence_type,
                "item_id": artifact.item_id,
            })
        })
        .collect::<Vec<_>>();
    let appendix = format!(
        "## 验证计划观察（不是 RTIS Finding）\n\n\
         以下内容是验证计划项的执行观察，不会被提升为漏洞 Finding。 \
         漏洞事实仍须由 RTIS 产生并另行引用。\n\n\
         | 计划项 | Provider | 结果 | 依据 | Evidence |\n\
         | --- | --- | --- | --- | --- |\n{}\n\n\
         ## Evidence 索引\n\n\
         Evidence 正文以采集时的原始 JSON 字节物化为 Artifact；SHA-256 与 P5 \
         research_evidence.content_hash 一致。\n\n{}\n",
        item_lines.join("\n"),
        artifact_refs
            .iter()
            .map(|artifact| format!(
                "- [{}](evidence:{}) — `{}` — `{}` — `{}`",
                artifact.evidence_id,
                artifact.evidence_id,
                artifact.evidence_type,
                artifact.uri,
                artifact.content_hash
            ))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let title = plan
        .title
        .as_deref()
        .filter(|title| !title.trim().is_empty())
        .ok_or_else(|| format!("plan {} has no title", plan.plan_id))?;
    let report = json!({
        "schema_version": "1",
        "report_id": report_id,
        "report_kind": "management_report",
        "title": title,
        "generated_at": generated_at,
        "language": "zh",
        "task_ref": {"task_id": task_id},
        "executive_summary": format!(
            "计划 `{}` 已完成，共 {} 个验证项，生成 {} 条 Evidence。\
             计划结果是执行观察，不等价于独立事实核验或 RTIS Finding。",
            plan.plan_id,
            items.len(),
            evidence.len()
        ),
        "scope": {
            "assets": items.iter().map(|item| item.target_ref.clone()).collect::<BTreeSet<_>>()
        },
        "methodology": "复用 P5 受治理验证计划与 Tool Engine 执行结果。报告只投影计划状态、Evidence 引用和内容哈希；不重新运行 Provider，不将验证项伪装成 Finding。",
        "timeline": [{
            "date": date_part(&plan.updated_at)?,
            "event": format!("验证计划 {} 完成并生成报告", plan.plan_id)
        }],
        "coverage": {"dimensions": dimensions},
        "findings": [],
        "attack_paths": [],
        "appendix": appendix,
        "properties": {
            "rip": {
                "generation_kind": "p5_verification_plan_projection",
                "plan_id": plan.plan_id,
                "workspace_id": plan.workspace_id,
                "result_counts": result_counts,
                "evidence_refs": evidence_index,
                "finding_policy": "P5 plan outcomes are observations; RTIS remains the Finding source of truth.",
                "evaluation": {
                    "accuracy": "INCOMPLETE",
                    "source_quality": "INCOMPLETE",
                    "reason": "No independent claim ground truth or calibrated source-quality assessment is attached."
                }
            }
        }
    });
    report_engine::validate_ir(&report)
        .map_err(|error| format!("generated Report IR v1 is invalid: {error}"))?;
    Ok(report)
}

fn date_part(timestamp: &str) -> Result<String, String> {
    timestamp
        .get(..10)
        .filter(|date| {
            date.len() == 10
                && date.as_bytes()[4] == b'-'
                && date.as_bytes()[7] == b'-'
                && date
                    .bytes()
                    .enumerate()
                    .all(|(index, byte)| matches!(index, 4 | 7) || byte.is_ascii_digit())
        })
        .map(str::to_owned)
        .ok_or_else(|| format!("invalid plan updated_at date: {timestamp:?}"))
}

fn markdown_cell(value: &str) -> String {
    value
        .replace('|', "\\|")
        .replace(['\r', '\n'], " ")
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures() -> (
        PlanRecord,
        PlanItemRecord,
        EvidenceRecord,
        EvidenceArtifactRef,
    ) {
        let plan = PlanRecord {
            schema_version: 1,
            plan_id: "vp-test-1".to_owned(),
            task_ref: Some("task-test-1".to_owned()),
            workspace_id: "default".to_owned(),
            title: Some("Test verification".to_owned()),
            target_summary: None,
            status: "completed".to_owned(),
            budget: None,
            created_at: "2026-12-01T10:00:00Z".to_owned(),
            updated_at: "2026-12-01T10:05:00Z".to_owned(),
        };
        let item = PlanItemRecord {
            schema_version: 1,
            item_id: "vi-test-1".to_owned(),
            plan_id: plan.plan_id.clone(),
            knowledge_ref: None,
            rtis_poc_id: None,
            provider_id: "provider-test".to_owned(),
            provider_version: Some("1".to_owned()),
            target_ref: "https://example.test/".to_owned(),
            dedup_fingerprint: "a".repeat(64),
            applicability_status: "applicable".to_owned(),
            applicability_reasons: vec![],
            risk_class: "low_impact".to_owned(),
            request_budget: 1,
            timeout_budget_s: 30,
            execution_order: 1,
            expected_observation: None,
            dimension: "assets".to_owned(),
            result_status: Some("CONFIRMED".to_owned()),
            result_reason: Some("provider observed the expected response".to_owned()),
            error_category: None,
            tool_run_id: Some("run-test".to_owned()),
            trace_id: Some("trace-test".to_owned()),
            created_at: plan.created_at.clone(),
            updated_at: plan.updated_at.clone(),
        };
        let evidence = EvidenceRecord {
            evidence_id: "re-test-1".to_owned(),
            item_id: item.item_id.clone(),
            plan_id: plan.plan_id.clone(),
            tool_run_id: Some("run-test".to_owned()),
            trace_id: Some("trace-test".to_owned()),
            evidence_type: "normalized_result".to_owned(),
            content_hash: "b".repeat(64),
            payload: json!({"status":"CONFIRMED"}),
            payload_json: r#"{"status":"CONFIRMED"}"#.to_owned(),
            created_at: plan.updated_at.clone(),
        };
        let artifact = EvidenceArtifactRef {
            evidence_id: evidence.evidence_id.clone(),
            artifact_id: "art-0123456789abcdef0123456789abcdef".to_owned(),
            tool_run_id: "run-test".to_owned(),
            trace_id: "trace-test".to_owned(),
            uri: "ripartifact://run-test/art-0123456789abcdef0123456789abcdef".to_owned(),
            content_hash: evidence.content_hash.clone(),
            evidence_type: evidence.evidence_type.clone(),
            item_id: evidence.item_id.clone(),
        };
        (plan, item, evidence, artifact)
    }

    #[test]
    fn completed_plan_projection_is_valid_and_does_not_invent_findings() {
        let (plan, item, evidence, artifact) = fixtures();
        let report = build_plan_report(
            "rep-test123",
            "2026-12-01T10:05:00Z",
            "task-test-1",
            &plan,
            &[item],
            &[evidence],
            &[artifact],
        )
        .unwrap();

        assert_eq!(report_engine::validate_ir(&report), Ok(()));
        assert_eq!(report["findings"], json!([]));
        assert_eq!(
            report["properties"]["rip"]["evidence_refs"][0]["evidence_id"],
            "re-test-1"
        );
        assert!(report["appendix"].as_str().unwrap().contains("re-test-1"));
    }

    #[test]
    fn projection_rejects_missing_artifact_and_task_mismatch() {
        let (plan, item, evidence, artifact) = fixtures();
        let missing_artifact = build_plan_report(
            "rep-test123",
            "2026-12-01T10:05:00Z",
            "task-test-1",
            &plan,
            std::slice::from_ref(&item),
            std::slice::from_ref(&evidence),
            &[],
        )
        .unwrap_err();
        assert!(missing_artifact.contains("every P5 Evidence"));

        let mismatch = build_plan_report(
            "rep-test123",
            "2026-12-01T10:05:00Z",
            "task-other",
            &plan,
            &[item],
            &[evidence],
            &[artifact],
        )
        .unwrap_err();
        assert!(mismatch.contains("task_ref"));
    }
}
