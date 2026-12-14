//! RTIS 工具箱（原 `integrations/rtis` 下 Python 的 Rust 等价实现）。
//!
//! 逐文件对应关系：
//!
//! | 原 Python | 本 crate |
//! |---|---|
//! | `eri_adapter.py` | [`eri`] + `rtis-eri` |
//! | `shadow_compare.py` | `shadow` + `rtis-shadow` |
//! | `rt.py` | `poc` / `skills` / `mcp` + `rt` |
//! | `rtis.py` | `task` + `rtis-task` |
//! | `curation/*.py` | `curation` + `rtis-curate` |
//!
//! 移植纪律（与 `kmeta_sync.py` → `kmeta.rs` 同法）：每搬一个单元，先用 Python 版
//! 产出行为样本做 oracle，再逐字段比对，零差异后才删 `.py`。检索与知识层
//! 归一化不在这里重复实现，直接用 [`rtis_search`]。

pub mod curation;
pub mod eri;
pub mod export;
pub mod mcp;
pub mod paths;
pub mod poc;
pub mod poc_curate;
pub mod proc;
pub mod shadow;
pub mod skill;
pub mod task;

pub use eri::{bridge_gate, derive_keywords, review_from_resolve, REVIEW_FIELDS};
pub use export::{export_index, export_index_to_path, EXPORT_FIELDS, EXPORT_SCHEMA_VERSION};
pub use paths::{kb_path, kit_home};
pub use poc::{add_poc, get_poc, kb_stats, search_pocs, update_poc, use_poc, SearchQuery};
pub use poc_curate::{add_negative, delete_poc, find_similar, merge_pocs, NegativeInput};
