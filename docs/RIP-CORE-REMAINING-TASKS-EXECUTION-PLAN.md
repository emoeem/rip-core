# RIP Core 后续全部任务执行总计划

> 本文是 RIP Core 从当前工程状态走向可独立复用、可验证交付和生产就绪的**执行型主计划**。它定义剩余工作、依赖关系、交付物、实施顺序和不可跳过的验收门。它不是“已完成”声明，也不授权执行危险的生产数据操作。

| 项目 | 当前记录 |
|---|---|
| 文档版本 | 1.0 |
| 编写日期 | 2026-12-11 |
| 仓库 | `emoeem/research-intelligence-platform` / `rip-core` |
| 工作目录 | `/media/emo/code/pensting/rip-core` |
| 分支 / 基线 | `main` / `d91558927a45b808f1cc8844128b091247f9b2ac` |
| 编写时工作区 | 97 个 tracked paths 有修改，48 个 untracked paths；具体以执行时 `git status --short` 为准 |
| 总体状态 | 工程治理和若干 Port/Adapter 已交付；**整体尚未完成，不能标记 Production Ready** |
| 变更纪律 | 不自动 commit/push/reset/clean/stash/checkout/rebase；保留所有既有用户改动 |

---

## 0. 本计划的目标和完成定义

RIP Core 要成为一组由稳定契约连接、可由多个应用独立消费的工程能力，而不是 RIP 平台代码的简单目录拆分或数据库索引层。外部应用应能在不依赖 RIP UI、Agent 内部实现和具体数据库句柄的情况下，组合使用工具执行、知识存储、摄取、上下文装配、检索、报告和媒体处理能力。

只有同时满足以下条件，才允许宣布整体完成：

1. **边界成立**：Kernel / Domain / App 依赖方向正确，Kernel 公共 API 不泄漏业务应用内部类型和具体数据库实现。
2. **契约可依赖**：公开契约有版本、错误语义、兼容策略、MSRV、feature 和平台支持范围。
3. **实现可替换**：每个核心 Port 至少有真实 Adapter；关键 Adapter 共用同一 conformance suite。
4. **数据安全**：workspace scope 在数据库查询层强制执行；写入归属唯一；审计、事务、并发、幂等、取消和重试语义经过负向测试。
5. **独立消费**：全新 Cargo 环境通过固定远程 Git revision 获取、编译、测试目标 crate；资源资产随包完整交付。
6. **端到端可用**：工具、知识、上下文、检索、报告、文档/媒体通道形成可观察、可恢复的端到端链路。
7. **生产可运维**：部署、升级、备份恢复、权限、密钥、监控、容量和灾备均有真实演练记录。
8. **证据闭环**：所有验收命令、环境、结果、失败和 SKIP 均可复现；未验证项不被写成通过。

本计划完成前，统一结论使用：**RIP Core 分阶段建设中 / 尚未 Production Ready**。

## 1. 执行规则和工作区保护

### 1.1 每个批次的开始检查

```bash
cd /media/emo/code/pensting/rip-core
git status --short --branch
git rev-parse HEAD
git diff --stat
git ls-files --others --exclude-standard
```

当前仓库有大量未提交修改，包含此前已完成的实现、用户已有改动和新建文档。每次变更前必须逐文件查看当前内容与 diff；不能因为文件位于本计划涉及的目录，就默认可以覆盖。

至少将以下既有用户内容视为受保护对象：

- `Cargo.toml` 中既有用户配置和 workspace 排除项；
- `docs/RIP-CORE-EXTRACTION.md`；
- `docs/RIP-CITATION-AUDIT-R5.md`；
- `.tmp/` 中任何未确认归属的内容；
- 架构 baseline、扫描器豁免和历史验收证据。

如果改动与用户已有 diff 冲突，先保留原样并停止该项，不得通过覆盖、重置或清理解决冲突。

### 1.2 变更纪律

- 默认只做 additive 变更；旧 API、旧表结构、旧消费者通过兼容 facade 迁移。
- 不自动提交或推送，不执行 reset、clean、stash、checkout、rebase。
- 不在生产数据库执行测试、清理或迁移演练；所有 PG 测试使用有名称 allowlist 的 disposable database 和独立凭据。
- 不修改三分架构 baseline 或增加豁免来制造通过。
- 不通过忽略测试、吞掉错误、扩大 SKIP 或降低门槛获得绿色结果。
- 不为追求抽象而复制 SQL、状态机、业务校验或安全策略。
- 不把未经执行的远程 Git、跨平台、资源打包、备份恢复或灾备测试写成 PASS。

### 1.3 批次实施模板

每个批次依次执行：审计现状与 dirty diff → 写清责任边界和失败语义 → 增加契约/ADR → 最小实现 → 正常/异常/权限/并发/回滚测试 → 旧 API 兼容回归 → crate 验证 → workspace 与架构门禁 → 外部消费者验证 → 更新状态文档和交接记录。

发现数据安全风险、生产凭据、不可逆迁移、基线修改需求或用户改动冲突时，停止该批次，不擅自做决定。

---

## 2. 当前已完成基线（不要重复建设）

以下内容已有实现或测试证据，后续只修复实际发现的缺陷，不重新造轮子：

| 领域 | 已有成果 | 当前边界 |
|---|---|---|
| 工程治理 | Rust/Web 格式检查、Workspace tests/Clippy、架构门禁、外部 consumer smoke、compile-time asset audit、actionlint | 仍需把 API/package/remote Git/生产门纳入最终供给链 |
| 大文件拆分 | plugin ingest、search index、agent loop 辅助职责、MCP dispatch 辅助职责已拆分 | 主文件仍有较大残余，按职责逐批治理 |
| Knowledge Store | `KnowledgeStoreV2` typed contract、PostgreSQL Adapter、隔离 PG conformance 6 项及负控 | 仍需纳入更广泛的权限/运维/备份恢复验收 |
| Ingestion | `IngestionEngineV2`、PostgreSQL Adapter、隔离 PG conformance 5 项 | DocumentRevision v2 端到端路径和更多故障注入待补强 |
| Runner | 独立 `runner-contracts`、Python Worker `RunnerV2`、Engine-backed cancel、Artifact metadata batch transaction | 通用 RunnerV2 调度、Container/Native v2、持久化 progress、artifact bytes/materialization 和完整 conformance 未收口 |
| Context | Manifest Store Port、SQLite 默认 Adapter、L1 Context v1 接入 | typed Context v2、来源 Port、预算策略与多 Adapter conformance 未完成 |
| Plugin Ingestion | KnowledgeSourceStore 与 Parser 注入第一阶段 | 独立 L1 contracts、Parser Registry、SourceReader/Collector、Store conformance 未完成 |
| Retrieval | SQLite / PostgreSQL L1 v1 adapter、独立 RRF/MMR | typed v2 统一请求、live PG extension parity 和固定语料质量门未完成 |
| Report | 独立 Report IR contract、旧路径兼容重导出 | Renderer Port、资源包闭包、格式安全与独立消费未完成 |
| Media / Document | 已有相关现存模块与 worker | 统一分阶段 ingestion channel contract 和多媒体端到端证据未完成 |
| 数据归属 | F2 ownership matrix 与扫描器、知识表写入 owner 收敛 | 仍需持续检查新增写入路径及 DB/Domain 类型泄漏 |

### 2.1 Runner 当前状态校正

代码检查已确认 `tool-engine::runner::RunnerOrchestrator` 不只是文档中的待办概念：它已实现 `begin`、`start_running`、`terminalize`，并已被 Python Worker、Native Rust、Podman Host 三条旧执行路径调用。因此不能把“抽取 RunnerOrchestrator”作为从零开始的任务。

但当前实现仍有明确边界：

- `RunnerOrchestrator` 是 `tool-engine` 内部生命周期协调器，尚未成为统一的通用 RunnerV2 执行入口；
- Python Worker 走 `RunnerV2`，Native Rust / Podman Host 仍有直接 Engine 生命周期编排；
- 需要审计 terminalization 的持久化幂等性、cancel/completion race、失败恢复和重复回调；
- progress、artifact materialization / URI policy、跨 adapter conformance 尚未闭环。

后续工作应基于当前实现做责任归一和测试增强，不要另起一个重复的 Orchestrator。

---

## 3. 总体阶段路线图

执行顺序按依赖关系排列。阶段可以拆成多个小批次，但不得跳过阶段出口门。

| 阶段 | 优先级 | 目标 | 主要交付 | 出口条件 |
|---|---|---|---|---|
| E0 | 阻断 | 基线和工作区归属 | 当前状态快照、dirty ownership、基线测试结果 | 不覆盖既有改动，失败已分类 |
| E1 | P1 | Runner 统一执行与生命周期 | RunnerV2 通用调度、adapter 迁移、conformance | 所有 Runner 走统一生命周期 owner，race/replay/crash 测试通过 |
| E2 | P1 | Context SDK 化 | typed Context v2、Source/Manifest Port、预算策略 | Memory/SQLite Adapter 共用 conformance，外部 consumer 通过 |
| E3 | P1 | Plugin Knowledge Ingestion SDK 化 | Parser Registry、SourceReader/Collector、Store conformance | Memory/SQLite Adapter 共用 conformance，权限/来源防伪测试通过 |
| E4 | P1 | Retrieval v2 | typed request/result、SQLite/PG parity、质量评估 | live PG extension + workspace isolation + ranking quality 门达标 |
| E5 | P1 | Report Rendering 与资源闭包 | Renderer Port、格式 Adapter、schema/assets package | 独立包解包编译，安全与 Golden tests 通过 |
| E6 | P1 | Document/Media Channel | 文档/图片/音频统一抽取流水线 | PDF/HTML/Markdown/OCR/ASR 端到端通过且可替换 |
| E7 | P1 | DB/Domain/Kernel 解耦 | 类型泄漏清理、ownership 复核 | Kernel contracts 无具体 DB/Domain 类型泄漏 |
| E8 | P1 | API 与供应链 | API inventory、SemVer、remote Git consumer、assets/package | 全新环境固定 revision 编译、测试和资产完整 |
| E9 | P2 | 模块边界与依赖债务 | 剩余大文件拆分、依赖风险处置 | 行为不变、架构门禁和全量测试通过 |
| E10 | P1 最终门 | Production Readiness | 部署、权限、备份恢复、观测、容量、灾备 | 所有生产矩阵有实际演练证据 |
| E11 | 最终结项 | 发布/维护移交 | 完整验收报告、兼容矩阵、运维手册、未决风险 | 所有 P1 完成；未验证项明确关闭或列为不支持 |

---

## 4. E1 — Runner 统一执行与生命周期收口

### 4.1 目标架构

- `runner-contracts` 继续保持 storage-neutral；Runner 只负责执行，不接触 Engine、DB pool、Registry 或终态写入。
- `tool-engine` 是受信任的 lifecycle owner：授权、budget、claim、deadline、cancel、progress、artifact registration、audit 和 terminalization 均由 Engine 侧控制。
- `RunnerOrchestrator` 是唯一生命周期协调入口；不要让每个 adapter 各自拼接状态转换与终态信封。
- Runner 的结果必须经过统一 validation / normalization，再由 orchestrator 进行唯一 terminal commit。
- 旧 `RunDriver` 暂时保留为兼容 facade，内部委托统一调度路径；在迁移完成前不删除旧 API。

### 4.2 实施任务

1. 审计 Python、Native Rust、Podman Host 三条路径，列出状态跃迁、timeout、cancel、artifact、usage、环境信息、错误映射与审计副作用。
2. 以当前 `RunnerOrchestrator` 为基础，定义通用 `execute` 流程：load/claim → PREPARING → adapter preparation → RUNNING → RunnerV2 execute → validate result/artifacts → transactional artifact registration → terminal CAS → envelope/audit。
3. 统一所有 adapter 的 terminalization；删除 adapter 内重复的 `begin/start/terminalize` 流程，但保留运行时特有的准备/清理职责。
4. 将 Native Rust 与 Podman Host 封装成 RunnerV2 实现。进程启动、sandbox、argv、cwd、环境变量 allowlist、网络策略、资源限制和 kill/reap 仍由可信 host adapter 控制。
5. 将 timeout 定义为绝对 deadline + cooperative cancellation + host-side hard kill；明确软超时、硬超时、kill 失败和结果迟到时的状态。
6. 处理 cancel/completion race：终态提交必须依赖数据库 CAS/事务结果，取消一旦先被接受，不得被迟到的成功结果覆盖；completion 先提交后 cancel 应返回明确不可取消结果。
7. 增加幂等键和重复执行保护：重复 callback、重复 artifact registration、重复 terminal request、进程退出通知重放都不能制造双终态或重复审计记录。
8. 将 `RunControl::report_progress` 从 no-op 升级为有速率限制、单调序号、workspace/run scope 和审计策略的持久化 progress event；明确 progress 不得改变 ToolRun 终态。
9. 补齐 `RunnerEnvironment` 的 image digest / host fingerprint 等字段；禁止收集密钥、token、环境变量明文和可识别主机敏感信息。
10. 完成 RunnerArtifact 真实产物路径：metadata 校验、URI scheme/host allowlist、大小上限、哈希校验、批次事务、重复 ID、部分失败回滚；设计 bytes 存储与外部对象存储引用的边界。
11. 明确 Artifact materialization API 的授权、临时文件生命周期、下载限制、内容类型嗅探、恶意文件隔离和访问审计。默认不把大型媒体本体复制进 Knowledge Store。
12. 建立统一 `RunnerV2` conformance suite，至少覆盖 success、tool failure、infra failure、timeout、cancel、cancel/completion race、worker crash、hard kill、partial artifacts、artifact batch rollback、duplicate callback、terminal replay、deadline 已过、progress rate limit。
13. 用真实 debug worker 和可控 fake process 做故障注入；不以纯 mock 代替 worker crash / kill / cleanup 证据。
14. 更新旧 `RunDriver` 兼容 facade、consumer guide 和迁移窗口说明。

### 4.3 验收

- Python、Native Rust、Podman Host 都通过同一 lifecycle conformance suite。
- 所有状态变更只由 Engine owner 提交；所有终态 CAS 只有一个赢家。
- artifact batch 在任意中间写失败时整批回滚。
- crash/timeout/cancel 后没有孤儿子进程、遗留临时文件或无法解释的 RUNNING 状态。
- `runner-contracts` 依赖闭包仍不包含 `tool-engine`、DB、Domain 或 Agent。
- 外部 consumer 可实现 RunnerV2 并通过独立测试。

---

## 5. E2 — Context Assembly / Budget SDK 化

### 5.1 目标

把上下文构建从 context-broker 的内部 DTO 和 Domain 模型中解耦，形成可被 Agent、CLI、IDE、视频编辑器等不同应用使用的稳定接口。来源读取、Manifest 持久化、token 估算和预算策略必须是不同职责。

### 5.2 实施任务

1. 定义 typed v2：`ContextRequest`、`ContextPlan`、`ContextItem`、`ContextManifest`、`ContextReference`、`BudgetPolicy`、`BudgetReport`、`ExpansionRequest`、`ExpansionResult`。
2. 定义 `ContextSource`：按 workspace、权限、query、时间范围和 capability 返回候选，不返回数据库 row 或 Domain entity。
3. 保留 `ContextManifestStore` 为独立持久化 Port；Memory 与 SQLite Adapter 共用 conformance suite。
4. 抽象 `TokenEstimator`，支持 tokenizer 版本、估算不确定度和 fallback；不要把某个模型 tokenizer 固定为 Kernel 必选依赖。
5. 明确预算选择算法：必选项、priority、recency、relevance、去重、截断顺序、单项上限、总 token 上限和 deterministic tie-break。
6. 定义缓存键、Manifest 版本、source snapshot、扩展权限、引用过期和缓存失效规则。
7. workspace scope 和来源权限必须在 Source Adapter 查询阶段执行，不能在拼装完上下文后再过滤。
8. 对敏感内容做来源级标记、脱敏策略和引用级权限检查；expand 不得成为绕过来源权限的读取通道。
9. 保留 v1 JSON/Value API 的兼容 Adapter；新增 v2 不改变现有 Agent/Workflow 的请求形状。
10. 添加大上下文、空来源、超预算、重复 item、同分排序、来源撤权、Manifest 重放、跨 workspace 负控。

### 5.3 验收

- Memory / SQLite 两类 Store 通过同一 suite；至少一个可替换 ContextSource 由仓库外 consumer 实现。
- 相同输入和策略产生确定性计划；预算报告能解释被选中/截断的原因。
- 任何跨 workspace 或越权 expand 请求 fail-closed。
- 旧 Agent/Workflow 路径行为保持兼容。

---

## 6. E3 — Plugin Knowledge Ingestion SDK 化

### 6.1 目标

形成从来源快照到知识写入的中性流水线。Parser 只解析内容，不决定信任；SourceReader 只读取授权来源；Orchestrator 统一校验 manifest、license、provenance、幂等和写入权限。

### 6.2 实施任务

1. 把 parser input/output DTO、source snapshot、parse diagnostics、filter stats 和 ingest batch 从 plugin-runtime 私有模型迁至中性 contract package。
2. 定义 `KnowledgeParser`、`ParserRegistry`、`KnowledgeSourceReader`、`IngestionCollector`、`KnowledgeSourceStore` 的稳定接口。
3. Parser Registry 依据 manifest 声明、content type、parser version、capability 和 allowlist 选择实现；禁止任意动态加载未经授权的 parser。
4. SourceReader/Collector 明确网络域名 allowlist、redirect、ETag/commit、最大字节数、超时、重试、压缩解包限制和 snapshot consistency。
5. Orchestrator 对 parser 输出重新赋权：source URL/path/commit/license/rights/source type 只能来自可信 manifest/source snapshot，不能相信 parser 自报字段。
6. 设计 Store conformance：幂等键、事务原子性、重复来源、冲突、部分失败、dry-run/no-write、审计事件、权限拒绝、重试和 workspace 隔离。
7. Memory 与 SQLite Adapter 共用 conformance suite；只有明确需求和独立安全评审后才增加 PostgreSQL Adapter。
8. 对 ZIP/TAR 解包炸弹、路径穿越、符号链接、超大文本、恶意 Markdown/HTML、伪造 provenance、license 缺失、manifest 撤权做故障注入。
9. 保留 `ingest_knowledge_source*` 兼容 facade；迁移调用方并记录弃用周期。
10. 形成外部 consumer 示例：自定义 parser + source reader + store，不依赖 plugin-runtime 内部 SQLite schema。

### 6.3 验收

- 自定义 parser 不能提升权限、伪造 license、来源 commit 或绕过 allowlist。
- dry-run 不留下任何持久化副作用；失败批次遵循明确的全有或全无/部分成功契约。
- 所有 Store Adapter 通过同一 conformance suite。
- 外部应用可在不依赖 plugin-runtime 内部实现的情况下接入。

---

## 7. E4 — Retrieval v2 与跨后端质量门

### 7.1 实施任务

1. 定义 typed `RetrievalRequest`、`RetrievalFilter`、`RetrievalHit`、`RetrievalPage`、`RetrievalTrace`，替代对外 `serde_json::Value` 主接口。
2. 统一 workspace、审核状态、risk、knowledge type、时间范围、分页、排序、cursor 和 score semantics。
3. 所有安全谓词必须进入 SQL WHERE / RLS 或等效存储层约束；禁止跨 workspace 取数后在应用层过滤。
4. 将 BM25、vector、hybrid 三通道的权重、归一化、空向量、缺失索引、超时、降级和错误映射写入契约。
5. SQLite FTS5/BM25 与 PostgreSQL BM25/pgvector adapter 共享 conformance suite；PG job 明确检查 extension 和 migration，不可静默 skip。
6. 使用固定、版本化语料建立评估集，覆盖中英混合、同义词、精确标识符、噪声 query、冷启动和权限过滤。
7. 记录 Recall@K、MRR、nDCG@K、P50/P95 latency、索引大小和资源消耗；为质量退化设置可解释阈值。
8. 复用独立 `retrieval-fusion` 的 RRF/MMR；补充 property/fuzz tests，验证空通道、重复 ID、非有限分、同分稳定性和极端 limit。
9. 保留 v1 Adapter，明确 v1/v2 排名和字段差异；不把两个后端原始 score 强行解释为同一量纲。

### 7.2 验收

- SQLite 与 PG 的过滤、权限和分页语义一致。
- Live PG extension conformance 通过；固定语料评估达到记录阈值。
- workspace 隔离负控在两个后端都失败关闭。
- 外部 consumer 可实现自定义 retrieval backend。

---

## 8. E5 — Report Renderer 与资源交付

### 8.1 实施任务

1. 保持 `report-contract` 只承载稳定 IR、schema 和 validation；Renderer 是独立能力，不把具体 HTML/PDF 依赖塞入契约包。
2. 定义 `ReportRenderer`、`RenderRequest`、`RenderOptions`、`RenderArtifact`、`TemplateRef`、`SourceMap`、`RenderDiagnostic`。
3. 至少实现 Markdown 和 HTML Renderer；PDF 作为独立 Adapter，需明确字体、分页、CSS、图片和外部资源策略。
4. 将 schema、模板、字体、CSS、静态图片等资源按许可证和体积分类；不允许通过 `../../` 引用仓库根路径。
5. 选择 crate-local assets 或独立 asset package，加入 SHA-256、版本和 `cargo package --list` 检查。
6. 防止模板注入、XSS、恶意 HTML/Markdown、远程资源 SSRF、路径穿越、超大图片和 PDF 外部文件读取。
7. 建立 Golden tests：多 locale、长报告、空字段、未知字段、缺失资源、恶意内容、版本兼容和可重复输出。
8. 保留 `report_engine::ir` 兼容 re-export 和现有报告生成 API。

### 8.2 验收

- 外部 consumer 在干净目录中仅依赖发布目标 package 即可编译 IR + Renderer。
- package archive 含所有声明资源，解包后不依赖 monorepo 根目录。
- 所有 renderer 通过一致的安全和 Golden test 套件。

---

## 9. E6 — Document / Media Channel Orchestration

### 9.1 目标流水线

统一分离六个阶段：**Source Fetch → Content Extraction → Normalization → Chunking → Embedding → Index Update**。媒体本体默认留在用户配置的对象存储或来源系统；Knowledge Core 保存受控引用、元数据、摘要和必要证据。

### 9.2 实施任务

1. 盘点 Document Router、Research Engine、Plugin Runtime、RTIS、OCR/ASR worker 和现有媒体处理模块的数据流、重复代码与数据所有权。
2. 定义 `DocumentRef`、`MediaRef`、`SourceSnapshot`、`ExtractionRequest`、`ExtractionArtifact`、`NormalizedDocument`、`Chunk`、`EmbeddingRequest`、`IndexUpdate`。
3. 定义 `IngestionChannel` 与阶段性 Worker Port；每阶段有独立超时、重试、幂等键、状态、错误和审计语义。
4. PDF、HTML、Markdown、纯文本、图片 OCR、音频 ASR 分别提供 Adapter；模型/外部服务通过配置和 capability 注入。
5. 统一 MIME sniffing，不信任文件扩展名；限制文件字节数、页数、像素、时长、解压后大小、递归深度和 CPU 时间。
6. 处理损坏媒体、恶意 PDF、ZIP bomb、路径穿越、超长音频、OCR/ASR 超时、空结果和部分提取。
7. 规定 chunk provenance、原文定位、时间戳/页码、语言、模型版本、内容 hash 和索引版本。
8. 明确 embedding 失败或模型升级时的重试、重算和旧向量保留策略。
9. 对对象存储引用设置访问授权、过期、签名 URL 生命周期、删除/撤权语义；不在普通知识表存放媒体二进制。
10. 形成至少五类输入的端到端测试和外部 Worker 替换测试。

### 9.3 验收

- PDF/HTML/Markdown/OCR/ASR 各至少一条端到端路径。
- 每个阶段可独立重试且幂等，不重复生成知识/索引记录。
- 失败/部分成功可追踪并恢复；来源定位可回溯。
- 超限、恶意输入和越权访问 fail-closed。

---

## 10. E7 — DB / Domain / Kernel 解耦与数据安全

### 10.1 实施任务

1. 扫描 Kernel 公共 API 中的 `PgPool`、SQLite `Pool`、SQL row、ORM、Domain entity 和具体数据库错误类型。
2. 对每个表/写入路径维护唯一 owner；对每个跨组件 DTO 维护唯一 contract owner。
3. SQL、migration、事务和 row mapping 放在 DB adapter；领域规则放在 Domain/service；跨组件数据模型放在 contracts。
4. 分 bounded context 迁移，避免全仓一次性搬 SQL；每批保留旧/新行为 parity tests。
5. 复核 F2 ownership checker 的生产代码范围、测试 SQL 排除规则和新增写入路径；不通过 baseline 豁免掩盖问题。
6. 复核所有 workspace scope 查询、权限谓词、审计 append-only 规则、事务边界、并发锁和删除/废弃语义。
7. 对 KnowledgeStore、Ingestion、Context、Plugin Store、Runner Artifact、Retrieval 执行跨 workspace 负向测试。
8. 为数据库迁移补充从空库安装、逐版本升级、重复执行、失败回滚和 schema drift 测试。

### 10.2 验收

- Kernel contract 依赖树不含具体数据库 driver、Domain 实现或应用 crate。
- 每张受管表只有一个明确写入 owner。
- workspace scope 在 SQL 层强制执行，所有跨 workspace 负控通过。
- 所有迁移具有升级、失败回滚和兼容说明。

---

## 11. E8 — API 稳定化、SemVer 与供应链

### 11.1 API Inventory

逐 crate 记录：public modules/types/traits/functions、feature flags、错误类型、MSRV、平台条件、运行时依赖、编译期资源、license、当前稳定等级（internal / experimental / stable）。

### 11.2 SemVer 与兼容策略

1. 写 ADR，明确 SemVer、预发布阶段、弃用周期、兼容 facade、feature policy、MSRV、错误模型和数据契约版本。
2. 明确 `CONTRACT_PLANE_VERSION` 与各 typed contract module 的版本关系；additive module 不自动要求 plane major bump。
3. 采用 cargo-public-api 或等价工具保存 public API 基线，并在 CI 检查破坏性变化。
4. 建立 CHANGELOG、release notes、迁移指南和 Rust/OS/feature 支持矩阵。
5. 未经稳定性评审的 crate 保持 experimental，不得把 `0.2.0` 或 `publish=false` 描述为稳定 API。

### 11.3 远程 Git Consumer

1. 在仓库外创建新的临时 consumer repository。
2. 使用全新 `CARGO_HOME` 和空 Cargo/Git 缓存，固定远程 Git URL + commit SHA。
3. 验证 fetch、metadata、build、test、feature 组合和目标平台条件。
4. 覆盖核心 contracts、Runner、Retrieval Fusion、Tool State Machine、Report Contract 等目标包。
5. 保存 Rust 版本、OS、网络来源、commit SHA、日志和复现命令。
6. path dependency smoke 不能替代此门；远程 Git consumer 也不能替代 crates.io package 检查。

### 11.4 编译期资源交付

1. 按 crate 清点所有 workspace 外部资源（当前审计记录为 27 个 unique assets），逐项记录来源、许可证、大小、hash、更新频率和再分发权。
2. 为每个资源选择 crate-local include、asset package、build-time generation 或显式 runtime configuration。
3. 不允许独立 package 依赖 monorepo 根目录相对路径。
4. 用 `cargo package --list` 审核归档；解包到临时目录后执行独立编译与测试。
5. 扩展 `core_compile_asset_audit.py`，检查 package manifest 的资源声明、hash 与归档内容，而不仅是源码路径存在。

### 11.5 独立 Package 发布门

对 `retrieval-fusion`、`tool-state-machine`、`report-contract`、`runner-contracts` 和其他拟独立发布 crate，逐个 ADR 决定：保持仓库内独立 package、迁入 workspace、独立仓库或 crates.io 发布。选择依据包括依赖闭包、资源交付、版本节奏、MSRV、许可证、维护责任和消费者需求。不得为了 CI 简单而破坏三分架构 baseline。

### 11.6 验收

- API inventory 与兼容策略完整；public API diff 有 CI 门。
- 全新 Cargo 环境固定远程 revision 构建通过。
- package archive 含全部必需资源，解包后独立构建通过。
- 所有目标包的 MSRV、feature、平台和许可证声明有证据。

---

## 12. E9 — 大文件、依赖与工程质量

### 12.1 大文件治理

优先审计候选：

- `crates/agent-engine/src/agent_loop.rs`
- `crates/mcp-server/src/dispatch.rs`
- `crates/tool-engine/src/adapter/native_rust.rs`
- 后续扫描发现的高耦合模块。

每个文件先做函数/类型/状态/IO/DB/外部副作用清单和调用图，再补测试、拆单一职责模块、保留旧路径 re-export。不得为了行数而拆；不能降低耦合或无法独立测试时，记录保留理由。

### 12.2 依赖治理

对 `docs/RIP-CORE-DEPENDENCY-RISK.md` 中 unmaintained/yanked 项按上游安全公告、维护状态、升级窗口和实际引入路径逐项复核。每次升级必须记录 `cargo tree -i`、license、MSRV、API diff、序列化兼容、全量测试和性能影响。不得盲目替换 unsafe 依赖、局部 pin serde 家族或删除 Cargo.lock。

### 12.3 最终 CI 门禁

至少包括：

- Rust fmt、Workspace tests、Clippy `-D warnings`、独立 package fmt/test/clippy；
- Python tests、锁文件一致性、依赖锁定和明确的 STIX/互操作专项 job；
- Web typecheck、format、Vitest、production build；Playwright/视觉门按现有约定执行；
- 三分架构、五层依赖、领域耦合、F2 ownership、compile asset audit、external consumer smoke；
- PostgreSQL migration/conformance、SQLite/PG parity、backup restore smoke；
- API compatibility、package contents、fresh remote Git consumer；
- actionlint 与 workflow 权限/供应链审计。

所有 SKIP 必须带原因、环境、替代验证和责任人；未执行不等于通过。

---

## 13. E10 — Production Readiness 最终矩阵

| 领域 | 必须交付的实测证据 |
|---|---|
| 安装部署 | 全新环境部署、依赖检查、最小权限、配置校验、升级和卸载说明 |
| 数据库迁移 | 空库安装、逐版本升级、重复执行、失败回滚、schema drift 检查 |
| 多租户安全 | 所有查询/写入 workspace scope、跨租户负向测试、权限绕过测试 |
| 备份恢复 | 自动备份、备份完整性验证、异机恢复、行数/哈希对账、FTS/vector/index 重建 |
| 密钥管理 | secret 不进入日志/错误/Artifact；最小权限；轮换与撤销演练 |
| 可观测性 | trace/run/correlation ID、结构化日志、关键指标、审计链、告警阈值 |
| 执行安全 | subprocess 隔离、CPU/内存/磁盘/时间限制、网络策略、文件系统边界、取消和清理 |
| 并发容量 | 并发模型、队列积压、连接池、限流、背压、P95/P99、压力与 soak test |
| 故障恢复 | worker crash、数据库短暂不可用、外部模型不可用、对象存储故障、重启恢复演练 |
| 灾备 | RPO/RTO、恢复步骤、故障演练、依赖不可用时的降级策略 |
| 发布升级 | 兼容矩阵、migration ordering、回滚窗口、不可逆迁移说明、release checklist |
| 平台支持 | 对声明支持的 Linux/Windows/macOS 进行真实构建与 smoke test；未测平台明确不支持 |

最终结论必须区分 `PASS`、`FAIL`、`SKIP`、`NOT VERIFIED`。只有实际执行并留存日志/配置摘要/环境信息的项目才能标记 PASS。

---

## 14. E11 — 最终结项与维护移交

交付一份带日期和 Git revision 的最终报告，至少包含：

1. 所有 crate、Port、Adapter、contract、migration 和工具链交付清单；
2. 各阶段验收矩阵及每项证据路径；
3. 实际命令、操作系统、Rust/Python/Node/PostgreSQL 版本、commit SHA、测试通过/失败/ignored/SKIP 数量；
4. 远程 Git consumer、package archive、资源闭包、PG conformance、备份恢复和灾备演练证据；
5. API 稳定等级、SemVer、MSRV、平台/feature/许可证支持矩阵；
6. 未解决风险、明确不支持能力、后续维护 owner 和升级/回滚步骤；
7. 明确结论：`PRODUCTION READY` 或 `NOT PRODUCTION READY`，不得使用模糊措辞。

任何 P1 阶段未完成、任何生产矩阵没有实测证据或任何高风险未解释时，结论必须保持 `NOT PRODUCTION READY`。

---

## 15. 每批次必须执行的质量门

### 15.1 Rust / Workspace

```bash
cargo fmt --all -- --check
cargo test --offline --workspace --no-fail-fast
cargo clippy --offline --workspace --all-targets -- -D warnings
```

### 15.2 独立 packages

```bash
for p in retrieval-fusion tool-state-machine report-contract runner-contracts; do
  cargo fmt --manifest-path "crates/$p/Cargo.toml" -- --check
  cargo test --manifest-path "crates/$p/Cargo.toml" --offline
  cargo clippy --manifest-path "crates/$p/Cargo.toml" --offline --all-targets -- -D warnings
done
```

如果某 package 的实际 manifest/路径或 workspace 归属发生变化，以当前仓库事实更新命令，不得把不存在的 package 当作通过。

### 15.3 架构 / 数据 / 资源

```bash
python3 scripts/arch_three_way_check.py
python3 scripts/arch_dep_check.py
python3 scripts/arch_domain_coupling_check.py
python3 scripts/f2_contract_check.py ownership
python3 scripts/core_compile_asset_audit.py
python3 scripts/verify_gates.py --gate 5
bash scripts/core_external_consumer_smoke.sh
actionlint .github/workflows/ci.yml
git diff --check
```

### 15.4 Python / Web / 数据库

按 CI 锁定版本执行 Python tests、Web typecheck/format/Vitest/build、Playwright 相关门禁；对数据库专项执行隔离 PG migration/conformance、并发/负控、备份恢复。测试输出必须保存为本批次证据，不得仅引用历史日志。

### 15.5 结果记录格式

每个批次报告必须记录：

| 字段 | 内容 |
|---|---|
| Batch | 阶段与批次编号 |
| Revision | 开始/结束 HEAD；如未提交则说明工作区状态 |
| Changed paths | 修改/新增文件清单 |
| Protected paths | 检查过但未覆盖的用户改动 |
| Tests | 命令、通过、失败、ignored、SKIP |
| Security | workspace、权限、secret、输入边界结果 |
| Compatibility | 旧 API/旧 schema/旧消费者回归 |
| Risks | 未解决风险与影响 |
| Next | 下一批次及其前置条件 |

---

## 16. 最终验收清单

### 架构与 API

- [ ] Kernel / Domain / App 边界与依赖方向成立。
- [ ] Runner、Context、Plugin Ingestion、Retrieval、Report、Media 均有稳定 contracts 和可替换 Adapter。
- [ ] 所有公开 contract 有版本、错误语义、MSRV、feature、平台和兼容策略。
- [ ] DB / Domain / Kernel 无不合理类型泄漏；写入 owner 唯一。

### 行为与安全

- [ ] Runner crash/timeout/cancel/race/replay/artifact conformance 全通过。
- [ ] Context budget/权限/缓存失效/跨 workspace conformance 全通过。
- [ ] Plugin parser/source/license/provenance/dry-run/批次原子性 conformance 全通过。
- [ ] Retrieval SQLite/PG 权限和分页 parity、固定语料质量门达标。
- [ ] Report Renderer 与 Document/Media 输入安全和端到端测试通过。
- [ ] 数据迁移、并发、幂等、审计、备份恢复有实测证据。

### 消费与供应链

- [ ] 全新 CARGO_HOME 固定远程 Git revision consumer 通过。
- [ ] 所有独立 package 资源完整，解包后可独立构建。
- [ ] API compatibility、SemVer、CHANGELOG、迁移指南和支持矩阵完成。
- [ ] CI 所有门禁通过，所有 SKIP 均有明确理由和替代验证。

### 生产就绪

- [ ] 部署、升级、回滚、权限、密钥轮换和撤销演练完成。
- [ ] 监控、日志、trace、告警、容量和压力测试完成。
- [ ] 故障恢复、备份恢复、RPO/RTO 和灾备演练完成。
- [ ] 所有生产矩阵均有证据；未验证能力已明确标注不支持。

### 结项判定

- [ ] 所有 P1 阶段完成并有证据。
- [ ] 最终报告已更新到当前 revision。
- [ ] 用户明确批准发布/提交动作后，才执行 commit/push；否则保持工作区原状。

---

## 17. 相关文档

- [当前工程实施状态](RIP-CORE-IMPLEMENTATION-STATUS.md)
- [既有完整交接与完成计划](HANDOVER-RIP-CORE-COMPLETION.md)
- [Runner Port](RIP-CORE-RUNNER-PORT.md)
- [Knowledge Source Store / Parser Port](RIP-CORE-KNOWLEDGE-SOURCE-STORE-PORT.md)
- [Context Manifest Store Port](RIP-CORE-CONTEXT-MANIFEST-STORE-PORT.md)
- [Retrieval Port](RIP-CORE-RETRIEVAL-PORT.md)
- [Retrieval Fusion](RIP-CORE-RETRIEVAL-FUSION.md)
- [Report Contract](RIP-CORE-REPORT-CONTRACT.md)
- [Tool State Machine](RIP-CORE-TOOL-STATE-MACHINE.md)
- [Knowledge Store v2 contract](../crates/knowledge-contracts/contracts/knowledge-store-v2.md)
- [Ingestion v2 contract](../crates/knowledge-contracts/contracts/ingestion-v2.md)
- [Compile-time asset audit](RIP-CORE-COMPILE-ASSET-AUDIT.md)
- [Dependency risk ledger](RIP-CORE-DEPENDENCY-RISK.md)
- [Kernel / Domain / App modularization](RIP-MODULARIZATION.md)

