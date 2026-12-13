# 04 · Dify（langgenius/dify，Python + TypeScript）

- 采集：2026-12-13，GitHub 目录列表 API + `raw.githubusercontent.com` 单文件取原文
- 语言/形态：Python（Flask + Celery）+ Next.js；容器化 + 插件化部署
- 结论先行：**不可整块复用**；可照搬两处**工程治理形态**：**分层规则写成可执行 linter 契约**、**外部契约哈希锁文件**。这两条都不是功能代码，而是「防止架构腐化」的机制，本仓已有雏形（`scripts/arch_*.py`）但未契约化。

## 1. 能力路径

| 层 | 路径 | 观察 |
|---|---|---|
| 分层契约 | `api/.importlinter` | 见 §2 |
| 契约锁 | `api/knowledge-fs-contract.lock.json` | 见 §3 |
| RAG | `api/core/rag/`（14 子目录） | `cleaner` / `data_post_processor` / `datasource` / `docstore` / `embedding` / `entities` / `extractor` / `index_processor` / `models` / `pipeline` / `rerank` / `retrieval` / **`splitter`** / `summary_index` |
| 分块 | `api/core/rag/splitter/` | `fixed_text_splitter.py` 见 §4 |
| 工作流 | `api/core/workflow/nodes/`（10 类） | `agent` / `agent_v2` / `datasource` / `human_input` / `human_input_v2` / `knowledge_index` / `knowledge_retrieval` / `trigger_plugin` / `trigger_schedule` / `trigger_webhook` |
| 插件 | `api/core/plugin/` | 插件模型 + 反向调用 |
| 模型 | `api/core/model_manager.py` / `provider_manager.py` | 多 provider |
| 权限 | `api/core/rbac/` | 工作空间级 |
| 评估 | `api/core/evaluation/` | 数据集评测 |
| 记忆 | `api/core/memory/` | 会话记忆 |
| MCP | `api/core/mcp/` | MCP 客户端/服务端 |
| 其它 | `plugin` / `tools` / `file` / `moderation` / `telemetry` | |

## 2. 可借鉴点 A：把分层规则写成可执行 linter 契约

`api/.importlinter` 的 `root_packages`：

```
adapters core constants context configs controllers domain extensions
factories fields libs machinery models repositories tasks services
runtime_contracts
```

契约 1 —— `[importlinter:contract:domain-boundary]`：

> 「Domain code depends on no application, persistence, framework, configuration, queue, transport, or legacy kernel code」

配套 `forbidden` 列表逐项列出禁依赖包。

契约 2 —— `[importlinter:contract:external-agents-application]`：

- `services.external_agents` 禁止 import：`adapters` / `celery` / `configs` / `controllers` / `core` / `enterprise` / `extensions` / `flask` / `models` / `repositories` / `sqlalchemy` / `tasks` / `werkzeug`
- `allow_indirect_imports=True`（间接依赖也查）

**关键**：规则不是 wiki 上的文字，而是**CI 会跑的契约**，且每条契约有**名字**（`domain-boundary` / `external-agents-application`），失败时能直接定位到「你违反了哪条契约」。

**本仓现状**：已有脚本但非契约化——

- `scripts/arch_dep_check.py`
- `scripts/arch_three_way_check.py`
- `scripts/arch_domain_coupling_check.py`
- `scripts/kernel_type_leak_scan.py`

它们检查的是「依赖方向」，但没有「具名契约 + 逐条 forbidden 列表 + 违规即红」的表达。建议：给每条规则起名（如 `kernel-no-adapter`、`registry-no-runtime`），违规输出带契约名，纳入 CI 门禁。**判为 `借鉴`，不改现有脚本语义，只加具名层。**

## 3. 可借鉴点 B：外部契约哈希锁文件

`api/knowledge-fs-contract.lock.json` 字段（原文）：

```
schemaVersion = 6
sourceCommit
sourceTree
sourceProvenanceSha256
openapiSha256
capabilityPolicySha256
capabilityV2AuthManifestSha256
capabilityV2AuthTestVectorSha256
productOperationManifestSha256
productOperationGapManifestSha256
```

**手法**：把「外部契约（另一仓库/另一服务的 API）」的**内容哈希**钉进本仓库的一个 lock 文件。上游一改，本地校验就红，必须显式更新 lock 才能过。`schemaVersion` 让 lock 自身也能演进。

**本仓现状**：`crates/registry-plane/src/connector/mod.rs` 有 `PROTOCOL_VERSION: &str = "1"` 与 `CONTRACT_REL_PATH = "schemas/connector-hub/connector-contract-v1.json"` —— 只有**人工维护的版本号字符串**，契约文件被改动不会有任何信号。

**落地形态**：新增 `schemas/connector-hub/connector-contract.lock.json`：

```json
{
  "schemaVersion": 1,
  "contractSha256": "<sha256 of connector-contract-v1.json>",
  "protocolVersion": "1"
}
```

配一个检查器（可与 `scripts/f2_contract_check.py` 同族）在 CI 跑：哈希不符 → 红，要求显式更新 lock。**判为 `借鉴`，不改 `PROTOCOL_VERSION` 的既有语义。**

## 4. 可借鉴点 C：分块器按「字符 / token」两种计量分层

`api/core/rag/splitter/fixed_text_splitter.py`：

```python
class EnhanceRecursiveCharacterTextSplitter(RecursiveCharacterTextSplitter):
    """Create recursive splitters that measure chunk limits in characters."""
```

import：`from core.rag.splitter.text_splitter import RecursiveCharacterTextSplitter`、`from core.model_manager import ModelInstance`。

**观察**：Dify 明确区分「按字符计」与「按 token 计」两种分块器，且 token 计量依赖 `ModelInstance`（即真 tokenizer）。这解释了为什么本仓不能只用一个 `chunk_size` 参数——**计量单位是分块器的一等属性**。

**本仓对位**：`crates/context-broker/Cargo.toml:37` 已有 `tokenizers = { version = "0.21.4", default-features = false, features = ["fancy-regex"] }`（**仅此一处，workspace 未统一钉版**）→ token 计量有现成依赖可用；字符计量可直接按 `char_indices` 切。

**落地形态**：`ChunkPolicy` 带 `unit: ChunkUnit { Chars, Tokens }`，两种实现共用注册表（见 `02-cognee.md` §2）。**判为 `借鉴`。**

## 5. 可借鉴点 D：工作流节点类型清单（对照用，不借鉴实现）

`api/core/workflow/nodes/` 十类：`agent` / `agent_v2` / `datasource` / `human_input` / `human_input_v2` / `knowledge_index` / `knowledge_retrieval` / `trigger_plugin` / `trigger_schedule` / `trigger_webhook`。

**只作对照**：本仓 `crates/workflow-engine/` 已有 `ToolRunDriver`（`exec/mod.rs:111`）与 `AgentNodeDriver`（`exec/node_agent.rs:100`），节点类型按 driver 抽象扩展。Dify 的 `human_input` / `trigger_*` 三类本仓没有，但**没有需求驱动**，不新增。

## 6. 明确不借鉴

| 项 | 理由 |
|---|---|
| Flask / Celery / SQLAlchemy 技术栈 | 与本仓 Rust Core 范式无关 |
| import-linter 工具本身（Python 包） | 本仓是 Rust，用 `cargo metadata` + 脚本已足够；借形态不借工具 |
| `api/core/plugin/` 插件运行时 | 本仓 `plugin-runtime` + `plugin-registry` 已更完整 |
| `human_input` / `trigger_*` 节点 | 无需求驱动 |
| Next.js 前端 | 非本卡范围 |

## 7. 版本与许可

- 仓库：`langgenius/dify`，Apache-2.0（含 `LICENSE` 附加条款：多租户 SaaS 需保留 logo/版权，本仓不自建 SaaS 故不受限）。
- 未锁定 commit（同 §02 限制）；引用只对 2026-12-13 默认分支成立。
