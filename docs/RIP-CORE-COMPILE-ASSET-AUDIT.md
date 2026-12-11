# RIP Core 编译期资源闭包审计

| 项 | 结果 |
|---|---:|
| 审计日期 | 2026-12-10 |
| 扫描范围 | crates/*/src/**/*.rs 的生产代码 |
| include_str!/include_bytes! 引用 | 39 |
| crate-local 资源引用 | 11 |
| Workspace 外部资源引用 | 28 |
| Workspace 外部唯一资源文件 | 27 |
| 缺失路径 | 0 |
| Workspace 外路径 | 0 |

## 1. 审计结论

RIP Core 的编译期资源闭包目前完整，但并非所有 Rust crate 都能脱离仓库根目录独立构建。

11 条 crate-local 引用集中在 knowledge-contracts 的 contracts/ 文档目录。其余 28 条引用来自 7 个 crate，依赖仓库根目录下的 schemas/ 与 manifests/ 资源。

因此，当前通过 Git 仓库依赖或 Monorepo Workspace 复用是可行的；若未来要将这些 crate 单独发布或复制到另一个仓库，必须同时交付对应资源目录，或将资源改为 crate-local。不能只复制 Cargo.toml 和 src/ 就宣称完成独立提取。

## 2. Workspace 外部资源清单

| Crate | 引用数 | 唯一资源 | 所需目录 |
|---|---:|---:|---|
| intel-db | 1 | 1 | schemas/document-ir/ |
| plugin-orchestrator | 4 | 3 | manifests/plugins/、manifests/tools/ |
| plugin-registry | 1 | 1 | schemas/plugin-manifest/ |
| report-engine | 2 | 2 | schemas/report-ir/、schemas/sarif/ |
| research-engine | 14 | 14 | schemas/research-capability/ |
| verification-engine | 5 | 5 | schemas/verification/ |
| workflow-engine | 1 | 1 | schemas/workflow/ |
| **合计** | **28** | **27** | |

plugin-orchestrator 对 knowledge.attack-stix.json 有两个编译期引用点，因此引用数比唯一文件数多 1。

## 3. Crate-local 资源

knowledge-contracts 的 11 条引用全部落在：

- contracts/CHANGELOG.md
- contracts/knowledge-store.md
- contracts/ingestion.md
- contracts/entity-relation.md
- contracts/evidence.md
- contracts/knowledge-graph.md
- contracts/retrieval.md
- contracts/context.md
- contracts/memory.md
- contracts/version.md
- contracts/evaluation.md

这些资源与 knowledge-contracts crate 同目录交付，不依赖仓库根目录之外的路径。

## 4. 测试资源边界

审计器只统计生产代码中的编译期资源引用：

- inline 的 #[cfg(test)] 测试模块、测试函数和测试专用 item 不计入生产资源闭包。
- 由 #[cfg(test)] mod tests; 声明的外置测试模块不计入生产资源闭包。
- 测试 fixture 仍由对应测试自行加载，不需要为了通过生产资源审计而复制到 assets/。

例如 report-engine/src/evaluation.rs 中对 tests/fixtures/main-report.json 的引用位于 #[cfg(test)] mod tests 内，因此不属于生产代码依赖。本次没有移动或复制该 fixture。

## 5. 自动化

- 扫描器：scripts/core_compile_asset_audit.py
- 扫描器测试：scripts/tests/test_core_compile_asset_audit.py（5 项）
- CI：Python job 中运行扫描器测试和完整资源闭包检查。

检查失败条件：

1. include 表达式无法解析。
2. 目标资源不存在。
3. 资源路径逃出 Workspace 根目录。

本轮扫描结果：CORE_COMPILE_ASSETS=PASS。

## 6. 后续交付建议

1. 继续保持 Monorepo 作为当前开发和测试载体。
2. 将上述 27 个 Workspace 外部资源文件视为未来发布包的显式交付清单。
3. 为每个可独立发布的 crate 生成 package manifest，声明其 Cargo 依赖与资源依赖。
4. 只有当资源闭包、外部消费者测试和版本兼容测试都通过后，才解除对应 crate 的 publish=false。
5. 暂不复制这些 JSON schema 到多个 crate；应优先保持仓库内单一权威来源，避免契约漂移。
