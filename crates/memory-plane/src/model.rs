//! 记忆平面的公开数据模型与 `MemorySource` 端口。

use crate::error::MemoryError;
use crate::workspace::WorkspaceId;
use serde::Serialize;
use sha2::{Digest, Sha256};

/// 记忆层级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum MemoryTier {
    /// 常驻运行时记忆（每轮注入、硬上限）。
    Resident,
    /// 项目文档（先检索后读，正文按需 load）。
    Document,
    /// 长期记忆空间（SQLite 支撑、按需 recall）。
    Space,
}

impl MemoryTier {
    /// 稳定字符串标识（回执 / 日志用）。
    pub fn as_str(self) -> &'static str {
        match self {
            MemoryTier::Resident => "resident",
            MemoryTier::Document => "document",
            MemoryTier::Space => "space",
        }
    }
}

/// 条目重要性（recall 的第一排序键）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize)]
pub enum Importance {
    /// 低。
    Low,
    /// 常规（默认）。
    #[default]
    Normal,
    /// 高。
    High,
    /// 关键。
    Critical,
}

impl Importance {
    /// 稳定字符串标识（与 `memory_entry.importance` 的 CHECK 取值一致）。
    pub fn as_str(self) -> &'static str {
        match self {
            Importance::Low => "low",
            Importance::Normal => "normal",
            Importance::High => "high",
            Importance::Critical => "critical",
        }
    }

    /// 排序权重（越大越靠前）。
    pub fn rank(self) -> u8 {
        match self {
            Importance::Low => 0,
            Importance::Normal => 1,
            Importance::High => 2,
            Importance::Critical => 3,
        }
    }

    /// 从数据库文本解析；未知取值回落为 [`Importance::Normal`]。
    pub fn parse(raw: &str) -> Self {
        match raw {
            "low" => Importance::Low,
            "high" => Importance::High,
            "critical" => Importance::Critical,
            _ => Importance::Normal,
        }
    }
}

/// 确定性 token 估算：1 字符计 1 token（中文近似、英文偏保守的上界）。
///
/// P1 不引入 tokenizer 依赖；该口径只用于预算截断，不用于计费。
pub fn estimate_tokens(text: &str) -> u64 {
    text.chars().count() as u64
}

/// recall 查询。
#[derive(Debug, Clone)]
pub struct MemoryQuery {
    /// 全文关键词（空串表示不过滤）。
    pub text: String,
    /// 可选 subject 精确过滤。
    pub subject: Option<String>,
    /// 命中条数上限。
    pub limit: usize,
}

impl MemoryQuery {
    /// 以关键词构造（limit 默认 32）。
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            subject: None,
            limit: 32,
        }
    }

    /// 追加 subject 精确过滤。
    pub fn with_subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }

    /// 调整命中条数上限。
    pub fn with_limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }
}

/// 记忆引用（recall → load 的句柄）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryRef {
    /// 产出该引用的 source id。
    pub source_id: String,
    /// source 内部的稳定 id（entry_id / doc_id …）。
    pub ref_id: String,
    /// 所属层级。
    pub tier: MemoryTier,
}

/// recall 命中（摘要，不含正文）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryHit {
    /// 引用句柄。
    pub reference: MemoryRef,
    /// 条目主题。
    pub subject: String,
    /// 摘要（Documents 只给标题；Space 给截断后的正文片段）。
    pub summary: String,
    /// 重要性。
    pub importance: Importance,
}

/// load 返回的正文。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryBody {
    /// 引用句柄。
    pub reference: MemoryRef,
    /// 条目主题。
    pub subject: String,
    /// 正文。
    pub body: String,
    /// 分类。
    pub category: String,
    /// 重要性。
    pub importance: Importance,
}

/// 写入候选。
#[derive(Debug, Clone)]
pub struct MemoryCandidate {
    /// 主题（去重口径：同 subject 才知道是「同一件事」）。
    pub subject: String,
    /// 正文（幂等口径：正文 sha256）。
    pub body: String,
    /// 分类。
    pub category: String,
    /// 重要性。
    pub importance: Importance,
    /// 实体列表（落 `entities_json`）。
    pub entities: Vec<String>,
}

impl MemoryCandidate {
    /// 以 subject + body 构造，category 默认 `note`、importance 默认 Normal。
    pub fn new(subject: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            subject: subject.into(),
            body: body.into(),
            category: "note".to_string(),
            importance: Importance::Normal,
            entities: Vec::new(),
        }
    }
}

/// 写入回执。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WriteReceipt {
    /// 命中的记忆空间（Runtime / Documents 用 source id）。
    pub space_id: String,
    /// 条目 id。
    pub entry_id: String,
    /// 本次命中的 revision id（幂等写入返回既有最后一条；无 revision 时为 0）。
    pub revision_id: i64,
    /// 同内容重复写入时为 `true`：不新增行、不新增 revision。
    pub deduped: bool,
}

/// 条目版本（只追加）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryRevision {
    /// revision 行号。
    pub revision_id: i64,
    /// 所属条目。
    pub entry_id: String,
    /// 该版本正文。
    pub body: String,
    /// 写入时间（unix epoch 毫秒的十进制文本）。
    pub created_at: String,
}

/// recall 结果页。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecallOutcome {
    /// 命中（已按 importance 排序）。
    pub hits: Vec<MemoryHit>,
    /// 是否因预算 / 硬上限 / limit 发生截断。
    pub truncated: bool,
    /// 本次命中占用的估算 token。
    pub est_tokens: u64,
}

impl RecallOutcome {
    /// 空结果。
    pub fn empty() -> Self {
        Self {
            hits: Vec::new(),
            truncated: false,
            est_tokens: 0,
        }
    }
}

/// 记忆空间绑定（空间与消费方的关联）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpaceBinding {
    /// 绑定 id。
    pub binding_id: String,
    /// 空间 id。
    pub space_id: String,
    /// 消费方类型（task / agent / manifest …）。
    pub kind: String,
    /// 消费方 id。
    pub target: String,
    /// 创建时间。
    pub created_at: String,
}

/// 记忆源端口：Source 拥有数据，Strategy（P2）决定参与方式。
pub trait MemorySource: Send + Sync {
    /// source 稳定标识（`runtime` / `documents` / `space:<id>`）。
    fn id(&self) -> &str;

    /// 所属层级。
    fn tier(&self) -> MemoryTier;

    /// 检索：只返回摘要与引用；`budget_tokens` 是本次可用的 token 预算。
    fn recall(
        &self,
        ws: &WorkspaceId,
        query: &MemoryQuery,
        budget_tokens: u64,
    ) -> Result<RecallOutcome, MemoryError>;

    /// 读取正文：引用必须属于同一 workspace，否则 `NotFound`。
    fn load(&self, ws: &WorkspaceId, reference: &MemoryRef) -> Result<MemoryBody, MemoryError>;

    /// 写入：同内容（sha256 相同）返回 `deduped: true` 且不新增行。
    fn write(
        &self,
        ws: &WorkspaceId,
        candidate: MemoryCandidate,
    ) -> Result<WriteReceipt, MemoryError>;

    /// 版本历史（只追加）。`id` 为条目 id；[`SpaceSource`](crate::SpaceSource) 额外接受
    /// 空间 id 以返回该空间的全量历史。
    fn revisions(&self, ws: &WorkspaceId, id: &str) -> Result<Vec<MemoryRevision>, MemoryError>;
}

/// 内容 sha256（小写 hex），幂等键。
pub(crate) fn content_sha256_hex(body: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(body.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// 由输入派生稳定短 id（非加密用途，仅作主键）。
pub(crate) fn derived_id(prefix: &str, seed: &str) -> String {
    let digest = content_sha256_hex(seed);
    format!("{prefix}-{}", &digest[..24])
}

/// 当前时间的十进制毫秒文本（不引入时间库）。
pub(crate) fn now_millis_text() -> String {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    millis.to_string()
}
