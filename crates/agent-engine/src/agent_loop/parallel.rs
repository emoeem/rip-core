use super::*;

/// MA-2（D3）fan-out 子步执行（worker 线程内跑）：受理 + 驱动 + Artifact/
/// Evidence 登记；轨迹落库 / memory 记账 / 审计由主线程收齐终态后按 plan
/// 顺序统一落（[`AgentLoop::run_round_parallel`] 阶段 C）。受理拒绝记
/// SUBMIT_REJECTED（与串行 execute_step 同口径）；写面经 Pool 串行化。
pub(super) fn execute_parallel_step(
    deps: &ParallelDeps<'_>,
    ordinal: usize,
    seq: usize,
    round: usize,
    step: &PlanStep,
) -> ParallelStepOut {
    let _ = round;
    let record = StepRecord {
        tool_id: step.tool_id.clone(),
        tool_version: String::new(),
        tool_run_id: String::new(),
        status: "SUBMIT_REJECTED".to_string(),
        artifact_id: None,
        evidence_id: None,
        content_hash: None,
        summary: None,
        error: None,
        elapsed_ms: 0,
    };
    let mut out = ParallelStepOut {
        ordinal,
        seq,
        record,
        reg: None,
        warnings: Vec::new(),
    };
    let spec = ToolCallSpec {
        tool_id: step.tool_id.clone(),
        version: step.version.clone(),
        input: step.input.clone(),
        task_id: deps.task_id.map(str::to_string),
        workspace_id: deps.workspace_id.to_string(),
        // 幂等提交键按步序区分（与串行 execute_step 同构；seq 确定性
        // 保证同 run 两子步不共享键）。
        submit_key: Some(format!(
            "agent:{}:{}:{}",
            deps.run_id.as_str(),
            seq,
            step.tool_id
        )),
        trace_id: deps.trace_id.map(str::to_string),
        caller_id: deps.caller_id.map(str::to_string),
    };
    let called = match deps.tool.call(&spec) {
        Ok(called) => called,
        Err(e) => {
            out.record.error = Some(e.to_string());
            return out;
        }
    };
    out.record.tool_run_id = called.run_id.clone();
    out.record.tool_version = called.tool_version.clone();
    out.record.status = called.envelope.status.as_str().to_string();
    out.record.summary = called.envelope.summary.clone();
    out.record.elapsed_ms = called.envelope.usage.elapsed_ms;
    if let Some(err) = &called.envelope.error {
        out.record.error = Some(err.message.clone());
    }
    // Artifact/Evidence 登记（SUCCEEDED 取 result，失败取错误对象；同哈希
    // 对账——与串行 execute_step 同实现）。登记失败降级 warning 不炸 run。
    let payload = called.envelope.result.clone().unwrap_or_else(|| {
        json!({
            "error_category": called.envelope.error.as_ref().map(|e| e.category.clone()),
            "error_message": called.envelope.error.as_ref().map(|e| e.message.clone()),
        })
    });
    match deps.evidence.register_tool_result(&Registration {
        agent_id: deps.agent_id.to_string(),
        task_id: deps.task_id.map(str::to_string),
        tool_run_id: called.run_id.clone(),
        tool_id: step.tool_id.clone(),
        tool_version: called.tool_version.clone(),
        payload,
        trace_id: deps.trace_id.map(str::to_string),
    }) {
        Ok(reg_out) => {
            out.record.artifact_id = Some(reg_out.artifact_id.clone());
            out.record.evidence_id = Some(reg_out.evidence_id.clone());
            out.record.content_hash = Some(reg_out.content_hash.clone());
            out.reg = Some(reg_out);
        }
        Err(e) => out
            .warnings
            .push(format!("evidence registration failed: {e}")),
    }
    out
}
