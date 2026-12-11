//! 灰度发布闸门（E10 R11）：把「切流量的那一刻该不该切」变成一个纯函数。
//!
//! 矩阵 R11 的缺口是「灰度/分批发布与回滚演练」。真正难的不是 shell 那几行
//! `systemctl start`，而是**判据**：新旧两侧同时探活之后，一共四种局面，
//! 每种该做什么、以及"不确定时偏向哪边"。这部分放在这里做成可穷举测试的决策表，
//! 编排（起停 systemd 实例、改反代 upstream）留在 `docs/operations/ROLLOUT-DRILL.md`。
//!
//! 设计纪律：
//!   * **不确定偏向旧版**。新版不健康就回退，绝不在"两边都不健康"时继续前进。
//!   * 探活只看「有没有人应答 + 状态码类别」，不解析业务 JSON——闸门的判据必须
//!     比被测物简单，否则闸门自己会成为新的故障点。
//!   * 结果必须落一条记录（JSON），不然"演练过"这句话事后无法复核。

#![forbid(unsafe_code)]

pub mod canary;
pub mod decision;
pub mod probe;

pub use canary::{bucket, side_for, Plan, PlanError, Side};
pub use decision::{decide, Action, Verdict};
pub use probe::{http_probe, ProbeOutcome};
