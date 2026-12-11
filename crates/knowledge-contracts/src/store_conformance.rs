//! `KnowledgeStoreV2` 的存储中立 conformance 用例集。
//!
//! 存在原因：conformance 一度只写在 PG 测试里，于是「换一个存储实现」这件事
//! 没有任何机器可读的验收面——谁想加 SQLite/内存/远端实现，只能靠人读 PG
//! 测试去猜该满足什么。这里把判据抽成函数，任何实现只写 3 行就能接进来：
//!
//! ```ignore
//! let results = store_conformance::run_all(&store, &ws_a, &ws_b);
//! ```
//!
//! 判据设计纪律：
//! - 每条都带**正向控制**（同 workspace 写后自读），防「全拒也是绿」的假绿；
//! - 每条失败只返回 `Err(String)`，由调用方决定怎么断言（本模块不 panic）；
//! - 每条自建数据，不假设目标 workspace 为空（同 workspace 可被多条判据共用）。
//!
//! 关于 `delete`：`KnowledgeStoreV2` 契约里**没有物理删除**，生命周期操作是
//! [`KnowledgeStoreV2::deprecate`]（逻辑废弃 + append-only 审核日志，
//! 见 `knowledge_store_v2.rs` 的 trait 文档）。因此 `case_*_delete_*` 命名的
//! 两条判据验的就是这条契约语义，不是 SQL `DELETE`。

use domain::kcard::{
    EvidenceLevel, KnowledgeType, ReviewStatus, RiskFlag, SourceTrust, VerificationStatus,
};

use crate::error::ContractError;
use crate::knowledge_store_v2::{
    Deprecation, KnowledgeCardDraft, KnowledgeCardFilter, KnowledgeCardPatch, KnowledgeCardRecord,
    KnowledgeStoreV2, PageRequest, WorkspaceId, MAX_PAGE_SIZE,
};

/// 单条判据的执行结果。
#[derive(Debug, Clone)]
pub struct CaseResult {
    /// 判据名（稳定，用于失败定位与红名单）。
    pub name: &'static str,
    /// `Ok(())` = 该实现满足这条判据；`Err(..)` = 违反，消息里含实际观察值。
    pub outcome: Result<(), String>,
}

type Outcome = Result<(), String>;

/// 逐条跑完所有判据；返回每条的结果（不 panic，调用方决定怎么断言）。
pub fn run_all(
    store: &dyn KnowledgeStoreV2,
    ws_a: &WorkspaceId,
    ws_b: &WorkspaceId,
) -> Vec<CaseResult> {
    let mut out = Vec::new();
    for (name, case) in CASES {
        out.push(CaseResult {
            name,
            outcome: case(store, ws_a, ws_b),
        });
    }
    out
}

type CaseFn = fn(&dyn KnowledgeStoreV2, &WorkspaceId, &WorkspaceId) -> Outcome;

/// 判据清单（顺序即执行顺序；新增判据请追加，不要改动既有名字）。
pub const CASES: &[(&str, CaseFn)] = &[
    ("case_create_then_get", case_create_then_get),
    (
        "case_cross_workspace_get_is_not_found",
        case_cross_workspace_get_is_not_found,
    ),
    (
        "case_cross_workspace_update_is_rejected",
        case_cross_workspace_update_is_rejected,
    ),
    (
        "case_cross_workspace_delete_is_rejected",
        case_cross_workspace_delete_is_rejected,
    ),
    (
        "case_delete_is_scoped_and_observable",
        case_delete_is_scoped_and_observable,
    ),
    (
        "case_list_is_workspace_scoped",
        case_list_is_workspace_scoped,
    ),
    (
        "case_list_pagination_is_stable",
        case_list_pagination_is_stable,
    ),
    (
        "case_update_validates_merged_record",
        case_update_validates_merged_record,
    ),
    ("case_deprecate_is_idempotent", case_deprecate_is_idempotent),
    (
        "case_create_rejects_invalid_draft",
        case_create_rejects_invalid_draft,
    ),
];

// ---------------------------------------------------------------------------
// 工具
// ---------------------------------------------------------------------------

fn draft(title: &str) -> KnowledgeCardDraft {
    KnowledgeCardDraft {
        knowledge_type: KnowledgeType::ResearchCase,
        title: title.to_string(),
        summary: String::new(),
        content: format!("body for {title}"),
        structured_content: None,
        confidence: 0.75,
        verification: VerificationStatus::Unverified,
        evidence_level: Some(EvidenceLevel::K1),
        source_trust: SourceTrust::Manual,
        ai_derived: false,
        quality_flags: Vec::<RiskFlag>::new(),
    }
}

fn deprecation() -> Deprecation {
    Deprecation {
        actor: "conformance-runner".to_string(),
        reason: "conformance case".to_string(),
    }
}

fn create(
    store: &dyn KnowledgeStoreV2,
    workspace: &WorkspaceId,
    title: &str,
) -> Result<KnowledgeCardRecord, String> {
    store
        .create(workspace, draft(title))
        .map_err(|e| format!("create({title}) failed: {e:?}"))
}

fn expect_not_found<T>(label: &str, result: Result<T, ContractError>) -> Outcome {
    match result {
        Err(ContractError::NotFound { .. }) => Ok(()),
        Err(other) => Err(format!(
            "{label}: 期望 NotFound（不泄漏存在性），实际 {other:?}"
        )),
        Ok(_) => Err(format!("{label}: 期望 NotFound，实际成功返回了记录")),
    }
}

fn expect_invalid<T>(label: &str, result: Result<T, ContractError>) -> Outcome {
    match result {
        Err(ContractError::Invalid { .. }) => Ok(()),
        Err(other) => Err(format!("{label}: 期望 Invalid，实际 {other:?}")),
        Ok(_) => Err(format!("{label}: 期望 Invalid，实际被接受")),
    }
}

fn full_page_limit() -> PageRequest {
    PageRequest::try_new(0, MAX_PAGE_SIZE).expect("MAX_PAGE_SIZE is valid")
}

// ---------------------------------------------------------------------------
// 判据
// ---------------------------------------------------------------------------

/// 正向控制：同 workspace 写后自读，字段原样回来。
pub fn case_create_then_get(
    store: &dyn KnowledgeStoreV2,
    ws_a: &WorkspaceId,
    _ws_b: &WorkspaceId,
) -> Outcome {
    let created = create(store, ws_a, "conformance-create-get")?;
    if &created.workspace_id != ws_a {
        return Err(format!(
            "created.workspace_id = {:?}, 期望 {:?}",
            created.workspace_id.as_str(),
            ws_a.as_str()
        ));
    }
    let read = store
        .get(ws_a, &created.id)
        .map_err(|e| format!("get 刚创建的卡失败: {e:?}"))?;
    if read.id != created.id {
        return Err(format!("id 不一致: {:?} vs {:?}", read.id, created.id));
    }
    if read.title != "conformance-create-get" {
        return Err(format!("title 读回漂移: {:?}", read.title));
    }
    if read.content != "body for conformance-create-get" {
        return Err(format!("content 读回漂移: {:?}", read.content));
    }
    if read.created_at.trim().is_empty() || read.updated_at.trim().is_empty() {
        return Err("created_at/updated_at 不得为空".to_string());
    }
    Ok(())
}

/// 跨 workspace `get` 必须是 `NotFound`（不是 permission denied：不泄漏存在性）。
pub fn case_cross_workspace_get_is_not_found(
    store: &dyn KnowledgeStoreV2,
    ws_a: &WorkspaceId,
    ws_b: &WorkspaceId,
) -> Outcome {
    let created = create(store, ws_a, "conformance-iso-get")?;
    // 正向控制：原 workspace 能读到。
    store
        .get(ws_a, &created.id)
        .map_err(|e| format!("正向控制失败，原 workspace 读不到自己的卡: {e:?}"))?;
    expect_not_found("跨 workspace get", store.get(ws_b, &created.id))
}

/// 跨 workspace `update` 被拒，且**不产生副作用**。
pub fn case_cross_workspace_update_is_rejected(
    store: &dyn KnowledgeStoreV2,
    ws_a: &WorkspaceId,
    ws_b: &WorkspaceId,
) -> Outcome {
    let created = create(store, ws_a, "conformance-iso-update")?;
    let before = store
        .get(ws_a, &created.id)
        .map_err(|e| format!("正向控制失败: {e:?}"))?;
    expect_not_found(
        "跨 workspace update",
        store.update(
            ws_b,
            &created.id,
            KnowledgeCardPatch {
                title: Some("hijacked-by-ws-b".to_string()),
                content: Some("hijacked body".to_string()),
                ..KnowledgeCardPatch::default()
            },
        ),
    )?;
    let after = store
        .get(ws_a, &created.id)
        .map_err(|e| format!("副作用检查读数失败: {e:?}"))?;
    if after.title != before.title || after.content != before.content {
        return Err(format!(
            "被拒的跨 workspace update 仍改了数据: title {:?} -> {:?}",
            before.title, after.title
        ));
    }
    Ok(())
}

/// 跨 workspace `deprecate` 被拒（契约里 delete = 逻辑废弃，无物理删除）。
pub fn case_cross_workspace_delete_is_rejected(
    store: &dyn KnowledgeStoreV2,
    ws_a: &WorkspaceId,
    ws_b: &WorkspaceId,
) -> Outcome {
    let created = create(store, ws_a, "conformance-iso-delete")?;
    expect_not_found(
        "跨 workspace deprecate",
        store.deprecate(ws_b, &created.id, &deprecation()),
    )?;
    let after = store
        .get(ws_a, &created.id)
        .map_err(|e| format!("副作用检查读数失败: {e:?}"))?;
    if after.review_status == ReviewStatus::Deprecated {
        return Err("被拒的跨 workspace deprecate 仍把记录置成了 DEPRECATED".to_string());
    }
    Ok(())
}

/// 废弃是本 workspace 内可见的生命周期转移：状态变了、记录仍可读、
/// 默认 list 不再返回、显式要 DEPRECATED 才返回。
pub fn case_delete_is_scoped_and_observable(
    store: &dyn KnowledgeStoreV2,
    ws_a: &WorkspaceId,
    _ws_b: &WorkspaceId,
) -> Outcome {
    let created = create(store, ws_a, "conformance-delete-observable")?;
    let before_list = store
        .list(ws_a, &KnowledgeCardFilter::default(), full_page_limit())
        .map_err(|e| format!("废弃前 list 失败: {e:?}"))?;
    if !before_list.items.iter().any(|r| r.id == created.id) {
        return Err("正向控制失败：废前默认 list 里没有刚创建的卡".to_string());
    }

    let deprecated = store
        .deprecate(ws_a, &created.id, &deprecation())
        .map_err(|e| format!("同 workspace deprecate 失败: {e:?}"))?;
    if deprecated.review_status != ReviewStatus::Deprecated {
        return Err(format!(
            "deprecate 后 review_status = {:?}，期望 Deprecated",
            deprecated.review_status
        ));
    }

    // 逻辑废弃 ≠ 物理删除：get 仍应返回（契约明示物理删除不在本面）。
    let read = store
        .get(ws_a, &created.id)
        .map_err(|e| format!("废弃后 get 应仍可读: {e:?}"))?;
    if read.review_status != ReviewStatus::Deprecated {
        return Err("废弃后 get 读到的状态不是 Deprecated".to_string());
    }

    let default_list = store
        .list(ws_a, &KnowledgeCardFilter::default(), full_page_limit())
        .map_err(|e| format!("废弃后默认 list 失败: {e:?}"))?;
    if default_list.items.iter().any(|r| r.id == created.id) {
        return Err("默认 list 仍返回 DEPRECATED 记录".to_string());
    }

    let tombstone_list = store
        .list(
            ws_a,
            &KnowledgeCardFilter {
                review_status: Some(ReviewStatus::Deprecated),
                ..KnowledgeCardFilter::default()
            },
            full_page_limit(),
        )
        .map_err(|e| format!("显式 DEPRECATED list 失败: {e:?}"))?;
    if !tombstone_list.items.iter().any(|r| r.id == created.id) {
        return Err("显式要 DEPRECATED 的 list 里没有刚废弃的卡".to_string());
    }
    Ok(())
}

/// `list` 只返回本 workspace 的行（不含别家、也不漏自家）。
pub fn case_list_is_workspace_scoped(
    store: &dyn KnowledgeStoreV2,
    ws_a: &WorkspaceId,
    ws_b: &WorkspaceId,
) -> Outcome {
    let mut in_a = Vec::new();
    for i in 0..3 {
        in_a.push(create(store, ws_a, &format!("conformance-scope-a-{i}"))?);
    }
    let mut in_b = Vec::new();
    for i in 0..2 {
        in_b.push(create(store, ws_b, &format!("conformance-scope-b-{i}"))?);
    }

    let a_items = store
        .list(ws_a, &KnowledgeCardFilter::default(), full_page_limit())
        .map_err(|e| format!("list(ws_a) 失败: {e:?}"))?
        .items;
    if let Some(alien) = a_items.iter().find(|r| &r.workspace_id != ws_a) {
        return Err(format!(
            "list(ws_a) 返回了别的 workspace 的行: {} @ {}",
            alien.id,
            alien.workspace_id.as_str()
        ));
    }
    for card in &in_a {
        if !a_items.iter().any(|r| r.id == card.id) {
            return Err(format!("list(ws_a) 漏掉了本 workspace 的卡 {}", card.id));
        }
    }
    for card in &in_b {
        if a_items.iter().any(|r| r.id == card.id) {
            return Err(format!("list(ws_a) 泄漏了 ws_b 的卡 {}", card.id));
        }
    }

    let b_items = store
        .list(ws_b, &KnowledgeCardFilter::default(), full_page_limit())
        .map_err(|e| format!("list(ws_b) 失败: {e:?}"))?
        .items;
    for card in &in_b {
        if !b_items.iter().any(|r| r.id == card.id) {
            return Err(format!("list(ws_b) 漏掉了本 workspace 的卡 {}", card.id));
        }
    }
    for card in &in_a {
        if b_items.iter().any(|r| r.id == card.id) {
            return Err(format!("list(ws_b) 泄漏了 ws_a 的卡 {}", card.id));
        }
    }
    Ok(())
}

/// 分页稳定：同参数两次调用结果一致；逐页翻完不重不漏且等于全量。
pub fn case_list_pagination_is_stable(
    store: &dyn KnowledgeStoreV2,
    ws_a: &WorkspaceId,
    _ws_b: &WorkspaceId,
) -> Outcome {
    for i in 0..5 {
        create(store, ws_a, &format!("conformance-page-{i}"))?;
    }
    let full: Vec<String> = store
        .list(ws_a, &KnowledgeCardFilter::default(), full_page_limit())
        .map_err(|e| format!("全量 list 失败: {e:?}"))?
        .items
        .into_iter()
        .map(|r| r.id.to_string())
        .collect();

    let page = PageRequest::try_new(0, 2).expect("2 is a valid limit");
    let first: Vec<String> = store
        .list(ws_a, &KnowledgeCardFilter::default(), page)
        .map_err(|e| format!("分页第一次失败: {e:?}"))?
        .items
        .into_iter()
        .map(|r| r.id.to_string())
        .collect();
    let second: Vec<String> = store
        .list(ws_a, &KnowledgeCardFilter::default(), page)
        .map_err(|e| format!("分页第二次失败: {e:?}"))?
        .items
        .into_iter()
        .map(|r| r.id.to_string())
        .collect();
    if first.is_empty() {
        return Err("正向控制失败：第一页为空（同 workspace 至少应有本判据创建的卡）".to_string());
    }
    if first != second {
        return Err(format!(
            "同样参数两次调用结果不一致:\n  第一次 {first:?}\n  第二次 {second:?}"
        ));
    }

    // 逐页翻完，与全量逐位比对。
    let mut walked = Vec::new();
    let mut offset = 0u64;
    loop {
        let p = PageRequest::try_new(offset, 2).expect("2 is a valid limit");
        let page_items = store
            .list(ws_a, &KnowledgeCardFilter::default(), p)
            .map_err(|e| format!("翻页 offset={offset} 失败: {e:?}"))?;
        let count = page_items.items.len();
        walked.extend(page_items.items.into_iter().map(|r| r.id.to_string()));
        match page_items.next_offset {
            Some(next) => {
                if next <= offset {
                    return Err(format!(
                        "next_offset 未推进: offset={offset} -> next={next}"
                    ));
                }
                offset = next;
            }
            None => break,
        }
        if count == 0 {
            return Err(format!("next_offset 仍有值但页为空 @ offset={offset}"));
        }
        if walked.len() > full.len() + 2 {
            return Err("翻页出现多于全量两倍的条目，疑似不推进".to_string());
        }
    }
    if walked != full {
        let dupes = {
            let mut seen = std::collections::HashSet::new();
            walked.iter().filter(|id| !seen.insert(*id)).count()
        };
        return Err(format!(
            "翻页结果与全量不一致（重 {dupes} 条）:\n  翻页 {} 条 {walked:?}\n  全量 {} 条 {full:?}",
            walked.len(),
            full.len()
        ));
    }
    Ok(())
}

/// `update` 必须校验**合并后的记录**（不是只校验 patch）：
/// patch 把 source_trust 改成 AgentDerived、没带 ai_derived 时，合并结果违反
/// 「agent_derived ⇒ ai_derived=true」，必须整笔拒绝且不落库。
pub fn case_update_validates_merged_record(
    store: &dyn KnowledgeStoreV2,
    ws_a: &WorkspaceId,
    _ws_b: &WorkspaceId,
) -> Outcome {
    let created = create(store, ws_a, "conformance-merged")?;
    if created.source_trust != SourceTrust::Manual || created.ai_derived {
        return Err(format!(
            "前置不符：期望 manual/false，实际 {:?}/{}",
            created.source_trust, created.ai_derived
        ));
    }

    // 只改 source_trust，合并后 ai_derived 仍为 false -> 必须拒绝。
    expect_invalid(
        "只把 source_trust 改成 AgentDerived（patch 未带 ai_derived）",
        store.update(
            ws_a,
            &created.id,
            KnowledgeCardPatch {
                source_trust: Some(SourceTrust::AgentDerived),
                ..KnowledgeCardPatch::default()
            },
        ),
    )?;
    let after = store
        .get(ws_a, &created.id)
        .map_err(|e| format!("被拒 update 后的读数失败: {e:?}"))?;
    if after.source_trust != SourceTrust::Manual {
        return Err(format!(
            "被拒的 update 仍落了 source_trust: {:?}",
            after.source_trust
        ));
    }

    // 越界 confidence 也必须拒绝（合并后校验的另一分支）。
    expect_invalid(
        "confidence = 2.0",
        store.update(
            ws_a,
            &created.id,
            KnowledgeCardPatch {
                confidence: Some(2.0),
                ..KnowledgeCardPatch::default()
            },
        ),
    )?;

    // 正向控制：成对给出 ai_derived=true 时必须成功。
    let updated = store
        .update(
            ws_a,
            &created.id,
            KnowledgeCardPatch {
                source_trust: Some(SourceTrust::AgentDerived),
                ai_derived: Some(true),
                ..KnowledgeCardPatch::default()
            },
        )
        .map_err(|e| format!("成对给出 ai_derived=true 时仍被拒: {e:?}"))?;
    if updated.source_trust != SourceTrust::AgentDerived || !updated.ai_derived {
        return Err(format!(
            "合并后的记录不符: source_trust={:?} ai_derived={}",
            updated.source_trust, updated.ai_derived
        ));
    }
    Ok(())
}

/// 重复废弃幂等：第二次不报错、状态不变、`updated_at` 不被再次推进。
pub fn case_deprecate_is_idempotent(
    store: &dyn KnowledgeStoreV2,
    ws_a: &WorkspaceId,
    _ws_b: &WorkspaceId,
) -> Outcome {
    let created = create(store, ws_a, "conformance-idempotent")?;
    let first = store
        .deprecate(ws_a, &created.id, &deprecation())
        .map_err(|e| format!("第一次 deprecate 失败: {e:?}"))?;
    let second = store
        .deprecate(ws_a, &created.id, &deprecation())
        .map_err(|e| format!("重复 deprecate 应幂等成功，实际失败: {e:?}"))?;
    if second.review_status != first.review_status {
        return Err("重复 deprecate 改变了状态".to_string());
    }
    if second.updated_at != first.updated_at {
        return Err(format!(
            "重复 deprecate 推进了 updated_at: {} -> {}",
            first.updated_at, second.updated_at
        ));
    }
    Ok(())
}

/// 草稿校验是存储侧的公共义务：空标题 / 越界 confidence /
/// agent_derived 但未标 ai_derived 都必须拒绝，合法草稿必须成功（正向控制）。
pub fn case_create_rejects_invalid_draft(
    store: &dyn KnowledgeStoreV2,
    ws_a: &WorkspaceId,
    _ws_b: &WorkspaceId,
) -> Outcome {
    let mut empty_title = draft("");
    empty_title.title = "   ".to_string();
    expect_invalid("空标题", store.create(ws_a, empty_title))?;

    let mut bad_confidence = draft("conformance-invalid-confidence");
    bad_confidence.confidence = 1.5;
    expect_invalid("confidence = 1.5", store.create(ws_a, bad_confidence))?;

    let mut bad_trust = draft("conformance-invalid-trust");
    bad_trust.source_trust = SourceTrust::AgentDerived;
    bad_trust.ai_derived = false;
    expect_invalid(
        "agent_derived 但 ai_derived=false",
        store.create(ws_a, bad_trust),
    )?;

    // 正向控制：合法草稿必须被接受（防「全拒也是绿」）。
    let ok = store
        .create(ws_a, draft("conformance-invalid-positive-control"))
        .map_err(|e| format!("合法草稿被拒: {e:?}"))?;
    if ok.id.as_str().is_empty() {
        return Err("创建成功但 id 为空".to_string());
    }
    Ok(())
}
