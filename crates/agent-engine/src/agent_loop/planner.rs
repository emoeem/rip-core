use super::*;

/// 内置测试规划器（内置测试 Agent 的最小确定性规划面）：
/// - 有历史即收尾（成功 → 闭环完成；失败 → 重试属 RunControl::retry）；
/// - 首轮取 capability_refs ∩ Broker L2 tool_briefs 的第一个工具（上下文
///   唯一来源 Broker），入参取显式 input 或从目标文本推导首个 ASCII 词元。
pub struct KeywordSearchPlanner;

impl Planner for KeywordSearchPlanner {
    fn plan(&self, ctx: &PlanContext<'_>) -> Decision {
        if !ctx.history.is_empty() {
            if ctx.history.iter().any(|s| s.status == "SUCCEEDED") {
                return Decision::Finish {
                    reason: "单工具调用闭环完成（P7-2 缩小版验收）".to_string(),
                };
            }
            return Decision::Finish {
                reason: "首轮工具调用未成功；重试走 RunControl::retry".to_string(),
            };
        }
        let brief_ids: Vec<&str> = ctx
            .context
            .layers
            .l2
            .tool_briefs
            .iter()
            .map(|b| b.tool_id.as_str())
            .collect();
        let target = ctx
            .capability_refs
            .iter()
            .find(|r| brief_ids.contains(&r.tool_id()))
            .or_else(|| ctx.capability_refs.first());
        let Some(reference) = target else {
            return Decision::Finish {
                reason: "capability_refs 为空：无可调用工具".to_string(),
            };
        };
        let input = match ctx.explicit_input {
            Some(v) => v.clone(),
            None => {
                let keyword = derive_keyword(ctx.goal);
                if keyword.is_empty() {
                    return Decision::Finish {
                        reason:
                            "目标无可用关键词（P7-2 最小规划器推导失败，可用 --input 显式给定）"
                                .to_string(),
                    };
                }
                if reference.tool_id() == "rip.kb.unified_search" {
                    json!({"query": keyword})
                } else {
                    // PB-014 面：L2 brief 摘要自 PB-006 批起携带 "输入必填: k1, k2"
                    // 段（registry 候选并入 input_schema.required）。按 required
                    // 键构造 input：首键填推导关键词，已知词表键填缺省，其余
                    // 留空串（D-TC-05 如实拒绝，不伪造）。无 brief/无 required
                    // 段回退 {"keyword": …}（P7-2 既有行为）。
                    let required: Vec<String> = ctx
                        .context
                        .layers
                        .l2
                        .tool_briefs
                        .iter()
                        .find(|b| b.tool_id == reference.tool_id())
                        .map(|b| parse_required_keys(&b.summary))
                        .unwrap_or_default();
                    if required.is_empty() {
                        json!({"keyword": keyword})
                    } else {
                        let mut obj = serde_json::Map::new();
                        for key in required.iter() {
                            let value = match key.as_str() {
                                // 已知词表键填缺省；关键词承载键填推导词；
                                // 其余留空串（D-TC-05 如实拒绝，不伪造）。
                                "surface" => json!("cli"),
                                "q" | "query" | "keyword" => json!(keyword),
                                _ => json!(""),
                            };
                            obj.insert(key.clone(), value);
                        }
                        Value::Object(obj)
                    }
                }
            }
        };
        Decision::Steps(vec![PlanStep {
            tool_id: reference.tool_id().to_string(),
            version: reference.version().map(str::to_string),
            input,
            rationale: format!(
                "capability_refs 绑定 ∩ Broker L2 tool_briefs；入参来源：{}",
                if ctx.explicit_input.is_some() {
                    "显式 input"
                } else {
                    "目标文本推导"
                }
            ),
        }])
    }
}

/// 关键词推导（最小启发式：首个长度 ≥3 的 ASCII 词元；缺省整段截断
/// 100 字符；P7-3 起由意图槽位与模型在环驱动）。
pub(super) fn derive_keyword(goal: &str) -> String {
    let token = goal.split_whitespace().find(|t| {
        t.len() >= 3
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    });
    let raw = token.unwrap_or(goal);
    raw.chars().take(100).collect()
}

/// 从 L2 brief 摘要提取 "输入必填: k1, k2" 键名列表（PB-006 批 registry
/// 候选并入 input_schema.required；无该段返回空表 = 规划器回退 P7-2 行为）。
fn parse_required_keys(summary: &str) -> Vec<String> {
    summary
        .lines()
        .find(|l| l.starts_with("输入必填:"))
        .map(|l| {
            l.trim_start_matches("输入必填:")
                .split(',')
                .map(|k| k.trim().to_string())
                .filter(|k| !k.is_empty())
                .collect()
        })
        .unwrap_or_default()
}
