# 稳定性分级（A3）

> 生成物：`cargo run -p api-inventory --bin rp-api -- stability --markdown PATH`。
> 手改本文档而不重跑生成器 = 文档在撒谎，CI 会 diff 出来。

## 级别语义

| 级别 | 含义 | 机器要求 |
|---|---|---|
| `experimental` | 面可以随时改，不通知 | 无 |
| `beta` | 面已冻结，破坏必须先被绊线抓到 | 在公共 API 签名基线覆盖集内 |
| `stable` | 面上 SemVer 承诺 | 同上，且版本 major ≥ 1 |

判定码：`STABILITY_UNKNOWN` / `STABILITY_UNGUARDED` / `STABILITY_SEMVER_CONFLICT`。

## 当前分布

| crate | version | stability | 签名基线覆盖 |
|---|---|---|---|
| `report-contract` | 0.2.0 | beta | 是 |
| `retrieval-fusion` | 0.2.0 | beta | 是 |
| `runner-contracts` | 0.1.0 | beta | 是 |
| `tool-state-machine` | 0.2.0 | beta | 是 |

其余 38 个 crate 未声明（默认 `experimental`）：agent-engine、api-inventory、audit-engine、context-broker、database、document-router、domain、error-codes、intel-db、knowledge-contracts、knowledge-orchestrator、mcp-server、memory-plane、observability、plugin-orchestrator、plugin-registry、plugin-runtime、quality-engine、registry-plane、report-engine、research-engine、resource-engine、rip-core-hash、rollout、rp-eri-parity、rp-mcp-parity、rtis-kit、rtis-search、runtime-gateway、search-engine、tool-engine、tool-registry、unified-search、verification-engine、workflow-engine、wsw-message、wsw-poc、wsw-runtime

## 门禁结论

全部声明自洽（`rp-api stability --check` → exit 0）。
