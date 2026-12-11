//! KnowledgeCard 治理域存取面（Phase 3 P3-1，03-DOMAIN-MODEL 1.5/1.6 + R2 第五部分）。
//!
//! 职责：卡片 CRUD（审核态词表 + 风险标记数组）、文档 N:M 关联、知识关系
//! 十型（UNIQUE(src,dst,type) 幂等；CONTRADICTS 命中即给双方打 CONTRADICTED
//! 标记并回退候选进审核，R2 5.2 D5）、D2 规范化哈希（去重键）、质量分六权重
//! （domain::kcard 纯函数 + 本模块可追溯启发式子面）、审核日志（append-only，
//! R2 5.4 审核原因/历史/回退可追溯）。
//!
//! 低质量不进正式上下文（R2 第十四部分 Phase 3 行）：[`LOW_QUALITY_FLOOR`]
//! 之下拒绝 APPROVED（调用方须先补强或隔离）；硬性风险标记
//!（POSSIBLE_PROMPT_INJECTION，13 号冻结物第三节）命中即禁 APPROVED。
//! D1 sha256 文件级去重复用 P1 content_objects 面（同文件多来源单对象已交付）。

use crate::{knowledge_graph, new_entity_id, IntelError, IntelResult, PgPool};
use domain::kcard::{
    quality_score, EvidenceLevel, KnowledgeCardId, KnowledgeRelationId, KnowledgeType,
    QualityInputs, QualityWeights, RelationType, ReviewStatus, RiskFlag, SourceTrust,
    VerificationStatus,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// 低质量地板：质量分低于此值拒绝 APPROVED（R2 5.3「不能只凭总分判定可信」
/// 的反向护栏——总分只是必要条件之一；风险标记为独立充分条件）。
pub const LOW_QUALITY_FLOOR: f32 = 0.35;

/// D2 规范化规则（R2 5.2：统一换行与编码、去无意义空白、保留代码与关键标点）。
/// 规则（按序，不改语义内容，原始版本由卡片 content 列承载）：
/// 1. CRLF/CR 统一 LF；2. 行首全角空格剥离（CJK 排版空白，非代码缩进），
///    其余行首缩进保留（代码语义不破坏）；3. 行尾空白剥离；
/// 4. 三连以上空行折叠为一行；5. 首尾空行剪除。
pub fn normalize_text(text: &str) -> String {
    let unified = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out: Vec<String> = Vec::new();
    let mut blank_run = 0usize;
    for line in unified.split('\n') {
        let line = line.trim_start_matches('\u{3000}').replace('\u{3000}', " ");
        let rstripped = line.trim_end();
        if rstripped.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !out.is_empty() {
                out.push(String::new());
            }
            continue;
        }
        blank_run = 0;
        out.push(rstripped.to_string());
    }
    // 首尾空行剪除（首行空行已被上面的 out.is_empty() 跳过；尾部再剪）。
    while out.last().map(|l| l.is_empty()).unwrap_or(false) {
        out.pop();
    }
    out.join("\n")
}

/// D2 规范化哈希（sha256 hex；规范化文本的寻址键）。
pub fn normalized_hash(text: &str) -> String {
    let normalized = normalize_text(text);
    let mut h = Sha256::new();
    h.update(normalized.as_bytes());
    format!("{:x}", h.finalize())
}

fn check_flags(words: &[String]) -> IntelResult<Vec<RiskFlag>> {
    words
        .iter()
        .map(|w| RiskFlag::parse(w).map_err(IntelError::from))
        .collect()
}

fn flags_to_strs(flags: &[RiskFlag]) -> Vec<String> {
    flags.iter().map(|f| f.as_str().to_string()).collect()
}

/// 卡片创建输入（审核态落 DISCOVERED；质量分由 score 面计算后回填）。
#[derive(Debug, Clone)]
pub struct CardInput {
    pub knowledge_type: KnowledgeType,
    pub title: String,
    pub summary: String,
    /// 卡片正文（D2 规范化哈希输入；原文随列保留）。
    pub content: String,
    /// 类型化载荷（可选）。
    pub structured_content: Option<Value>,
    pub confidence: f32,
    pub verification: VerificationStatus,
    pub evidence_level: Option<EvidenceLevel>,
    pub source_trust: SourceTrust,
    /// 原则 C：AI 派生必标。
    pub ai_derived: bool,
    /// 风险标记（D2/D3/D4/D5 与导入面产出的判定依据随行）。
    pub quality_flags: Vec<RiskFlag>,
    pub workspace_id: String,
    /// 供体署名 caller（MA-3 V0007；None = 既有路径产出，行落 NULL 零回归）。
    pub donor_caller_id: Option<String>,
    /// 供体写入通道词表（'mcp'|'cli'，V0007 CHECK；None = 既有路径）。
    pub donor_channel: Option<String>,
}

/// 创建卡片（幂等键不在本面：D2 相同哈希产 SAME_CONTENT 候选边，不拒绝创建，
/// R2 5.2「语义相似不得直接触发自动合并」对 D2 同理——合并走审核）。
pub fn create_card(pool: &PgPool, input: &CardInput) -> IntelResult<KnowledgeCardId> {
    let mut conn = pool.get()?;
    let mut tx = conn.transaction()?;
    let id = create_card_tx(&mut tx, input)?;
    tx.commit()?;
    Ok(id)
}

/// Transaction-bound card creation. Promotion callers use this to keep candidate,
/// card, review log, and candidate state updates in one PostgreSQL transaction.
pub(crate) fn create_card_tx(
    tx: &mut postgres::Transaction<'_>,
    input: &CardInput,
) -> IntelResult<KnowledgeCardId> {
    if input.title.trim().is_empty() {
        return Err(IntelError::Invalid("title must be non-empty".to_string()));
    }
    if !(0.0..=1.0).contains(&input.confidence) {
        return Err(IntelError::Invalid(
            "confidence must be within [0,1]".to_string(),
        ));
    }
    let id = KnowledgeCardId::try_new(new_entity_id("kc-"))?;
    let norm = normalized_hash(&input.content);
    // MA-3（V0007 D5）：供体通道词表 fail-closed（'mcp'|'cli'，与 V0007
    // CHECK 双保险）；None = 既有路径零回归。
    if let Some(channel) = &input.donor_channel {
        if channel != "mcp" && channel != "cli" {
            return Err(IntelError::Invalid(format!(
                "donor_channel must be 'mcp' or 'cli', got {channel:?}"
            )));
        }
    }
    if input.donor_caller_id.is_some() && input.donor_channel.is_none() {
        return Err(IntelError::Invalid(
            "donor_caller_id requires donor_channel (mcp/cli)".to_string(),
        ));
    }
    tx.execute(
        "INSERT INTO knowledge_cards (knowledge_id, knowledge_type, title, summary, content,
             structured_content, confidence, verification_status, review_status, evidence_level,
             source_trust, ai_derived, normalized_hash, quality_flags, workspace_id,
             donor_caller_id, donor_channel)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'DISCOVERED',$9,$10,$11,$12,$13,$14,$15,$16)",
        &[
            &id.as_str(),
            &input.knowledge_type.as_str(),
            &input.title,
            &input.summary,
            &input.content,
            &input.structured_content,
            &input.confidence,
            &input.verification.as_str(),
            &input.evidence_level.map(|e| e.as_str()),
            &input.source_trust.as_str(),
            &input.ai_derived,
            &norm,
            &flags_to_strs(&input.quality_flags),
            &input.workspace_id,
            &input.donor_caller_id,
            &input.donor_channel,
        ],
    )?;
    knowledge_graph::register_entity_ref_tx(
        tx,
        &knowledge_graph::EntityRefInput {
            entity_type: domain::kcard::KnowledgeEntityType::KnowledgeCard,
            canonical_key: id.as_str().to_string(),
            source: knowledge_graph::EntitySourceInput {
                source_system: "rip.intel-db".to_string(),
                source_entity_id: id.as_str().to_string(),
                source_version: String::new(),
                canonical_uri: None,
                source_commit: None,
                content_sha256: None,
            },
        },
    )?;
    Ok(id)
}

/// 供体署名读取面（MA-3 V0007：卡 → (donor_caller_id, donor_channel)；
/// 既有路径行两者均 None）。
pub fn donor_info(
    pool: &PgPool,
    card: &KnowledgeCardId,
) -> IntelResult<(Option<String>, Option<String>)> {
    let mut conn = pool.get()?;
    let row = conn.query_one(
        "SELECT donor_caller_id, donor_channel FROM knowledge_cards WHERE knowledge_id = $1",
        &[&card.as_str()],
    )?;
    Ok((row.get(0), row.get(1)))
}

/// 卡片-文档 N:M 关联（版本锚定；幂等：PRIMARY KEY 冲突忽略）。
pub fn link_document(
    pool: &PgPool,
    document_id: &domain::DocumentId,
    revision_id: &domain::DocumentRevisionId,
    card: &KnowledgeCardId,
) -> IntelResult<()> {
    let mut conn = pool.get()?;
    conn.execute(
        "INSERT INTO document_cards (document_id, knowledge_id, document_revision_id)
         VALUES ($1,$2,$3)
         ON CONFLICT (document_id, knowledge_id, document_revision_id) DO NOTHING",
        &[&document_id.as_str(), &card.as_str(), &revision_id.as_str()],
    )?;
    Ok(())
}

/// 追加知识关系（幂等：UNIQUE(src,dst,type) 命中返回既有关系）。
/// D5 硬性：CONTRADICTS 命中即给 dst 打 CONTRADICTED 标记并把审核态回退到
/// CANDIDATE（进审核而非删一方），全程落审核日志。
pub fn add_relation(
    pool: &PgPool,
    src: &KnowledgeCardId,
    dst: &KnowledgeCardId,
    relation_type: RelationType,
    evidence: Option<&Value>,
    source: &str,
    confidence: f32,
) -> IntelResult<(KnowledgeRelationId, bool)> {
    let mut conn = pool.get()?;
    let mut tx = conn.transaction()?;
    let (rid, created) = knowledge_graph::add_relation_tx(
        &mut tx,
        src.as_str(),
        dst.as_str(),
        knowledge_graph::RelationAssertion {
            relation_type,
            evidence,
            source,
            confidence,
            valid_from: None,
            valid_to: None,
        },
    )?;
    if created && relation_type == RelationType::Contradicts {
        // D5 硬性：命中 CONTRADICTS 即回退候选进审核（from 态先取后改，日志可追溯）。
        let from_status: String = tx
            .query_one(
                "SELECT review_status FROM knowledge_cards WHERE knowledge_id = $1 FOR UPDATE",
                &[&dst.as_str()],
            )?
            .get(0);
        tx.execute(
            "UPDATE knowledge_cards
             SET quality_flags = (SELECT array_agg(DISTINCT f) FROM unnest(quality_flags || ARRAY['CONTRADICTED']) AS f),
                 review_status = CASE WHEN review_status = 'APPROVED' THEN 'CANDIDATE' ELSE review_status END,
                 updated_at = now()
             WHERE knowledge_id = $1",
            &[&dst.as_str()],
        )?;
        tx.execute(
            "INSERT INTO knowledge_review_log (knowledge_id, from_status, to_status, decision, reason, reviewer)
             VALUES ($1,$2,'CANDIDATE','contradicted',$3,'deducer')",
            &[
                &dst.as_str(),
                &from_status,
                &format!("CONTRADICTS by {}", src.as_str()),
            ],
        )?;
    }
    tx.commit()?;
    Ok((rid, created))
}

/// 卡片摘要视图。
#[derive(Debug, serde::Serialize)]
pub struct CardSummary {
    pub knowledge_id: String,
    pub knowledge_type: String,
    pub title: String,
    pub review_status: String,
    pub verification_status: String,
    pub quality_score: Option<f32>,
    pub quality_flags: Vec<String>,
    pub evidence_level: Option<String>,
    pub source_trust: String,
    pub normalized_hash: Option<String>,
    pub created_at: String,
}

/// 按审核态列卡（workspace 前置谓词在 SQL 内，13 号冻结物第五节口径）。
pub fn list_by_review(
    pool: &PgPool,
    workspace_id: &str,
    status: Option<ReviewStatus>,
) -> IntelResult<Vec<CardSummary>> {
    let mut conn = pool.get()?;
    let rows = match status {
        Some(s) => conn.query(
            "SELECT knowledge_id, knowledge_type, title, review_status, verification_status,
                    quality_score, quality_flags, evidence_level, source_trust, normalized_hash, created_at
             FROM knowledge_cards WHERE workspace_id = $1 AND review_status = $2
             ORDER BY created_at DESC",
            &[&workspace_id, &s.as_str()],
        )?,
        None => conn.query(
            "SELECT knowledge_id, knowledge_type, title, review_status, verification_status,
                    quality_score, quality_flags, evidence_level, source_trust, normalized_hash, created_at
             FROM knowledge_cards WHERE workspace_id = $1
             ORDER BY created_at DESC",
            &[&workspace_id],
        )?,
    };
    Ok(rows
        .iter()
        .map(|r| {
            let ts: std::time::SystemTime = r.get(10);
            CardSummary {
                knowledge_id: r.get(0),
                knowledge_type: r.get(1),
                title: r.get(2),
                review_status: r.get(3),
                verification_status: r.get(4),
                quality_score: r.get(5),
                quality_flags: r.get(6),
                evidence_level: r.get(7),
                source_trust: r.get(8),
                normalized_hash: r.get(9),
                created_at: crate::document_repo::timestamp_to_string(ts),
            }
        })
        .collect())
}

/// 卡片详情（含关系与文档关联）。
#[derive(Debug, serde::Serialize)]
pub struct CardDetail {
    #[serde(flatten)]
    pub summary: CardSummary,
    pub summary_text: String,
    pub content: String,
    pub structured_content: Option<Value>,
    pub confidence: f32,
    pub ai_derived: bool,
    pub documents: Vec<String>,
    pub relations: Vec<Value>,
    pub review_log: Vec<Value>,
}

/// 取卡片详情。
pub fn get_card(
    pool: &PgPool,
    workspace_id: &str,
    card: &KnowledgeCardId,
) -> IntelResult<CardDetail> {
    if workspace_id.trim().is_empty() {
        return Err(IntelError::Invalid("workspace_id must be non-empty".into()));
    }
    let mut conn = pool.get()?;
    let row = conn
        .query_opt(
            "SELECT knowledge_id, knowledge_type, title, summary, content, structured_content,
                    confidence, verification_status, review_status, quality_score, quality_flags,
                    evidence_level, source_trust, ai_derived, normalized_hash, created_at
             FROM knowledge_cards WHERE knowledge_id = $1 AND workspace_id = $2",
            &[&card.as_str(), &workspace_id],
        )?
        .ok_or_else(|| IntelError::Invalid(format!("card {} not found", card.as_str())))?;
    let docs = conn.query(
        "SELECT document_id FROM document_cards WHERE knowledge_id = $1",
        &[&card.as_str()],
    )?;
    let rels = conn.query(
        "SELECT r.relation_id, r.src_id, r.dst_id, r.relation_type, r.relation_source,
                r.confidence, r.review_status, r.valid_from::text, r.valid_to::text,
                src.entity_type, dst.entity_type,
                COALESCE(
                    jsonb_agg(jsonb_build_object(
                        'evidence_entity_ref_id', re.evidence_entity_ref_id,
                        'source_ref_id', s.source_ref_id,
                        'source_system', s.source_system,
                        'source_entity_id', s.source_entity_id,
                        'source_version', s.source_version,
                        'source_uri', s.canonical_uri,
                        'source_commit', s.source_commit,
                        'content_sha256', s.content_sha256,
                        'source_review_status', a.review_status,
                        'source_trust_class', a.trust_class,
                        'license_expression', a.license_expression,
                        'license_status', a.license_status,
                        'role', re.evidence_role,
                        'observed_at', s.observed_at
                    ) ORDER BY s.observed_at)
                    FILTER (WHERE re.relation_id IS NOT NULL),
                    '[]'::jsonb
                ) AS evidence_refs
         FROM knowledge_relations r
         JOIN knowledge_entity_refs src ON src.entity_ref_id=r.src_id
         JOIN knowledge_entity_refs dst ON dst.entity_ref_id=r.dst_id
         LEFT JOIN knowledge_relation_evidence re ON re.relation_id=r.relation_id
         LEFT JOIN knowledge_entity_sources s ON s.source_ref_id=re.evidence_source_ref_id
         LEFT JOIN knowledge_entity_source_assessments a ON a.source_ref_id=s.source_ref_id
         WHERE r.src_id=$1 OR r.dst_id=$1
         GROUP BY r.relation_id, src.entity_type, dst.entity_type",
        &[&card.as_str()],
    )?;
    let log = conn.query(
        "SELECT from_status, to_status, decision, reason, reviewer, created_at
         FROM knowledge_review_log WHERE knowledge_id = $1 ORDER BY created_at",
        &[&card.as_str()],
    )?;
    let ts: std::time::SystemTime = row.get(15);
    let summary = CardSummary {
        knowledge_id: row.get(0),
        knowledge_type: row.get(1),
        title: row.get(2),
        review_status: row.get(8),
        verification_status: row.get(7),
        quality_score: row.get(9),
        quality_flags: row.get(10),
        evidence_level: row.get(11),
        source_trust: row.get(12),
        normalized_hash: row.get(14),
        created_at: crate::document_repo::timestamp_to_string(ts),
    };
    Ok(CardDetail {
        documents: docs.iter().map(|r| r.get(0)).collect(),
        relations: rels
            .iter()
            .map(|r| {
                serde_json::json!({
                    "relation_id": r.get::<_, String>(0),
                    "src_id": r.get::<_, String>(1),
                    "dst_id": r.get::<_, String>(2),
                    "relation_type": r.get::<_, String>(3),
                    "relation_source": r.get::<_, String>(4),
                    "confidence": r.get::<_, Option<f32>>(5),
                    "review_status": r.get::<_, String>(6),
                    "valid_from": r.get::<_, Option<String>>(7),
                    "valid_to": r.get::<_, Option<String>>(8),
                    "src_entity_type": r.get::<_, String>(9),
                    "dst_entity_type": r.get::<_, String>(10),
                    "evidence_refs": r.get::<_, Value>(11),
                })
            })
            .collect(),
        review_log: log
            .iter()
            .map(|r| {
                let c: std::time::SystemTime = r.get(5);
                serde_json::json!({
                    "from_status": r.get::<_, String>(0),
                    "to_status": r.get::<_, String>(1),
                    "decision": r.get::<_, String>(2),
                    "reason": r.get::<_, String>(3),
                    "reviewer": r.get::<_, String>(4),
                    "created_at": crate::document_repo::timestamp_to_string(c),
                })
            })
            .collect(),
        summary_text: row.get(3),
        content: row.get(4),
        structured_content: row.get(5),
        confidence: row.get(6),
        ai_derived: row.get(13),
        summary,
    })
}

/// 审核决定（append-only 日志 + 状态迁移；转移矩阵 fail-closed）。
pub fn decide(
    pool: &PgPool,
    card: &KnowledgeCardId,
    to: ReviewStatus,
    reason: &str,
    reviewer: &str,
) -> IntelResult<()> {
    let mut conn = pool.get()?;
    let mut tx = conn.transaction()?;
    decide_tx(&mut tx, card, to, reason, reviewer)?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn decide_tx(
    tx: &mut postgres::Transaction<'_>,
    card: &KnowledgeCardId,
    to: ReviewStatus,
    reason: &str,
    reviewer: &str,
) -> IntelResult<()> {
    let row = tx.query_one(
        "SELECT review_status, quality_score, quality_flags FROM knowledge_cards WHERE knowledge_id = $1 FOR UPDATE",
        &[&card.as_str()],
    )?;
    let (from, score, flags): (String, Option<f32>, Vec<String>) =
        (row.get(0), row.get(1), row.get(2));
    let flags = check_flags(&flags)?;
    let hard_hit = flags.iter().any(|f| f.is_hard_block());
    if to == ReviewStatus::Approved {
        if hard_hit {
            return Err(IntelError::Invalid(format!(
                "approve blocked: hard risk flag present ({:?}); quarantine or remediate first (13-SECURITY 第三节)",
                flags
                    .iter()
                    .filter(|f| f.is_hard_block())
                    .map(|f| f.as_str())
                    .collect::<Vec<_>>()
            )));
        }
        if let Some(s) = score {
            if s < LOW_QUALITY_FLOOR {
                return Err(IntelError::Invalid(format!(
                    "approve blocked: quality score {s} below floor {LOW_QUALITY_FLOOR} (低质量不进正式上下文)"
                )));
            }
        } else {
            return Err(IntelError::Invalid(
                "approve blocked: quality score not computed yet (rp-kc score first)".to_string(),
            ));
        }
    }
    let from_parsed = ReviewStatus::parse(&from).map_err(IntelError::from)?;
    let allowed = matches!(
        (from_parsed, to),
        (_, ReviewStatus::Quarantined)
            | (_, ReviewStatus::Rejected)
            | (ReviewStatus::Discovered, ReviewStatus::Parsed)
            | (ReviewStatus::Parsed, ReviewStatus::Candidate)
            | (ReviewStatus::Discovered, ReviewStatus::Candidate)
            | (ReviewStatus::Candidate, ReviewStatus::Approved)
            | (ReviewStatus::Parsed, ReviewStatus::Approved)
            | (ReviewStatus::Discovered, ReviewStatus::Approved)
            | (ReviewStatus::Quarantined, ReviewStatus::Approved)
            | (ReviewStatus::Approved, ReviewStatus::Candidate)
            | (ReviewStatus::Quarantined, ReviewStatus::Candidate)
            | (ReviewStatus::Approved, ReviewStatus::Deprecated)
            | (ReviewStatus::Candidate, ReviewStatus::Deprecated)
            | (_, ReviewStatus::Parsed)
    );
    if !allowed || from == to.as_str() {
        return Err(IntelError::Invalid(format!(
            "review transition {from} -> {} not allowed",
            to.as_str()
        )));
    }
    tx.execute(
        "UPDATE knowledge_cards SET review_status = $2, updated_at = now() WHERE knowledge_id = $1",
        &[&card.as_str(), &to.as_str()],
    )?;
    tx.execute(
        "INSERT INTO knowledge_review_log (knowledge_id, from_status, to_status, decision, reason, reviewer)
         VALUES ($1,$2,$3,$4,$5,$6)",
        &[
            &card.as_str(),
            &from,
            &to.as_str(),
            &to.as_str().to_lowercase(),
            &reason,
            &reviewer,
        ],
    )?;
    Ok(())
}

/// 来源可靠性与可验证性子面（启发式，依据 = source_trust 词表 + K 分级 +
/// 验证状态；映射表在本函数内，可追溯）。
fn heuristic_inputs(
    source_trust: &str,
    evidence: Option<&str>,
    verification: &str,
    summary: &str,
    structured: Option<&Value>,
    doc_count: i64,
    age_days: i64,
) -> QualityInputs {
    let trust = match SourceTrust::parse(source_trust)
        .ok()
        .unwrap_or(SourceTrust::ExternalImport)
    {
        SourceTrust::Manual => 0.8,
        SourceTrust::RtisSnapshot => 0.9,
        SourceTrust::ExternalImport => 0.5,
        SourceTrust::AgentDerived => 0.35,
    };
    let k = EvidenceLevel::parse(evidence.unwrap_or("K0"))
        .ok()
        .unwrap_or(EvidenceLevel::K0);
    let source_reliability: f32 = (trust
        + match k {
            EvidenceLevel::K4 => 0.05_f32,
            EvidenceLevel::K3 => 0.05_f32,
            _ => 0.0_f32,
        })
    .clamp(0.0, 1.0);
    let c_struct: f32 = if structured.is_some() { 0.3 } else { 0.0 };
    let c_summary: f32 = if summary.trim().is_empty() { 0.0 } else { 0.3 };
    let completeness: f32 = (0.4 + c_struct + c_summary).clamp(0.0, 1.0);
    let verifiability = if verification == VerificationStatus::Verified.as_str() {
        1.0
    } else {
        match k {
            EvidenceLevel::K4 | EvidenceLevel::K3 | EvidenceLevel::K2 => 0.7,
            EvidenceLevel::K1 | EvidenceLevel::K0 => 0.4,
        }
    };
    let timeliness: f32 = if age_days <= 30 {
        1.0
    } else {
        (1.0 - 0.6 * ((age_days - 30) as f32 / 700.0)).clamp(0.4, 1.0)
    };
    let independence = (0.4 + 0.2 * doc_count.clamp(0, 3) as f32).clamp(0.0, 1.0);
    let accuracy = if verification == VerificationStatus::Verified.as_str() {
        1.0
    } else {
        0.5
    };
    QualityInputs {
        source_reliability,
        completeness,
        verifiability,
        timeliness,
        independence,
        accuracy,
    }
}

/// 计算并回填质量分（六权重 R2 5.3 缺省；输入面见 heuristic_inputs，可追溯）。
pub fn score_card(
    pool: &PgPool,
    card: &KnowledgeCardId,
    weights: &QualityWeights,
) -> IntelResult<f32> {
    weights.validate().map_err(IntelError::from)?;
    let mut conn = pool.get()?;
    let row = conn
        .query_opt(
            "SELECT source_trust, evidence_level, verification_status, summary, structured_content, updated_at,
                    (SELECT COUNT(DISTINCT document_id) FROM document_cards WHERE knowledge_id = $1)
             FROM knowledge_cards WHERE knowledge_id = $1",
            &[&card.as_str()],
        )?
        .ok_or_else(|| IntelError::Invalid(format!("card {} not found", card.as_str())))?;
    let updated: std::time::SystemTime = row.get(5);
    let age_days = updated
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86400)
        .unwrap_or(0);
    let now_days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86400)
        .unwrap_or(0);
    let age = (now_days - age_days) as i64;
    let inputs = heuristic_inputs(
        &row.get::<_, String>(0),
        row.get::<_, Option<String>>(1).as_deref(),
        &row.get::<_, String>(2),
        &row.get::<_, String>(3),
        row.get::<_, Option<Value>>(4).as_ref(),
        row.get::<_, i64>(6),
        age,
    );
    let score = quality_score(weights, &inputs);
    conn.execute(
        "UPDATE knowledge_cards SET quality_score = $2, updated_at = now() WHERE knowledge_id = $1",
        &[&card.as_str(), &score],
    )?;
    Ok(score)
}

/// D2 去重扫描（规范化哈希一致的卡片间建 SAME_CONTENT 候选边；不自动合并，
/// R2 5.2）。返回新建关系数。source = "card_repo.dedup-scan:0.1.0"。
pub fn dedup_scan_same_content(pool: &PgPool, workspace_id: &str) -> IntelResult<usize> {
    let mut conn = pool.get()?;
    let rows = conn.query(
        "SELECT knowledge_id, normalized_hash FROM knowledge_cards
         WHERE workspace_id = $1 AND normalized_hash IS NOT NULL
         ORDER BY created_at",
        &[&workspace_id],
    )?;
    let mut groups: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    for r in rows {
        let hash: String = r.get(1);
        groups.entry(hash).or_default().push(r.get(0));
    }
    let mut created = 0usize;
    for (_hash, mut ids) in groups {
        if ids.len() < 2 {
            continue;
        }
        ids.sort();
        let first = ids[0].clone();
        for other in ids.iter().skip(1) {
            let src = KnowledgeCardId::try_new(first.clone()).map_err(IntelError::from)?;
            let dst = KnowledgeCardId::try_new(other.clone()).map_err(IntelError::from)?;
            let n = add_relation(
                pool,
                &src,
                &dst,
                RelationType::SameContent,
                Some(&serde_json::json!({"rule": "D2 normalized_hash equal"})),
                "card_repo.dedup-scan:0.1.0",
                0.95,
            )?;
            if n.1 {
                created += 1;
            }
        }
    }
    Ok(created)
}

// ===== v2 typed workspace-scoped store surface（HANDOVER §5.1） =====
//
// 分工（F2 唯一写入方矩阵）：`knowledge_cards` / `knowledge_review_log` 的
// INSERT/UPDATE/DELETE 只允许出现在本文件；v2 契约的合并与校验（merged-record
// validation）在 knowledge-orchestrator 的薄 adapter 里做，通过这里的
// lock / save / log 三段式事务原语落地。这样 intel-db 不反向依赖
// knowledge-contracts（dependency-baseline 无该边）。

/// v2 卡片行视图（workspace 作用域；时间戳已转 RFC3339）。
#[derive(Debug, Clone)]
pub struct CardV2Row {
    pub knowledge_id: String,
    pub workspace_id: String,
    pub knowledge_type: String,
    pub title: String,
    pub summary: String,
    pub content: String,
    pub structured_content: Option<Value>,
    pub confidence: f32,
    pub quality_score: Option<f32>,
    pub verification_status: String,
    pub review_status: String,
    pub evidence_level: Option<String>,
    pub source_trust: String,
    pub ai_derived: bool,
    pub quality_flags: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// v1 与 v2 共用的列清单（顺序与 [`map_card_v2_row`] 一致）。
const CARD_V2_COLUMNS: &str = "knowledge_id, workspace_id, knowledge_type, title, summary, \
     content, structured_content, confidence, quality_score, verification_status, \
     review_status, evidence_level, source_trust, ai_derived, quality_flags, \
     created_at, updated_at";

fn map_card_v2_row(row: &postgres::Row) -> CardV2Row {
    let created: std::time::SystemTime = row.get(15);
    let updated: std::time::SystemTime = row.get(16);
    CardV2Row {
        knowledge_id: row.get(0),
        workspace_id: row.get(1),
        knowledge_type: row.get(2),
        title: row.get(3),
        summary: row.get(4),
        content: row.get(5),
        structured_content: row.get(6),
        confidence: row.get(7),
        quality_score: row.get(8),
        verification_status: row.get(9),
        review_status: row.get(10),
        evidence_level: row.get(11),
        source_trust: row.get(12),
        ai_derived: row.get(13),
        quality_flags: row.get(14),
        created_at: crate::document_repo::timestamp_to_string(created),
        updated_at: crate::document_repo::timestamp_to_string(updated),
    }
}

/// v2 列表过滤（词表值由 adapter 从契约枚举转成存储词形后传入）。
#[derive(Debug, Clone, Default)]
pub struct CardV2Filter {
    pub knowledge_type: Option<String>,
    pub review_status: Option<String>,
    pub verified_only: bool,
    pub ai_derived_only: bool,
}

/// 按 (id, workspace) 读取；作用域不匹配按不存在处理（不泄露跨租户存在性）。
pub fn get_card_v2(
    pool: &PgPool,
    workspace_id: &str,
    card: &KnowledgeCardId,
) -> IntelResult<Option<CardV2Row>> {
    let mut conn = pool.get()?;
    let sql = format!(
        "SELECT {CARD_V2_COLUMNS} FROM knowledge_cards WHERE knowledge_id = $1 AND workspace_id = $2"
    );
    let row = conn.query_opt(&sql, &[&card.as_str(), &workspace_id])?;
    Ok(row.as_ref().map(map_card_v2_row))
}

/// 事务内加行锁读取（读-合并-校验-写 的读一半；FOR UPDATE 阻断并发丢更新）。
pub fn lock_card_v2_tx(
    tx: &mut postgres::Transaction<'_>,
    workspace_id: &str,
    card: &KnowledgeCardId,
) -> IntelResult<Option<CardV2Row>> {
    let sql = format!(
        "SELECT {CARD_V2_COLUMNS} FROM knowledge_cards \
         WHERE knowledge_id = $1 AND workspace_id = $2 FOR UPDATE"
    );
    let row = tx.query_opt(&sql, &[&card.as_str(), &workspace_id])?;
    Ok(row.as_ref().map(map_card_v2_row))
}

/// 写回合并后的记录（可变列全量覆盖；normalized_hash 随 content 重算）。
/// 返回库里 `updated_at` 转换后的 RFC3339 字符串。
pub fn save_card_v2_tx(tx: &mut postgres::Transaction<'_>, row: &CardV2Row) -> IntelResult<String> {
    let norm = normalized_hash(&row.content);
    let updated = tx.query_one(
        "UPDATE knowledge_cards
            SET title = $3, summary = $4, content = $5, structured_content = $6,
                confidence = $7, verification_status = $8, evidence_level = $9,
                source_trust = $10, ai_derived = $11, quality_flags = $12,
                normalized_hash = $13, updated_at = now()
          WHERE knowledge_id = $1 AND workspace_id = $2
        RETURNING updated_at",
        &[
            &row.knowledge_id,
            &row.workspace_id,
            &row.title,
            &row.summary,
            &row.content,
            &row.structured_content,
            &row.confidence,
            &row.verification_status,
            &row.evidence_level,
            &row.source_trust,
            &row.ai_derived,
            &row.quality_flags,
            &norm,
        ],
    )?;
    let ts: std::time::SystemTime = updated.get(0);
    Ok(crate::document_repo::timestamp_to_string(ts))
}

/// 事务内逻辑废弃：置 DEPRECATED + 追加一条审核日志；已废弃则原样返回
/// （幂等，不重复追加日志；物理删除不在此面，契约明示）。
pub fn deprecate_card_v2_tx(
    tx: &mut postgres::Transaction<'_>,
    workspace_id: &str,
    card: &KnowledgeCardId,
    actor: &str,
    reason: &str,
) -> IntelResult<Option<CardV2Row>> {
    let Some(mut row) = lock_card_v2_tx(tx, workspace_id, card)? else {
        return Ok(None);
    };
    if row.review_status == ReviewStatus::Deprecated.as_str() {
        return Ok(Some(row));
    }
    let from = row.review_status.clone();
    let updated = tx.query_one(
        "UPDATE knowledge_cards SET review_status = $3, updated_at = now()
          WHERE knowledge_id = $1 AND workspace_id = $2
        RETURNING updated_at",
        &[
            &card.as_str(),
            &workspace_id,
            &ReviewStatus::Deprecated.as_str(),
        ],
    )?;
    let ts: std::time::SystemTime = updated.get(0);
    row.review_status = ReviewStatus::Deprecated.as_str().to_string();
    row.updated_at = crate::document_repo::timestamp_to_string(ts);
    tx.execute(
        "INSERT INTO knowledge_review_log (knowledge_id, from_status, to_status, decision, reason, reviewer)
         VALUES ($1,$2,$3,'deprecated',$4,$5)",
        &[&card.as_str(), &from, &row.review_status, &reason, &actor],
    )?;
    Ok(Some(row))
}

/// v2 列表：确定性排序 `(created_at, knowledge_id)` + 有界分页。
/// 返回 `(行, 是否还有下一页)`；默认排除 DEPRECATED（显式要废弃态才包含）。
pub fn list_cards_v2(
    pool: &PgPool,
    workspace_id: &str,
    filter: &CardV2Filter,
    offset: i64,
    limit: i64,
) -> IntelResult<(Vec<CardV2Row>, bool)> {
    let include_deprecated =
        filter.review_status.as_deref() == Some(ReviewStatus::Deprecated.as_str());
    let sql = format!(
        "SELECT {CARD_V2_COLUMNS} FROM knowledge_cards
          WHERE workspace_id = $1
            AND ($2::text IS NULL OR knowledge_type = $2)
            AND ($3::text IS NULL OR review_status = $3)
            AND (NOT $4::boolean OR verification_status = 'VERIFIED')
            AND (NOT $5::boolean OR ai_derived)
            AND ($6::boolean OR review_status <> 'DEPRECATED')
          ORDER BY created_at, knowledge_id
          LIMIT $7 OFFSET $8"
    );
    let mut conn = pool.get()?;
    let rows = conn.query(
        &sql,
        &[
            &workspace_id,
            &filter.knowledge_type,
            &filter.review_status,
            &filter.verified_only,
            &filter.ai_derived_only,
            &include_deprecated,
            &(limit + 1),
            &offset,
        ],
    )?;
    let has_more = rows.len() as i64 > limit;
    let items = rows
        .iter()
        .take(limit as usize)
        .map(map_card_v2_row)
        .collect();
    Ok((items, has_more))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_rules() {
        // CRLF 统一 + 行尾空白 + 全角空格 + 三连空行折叠 + 首尾空行剪除。
        let raw = "第一行  \r\n\u{3000}第二行\r\n\n\n\n第三行";
        let n = normalize_text(raw);
        assert_eq!(n, "第一行\n第二行\n\n第三行");
        // 代码缩进保留（行首不剥离：代码语义不破坏，R2 5.2 保留代码）。
        let code = "def f():\n    return 1";
        assert_eq!(normalize_text(code), "def f():\n    return 1");
        // 尾空行与首空行剪除。
        assert_eq!(normalize_text("\n\n内容\n\n\n"), "内容");
    }

    #[test]
    fn normalized_hash_stable_and_distinct() {
        let a = normalized_hash("同一段内容\n");
        let b = normalized_hash("同一段内容");
        assert_eq!(a, b, "尾随换行不影响规范化哈希");
        let c = normalized_hash("不同内容");
        assert_ne!(a, c);
        assert_eq!(a.len(), 64);
    }

    #[test]
    fn score_floor_gate_values() {
        // LOW_QUALITY_FLOOR 常量 (0,1) 开区间为编译期事实（const assert 口径，
        // clippy assertions_on_constants -D warnings）。
        const { assert!(LOW_QUALITY_FLOOR > 0.0 && LOW_QUALITY_FLOOR < 1.0) }
        let w = QualityWeights::default();
        let weak = QualityInputs {
            source_reliability: 0.3,
            completeness: 0.3,
            verifiability: 0.3,
            timeliness: 0.3,
            independence: 0.3,
            accuracy: 0.3,
        };
        assert!(
            quality_score(&w, &weak) < LOW_QUALITY_FLOOR,
            "弱输入必须低于地板"
        );
    }
}
