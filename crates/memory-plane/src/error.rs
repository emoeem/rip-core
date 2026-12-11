//! 记忆平面错误类型。

use std::fmt;

/// 记忆平面错误。
#[derive(Debug)]
pub enum MemoryError {
    /// workspace 构造失败（空 / 纯空白 / 超长）。
    Workspace {
        /// 失败原因。
        reason: String,
    },
    /// 数据库层错误（含迁移 / SQLite）。
    Database(database::DbError),
    /// 引用在给定 workspace 下不存在（跨 workspace 读取同样落到这里）。
    NotFound {
        /// 被查询的引用。
        reference: String,
    },
    /// 输入不合法（空 subject / 序列化失败等）。
    Invalid {
        /// 失败原因。
        reason: String,
    },
}

impl fmt::Display for MemoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MemoryError::Workspace { reason } => write!(f, "invalid workspace id: {reason}"),
            MemoryError::Database(err) => write!(f, "memory database error: {err}"),
            MemoryError::NotFound { reference } => {
                write!(f, "memory reference not found: {reference}")
            }
            MemoryError::Invalid { reason } => write!(f, "invalid memory input: {reason}"),
        }
    }
}

impl std::error::Error for MemoryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            MemoryError::Database(err) => Some(err),
            MemoryError::Workspace { .. }
            | MemoryError::NotFound { .. }
            | MemoryError::Invalid { .. } => None,
        }
    }
}

impl From<database::DbError> for MemoryError {
    fn from(err: database::DbError) -> Self {
        MemoryError::Database(err)
    }
}
