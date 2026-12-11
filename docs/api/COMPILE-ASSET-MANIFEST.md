# RIP Core 编译期资源清单（E8.4）

> 本文件由 `scripts/core_compile_asset_audit.py --manifest` 生成，请勿手改。重新生成：
> `python3 scripts/core_compile_asset_audit.py --manifest docs/api/COMPILE-ASSET-MANIFEST.md --json docs/api/compile-asset-manifest.json`

## 汇总

| 项 | 数量 |
|---|---:|
| 编译期引用（include_str!/include_bytes!） | 39 |
| 唯一资源文件（清单行数） | 38 |
| 其中 crate-local | 11 |
| 其中 workspace-external | 27 |
| 许可证未标明（需人工确认） | 38 |
| 需随包分发（>1KiB 或二进制） | 37 |

## 清单

| 资源相对路径 | 引用点(file:line) | 引用方式 | 字节数 | sha256 前 12 位 | 归属 crate | 许可证判定 | 再分发风险 |
|---|---|---|---:|---|---|---|---|
| crates/knowledge-contracts/contracts/CHANGELOG.md | crates/knowledge-contracts/src/bin/check_contracts.rs:29 | include_str! | 657 | `df122f03de4c` | knowledge-contracts | 未标明（需人工确认） | 无（源码内） |
| crates/knowledge-contracts/contracts/context.md | crates/knowledge-contracts/src/lib.rs:89 | include_str! | 1761 | `040171b8c716` | knowledge-contracts | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| crates/knowledge-contracts/contracts/entity-relation.md | crates/knowledge-contracts/src/lib.rs:81 | include_str! | 1829 | `8aa6b9678ae1` | knowledge-contracts | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| crates/knowledge-contracts/contracts/evaluation.md | crates/knowledge-contracts/src/lib.rs:92 | include_str! | 1641 | `d19facf5902c` | knowledge-contracts | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| crates/knowledge-contracts/contracts/evidence.md | crates/knowledge-contracts/src/lib.rs:83 | include_str! | 1780 | `79202add0c5b` | knowledge-contracts | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| crates/knowledge-contracts/contracts/ingestion.md | crates/knowledge-contracts/src/lib.rs:78 | include_str! | 1722 | `99c8ed703ace` | knowledge-contracts | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| crates/knowledge-contracts/contracts/knowledge-graph.md | crates/knowledge-contracts/src/lib.rs:86 | include_str! | 1875 | `eaaee001284c` | knowledge-contracts | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| crates/knowledge-contracts/contracts/knowledge-store.md | crates/knowledge-contracts/src/lib.rs:76 | include_str! | 2414 | `406a46641e41` | knowledge-contracts | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| crates/knowledge-contracts/contracts/memory.md | crates/knowledge-contracts/src/lib.rs:90 | include_str! | 1980 | `f4bc0e5b12f6` | knowledge-contracts | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| crates/knowledge-contracts/contracts/retrieval.md | crates/knowledge-contracts/src/lib.rs:88 | include_str! | 2359 | `3a11bfec758b` | knowledge-contracts | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| crates/knowledge-contracts/contracts/version.md | crates/knowledge-contracts/src/lib.rs:91 | include_str! | 1682 | `1d2facda4c31` | knowledge-contracts | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| manifests/plugins/knowledge.attack-stix.json | crates/plugin-orchestrator/src/bin/rp-graph.rs:43<br>crates/plugin-orchestrator/src/lib.rs:615 | include_str! | 2123 | `bcfa0d0ec9e8` | plugin-orchestrator | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| manifests/tools/rip.knowledge.stix.decode.json | crates/plugin-orchestrator/src/lib.rs:23 | include_str! | 8004 | `9cb7552b5487` | plugin-orchestrator | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| manifests/tools/rip.knowledge.stix.interop.json | crates/plugin-orchestrator/src/lib.rs:380 | include_str! | 4390 | `26f1c62da0ba` | plugin-orchestrator | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/document-ir/ir-v1.schema.json | crates/intel-db/src/ir.rs:17 | include_str! | 11982 | `1699bf9dc1a4` | intel-db | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/plugin-manifest/v1.json | crates/plugin-registry/src/manifest.rs:30 | include_str! | 22709 | `49ee754c8652` | plugin-registry | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/report-ir/report-ir-v1.schema.json | crates/report-contract/src/ir.rs:21 | include_str! | 11551 | `888e9210f1ba` | report-contract | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/research-capability/citation.request-v1.json | crates/research-engine/src/contract.rs:83 | include_str! | 3662 | `fa7f8780e4c1` | research-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/research-capability/citation.result-v1.json | crates/research-engine/src/contract.rs:87 | include_str! | 5524 | `99e47aca8530` | research-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/research-capability/discovery.request-v1.json | crates/research-engine/src/contract.rs:51 | include_str! | 3095 | `72351d4da64f` | research-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/research-capability/discovery.result-v1.json | crates/research-engine/src/contract.rs:55 | include_str! | 5684 | `a8b212d735ab` | research-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/research-capability/evaluator.request-v1.json | crates/research-engine/src/contract.rs:91 | include_str! | 8987 | `c6cdea4925ed` | research-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/research-capability/evaluator.result-v1.json | crates/research-engine/src/contract.rs:95 | include_str! | 8679 | `933854dd77da` | research-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/research-capability/evidence-extraction.request-v1.json | crates/research-engine/src/contract.rs:59 | include_str! | 3377 | `a2744371ac09` | research-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/research-capability/evidence-extraction.result-v1.json | crates/research-engine/src/contract.rs:63 | include_str! | 5473 | `1f201141373c` | research-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/research-capability/planner.request-v1.json | crates/research-engine/src/contract.rs:43 | include_str! | 2948 | `4574518d7f71` | research-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/research-capability/planner.result-v1.json | crates/research-engine/src/contract.rs:47 | include_str! | 5687 | `015be2486c2d` | research-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/research-capability/synthesis.request-v1.json | crates/research-engine/src/contract.rs:75 | include_str! | 3374 | `f76bc4d7e206` | research-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/research-capability/synthesis.result-v1.json | crates/research-engine/src/contract.rs:79 | include_str! | 5437 | `701ae840de84` | research-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/research-capability/verification.request-v1.json | crates/research-engine/src/contract.rs:67 | include_str! | 3545 | `a87a6620327d` | research-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/research-capability/verification.result-v1.json | crates/research-engine/src/contract.rs:71 | include_str! | 5720 | `0629484b01e1` | research-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/sarif/sarif-schema-2.1.0.json | crates/report-engine/src/qc.rs:29 | include_str! | 112768 | `c3b4bb2d6093` | report-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/verification/provider-capability.v1.json | crates/verification-engine/src/contract.rs:34 | include_str! | 2571 | `f4c7f0aff220` | verification-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/verification/result-normalized.v1.json | crates/verification-engine/src/contract.rs:38 | include_str! | 2095 | `905e6ef6d12c` | verification-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/verification/verification-event.v1.json | crates/verification-engine/src/contract.rs:30 | include_str! | 1990 | `03fda4b78c20` | verification-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/verification/verification-item.v1.json | crates/verification-engine/src/contract.rs:26 | include_str! | 4613 | `a8a461467a67` | verification-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/verification/verification-plan.v1.json | crates/verification-engine/src/contract.rs:22 | include_str! | 2354 | `9aa6fe5b6a3d` | verification-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |
| schemas/workflow/definition-v1.schema.json | crates/workflow-engine/src/dsl.rs:37 | include_str! | 4881 | `e52fad9f2ada` | workflow-engine | 未标明（需人工确认） | 需随包分发（>1KiB 或二进制） |

## 判据

- 许可证：从资源所在目录逐级向上到仓库根，取第一个 `LICENSE` / `COPYING` / `NOTICE`（含 `LICENSE.*`、`LICENSE-*` 变体）；找到记 `见 <路径>`，否则记 `未标明（需人工确认）`。不从 Cargo.toml 推断许可证名。
- 再分发风险：文件字节数 > 1024，或前 8192 字节含 NUL / 不是合法 UTF-8，记 `需随包分发（>1KiB 或二进制）`；否则记 `无（源码内）`。
- 引用点只统计生产代码：`#[cfg(test)]` 的 inline 模块/函数与 `#[cfg(test)] mod x;` 外置测试模块不计入。
- 归属 crate 取引用该资源的生产代码所在 crate；同一资源被多个 crate 引用时列首个并保留全部于 JSON `crates` 字段。
