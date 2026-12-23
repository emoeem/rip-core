# ADR-005：仓库许可证采用 Apache-2.0

- 状态：已采纳（2026-12-23）
- 决策者：项目 owner（开源发布批次，提交 `dc8f1e37`）
- 取代：无（此前只有 Phase 6 V-16 的「维持 UNLICENSED、选型移交维护者」挂起项，没有成文许可证决策）

## 背景

Phase 6（V-16）把顶层 LICENSE 选型挂起：仓库公开但未定许可，`Cargo.toml` 用 `UNLICENSED`
（SPDX 保留标识，语义为「未授予任何许可」），README 写「内部专有工程」。仓库此后已公开，
ADR-003 的 C 路径（crates.io 发布）也把「LICENSE 齐备」列为前置条件；「公开且未定许可」
对使用者等于「默认保留所有权利」，不能复用、不能分发。

2026-12-23 用户确认 RIP 自有代码采用 **Apache-2.0**；第三方依赖、素材和数据保留各自
许可证或使用条款，本决策不改变任何第三方授权。

## 决策

1. **RIP 自有代码：Apache-2.0。** 根 `LICENSE` 为 GitHub 标准 Apache-2.0 全文；`NOTICE`
   记录版权（`Copyright 2026 RIP core team`）与第三方条款边界。
2. **机器可读声明**：根 `Cargo.toml` `[workspace.package] license = "Apache-2.0"`；
   37 个 workspace 成员经 `license.workspace = true` 继承，6 个非继承成员或独立包
   （`report-contract` / `retrieval-fusion` / `runner-contracts` / `tool-state-machine` /
   `probe-cargo` / `rust/rip-core-hash`）显式写同一标识。`web/package.json` 同步
   `license: "Apache-2.0"`。
3. **A3 门禁口径不变**：`rp-api inventory --require-license` 继续检查各包许可字段非空；
   `cargo deny check licenses` 的 allow 清单只约束第三方依赖树，自有 crate 经
   `private.ignore` 排除，不受本决策影响。
4. **边界**：`publish = false` 全部保留（ADR-003 路径 A 不变）；第三方清单
   （`docs/phase10/DEPENDENCIES-RUST.md`、`DEPENDENCIES-WEB.md`）与插件目录里的
   `UNLICENSED` 条目（如 tongui 课程，上游未定许可）是第三方事实记录，不改写。

## 后果

- 正面：仓库公开但「未定许可」的状态结束；Apache-2.0 含明确专利授权，下游可商用、可闭源
  衍生（保留许可与 NOTICE）。
- 负面：无。第三方条款不变；`deny.toml` 语义零改动（仅注释更新）。
- 中立：历史报告（PRODUCTION-READINESS-MATRIX §1 到 §7、Phase 6 RELEASE 等）记录当时
  `UNLICENSED` 的事实，按 DOC-STANDARD「更新记录是快照」规则不回改。

## 与其他文档的关系

- `docs/api/CONTRACT-MATRIX.md` 许可证行、`docs/api/API-INVENTORY.md` / `api-inventory.json`
  的 license 列随本 ADR 同步为 `Apache-2.0`（提交 `dc8f1e37`）。
- README License 节、`docs/guides/INSTALL.md` §八、`docs/phase10/DEPENDENCIES-RUST.md`
  §一.4 同步。
- ADR-003 的 C 路径前置条件「README/LICENSE 齐备」自此满足；是否走 C 仍按其触发条件另判。
