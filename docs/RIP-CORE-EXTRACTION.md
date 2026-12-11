# RIP 核心能力提取清单（跨项目复用评估）

> 这份文档回答一件事：RIP 的这些代码，哪些能整块搬到别的项目去用、搬走要付多少代价、代价里有没有承担不起的部分。
> 读者是手上另有一个项目（代码开发类或视频剪辑类）的负责人，只读一次、不提问。
> 结论全部对应到仓库内的真实文件与行号，可用第十六节的命令复算。

| 项 | 值 |
| --- | --- |
| 状态 | 审计基线；直接复用清单仍需逐项验收 |
| 日期 | 2026-12-10 |
| 适用版本 | Git HEAD `d9155892`；工作树含未提交改动 |
| 相关 | `docs/RIP-DOC-IA-SPEC.md`（结构判据）、`docs/DOC-STANDARD.md`（数字口径） |

## 一、怎么读这份清单

### 1.1 这是什么，不做什么

这是什么：一份「能力 → crate → 可搬性 → 改造代价 → 阻塞点」的对照表，以及每一项的代码落点。它评估的是**内核层**（可复用引擎）与**领域层**（RIP 自有知识模型）的分离成本。

不做什么：不含新功能设计、不含重构计划、不含排期。它也不评估派生产物（React 工作台、Python worker、迁移脚本）的可搬性，只评估 Rust crate。

怎么用：先读 1.2 的三分判据与 1.4 的估算口径（两分钟），再看第二节总表判断目标能力落在哪一档，最后跳到对应能力小节看剥离动作与接入步骤。只想知道「能不能拿」的读者看完第二节即可停；要动手搬的读者再读第十四与十五节。

### 1.2 三分判据（每条一句话）

| 结论 | 判据（一句话） |
| --- | --- |
| 直接可复用 | 生产代码里没有 RIP 专有词汇，改依赖坐标即可编译（成本有 path 坐标与公开坐标两档，见本节末） |
| 抽 trait 后可复用 | 核心算法与 RIP 词汇同处一文件，需先删词汇面再换数据源 |
| 不建议复用 | 该 crate 的存在理由就是 RIP 的数据模型，搬走等于重写 |

「红队语义」（指与渗透测试、漏洞研究业务直接绑定的词汇与数据结构，搬到别的项目里没有意义）在本文一律用「RIP 专有词汇」指代。

**「改依赖坐标」的成本两档**：

- 第一档：同 workspace 内改 path 坐标指向副本目录。实测 0 字节业务代码改动即可编译（[RIP-CORE-COMPILE-PROOF.md](RIP-CORE-COMPILE-PROOF.md) 第五节）。
- 第二档：新项目要把它**发布/复用为独立依赖**。得先把 crate 抽成独立 workspace 成员，并维护自己的 Cargo.lock 与版本，成本远高于第一档。

本文「直接可复用」指第一档；对外承诺复用前必须说明是哪一档。

「RIP 专有词汇」的机器口径：正则 `rtis|red.?team|红队|pentest|vuln|wsw` 在 `src/` 下**非注释生产代码行**的命中数。用词命中而非语义判断，是因为它可复算；语义判断放在逐能力小节里人工说明。

**已知盲区（2026-12-10 补）**：该正则不含项目自身名 `rip`，所以「0 命中」证明的是「没写 rtis」，不等于「代码里没有 RIP 印记」。

补测正则 `\brip\b` 后，五个直接可复用 crate 的**生产代码**共 5 处命中：

- `crates/tool-registry/src/bin/rp-tool.rs:349` 到 `:351`：三个 MCP 通道名
- `crates/tool-registry/src/validate.rs:579`：`provenance.origin` 词表
- `crates/plugin-registry/src/source/mcp_server.rs:80`：MCP clientInfo 名

五处都是字面量，不影响可编译性与依赖方向，改名即可；判据与负控见 [RIP-CORE-COMPILE-PROOF.md](RIP-CORE-COMPILE-PROOF.md) 5.2。

### 1.3 六列表格每一列的口径

| 列名 | 填什么 | 不填什么 |
| --- | --- | --- |
| 能力 | 一句话功能名，不带批次代号 | 交付批次、阶段编号 |
| 现有 crate | 仓库内的 crate 名，多个用加号连接 | 目录路径 |
| 通用性 | 判据结论三值：通用、需剥离、强绑定 | 主观评价（如「较好」） |
| 跨项目复用方式 | 搬运动作：复制、删哪块、换哪个数据源 | 收益描述 |
| 改造量 | must-edit 文件数 + 生产代码行数 | 百分比、人天 |
| 阻塞点 | 具体依赖名或具体语义 | 「有一定耦合」 |

### 1.4 改造量的估算方法与误差

估算方法三步，可复算：

1. 用 1.2 的正则扫 `crates/<c>/src`，得到**命中行数**（含注释）与**生产代码命中行数**（排除以 `//`、`///`、`/*`、`*` 开头的行，并排除 `#[cfg(test)]` 之后的模块体）。
2. `must-edit 文件数` = 有生产代码命中的文件数，加上被删文件的整文件（如整文件都是 RIP 词汇的源）。
3. 行数取「生产代码命中行数」为下界、「命中文件总行数」为上界，表里填下界，小节里给上下界。

口径的一个已知偏差：正则会把 `vulnerability`、`vuln` 这类通用英文词也计入，而它们出现在停用词表、数据源字段名里时与 RIP 语义无关（例如 `crates/context-broker/src/score.rs:209` 的停用词表）。这类行在表里仍计入下界，因此下界在个别 crate 上偏高十到十余行；逐能力小节已逐条注明哪几行属于这种情况。

误差：下界偏乐观，因为它只数词汇命中行，不数因类型改名而连带修改的调用点。这类连带修改（重命名后要跟着改的调用点）的行数本次未逐处统计，因此下界只给出方向不含倍数；取保守档时请用上界。上界（文件总行数）偏悲观，因为并非整文件都要改。两个数都给出，读者可自选。

三个动作名词在这里各有定指：「剥离」（把 RIP 专有语义从代码里摘出去，使该模块不再引用这些词汇）、「接入方式」（搬过去之后，新项目用什么数据与配置喂给它）、「阻塞点」（搬走之前必须先解决的依赖、外部二进制或数据格式，不解决就编不过或跑不起来）。三者是三个不同的问题，分开写。

## 二、六列总表

| 能力 | 现有 crate | 通用性 | 跨项目复用方式 | 改造量 | 阻塞点 |
| --- | --- | --- | --- | --- | --- |
| 工具清单注册与校验 | tool-registry | 通用 | 复制 crate，换 manifests 目录 | 0 文件 0 行 | 依赖 database 与 domain |
| 工具执行状态机与适配器 | tool-engine | 需剥离 | 复制 crate，删 B5 形状分支 | 1 文件 5 行 | 适配器内置两个 RIP 工具 id |
| 运行节点派发与健康探测 | runtime-gateway | 通用 | 复制 crate，改 NodeId 来源 | 0 文件 0 行 | 依赖 tool-engine 与 database |
| 审计事件流与补偿缓冲 | audit-engine | 通用 | 复制 crate，改 action 词表 | 0 文件 0 行 | 仅依赖 database 与 domain |
| 上下文装配与预算分配 | context-broker | 需剥离 | 复制 crate，删 rtis 源 | 6 文件 54 行 | 含 517 行整文件 RIP 源 |
| 插件注册与插件运行时 | plugin-registry | 通用 | 复制 crate，换 source 类型 | 0 文件 0 行 | 清单 schema 需随项目改 |
| 插件知识摄取 | plugin-runtime | 需剥离 | 复制 crate，删三类摄取 | 2 文件 30 行 | 摄取白名单写死 RIP 三类 |
| 知识层 trait 契约 | knowledge-contracts | 通用 | 整 crate 复制 | 0 文件 0 行 | 无反向依赖，最干净 |
| 报告中间表示与渲染 | report-engine | 需剥离 | 复制 crate，改 IR 词表 | 7 文件 44 行 | IR 字段与报告类型绑 RIP |
| 检索原语（BM25 与向量） | search-engine | 需剥离 | 复制 crate，删 overlay 链路 | 5 文件 68 行 | 索引构建绑 RIP 导出格式 |
| 检索融合原语（RRF 与 MMR） | knowledge-orchestrator | 需剥离 | 抽出 4 个函数单独成 crate | 1 文件 4 函数 | 函数签名绑 PgPool 与 RIP 过滤 |
| 工作流断点续跑 | workflow-engine | 通用 | 复制 crate，换图 DSL | 1 文件 1 行 | 依赖 context-broker |
| 纯类型域模型 | domain | 需剥离 | 复制 crate，删两类知识枚举 | 2 文件 14 行 | 两个枚举整体是 RIP 领域 |
| 文档与媒体通道编排 | document-router | 需剥离 | 复制 crate，改通道表 | 1 文件 0 行 | 复用 tool-engine 公开 API |

说明两处容易误读的格子：`tool-engine` 的 5 行在一个 729 行文件里，删掉后该文件仍要保留其余形状逻辑；`knowledge-orchestrator` 的 4 个函数所在文件 784 行，函数本身净约 180 行，搬走时值得单独成 crate 而不是整 crate 复制。

## 三、工具注册与工具执行（tool-registry + tool-engine）

### 3.1 现有实现位置

- 清单校验主入口：`crates/tool-registry/src/validate.rs:1233`（`validate_static`）、`:1257`（版本可比较性）、`:1303`（secrets 声明）。
- 注册与查询：`crates/tool-registry/src/lib.rs:79`（`register`，九条串接），`:103`（`probe_health`），`:111`（`discover`），`:116`（`query`），`:121`（`schemas`）。
- 容器与存储：`crates/tool-registry/src/lib.rs:44`（`Registry` 结构体），`crates/tool-registry/src/store.rs`（403 行，表读写）。
- 执行状态机：`crates/tool-engine/src/lib.rs:148`（`Engine`），`:165`（`submit`），`:318`（`submit_correlated`），`:399`（`request_cancel`），`:423`（`drive`），`:722`（`run_status`）。
- 执行策略纯函数：`crates/tool-engine/src/policy.rs:1310`（`decide`，R0 到 R7 瀑布，零 IO），`:1278`（`derive_target`）。
- 适配器五个子模块：`crates/tool-engine/src/adapter/mod.rs:13` 到 `:17` 依次声明 egress_proxy、native_rust、podman_host、python_worker、structured_output。

### 3.2 对外 API 面

- `Registry::register(&Value) -> Result<Registered, RegistryError>`：入参是清单 JSON 原值，出参是登记结果，调用方不需要懂表结构。
- `Registry::query(...)` 与 `Registry::discover(...)`：按族、状态、关键字取清单，是上下文装配与工作台共用的读面。
- `Engine::submit(&Value) -> ...`：提交一次工具运行，返回运行 id 与初始状态；`Engine::drive` 负责推进状态机。
- `policy::decide(&DecisionInput) -> RuntimeDecision`：纯函数，不碰数据库，可直接单元测试，这是最有复用价值的单点。

### 3.3 剥离红队语义要动什么

生产代码命中共 5 行，全在 `crates/tool-engine/src/adapter/structured_output.rs`（19、112、144、227、228）。内容是 `rip.kb.rtis` 与 `rip.kb.eri` 两个工具 id 的专属参数整形分支 `shape_task_b5`，这块整段删除。

函数体不计入那 5 行命中，实际删除约 60 行。删后该文件其余形状逻辑（另外 40 多个工具 id）完好。

`tool-registry` 生产代码 0 命中，`crates/tool-registry/src/health.rs` 里 1 处提及是注释（提到工具名 `rip.wsw.browser`），可留可改。

配套要删的是两个清单文件：`manifests/tools/rip.kb.rtis.json` 与 `manifests/tools/rip.kb.eri.json`；以及它们引用的外部二进制（rt 命令行、bridge-gate）。

### 3.4 接入方式

代码开发项目：

1. 复制 `crates/tool-registry` 与 `crates/tool-engine`，`Cargo.toml` 里把 `database`、`domain` 换成项目自己的存储与类型 crate。
2. 把 `manifests/tools/` 换成「lint、格式化、测试、构建、依赖审计」这五族的清单，schema 不动（`schemas/tool-manifest/v1.json` 的 13 族枚举里已有 `source_code` 与 `utility`）。
3. `policy::decide` 直接当「这条命令该不该在沙箱里跑」的判定函数用，入参是命令、参数、目标路径，不需要改一行。

视频剪辑项目：

1. 同一套引擎当渲染任务队列用：一次 ffmpeg 调用就是一个工具运行，复用状态机八态与取消语义。
2. 清单里 `document` 族已覆盖 ffmpeg、ffprobe、ImageMagick、Tesseract，`rip.media.probe` 与 `rip.media.frames` 现成可用（见第十三节）。
3. 采纳理由：渲染任务需要「排队、推进、超时、取消、产物登记」，这四件事是 tool-engine 的现成能力，重写要两周。

### 3.5 改造量与估算

- `tool-registry`：src 3548 行 10 文件，tests 1298 行 4 文件，生产代码命中 0 行。改造量 0 文件 0 行。
- `tool-engine`：src 15805 行 21 文件，tests 10680 行 18 文件，生产代码命中 5 行 1 文件。改造量 1 文件 5 行（下界），上界 729 行（该文件总行数）。
- 估算方法见 1.4；两 crate 的反向依赖分别为 14 与 10（见第十六节命令），说明它们被大量 crate 引用，搬走时这些引用方也要跟着改。

## 四、运行节点派发与健康探测（runtime-gateway）

### 4.1 现有实现位置

- `crates/runtime-gateway/src/lib.rs:109`（`Gateway`），`:245`（`dispatch`），`:279`（`probe_and_resume`），`:307`（`recover_waiting_runs`）。
- `crates/runtime-gateway/src/lib.rs:66`（`DispatchOutcome`，两值：`Queued` 与 `WaitingForRunner`）。
- 探测实现：`crates/runtime-gateway/src/heartbeat.rs`，三种探针 `HeartbeatProbe`、`CommandProbe`、`SwitchProbe`，默认间隔 `DEFAULT_PROBE_INTERVAL` 600 秒（`:22`）。

### 4.2 对外 API 面

`Gateway::dispatch(&Value) -> Result<DispatchOutcome, GatewayError>`：入参是一个提交信封，出参是「已排队」或「等 runner」。它把「目标节点离线」这个分支从引擎里抽出来，引擎因此不需要知道节点存在。

`probe_and_resume(run_id)`：探测节点回来之后把挂起的运行推回队列，这是整个 crate 的核心价值，代码只有 30 行但状态推演复杂。

### 4.3 剥离红队语义要动什么

生产代码命中 0 行，`crates/runtime-gateway/src/` 三个文件里没有任何 RIP 词汇。唯一要换的是节点身份来源：`domain::node::RuntimeNode`（`crates/domain/src/node.rs`）。

### 4.4 接入方式

代码开发项目与视频剪辑项目同构，都是「一台机器上跑重活、机器可能睡着」：

- 把「节点」映射成「构建机」或「渲染机」，`dispatch` 的语义不变。
- 视频剪辑项目的额外收益：渲染机常常是临时开机的云实例，`probe_and_resume` 正好处理「机器起来之前任务已经提交」。

### 4.5 改造量与估算

src 789 行 3 文件，tests 1338 行 3 文件，生产代码命中 0 行 → 改造量 0 文件 0 行。反向依赖 3 个 crate，是这个清单里耦合面最小的可复用件之一。

## 五、审计事件流与补偿缓冲（audit-engine）

### 5.1 现有实现位置

- `crates/audit-engine/src/lib.rs:56`（`AuditEngine`），`:72`（`new`），`:80`（`emit`），`:90`（`emit_best_effort`），`:108`（`flush`），`:138`（`trace`），`:155`（`trace_by_trace_id`）。
- 缓冲上限 `BUFFER_CAP = 1024`（`:18`），写失败的处置在 `push_capped`（`:125` 附近）。
- 落表语句在 `:180`（`INSERT INTO audit_event`）。
- action 词表在 `:23` 起的 `plugin_actions` 模块，共 13 个常量。

### 5.2 对外 API 面

`emit(event: AuditEvent) -> DbResult<i64>`：写成功返回行 id，写失败返回错误，调用方决定是否降级。
`emit_best_effort(event) -> bool`：永不返回错误，写失败进有界缓冲，返回是否直接落库。这是审计旁路的核心约定：审计写失败不得中断业务。
`trace(correlation_id)` 与 `trace_by_trace_id(trace_id)`：按两条链路维度取回事件序列。

### 5.3 剥离红队语义要动什么

生产代码命中 0 行。要改的只有 `plugin_actions` 那 13 个常量（`plugin.install`、`plugin.knowledge.review` 等），换成新项目的动作名即可，机制不动。

### 5.4 接入方式

两个项目都直接可用，且用法相同：把「谁在什么时候对哪个对象做了什么」写进一张只追加表，事后按 correlation id 串起来。

- 代码开发项目：记录「谁触发了构建、改了哪个分支、哪次自动修复」。
- 视频剪辑项目：记录「哪个素材被替换、哪次导出被取消、成片哈希」。

### 5.5 改造量与估算

src 348 行 1 文件，单元测试在 `lib.rs` 内（5 条），独立 tests 目录 0 文件，生产代码命中 0 行 → 改造量 0 文件 0 行。反向依赖 7 个 crate。

## 六、上下文装配与预算分配（context-broker）

### 6.1 现有实现位置

- 装配主入口：`crates/context-broker/src/assemble.rs:132`（`assemble`），`:665`（`expand`，按需展开 L3），`:797`（`manifest`，清单落库）。
- 源端口（trait）：`crates/context-broker/src/source.rs`（`ContextSource`：`candidates`、`candidates_for_task`、`load`、`brief_for`）。
- 清单持久化端口：`crates/context-broker/src/manifest.rs`（`ContextManifestStore`），默认实现仍是 SQLite `ManifestStore`。
- 七个源实现：`crates/context-broker/src/sources/` 下 artifact、curated_knowledge、knowledge、plugin、registry、rtis、rulepack 七个文件，全部声明在 `crates/context-broker/src/sources/mod.rs:8` 到 `:14`（文件共 14 行）。
- 预算策略：`crates/context-broker/src/policy.rs:129`（`BudgetPolicy`），`:189`（`default_for`），`:382`（`allocate`）；七个预算分量在 `:43` 起的 `BudgetComponent`。
- 打分：`crates/context-broker/src/score.rs:456` 行内，权重常量 `W_FAMILY_MATCH` 等五个。
- 缓存与过期：`crates/context-broker/src/cache.rs:38`（`TTL_CATALOG` 600 秒）、`:41`（`TTL_KNOWLEDGE` 3600 秒）、`:44`（`TTL_SCHEMA` 86400 秒）、`:47`（`TTL_RTIS` 600 秒）。
- 清单持久化：`crates/context-broker/src/manifest.rs`（331 行，三表只追加）。

### 6.2 对外 API 面

`Broker::assemble(&AssembleRequest) -> Result<AssembledContext, ContextBrokerError>`：入参是一个意图查询加预算，出参是分好层的上下文加预算报告加引用清单。这是「给模型喂什么」的唯一入口。

`ContextSource` trait 把「从哪取候选」和「怎么装配」分开；`ContextManifestStore` 又把「如何保存装配清单」和「如何装配」分开。新项目可以分别注入自己的数据源与 Manifest Store，但 DTO 和词表仍依赖 context-broker/domain。

### 6.3 剥离红队语义要动什么

生产代码命中 54 行、6 文件，是这份清单里最重的一项：

- `crates/context-broker/src/sources/rtis.rs` 整文件 517 行，全部是 RIP 前身知识库的子进程适配（`RtisSource` 在 `:159`，`search_with_status` 在 `:262`，`get_poc` 在 `:321`，超时 `RTIS_TIMEOUT` 5 秒在 `:28`）。整文件删除。
- `crates/context-broker/src/sources/mod.rs:13` 的 `pub mod rtis;` 与对应 re-export。
- `crates/context-broker/src/lib.rs` 里 4 行 re-export（`RtisSource`、`RtisProtocol`、`RTIS_SOURCE_ID` 等）。
- `crates/context-broker/src/cache.rs:47` 的 `TTL_RTIS` 常量与两处使用（`:200`、`:398`）。
- `crates/context-broker/src/score.rs:209` 到 `:212` 的 4 行，内容是查询停用词表里的 `vulnerability`、`vulnerabilities`、`vuln`、`vulns`；它们是通用英文词，删不删都不影响语义，保留亦可。
- `crates/context-broker/src/bin/rp-context.rs` 里 9 行命令行参数。

删完之后剩六个源里的五个（artifact、curated_knowledge、knowledge、plugin、registry、rulepack），装配、预算、打分、缓存、清单五套机制完整保留。

### 6.4 接入方式

代码开发项目：

1. 实现一个 `CodebaseSource`，`candidates` 从代码索引里按符号名、路径、注释取候选，`load` 返回文件片段。
2. 实现一个 `DocSource`，接项目文档与规范文件。
3. 预算策略直接沿用七分量默认值：`policy.rs:105` 的 `default_shares` 给的就是「目录少、知识多、留出力」的通用配比。

视频剪辑项目：

1. 实现一个 `AssetSource`，`candidates` 按镜头描述、时间码、标签取素材，`load` 返回素材元数据摘要而不是整段视频（对应它「正文永不预装」的设计）。
2. `expand` 的按需展开正好对应「先给缩略图，需要时才取原片」，这个两段式是现成的。

### 6.5 改造量与估算

src 7258 行 20 文件，tests 4922 行 13 文件，生产代码命中 54 行 6 文件。改造量 6 文件 54 行（下界），其中含 1 个整文件 517 行（`crates/context-broker/src/sources/rtis.rs`）。

上界 1978 行，即这 6 个命中文件的总行数。

| 命中文件 | 行数 |
| --- | --- |
| `crates/context-broker/src/sources/rtis.rs` | 517 |
| `crates/context-broker/src/cache.rs` | 491 |
| `crates/context-broker/src/score.rs` | 456 |
| `crates/context-broker/src/bin/rp-context.rs` | 419 |
| `crates/context-broker/src/lib.rs` | 81 |
| `crates/context-broker/src/sources/mod.rs` | 14 |

装配主文件 `crates/context-broker/src/assemble.rs` 1315 行不在命中文件里，可整文件保留，这也是上界只有 1978 而非 3293 的原因。

## 七、插件注册与插件运行时（plugin-registry + plugin-runtime）

### 7.1 现有实现位置

- 静态链与状态机：`crates/plugin-registry/src/lib.rs:225`（`StaticChain`），`:306`（`discover`），`:336`（`validate`），`:392`（`install`）。
- 十二态枚举：`crates/plugin-registry/src/lib.rs:76`（`PluginState`，从 `Discovered` 到 `Uninstalled`）。
- 清单校验：`crates/plugin-registry/src/validate.rs:849`（`validate`），`:937`（`validate_document`）。
- 校验和与锁：`crates/plugin-registry/src/checksums.rs`（fail-closed 设计），`crates/plugin-registry/src/lock.rs`（211 行，`PluginLock`、`PinnedRef`、`TrustLevel`）。
- 运行期生命周期（`crates/plugin-runtime/src/lib.rs`）：`:312`（`PluginRuntime`）、`:401`（`install`）、`:656`（`enable`）、`:717`（`disable`）、`:773`（`uninstall`）。
- 另三个：`:834`（`update_check`）、`:927`（`upgrade`）、`:248`（`transition_allowed` 纯函数跃迁表）。
- 知识摄取：`crates/plugin-runtime/src/ingest.rs`（4547 行），`RTIS_CONTENT_KINDS` 在 `:71`，主入口 `ingest_knowledge_source` 在 `:217`。

### 7.2 对外 API 面

`PluginRuntime::install / enable / disable / uninstall`：四动作加一个 `upgrade`，每个动作自动写审计（走第五节的 `plugin_actions` 词表）。
`transition_allowed(action, from) -> Option<PluginState>`（`lib.rs:248`）：纯函数跃迁表，是最容易单独测试与复用的一小块。
`StaticChain::validate`：静态检查链，把「清单合规、校验和一致、版本兼容」三件事在一个入口判完。

### 7.3 剥离红队语义要动什么

- `plugin-registry` 生产代码命中 0 行（2 处命中都在 `crates/plugin-registry/src/lock.rs` 的测试数据里，插件 id 字面量）。改造量为 0。
- `plugin-runtime` 生产代码命中 30 行 2 文件，29 行集中在 `crates/plugin-runtime/src/ingest.rs`，另 1 行是 `crates/plugin-runtime/src/lib.rs:55` 的 re-export。
- `ingest.rs` 里要删的是：`RTIS_CONTENT_KINDS` 常量（`:71`，三值 `poc`、`skill_md`、`method_case`）、它在 `:313` 到 `:318` 的过滤分支、`collect_rtis_items`（`:2442`）、`load_rtis_meta_overlay`（`:2914`）。
- 这 29 行里有 14 行是 CISA KEV 数据源里的 `vulnerabilities` 字段名（`:996` 到 `:1196`），属于任何漏洞数据源都会有的通用英文词，不随 RIP 一起删除。
- 删掉三类摄取白名单后，`crates/plugin-runtime/src/ingest.rs` 的通用摄取管线（文档、目录条目、候选元数据四类）保留。

### 7.4 接入方式

代码开发项目：

1. 复制 `plugin-registry`，把六类插件（knowledge、tool、project、agent、workflow、integration）的 `source` 类型从 `local_dir` 换成 `git_repo`，清单 schema 不动。
2. `StaticChain` 的 checksums 与 lock 现成可当「依赖锁文件」用。

视频剪辑项目：

1. 复制 `plugin-registry` 当「素材包与预设包」的安装器：一个 LUT 包、一个字幕样式包就是一个插件，十二态里的 `Installed`、`Disabled`、`UpdatePending` 全部对得上。
2. `plugin-runtime` 的 `upgrade`（`:927`）带着回滚分支，正好对应素材包换版本的要求。

### 7.5 改造量与估算

- `plugin-registry`：src 4471 行 13 文件，tests 1132 行 2 文件，生产代码命中 0 行 → 改造量 0 文件 0 行。
- `plugin-runtime`：src 11800 行 19 文件，tests 4294 行 10 文件，生产代码命中 30 行 2 文件 → 改造量 2 文件 30 行（下界）。
- 上界 5864 行，即两个命中文件总行数：`crates/plugin-runtime/src/ingest.rs` 4547 加 `crates/plugin-runtime/src/lib.rs` 1317。实际只改 30 行所在的两段与一行 re-export。

### 7.6 2026-12-10 Store Port 实施更新

在原审计快照之后，Plugin Knowledge Source 已完成第一阶段的存储适配抽取：

- `crates/plugin-runtime/src/ingest.rs` 现在负责 Manifest 校验、内容类型路由、Parser 编排和批次组装；解析器/来源收集代码已位于 `ingest/` 子模块。
- `KnowledgeSourceStore` trait、`IngestBatch` 与 `IngestWriteReport` 定义了来源权益校验和批次持久化边界。
- `ingest_knowledge_source_with_store` 允许调用方注入自有 Adapter；旧 SQLite `Pool` 入口继续兼容。
- 原 SQLite SQL、事务、幂等、changed 统计与 Nuclei 快照对账（将本次快照与已存条目比较并标记缺失项）移至 `crates/plugin-runtime/src/ingest/sqlite_store.rs`。
- `crates/plugin-runtime/tests/knowledge_source_store_port.rs` 以外部 integration-test crate 实现内存 Adapter，并实际解析 Markdown fixture 后接收批次。

这不是独立 SDK 完成声明：Parser/Collector、DTO 和 RuntimeError 仍属于
plugin-runtime；来源读取仍存在 RTIS/Nuclei SQLite 格式耦合；事务、dry-run 和
来源权益要求还需 Adapter conformance suite。细节与验收边界见
[RIP-CORE-KNOWLEDGE-SOURCE-STORE-PORT.md](RIP-CORE-KNOWLEDGE-SOURCE-STORE-PORT.md)。

## 八、知识层 trait 契约（knowledge-contracts）

### 8.1 现有实现位置

- 十个契约的注册表：`crates/knowledge-contracts/src/lib.rs:50`（`CONTRACTS`），`:64`（`CONTRACT_PLANE_VERSION`，当前 `1.0.0`）。
- 十个 trait，每个一文件，路径前缀都是 `crates/knowledge-contracts/src/`：

| 文件 | trait 声明行 |
| --- | --- |
| `knowledge_store.rs` | 23 |
| `ingestion.rs` | 27 |
| `entity_relation.rs` | 29 |
| `evidence.rs` | 25 |
| `knowledge_graph.rs` | 25 |
| `retrieval.rs` | 24 |
| `context.rs` | 24 |
| `memory.rs` | 30 |
| `version.rs` | 24 |
| `evaluation.rs` | 24 |
- 契约文档内嵌：`crates/knowledge-contracts/src/lib.rs:70`（`contract_docs`，用 `include_str!` 把 `contracts/*.md` 编进二进制，离线可校验）。

### 8.2 对外 API 面

以 `Retrieval` 为例，三个方法：`search(&Value) -> Result<Vec<Value>, ContractError>`、`fuse(...)`、`diversify(..., lambda: f32)`。入参出参都是 `serde_json::Value`，这是刻意的：契约不绑定具体结构体，实现方可以自由定义自己的类型。

配套一个检查器（`crates/knowledge-contracts/src/bin/`），交叉核对「文档版本等于代码版本、必需章节齐全、每个 trait 方法在文档里出现」。

### 8.3 剥离红队语义要动什么

生产代码命中 0 行。`crates/knowledge-contracts/src/retrieval.rs` 里那一处提及是注释，列举「检索现状分散在哪些 crate」。反向依赖 0 个 crate，是整个 workspace 里唯一没人依赖的 crate。

### 8.4 接入方式

这是这份清单里最「即插即用」的一项，两个项目都能直接整 crate 复制：

1. 复制 crate，`CONTRACTS` 数组按新项目的域改（比如把 `knowledge_graph` 换成 `asset_graph`）。
2. 每个 trait 写一份 `contracts/<name>.md` 文档，`contract_docs` 会自动把它编进去，检查器随即生效。
3. 采纳理由：「契约先于实现」这件事在小项目里最容易被跳过，而它的代价是改一处接口要动五个调用方。这套骨架把这件事固化成可机器检查的形式。

### 8.5 改造量与估算

src 792 行 14 文件，tests 157 行 1 文件，生产代码命中 0 行 → 改造量 0 文件 0 行。它的成本不在代码，在写十份契约文档。

## 九、报告中间表示与渲染（report-engine）

### 9.1 现有实现位置

- Report IR（报告中间表示：报告的结构化中间层，渲染器只读它、不读业务数据）：`crates/report-engine/src/ir.rs:71`（`ReportIr`），`:284`（`from_json`），`:269`（`validate_ir`）。
- 报告类型词表：`crates/report-engine/src/ir.rs:38`（`REPORT_KINDS`，三值）。
- 七种渲染器，路径前缀都是 `crates/report-engine/src/render/`：

| 渲染器 | 入口行 | 渲染器 | 入口行 |
| --- | --- | --- | --- |
| `markdown.rs` | 12 | `docx.rs` | 256 |
| `html.rs` | 13 | `pdf.rs` | 455 |
| `json.rs` | 10 | `svg.rs` | 40 |
| `sarif.rs` | 44 |  |  |
- 质量自检：`crates/report-engine/src/qc.rs:113`（`qc_pdf`）、`:281`（`qc_docx`）、`:403`（`qc_sarif`）。
- 字体与 PDF 底层：`crates/report-engine/src/fonts.rs`（`discover_system_fonts`），`crates/report-engine/src/ooxml.rs`（`OoxmlZip`、`crc32`）。

### 9.2 对外 API 面

七个渲染函数签名统一为「入 IR，出字节或字符串」：`render_markdown(&ReportIr) -> String`、`render_pdf(&ReportIr, &[FontSource]) -> Vec<u8>` 等。crate 文档声明纯函数零 IO，同一份 IR 两次渲染字节一致，这让它可以被当成纯函数测试。

`validate_ir(&ReportIr)`：渲染前先校验词表与引用前缀，把「报告写错」挡在渲染之前。

### 9.3 剥离红队语义要动什么

生产代码命中 44 行 7 文件，是第二重的一项：

- `crates/report-engine/src/ir.rs` 11 行：`rtis_ref` 字段（`:173`）、`RTIS_REF_PREFIX`（`:59`）、`EVIDENCE_URI_PREFIXES` 里的 `rtis://`（`:62`）、`REPORT_KINDS` 三值里的 `src_vuln_report` 与 `pentest_report`（`:38`）。
- `crates/report-engine/src/qc.rs` 12 行：质检项里按报告类型分支的判断。
- 七个渲染文件各 4 到 5 行：`rtis_ref` 的透传段（如 `crates/report-engine/src/render/docx.rs:94`、`crates/report-engine/src/render/sarif.rs:105`、`crates/report-engine/src/render/markdown.rs:159`），每处三到五行。

删完全部透传段之后，七种渲染器的骨架、OOXML 打包、PDF 排版、字体子集化（`subsetter`、`skrifa`）四块重资产完整保留，这几块自己写要几个月。

### 9.4 接入方式

代码开发项目：

1. `ReportIr` 的 `findings` 换成 `issues`（一个问题一条），`severity` 五态词表直接沿用。
2. `REPORT_KINDS` 改成 `code_review`、`dependency_audit`、`release_note` 三值。
3. 渲染器不动：SARIF 输出可以直接喂给 GitHub 代码扫描面板，这是现成的最大收益。

视频剪辑项目：

1. `ReportIr` 当「审片单」用：`findings` 换成「问题镜头」，`attack_paths` 换成「修改建议链」，`coverage.dimensions` 换成「检查维度」（画面、音频、字幕、色彩）。
2. `render_pdf` 与 `render_docx` 直接产出交付给客户的审片报告；`render_attack_path_svg`（`crates/report-engine/src/render/svg.rs:40`）改数据源即可画「修改点时间轴」。

### 9.5 改造量与估算

src 3571 行 15 文件，tests 1532 行 8 文件，生产代码命中 44 行 7 文件 → 改造量 7 文件 44 行（下界），上界 2899 行（7 个命中文件总行数）。改动集中处在 `crates/report-engine/src/ir.rs`（445 行）与 `crates/report-engine/src/qc.rs`（721 行）；五个渲染文件各改 3 到 5 行。

## 3.6 2026-12-10 Tool State Machine 独立包实施更新

已新增 `crates/tool-state-machine`，作为零依赖独立 package：

- 把八个运行状态、11 个合法迁移、终态不可迁出和取消请求状态规则放入中性 package。
- `tool-engine::state` 保留 `domain::ToolRunStatus` 旧签名，负责类型映射并委托独立状态机。
- parity test 确保原公开 transition list 与独立 package 一致；`contract_min_set` 全路径继续通过。
- package 被显式排除于 Workspace，CI 独立 test/fmt/clippy，外部 consumer 直接依赖验证。

此批没有移动 `Engine`、Runner Adapter、持久化、预算、Artifact（执行产物记录）或 Envelope（标准化执行结果信封）；这些仍属于 Tool Engine 的编排与运行时边界。详见 [RIP-CORE-TOOL-STATE-MACHINE.md](RIP-CORE-TOOL-STATE-MACHINE.md)。

## 十、检索原语（search-engine + knowledge-orchestrator）

### 10.1 现有实现位置

- SQLite 侧索引：`crates/search-engine/src/index.rs:216`（`build`），`:130`（`build_with_plugin_db`），`:142`（`rebuild_with_rtis_curation`），`:198`（`build_with_rtis_curation`）。
- 查询：`crates/search-engine/src/query.rs:24`（`SearchEngine`），`:36`（`build_match_query`），`:83`（`search`）。
- 权重：`crates/search-engine/src/weights.rs:17`（`FTS_BM25_WEIGHT = 0.5`，另两分量 0.3 与 0.2）。
- PostgreSQL 侧原语（`crates/knowledge-orchestrator/src/search.rs`）：`bm25_search`、`vector_search`、兼容包装 `rrf_fuse` / `mmr_diversify`、`hybrid_search`、`rerank_search`。
- 通用融合算法现已抽至独立包 `crates/retrieval-fusion/src/lib.rs`。
- 两个可调常量：`RRF_K = 60.0`（`:25`）、`DEFAULT_MMR_LAMBDA = 0.7`（`:27`）。
- 双库归并：`crates/unified-search/src/lib.rs:422`（`unified_search`），`:52`（`UnifiedSearch`）。

这里要解释三个术语，因为它们决定能不能搬：

BM25（一种按词频与文档长度打分的文本相关性算法，是全文检索的默认基线，不含语义理解）。RRF（倒数排名融合：把多路检索结果按名次而非分数合并，避免不同检索器的分数量纲不可比）。MMR（最大边际相关：在相关性之外惩罚「与已选结果太像」的候选，用来去重同质结果）。

### 10.2 对外 API 面

`SearchEngine::search(&SearchQuery) -> Hits`：SQLite 侧一次查询，内部走 FTS5（SQLite 的全文索引模块），索引是无内容模式（contentless，只存倒排不存原文）。
`bm25_search(pool, filters, query, limit)`：PostgreSQL 侧走 `pg_search` 扩展的 `@@@` 操作符。
`retrieval-fusion` 的 `reciprocal_rank_fusion<T: FusionHit>` 与 `maximal_marginal_relevance<T: FusionHit>`：两个纯函数，不碰数据库；RIP `SearchHit` 通过适配 trait 接入，原包装函数保留。

### 10.3 剥离红队语义要动什么

- `search-engine` 生产代码命中 68 行 5 文件，62 行集中在 `crates/search-engine/src/index.rs`（42 行）与 `crates/search-engine/src/bin/rp-search-index.rs`（20 行）。
- 要删的是：`rebuild_with_rtis_curation` 系列四个入口（`:142`、`:160`、`:179`、`:198`）与两个载入函数 `load_rtis_curated_pocs`（`:1143`）、`load_rtis_candidate_weapons`（`:929`）。它们读 RIP 的 JSON 导出与 overlay 覆盖文件，整段删除。
- `knowledge-orchestrator` 的融合算法已移出；`PgPool`、`SearchFilters`、BM25/vector SQL、治理过滤和 reranker 仍留在编排层。通用包不携带 `SearchHit` 或 `SearchFilters`，消费者实现 `FusionHit` 即可。
- `search-engine/src/neutral.rs`（246 行）读的是中性 JSON 导出格式，可以保留作为「外部索引导入」的示例。

### 10.7 2026-12-10 Plugin Knowledge Parser Port 实施更新

`KnowledgeSourceParser` 与 `BuiltinKnowledgeSourceParser` 已作为注入边界加入
plugin-runtime；`ingest_knowledge_source_with_adapters` 可同时注入 parser 和 store。
原 `with_store` API 保持兼容并使用默认 parser。权限、内容类型白名单、rights policy、
来源快照和 max_entries 仍由 orchestrator 执行。详见
[RIP-CORE-KNOWLEDGE-SOURCE-STORE-PORT.md](RIP-CORE-KNOWLEDGE-SOURCE-STORE-PORT.md)。

### 10.8 2026-12-10 Runner Port ownership correction

`RunDriver`、`MockDriver` 与 `PythonWorkerDriver` 已下沉至 `tool-engine::runner`；
`agent_engine::tool_link` 保留兼容 re-export。第三方消费者可直接实现 `tool_engine::RunDriver`。
当前 trait 仍接收 `&Engine`，尚未完成 storage-neutral `RunnerContext` / `RunControl` 拆分。
详见 [RIP-CORE-RUNNER-PORT.md](RIP-CORE-RUNNER-PORT.md)。

### 10.9 2026-12-10 Knowledge Store v2 typed contract

新增 `knowledge_contracts::knowledge_store_v2::KnowledgeStoreV2`，显式 workspace scope、
typed filter/page/patch 与审计化 deprecate；legacy v1 保持兼容。当前仍无生产 PG adapter，
禁止将不安全的 v1 直接桥接到生产写入。详见
[knowledge-store-v2.md](../crates/knowledge-contracts/contracts/knowledge-store-v2.md)。

### 10.10 2026-12-10 Ingestion Engine v2 adapter

新增 `knowledge_contracts::ingestion_v2::IngestionEngineV2` 与
`knowledge-orchestrator::PostgresIngestionEngine`，映射现有持久化作业表及其五态/幂等/lease/retry；
没有新增迁移，也没有伪造 cancel。当前机器未配置 `RP_TEST_PG_DSN`，live PG adapter integration
仍待部署验收。详见
[ingestion-v2.md](../crates/knowledge-contracts/contracts/ingestion-v2.md)。

### 10.6 2026-12-10 Retrieval L1 Adapter 实施更新

`search-engine::SearchEngine` 已实现 `knowledge_contracts::retrieval::Retrieval`：

- `search` 接收 SearchQuery serde 形状，返回序列化 SearchHit。
- `fuse` 与 `diversify` 解析通用 Hit payload，委托 `retrieval-fusion`。
- malformed payload 与后端错误映射到 `ContractError`，不向调用方泄漏 SQLite 错误类型。
- PostgreSQL `PostgresRetrieval` 也已接入同一 trait，使用 hybrid BM25 + pgvector；workspace_id 与 approved_only 过滤仍在 SQL 前置。
- 两个后端的 search JSON shape 仍不同（v1 使用 Value）；live PG 扩展集成与跨后端排名 parity 未完成。

详见 [RIP-CORE-RETRIEVAL-PORT.md](RIP-CORE-RETRIEVAL-PORT.md)。

### 10.5 2026-12-10 RRF / MMR 独立包实施更新

已完成 `crates/retrieval-fusion`，它是显式排除于主 Workspace 的独立 Cargo package：

- 零第三方依赖，不引用 RIP domain、数据库、索引或运行时类型。
- `FusionHit` 由消费者实现，算法通过稳定 ID 合并、按 rank 计算 RRF，并按 score/ID 确定性排序。
- MMR 以归一化相关分和词面 Jaccard 相似度做贪心选择；非有限 lambda 回退默认值，越界 lambda clamp，零 limit 返回空集。
- `knowledge-orchestrator::search::SearchHit` 适配 `FusionHit`，旧 `rrf_fuse`、`mmr_diversify` 和常量保留，hybrid 与 rerank 流程不改。
- 独立 package 通过自己的 test/fmt/clippy；CI 与外部临时 Cargo consumer 都执行它。主三分架构 baseline 未修改。

限制：Jaccard 是词面相似度代理，不是 embedding cosine；该 package 尚未发布，SemVer 仍未承诺。详见 [RIP-CORE-RETRIEVAL-FUSION.md](RIP-CORE-RETRIEVAL-FUSION.md)。

### 10.4 接入方式

代码开发项目：

1. `search-engine` 当代码检索底座：`crates/search-engine/src/tokenizer.rs` 需要换成代码分词（按标识符驼峰与下划线切），其余不动。
2. `rrf_fuse` 用于合并「符号检索 + 全文检索 + 注释检索」三路结果，30 行代码换来一个稳定的融合口径。
3. `mmr_diversify` 用于避免检索结果全是同一个文件的不同片段，这是编码助手场景的常见问题。

视频剪辑项目：

1. `bm25_search` 当素材检索：素材的「标签 + 描述 + 文件名」是文本，BM25 够用，不需要向量。
2. `vector_search`（`:160`）当「找相似画面」：它已经是「查询向量 + pgvector 近邻 + 缓存键含 query」的完整实现，缓存键那段的注释（`:340` 附近）记录了漏 query 导致召回从 0.54 掉到 0.04 的实测，这个坑不用重踩。
3. `mmr_diversify` 在挑镜头时按 lambda 0.7 默认值就能避免「十条结果都是同一场景」。

### 10.5 改造量与估算

- `search-engine`：src 4478 行 9 文件，tests 222 行 1 文件，生产代码命中 68 行 5 文件 → 改造量 5 文件 68 行（下界）。
- 上界 4129 行，即 5 个命中文件总行数。按行数降序：

| 文件 | 行数 |
| --- | --- |
| `crates/search-engine/src/index.rs` | 2460 |
| `crates/search-engine/src/query.rs` | 771 |
| `crates/search-engine/src/bin/rp-search-index.rs` | 347 |
| `crates/search-engine/src/model.rs` | 314 |
| `crates/search-engine/src/tokenizer.rs` | 237 |
- `knowledge-orchestrator`：src 7377 行 13 文件，生产代码命中 0 行，但搬运四个函数涉及约 300 行加两个类型定义。改造量按 1 文件 300 行计。

## 十一、工作流断点续跑（workflow-engine）

### 11.1 现有实现位置

- 状态与检查点（checkpoint，即把「跑到哪一步」写成一行数据库记录，进程重启后从这里接着跑）：`crates/workflow-engine/src/state.rs:724`（`record_checkpoint`），`:760`（`latest_checkpoint`），`:126`（`CheckpointRow`）。
- 恢复：`crates/workflow-engine/src/exec/mod.rs:294`（`resume`），`:299`（`resume_with_injection`）。
- 图定义与校验：`crates/workflow-engine/src/validate.rs`、`crates/workflow-engine/src/dsl.rs`（模块声明在 `crates/workflow-engine/src/lib.rs:37` 到 `:44`）。
- 持久化：`migrations/017_workflow_run.sql` 三张表（run、run_node、checkpoint），只追加，序号单调。

### 11.2 对外 API 面

`record_checkpoint(&self, run_id, node_id) -> Result<i64, WorkflowError>`：写一行检查点，返回序号。
`resume(&self, run_id) -> Result<RunOutcome, WorkflowError>`：从最新检查点继续，已经完成的节点不重跑。
`resume_with_injection(...)`：从外部注入一个节点结果再继续，用于人工修正。

### 11.3 剥离红队语义要动什么

生产代码命中 1 行 1 文件（`crates/workflow-engine/src/store.rs:421` 到 `:423`，是一条写进 `compat` 字段的字符串字面量，说明旧表是「RTIS（RIP 前身知识库，本地红队知识检索系统）方法论定义」而非可执行节点图）。改造量 1 行字符串，机制零改动。

### 11.4 接入方式

代码开发项目：

1. 图定义换成「克隆、构建、检查、测试、打包、发布」六节点，DSL 不动。
2. `resume` 直接对应「构建中途失败后从失败的节点重跑，前面已过的步骤跳过」，这是 CI 里最贵的一段逻辑。

视频剪辑项目：

1. 图定义换成「导入、转码、剪裁、加字幕、配乐、渲染、导出」七节点，每个节点耗时从秒到分钟，断点续跑的价值比代码项目更高（一次渲染失败重跑全片是致命的）。
2. `resume_with_injection` 对应「某一段渲染产物人工替换后继续」，这是剪辑流程的常态。

### 11.5 改造量与估算

src 9706 行 17 文件，tests 3364 行 7 文件，生产代码命中 1 行 1 文件 → 改造量 1 文件 1 行（上界 513 行，即 `crates/workflow-engine/src/store.rs` 总行数）。注意它的依赖里含 `context-broker` 与 `tool-engine`，搬走时要连带处理（这两项本身也在本清单里）。

## 十二、纯类型域模型（domain）

### 12.1 现有实现位置

- `crates/domain/src/lib.rs` 声明 16 个模块；crate 自身零外部依赖（纯 std）。
- 状态词表：`crates/domain/src/tool.rs:14`（`ToolRunStatus` 八态）。
- 审计事件类型：`crates/domain/src/audit.rs:11`（`AuditEvent`，13 个字段）。
- 工具族：`crates/domain/src/context.rs:308`（`ToolFamily` 十三族），与 `schemas/tool-manifest/v1.json` 的枚举一一对应。
- 标记为强绑定的两个：`crates/domain/src/kcard.rs:197`（`KnowledgeType` 八值，全是漏洞研究词汇）、`crates/domain/src/knowledge.rs:20`（`EntryKind` 七值，三类是 RIP 前身知识库条目）。
- 另有两处带 RIP 词汇但不算强绑定。
- `crates/domain/src/kcard.rs:102` 的 `KnowledgeEntityType`：17 个实体类别里的 `Vulnerability`、`Poc`、`DetectionTemplate`。
- `crates/domain/src/kcard.rs:582` 的 `SourceTrust`：`RtisSnapshot`，存储词形 `rtis_snapshot` 已写进数据库词表。

### 12.2 对外 API 面

全部是数据定义加小函数，没有 IO、没有异步、没有外部依赖。十六个模块里最通用的四个是 `tool`（运行状态八态）、`audit`（审计事件）、`ids`（稳定 id 新类型）、`time`（UTC 时间戳）。

### 12.3 剥离红队语义要动什么

生产代码命中 14 行，落在 2 个文件的 5 处：

| 位置 | 行数 | 内容 | 处置 |
| --- | --- | --- | --- |
| `crates/domain/src/kcard.rs:197`（`KnowledgeType`） | 6 | `VulnPrinciple`、`VulnSignature` 及其两个存储词形与两个反查表项（`:199`、`:201`、`:220`、`:221`、`:234`、`:235`） | 整个枚举删掉，由项目自己的领域枚举替代 |
| `crates/domain/src/kcard.rs:102`（`KnowledgeEntityType`） | 3 | `Vulnerability`（`:105`）、`:142` 的 `ALL` 数组项、`:164` 的存储词形 | 三个变体改名或删除；枚举骨架（17 值 + `ALL` + `as_str`）可留 |
| `crates/domain/src/kcard.rs:582`（`SourceTrust`） | 3 | `RtisSnapshot` 及 `:598`、`:608` 的存储词形 `rtis_snapshot` | 改名（数据库词表要同步迁移），枚举骨架可留 |
| `crates/domain/src/knowledge.rs:51`、`:60` | 2 | `is_rtis` 及其在 `is_extended` 里的调用 | 两个函数一起删或改名 |

合起来是 12 加 2 共 14 行，与第十二节的六列总表一致。

还有一处正则没抓到、但语义上属于 RIP：`crates/domain/src/knowledge.rs:20` 的 `EntryKind` 七值里有 `NucleiTemplate`（`crates/domain/src/knowledge.rs:35`）。它不含那六个词根所以不计入 14 行，但删的时候要连存储词形（`:72`）与 `ALL` 数组项（`:47`）一起收。

其余 14 个模块可原样保留。

这两个枚举不能改造成通用值：`vuln_principle`、`exploit_condition`、`poc`、`nuclei_template` 这些词离开本仓库就失去含义，改成 `Kind1` 到 `Kind8` 等于没有语义。

### 12.4 接入方式

两个项目都直接复制 crate，然后：

1. 保留 `tool`、`audit`、`ids`、`time`、`resource`、`node`、`error` 七个模块，它们是任何有「任务 + 审计 + 稳定 id」的系统都要的。
2. 把 `context`、`workflow`、`document`、`agent`、`plugin` 五个模块按项目域改名（例如 `context` 保留，`document` 改成 `media`）。
3. 各自新增自己的领域枚举，替代被删的两个。

采纳理由：`domain` 被 24 个 crate 依赖，是全仓库耦合面的根。搬走它等于搬走「所有模块共享同一套类型」这一约定，这是这类项目最容易失控的地方。

### 12.5 改造量与估算

src 7267 行 16 文件，tests 289 行 2 文件，生产代码命中 14 行 2 文件 → 改造量 2 文件 14 行（下界），上界 1295 行（`crates/domain/src/kcard.rs` 1006 行与 `crates/domain/src/knowledge.rs` 289 行，其中大部分是测试）。

## 十三、文档与媒体通道编排（document-router）

### 13.1 现有实现位置

- 主入口：`crates/document-router/src/router.rs:173`（`route`，五参数），`:513`（`route_ocr`），`:1229`（`RouteStatus`），`:1238`（`RouteOutcome`）。
- 通道表：`crates/document-router/src/channel.rs:21`（`Channel` 六值：Pdf、Office、Image、Ocr、Media、Archive），`:107`（`channel_steps`，每通道的步骤序列）。
- 媒体通道的两步：`crates/document-router/src/channel.rs` 里的 `TOOL_MEDIA_PROBE`（ffprobe 探针）与 `TOOL_MEDIA_FRAMES`（ffmpeg 抽帧，条件步）。
- 魔数嗅探：`crates/document-router/src/sniff.rs`（按文件头字节判断真实类型，不信扩展名）。
- 输出规范化：`crates/document-router/src/normalize.rs`（PDF 元信息、图像元信息、OCR 的 TSV、ffprobe 元信息四个解析器）。
- 帽值表：`crates/document-router/src/channel.rs:195` 起，单文件上限 64 MiB、PDF 页数上限 2000、像素上限 1 亿、单步输出上限 1 MiB。

### 13.2 对外 API 面

`Router::route(&engine, &adapter, capability, source_bytes, source_name, ext) -> Result<RouteOutcome, RouterReject>`：给它一段字节加文件名，它嗅探真实类型、选通道、逐步提交子运行、把每步产物规范化成统一输出。

设计上的关键约定（`crates/document-router/src/lib.rs` 头注写明）：Router 自身零 `std::process::Command`，每一步都通过 tool-engine 的公开 API 提交成真实运行。这意味着它不建第二套执行与留痕体系，这是它能被搬走的前提。

### 13.3 剥离红队语义要动什么

生产代码命中 0 行。要改的是通道表本身：`Channel` 六值里 Archive 与 Ocr 在两个新项目里用处不大，Media 要扩成主力（加音频波形、字幕抽取两个步骤）。

`crates/document-router/src/channel.rs` 的步骤表是纯数据，加一个通道等于加一个枚举值加一个 `channel_steps` 分支，不动编排逻辑。改造量按 1 文件 0 行（RIP 词汇）计，但功能扩展另算。

### 13.4 接入方式

视频剪辑项目（这一项对剪辑项目的价值最高）：

1. 媒体通道现成：`ffprobe` 取时长、分辨率、帧率、码率、音轨数，`ffmpeg` 抽帧做缩略图，两步都是已有实现。
2. 扩展路径：在 `channel_steps` 的 Media 分支后追加「音频波形」「字幕抽取」两步，编排、重试、超时、产物登记全部复用。
3. 直接收益：素材导入这个环节的脏活（格式判错、超时、产物丢失）已经在 3687 行测试里覆盖过。

代码开发项目：

1. 用处较小，主要是 PDF 与 Office 通道：解析需求文档、把 Markdown 报告转 PDF。
2. 若只需要 PDF 文本抽取，可以只搬 Pdf 通道三步（pdfinfo、pdftotext）加嗅探，其余不搬。

### 13.5 改造量与估算

src 3574 行 6 文件，tests 3687 行 4 文件，生产代码命中 0 行 → 剥离改造量 0 文件 0 行。它的成本在接入：必须同时搬 tool-engine 的公开 API（第三节），这是硬依赖。

## 十四、三分结论表

| 结论 | 能力 | 判据 |
| --- | --- | --- |
| 直接可复用 | 工具清单注册与校验 | 生产代码 0 命中，改依赖坐标即可 |
| 直接可复用 | 审计事件流与补偿缓冲 | 生产代码 0 命中，仅换动作词表 |
| 直接可复用 | 运行节点派发与健康探测 | 生产代码 0 命中，反向依赖仅 3 |
| 直接可复用 | 知识层 trait 契约 | 生产代码 0 命中，零反向依赖 |
| 直接可复用 | 插件注册 | 生产代码 0 命中，仅测试数据含词汇；**搬走时须同时复制仓库根 `schemas/`**（`crates/plugin-registry/src/manifest.rs:30` 用 `include_str!` 在编译期读 `schemas/plugin-manifest/v1.json`，这份资产不在 crate 目录里，单搬 crate 会编译失败）|
| 抽 trait 后可复用 | 工具执行状态机与适配器 | 5 行绑定两个工具 id，删后可编译 |
| 部分可复用 | 上下文装配与预算分配 | ContextSource 与 ContextManifestStore 双端口已接入；DTO/Intent/词表与预算模型仍依赖 context-broker/domain |
| 抽 trait 后可复用 | 插件知识摄取 | 30 行三类白名单，通用管线完整 |
| 抽 trait 后可复用 | 报告中间表示与渲染 | 44 行透传段，渲染器骨架重资产 |
| 抽 trait 后可复用 | 检索原语（BM25 与向量） | 68 行 overlay 链路，算法与数据源可分离 |
| 直接可复用 | 检索融合原语（RRF 与 MMR） | `retrieval-fusion` 独立 package，无第三方依赖；外部 consumer 已验证 |
| 抽 trait 后可复用 | 文档与媒体通道编排 | 词汇 0 命中，但强依赖 tool-engine 公开 API |
| 不建议复用 | 域模型的知识卡与知识条目枚举 | 枚举值本身是 RIP 领域词汇，改名即失义 |
| 不建议复用 | 上下文装配里的旧知识库源 | 整文件 517 行是子进程协议适配，无通用面 |
| 不建议复用 | 检索索引的 overlay 载入链路 | 读的是 RIP 专有导出格式与审核文件 |

判据补充说明：最后三行的判据不是「词汇多」，而是「该文件的唯一存在理由就是 RIP 的数据形态」。把 `crates/context-broker/src/sources/rtis.rs` 改成通用子进程源，等于重写一个与它无关的模块；把 `KnowledgeType` 八值改成中性名，等于删掉它。

## 十五、已知缺口与待核实

### 15.1 已知缺口

1. 本文只评估 Rust crate，未评估 `manifests/` 之外的派生产物：React 工作台、Python worker 池、MCP 网关、迁移脚本。若复用方需要工作台，成本远高于本文任何一项。
2. 六个源里的 `curated_knowledge` 源（`crates/context-broker/src/sources/curated_knowledge.rs`）只有 1 处词汇命中，但它读的是 RIP 的人工审核文件格式。本文把它归入可复用，实际接入时仍需改数据源，估算里按 1 文件计。
3. `crates/tool-engine/tests/` 共 10680 行，其中 75 处命中 RIP 词汇。这些测试搬走后必须一并删除或改写，本文的改造量只统计 `src/`，不含测试。实际搬运成本要加上这一项。
4. `crates/search-engine/tests/` 只有 222 行 1 文件、0 处词汇命中，但它的索引构建测试依赖 RIP 的导出文件，搬走后会因缺数据而失败，需补夹具。
5. 本文自身未做编译验证：所有「删掉这块就能编译」的结论来自依赖关系与调用点阅读，未实际删后跑 `cargo build`。该缺口已由 [RIP-CORE-COMPILE-PROOF.md](RIP-CORE-COMPILE-PROOF.md) 补上：

   - 五个直接可复用 crate 搬进隔离 workspace 冷编，5/5 通过、`--all-targets` 5/5、warnings 0。
   - 17 个复制目录与源仓聚合 sha256 一致。
   - 另有五条负控（依赖坐标破坏、闭包外符号、原仓同命令、抽掉 schemas、加回 rtis_core）证明该通过不是空绿。

   「抽 trait 后可复用」与「不建议复用」两类仍未做编译验证。

### 15.2 待核实

1. `crates/plugin-runtime/src/ingest.rs` 4547 行里，除 `RTIS_CONTENT_KINDS` 之外是否还有硬编码的 RIP 内容结构，未逐段核对。30 行是词汇命中下界；该文件内是否存在未命名的结构耦合，本次未逐段排除。
2. `knowledge-orchestrator` 的四个检索函数搬到独立 crate 的精确行数，是估算（约 300 行含两个类型），未做实际拆分试验。
3. 两个新项目的具体需求（代码开发项目用什么语言栈、视频剪辑项目用什么渲染后端）本文不知道，接入方式按通用形态写，与具体栈的适配成本未估。
4. `docs/RIP-DOC-IA-SPEC.md` 要求的三份交付文档中，另两份（现状梳理与模块化）不在本文范围。本文只覆盖第三份。

### 15.3 一条环境噪声（与本任务无关，如实记录）

`crates/tool-engine/tests/first_batch_b5.rs:276` 有一条断言在当前工作树失败。原因是 `integrations/rtis/pocs/.nuclei-index.json` 被运行期副产物改写，不是代码回归。

采数时的 `cargo test` 输出因此是 tool-engine 96 通过 1 失败，其余 11 个 crate 全绿。这条与本清单的所有数字无关，但会影响「测试全绿」这类表述，故单列。

## 十六、数据采集口径

采集时间 2026-12-09，仓库 `/media/emo/code/pensting/rip-core`，HEAD `46d81c33`。

| 数字 | 采集命令 |
| --- | --- |
| src 行数与文件数 | `find crates/<c>/src -name '*.rs' \| xargs wc -l` 取末行 |
| 测试行数与文件数 | `find crates/<c>/tests -name '*.rs' \| xargs wc -l` 取末行 |
| 词汇命中行数 | `grep -rniE "rtis\|red.?team\|红队\|pentest\|vuln\|wsw" crates/<c>/src \| wc -l` |
| 生产代码命中（排除注释与测试模块） | 逐行判定：跳过以 `//` 或 `*` 开头的行，跳过 `#[cfg(test)]` 之后的块 |
| 反向依赖数 | `cargo metadata --offline --no-deps --format-version 1` 后统计 `dependencies` 里点名该 crate 的包数，含 dev-dependencies |
| 直接依赖列表 | `sed -n '/^\[dependencies\]/,/^\[/p' crates/<c>/Cargo.toml` |
| 测试通过数 | `cargo test -p <c> --offline`，累加各行 `test result: ok.` 的 passed |
| 工具清单数 | `ls manifests/tools \| sed 's/\.\(json\|yaml\)$//' \| sort -u \| wc -l` |

实测汇总，供复算对照：

| crate | src 行/文件 | tests 行/文件 | src 命中（含注释/生产） | 反向依赖 |
| --- | --- | --- | --- | --- |
| tool-registry | 3548 / 10 | 1298 / 4 | 1 / 0 | 14 |
| tool-engine | 15805 / 21 | 10680 / 18 | 17 / 5 | 10 |
| runtime-gateway | 789 / 3 | 1338 / 3 | 0 / 0 | 3 |
| audit-engine | 348 / 1 | 0 / 0 | 0 / 0 | 7 |
| context-broker | 7258 / 20 | 4922 / 13 | 81 / 54 | 3 |
| plugin-registry | 4471 / 13 | 1132 / 2 | 3 / 0 | 2 |
| plugin-runtime | 11800 / 19 | 4294 / 10 | 88 / 30 | 1 |
| knowledge-contracts | 792 / 14 | 157 / 1 | 1 / 0 | 0 |
| report-engine | 3571 / 15 | 1532 / 8 | 69 / 44 | 2 |
| search-engine | 4478 / 9 | 222 / 1 | 123 / 68 | 4 |
| knowledge-orchestrator | 7377 / 13 | 3667 / 9 | 2 / 0 | 1 |
| workflow-engine | 9706 / 17 | 3364 / 7 | 4 / 1 | 1 |
| domain | 7267 / 16 | 289 / 2 | 40 / 14 | 24 |
| document-router | 3574 / 6 | 3687 / 4 | 0 / 0 | 2 |

- 上一表第 4 列的两个数都只统计 `src/`：「含注释」是 `grep` 命中行数，「生产」是排除注释与测试模块后的行数，差额即注释里的提及。
- 两数之差正是本文给上下界的原因（见 1.4）。
- `tests/` 目录另有命中，本文改造量未计入，搬运时须一并删除或改写。
- 按 crate 计：tool-engine 75、plugin-runtime 76、context-broker 74、report-engine 48、workflow-engine 32。
- 其余：plugin-registry 18、knowledge-orchestrator 6、knowledge-contracts 5、domain 1，其他 crate 为 0。

补充事实两项：

- workspace member 共 32 个（`cargo metadata --no-deps` 实测）；`crates/` 目录 31 项，第 32 个是 `tests/Cargo.toml` 的 `rp-eri-parity`。
- 工具清单去重后 46 个（45 个 json 加 17 个 yaml，其中 16 组同名双格式）；族分布按 46 个去重 id 计为 network 17、knowledge 10、document 10、data_processing 3、utility 2、source_code 2、web_http 1、browser_automation 1；web_http 无 json 孪生。
