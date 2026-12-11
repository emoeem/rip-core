//! Workspace 作用域标识（E10 R3：上下文清单的租户边界）。
//!
//! 纪律：
//! - 构造即校验：空串与纯空白不可表达，因此「忘了传 workspace」在类型上
//!   就不可写成 `""` 蒙混过去；
//! - 读取路径 fail-closed：跨 workspace 读 manifest/expand 一律
//!   [`ContextBrokerError::Workspace`]，不是「查不到就当没有」；
//! - `legacy_default()` 只服务迁移前的历史行（`workspace_id = 'default'`），
//!   生产调用面必须用 `assemble_in` / `expand_in` / `manifest_in` 显式传入
//!   真实 workspace。

use std::fmt;

use crate::error::ContextBrokerError;

/// 非空 workspace 标识（最长 [`WorkspaceId::MAX_LEN`] 字节）。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WorkspaceId(String);

impl WorkspaceId {
    /// 允许的最大长度（与 `plugin-runtime` 的 workspace 取值口径一致）。
    pub const MAX_LEN: usize = 128;

    /// 构造并校验（去首尾空白后不得为空、不超长）。
    pub fn new(raw: &str) -> Result<Self, ContextBrokerError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(ContextBrokerError::Workspace {
                reason: "workspace id 不能为空".to_string(),
            });
        }
        if trimmed.len() > Self::MAX_LEN {
            return Err(ContextBrokerError::Workspace {
                reason: format!("workspace id 超过 {} 字节", Self::MAX_LEN),
            });
        }
        Ok(Self(trimmed.to_string()))
    }

    /// 迁移前历史行的归属值（`'default'`）。
    ///
    /// 只用于兼容既有用例与 `assemble()` 旧入口；它**不是**全局可见桶：
    /// 用别的 workspace 去读 `'default'` 行同样会被拒绝。
    pub fn legacy_default() -> Self {
        Self("default".to_string())
    }

    /// 借用内部字符串（写库/过滤参数）。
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_blank_and_trims() {
        assert!(WorkspaceId::new("   ").is_err());
        assert!(WorkspaceId::new("").is_err());
        assert_eq!(WorkspaceId::new("  ws-a  ").unwrap().as_str(), "ws-a");
    }

    #[test]
    fn rejects_overlong() {
        let long = "x".repeat(WorkspaceId::MAX_LEN + 1);
        assert!(WorkspaceId::new(&long).is_err());
    }

    #[test]
    fn comparison_is_exact_not_prefix() {
        let ws = WorkspaceId::new("ws-a").unwrap();
        assert!(ws.owns("ws-a"));
        assert!(!ws.owns("ws-a-2"));
        assert!(!ws.owns("default"));
    }
}
