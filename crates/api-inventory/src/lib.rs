//! RIP 公共 API 面工具（C3：E8.1 inventory + E8.2 baseline，Rust 化）。
//!
//! 两个能力：
//! - [`inventory`]：逐 crate 的 public item / feature / 运行时依赖 / MSRV / stability 清单
//!   （`docs/api/API-INVENTORY.md`、`docs/api/api-inventory.json`）；
//! - [`snapshot`]：把每个 `pub` 声明折成一行做签名基线（`docs/api/public-api-baseline.txt`），
//!   `--check` 比对，删除/改签名 = BREAKING，新增 = ADDITIVE，两者都 exit 1。
//!
//! 两者都是**词法级**工具：读声明行，不解析类型。它们回答「这个 crate 对外
//! 暴露了什么、依赖了什么」，不回答「解析后的确切签名」。基线是绊线，不是
//! rustdoc JSON 的替代品（升级路径仍是装 `cargo-public-api` 在 CI 里 diff）。
//!
//! 兼容口径：输出必须与 `scripts/api_inventory.py` / `scripts/public_api_snapshot.py`
//! 逐字节一致（`tests/parity.rs` 真跑两侧比对）。改动渲染逻辑一定先跑它。

pub mod api_break;
pub mod inventory;
pub mod platform;
pub mod snapshot;
pub mod stability;
pub mod toml_min;

pub use api_break::{
    detect_breaks, detect_breaks_scoped, detect_breaks_with, BreakFinding, BreakKind, BreakScope,
};
pub use inventory::{collect, render_json, render_markdown, render_table, CrateInfo, Inventory};
pub use platform::{Baseline, Drift, Hit, PlatformReport};
pub use snapshot::{build, check, CheckOutcome, DEFAULT_CRATES};
