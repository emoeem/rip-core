//! workspace 标识。
//!
//! 与 `context-broker` 的同名类型语义一致（去首尾空白后非空、≤128 字节），
//! 但**故意**各定义一份：`memory-plane` 不依赖 `context-broker`，避免两个 crate
//! 互相引用形成循环，也避免把上下文装配的错误类型拖进记忆层。

use crate::error::MemoryError;
use std::fmt;

/// 记忆平面的 workspace 标识（非空 newtype）。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WorkspaceId(String);

impl WorkspaceId {
    /// 允许的最大长度（与 `context-broker` / `plugin-runtime` 的取值口径一致）。
    pub const MAX_LEN: usize = 128;

    /// 构造并校验：去首尾空白后不得为空，且不超过 [`WorkspaceId::MAX_LEN`] 字节。
    pub fn new(raw: &str) -> Result<Self, MemoryError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(MemoryError::Workspace {
                reason: "workspace id 不能为空或纯空白".to_string(),
            });
        }
        if trimmed.len() > Self::MAX_LEN {
            return Err(MemoryError::Workspace {
                reason: format!("workspace id 超过 {} 字节", Self::MAX_LEN),
            });
        }
        Ok(Self(trimmed.to_string()))
    }

    /// 借用内部字符串（写库 / 过滤参数）。
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 判断某行归属是否属于本 workspace（精确相等，不做通配）。
    pub fn owns(&self, row_workspace: &str) -> bool {
        self.0 == row_workspace
    }
}

impl fmt::Display for WorkspaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
