use super::*;

// 函数纯确定性——同转录前缀 → 同折叠视图/digest（D1，resume 由重算兜底）。

/// 折叠合成行 tool_id（CB-1 D3 词形；`transcript-fold` 词形自别——
/// compress/压缩 词形被 013 memory 面占用（A13），折叠面不复用）。
pub const FOLD_TOOL_ID: &str = "transcript:fold";

/// 折叠合成行 tool_version（CB-1 D3 折叠版本常量；折叠纯函数语义变更时
/// 递增，重算对账随版本对齐）。
pub const TRANSCRIPT_FOLD_VERSION: &str = "1";

/// 折叠确定性摘要词形前缀（CB-1 D1：无时间戳无进程内计数，同转录前缀 →
/// 同摘要；run-folds 回查与 resume 漂移检测按此前缀识别折叠行）。
pub const FOLD_SUMMARY_PREFIX: &str = "transcript-fold:";

/// 折叠事件留痕（CB-1 B1/B3 additive；RunReport.fold_events 元素，折叠行
/// content_json 出处载荷与摘要词形同源数据面——Phase 6 检索面折叠摘要
/// 引用输入，§8 前置输出①）。
#[derive(Debug, Clone, Serialize)]
pub struct FoldEvent {
    /// 折叠覆盖轮区间（含端点 [start, end]）。
    pub rounds: [usize; 2],
    /// 折入步数（被折叠的原始 StepRecord 条数）。
    pub steps_folded: usize,
    /// 折叠前段 est_tokens（context_broker::est_tokens 单点计量，D6）。
    pub est_before: u64,
    /// 折叠后合成行 est_tokens（摘要 sizing 同源计量）。
    pub est_after: u64,
    /// 折前段 canonical JSON 的 sha256（确定性 digest；fresh 折叠与 resume
    /// 重算对账锚点，判据 2）。
    pub digest: String,
    /// 确定性摘要词形（`transcript-fold:` 前缀自别）。
    pub summary: String,
    /// 落 agent_task_memory 的折叠行 memory_id（未挂折叠落库面或落库失败
    /// 为 None；回查走 rp-agent run-folds）。
    pub memory_id: Option<String>,
}

/// 已应用折叠（drive 内部载具：FoldEvent 报告/落库载荷 + 投影合成行）。
pub(super) struct AppliedFold {
    pub(super) event: FoldEvent,
    pub(super) synthetic: StepRecord,
}

/// 折叠覆盖段产出（纯函数输出）。
pub(super) struct FoldSegment {
    /// 覆盖轮区间（含端点）。
    pub(super) rounds: (usize, usize),
    pub(super) steps_folded: usize,
    pub(super) est_before: u64,
    pub(super) est_after: u64,
    pub(super) digest: String,
    pub(super) summary: String,
    pub(super) synthetic: StepRecord,
}

/// 折叠纯函数（CB-1 D1/D3/D6）：对 [a, b] 轮区间内的步骤段构造确定性折叠
/// 产出——同转录前缀 → 同摘要/digest/est 前后值（无时间戳无进程内计数）。
/// 折前段 canonical JSON = serde_json 规范序列化（Value 默认 BTreeMap 键
/// 序纪律同 canonical_call_key），sha256 走 tool-registry::hash 既有依赖
/// （D7 零新依赖）。区间内无步骤返回 None。
pub(super) fn fold_segment(
    steps: &[StepRecord],
    rounds: &[usize],
    a: usize,
    b: usize,
) -> Option<FoldSegment> {
    debug_assert_eq!(steps.len(), rounds.len(), "fold span table parity");
    let mut segment: Vec<StepRecord> = Vec::new();
    for (i, record) in steps.iter().enumerate() {
        if rounds[i] >= a && rounds[i] <= b {
            segment.push(record.clone());
        }
    }
    if segment.is_empty() {
        return None;
    }
    // est_before：折前段序列化 est（est_tokens 单点；tokenizer 在位/缺席
    // 只影响数值不改变触发判定结构，D6）。
    let canonical = serde_json::to_string(&segment).unwrap_or_else(|_| "[]".to_string());
    let digest = sha256_hex(canonical.as_bytes());
    let est_before = est_tokens(&canonical);
    // 确定性摘要词形（D1）：tools = 折入步去重排序 tool_id 集；
    // artifacts = 折入步登记 artifact 计数。
    let mut tools: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for record in &segment {
        tools.insert(record.tool_id.as_str());
    }
    let artifacts = segment
        .iter()
        .filter(|s| s.artifact_id.as_deref().is_some_and(|a| !a.is_empty()))
        .count();
    let summary = format!(
        "{FOLD_SUMMARY_PREFIX}rounds={a}-{b};steps={};tools={{{}}};artifacts={{{}}}",
        segment.len(),
        tools.into_iter().collect::<Vec<&str>>().join(","),
        artifacts
    );
    let est_after = est_tokens(&summary);
    let synthetic = StepRecord {
        tool_id: FOLD_TOOL_ID.to_string(),
        tool_version: TRANSCRIPT_FOLD_VERSION.to_string(),
        tool_run_id: String::new(),
        // ToolRunStatus 词形内（D3：合成行词形全部落在既有词表内）。
        status: "SUCCEEDED".to_string(),
        artifact_id: None,
        evidence_id: None,
        content_hash: None,
        summary: Some(summary.clone()),
        error: None,
        elapsed_ms: 0,
    };
    Some(FoldSegment {
        rounds: (a, b),
        steps_folded: segment.len(),
        est_before,
        est_after,
        digest,
        summary,
        synthetic,
    })
}

/// 折叠投影（纯函数，CB-1 D3）：已折叠段以每段一条合成行原位替代，未折叠
/// 段原样透传；无折叠事件返回 None（调用方直用全量切片——默认关路径零
/// 分配零行为差）。`rounds` 与 `steps` 等长（轮界跨度表内建，D3）。
pub(super) fn fold_projection(
    steps: &[StepRecord],
    rounds: &[usize],
    folds: &[AppliedFold],
) -> Option<Vec<StepRecord>> {
    debug_assert_eq!(steps.len(), rounds.len(), "fold span table parity");
    if folds.is_empty() {
        return None;
    }
    let mut out: Vec<StepRecord> = Vec::with_capacity(steps.len());
    let mut ei = 0usize;
    let mut i = 0usize;
    while i < steps.len() {
        if ei < folds.len() && rounds[i] == folds[ei].event.rounds[0] {
            out.push(folds[ei].synthetic.clone());
            let b = folds[ei].event.rounds[1];
            while i < steps.len() && rounds[i] <= b && rounds[i] >= folds[ei].event.rounds[0] {
                i += 1;
            }
            ei += 1;
            continue;
        }
        out.push(steps[i].clone());
        i += 1;
    }
    // 残余事件（覆盖轮区间在轨迹中无对应步骤的异常形态）按序补尾合成行，
    // 保证投影与 fold_events 事件数一致（不丢事件）。
    while ei < folds.len() {
        out.push(folds[ei].synthetic.clone());
        ei += 1;
    }
    Some(out)
}
