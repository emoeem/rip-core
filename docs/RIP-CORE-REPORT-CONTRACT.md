# Report IR v1 独立契约包

| 项 | 值 |
|---|---|
| Package | `report-contract` |
| Version | `0.2.0`（沿用 RIP Core 当前工作区版本线；不是稳定 SemVer 承诺） |
| 状态 | 独立 package + path/Git consumer smoke 已通过 |
| Adapter | `report-engine::ir` 兼容重导出 |

## 1. 解决的问题

此前 Report IR v1 的数据模型和校验器位于 `report-engine`，任何只想生产或校验报告 JSON 的项目都必须依赖整个报告渲染引擎及其 PDF/DOCX 相关依赖。现在把**数据契约**与**格式渲染**分开：

- `report-contract`：Report IR v1 serde 模型、schema、词表/ID/跨字段 fail-closed 校验。
- `report-engine`：Markdown / HTML / JSON / SARIF / PDF / DOCX / SVG 渲染、字体发现、导出质检。

报告生产端、API 服务、其他项目可只依赖 `report-contract`，不必引入 PDF/DOCX 工具链。

## 2. Public API

```rust
use report_contract::{from_json, validate_ir, ReportIr};
use serde_json::Value;

fn validate_report(value: &Value) -> Result<ReportIr, String> {
    from_json(value)
}
```

- `ReportIr`：版本化报告数据模型。
- `validate_ir(&Value)`：schema + Rust 兜底约束校验。
- `from_json(&Value)`：校验成功后反序列化。
- `report_contract::ir::*`：包含 schema 常量、词表和详细 IR 子类型。

## 3. 依赖与资产闭包

运行时依赖仅为 serde、serde_json、jsonschema；没有 database、domain、PostgreSQL、SQLite 或 report renderer 依赖。

`IR_V1_SCHEMA` 仍从仓库根 `schemas/report-ir/report-ir-v1.schema.json` 通过 `include_str!` 编译期嵌入，避免复制第二份 schema 真相。因而当前 path/Git consumer 必须保留仓库内该相对路径；若未来发布独立 tarball/crates.io，需要在发布前把 schema 纳入包内或生成经 hash 校验的包内资产。

## 4. 兼容策略

`report-engine::ir` 没有立即删除，而是重导出 `report_contract::ir::*`；`report_engine::{ReportIr, from_json, validate_ir}` 的旧根导出保持不变。现有 renderer/tests 无需同时迁移。

新消费者优先依赖 `report-contract`。不要将当前 `0.2.0` 解释为已承诺稳定 API；正式 SemVer 与 release workflow 仍在 Core backlog。

## 5. 验证

- standalone `cargo test --offline --manifest-path crates/report-contract/Cargo.toml --locked`：4 passed。
- `cargo test --offline -p report-engine`：48 passed。
- `scripts/core_external_consumer_smoke.sh`：外部 package 直接依赖 `report-contract` 并通过 `from_json()`，1 passed。
- CI 增加独立 package fmt / test / clippy 检查。
