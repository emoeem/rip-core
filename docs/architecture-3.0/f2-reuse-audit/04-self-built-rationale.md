# F2 · 27 个「保留自研」项的判据（a2 反面）

a2 原话：*"对保留自研的项，说明为什么不能换"*。

27 项逐条重述理由会变成 `01-inventory.md` 的复读。本文换一个角度：把 27 项按**「换库会破坏什么」**归成 6 类，每类给判据、成员、以及一个反例（说明同类里什么情况下**可以**换）。

这个分类的用处：F4 复核时不必逐项看，只需判断「本项属于哪一类」，再看该类判据是否成立。

## 分类总览

| 类 | 换库会破坏什么 | 项数 | 成员 |
|---|---|---|---|
| A · 落盘格式契约 | 换库 → 已落盘的数据读不出来 / 备份恢复链断 | 2 | `F2-L0-sqlite-migrate`、`F2-L0-sqlite-pool` |
| B · 对外词表/码表契约 | 换库 → 对外承诺的字符串、码、状态值变了 | 4 | `F2-L0-error-catalog`、`F2-L2-registry-plane`、`F2-L2-manifest-validate`、`F2-L1-tokenize-fts` |
| C · 安全边界实现 | 换库 → 失去「不可信输入」的显式收口点 | 4 | `F2-L1-doc-sniff`、`F2-L1-doc-channel`、`F2-L2-tool-exec`、`F2-L1-parse-dispatch` |
| D · 领域语义无等价物 | 换库 → 通用库表达不了本仓的业务概念 | 9 | `F2-L1-knowledge-graph`、`F2-L1-memory-plane`、`F2-L3-verification`、`F2-L3-workflow-exec`、`F2-L3-agent-loop`、`F2-L3-research-engine`、`F2-L2-kind-tool`、`F2-L2-kind-plugin`、`F2-L2-kind-workflow` |
| E · 可复现性契约 | 换库 → 缓存失效 / 结果不可复算 | 2 | `F2-L1-embedding`、`F2-L3-observability` |
| F · 已裁决的技术路线 | 换库 → 踩回已被 RUSTSEC 否决的坑 | 2 | `F2-L3-report-render`、`F2-L3-ooxml-container` |
| G · 契约先行（实现未落） | 不是「不能换」，是「还没实现，谈不上换」 | 4 | `F2-L1-contracts`、`F2-L2-kind-skill`、`F2-L2-kind-mcp-gateway`、`F2-L2-kind-evaluator` |
| **合计** | | **27** | |

---

## A · 落盘格式契约（2 项）

### 判据

「换库会不会改变**磁盘上已有的字节结构**」。会 → 保留自研。

这类与「代码好不好」无关，只与「老数据还能不能读」有关。判据是可机器验证的：`PRAGMA user_version` 的值、备份清单里的字段、恢复时的校验步骤。

### A1 `F2-L0-sqlite-migrate`

- 台账形态：`PRAGMA user_version` + `migrations/NNN_name.sql` 文件名版本号（`crates/database/src/migrate.rs:34 discover_migrations`、`:76 apply`）。
- 破坏点：refinery 会建自己的 `refinery_schema_history` 表。`crates/database/src/backup.rs:56` 与 `admin_cli.rs:126` 都按 `user_version` 做 restore 的三重校验之一——换库后这个字段不再被维护，**校验链断掉**，restore 会在「版本号对不上」这一步误报。
- **反例（什么情况下可以换）**：如果哪天 `user_version` 从备份清单里移除、restore 改成「只看 tar 内文件 sha256」，这条约束就消失，refinery 可用。也就是说：**约束来自 backup/restore 的实现，不来自迁移本身**。

### A2 `F2-L0-sqlite-pool`

- 形态：`Mutex<PoolState>` + `Condvar`，`PooledConn` Drop 归还（`crates/database/src/pool.rs:1-15`）。
- 破坏点：`DbPath::Memory` 的语义是「SQLite `:memory:` 每个连接独立 → 必须强制池容量 1 且所有句柄是**同一个连接**」。`r2d2` 的 `Pool::new` 抽象里「池里有 N 个连接，每次取一个」，无法表达「N=1 且这一个是共享的」；`r2d2_sqlite` 也不在 `vendor/`（511 目录里没有）。
- **反例**：如果内存库被彻底废弃（全部改文件库），r2d2 就可用。

---

## B · 对外词表/码表契约（4 项）

### 判据

「换库会不会让**对外可见的字符串**变化」。会 → 保留自研。

这类是产品契约：码表、词表、状态值一旦对外承诺（写进文档、被客户端解析、被测试断言），换实现就变成破坏性变更。判据是：`grep` 这些字符串是否出现在测试断言、schema 文件、对外文档里。

### B1 `F2-L0-error-catalog`

- 形态：`rip.<域>.<枚举>.<变体>` 码空间，永不复用、删除变体标记 `retired`；8 类 `Class`（`Validation`/`NotFound`/`Conflict`/`Permission`/`Timeout`/`Cancelled`/`Unavailable`/`Internal`）到 HTTP 状态的映射。
- 破坏点：这是本仓协议。成熟库的错误码体系（如 `http` crate 的 `StatusCode`）只覆盖 HTTP 语义，不含「哪个 crate 的哪个变体」这一层，也不含 `retired` 保留语义。
- 真源是生成物：`scripts/generate_error_catalog.py` 从源码 `pub enum *Error` 抽取，`--check` 模式与源码不一致即失败——**码表不许手工漂移**。
- **反例**：无。这类码表任何仓都得自己定。

### B2 `F2-L2-registry-plane`

- 形态：`authority` 二分（`registry_entry` 5 类 / `external` 4 类）+ `reconcile` 四类漂移（Missing/Version/Dangling/Rollout）。
- 破坏点：`migrations/035_registry_entry.sql:10-17` 的语义是「`external` 四类的业务字段禁止复制进来，一致性靠 reconcile 校验而非双写」。这是本仓防止「第二套事实体系」的机制（AGENTS.md 硬约束）。通用注册中心（Consul/etcd 客户端）没有「authority 二分 + 单向派生对账」这个概念。
- 生命周期六态（`REGISTERED`/`VALIDATED`/`ENABLED`/`DISABLED`/`DEPRECATED`/`RETIRED`）与 `governance` 四态词表抄的是既有 `tool`/`plugin` 表的 CHECK 约束（`035:37-42`），不是新造。
- **反例**：无。

### B3 `F2-L2-manifest-validate`

- 形态：`schemas/registry-entry/v1.json` 契约本体 + `tool-registry` 3548 行校验。
- 破坏点：校验的**对象**是 `schemas/` 下的本仓 schema；换成任何通用校验框架，schema 文件本身仍要自己写。所以这里「自研」的其实是 schema 与业务校验规则，不是校验算法（算法已用 `jsonschema` crate，见 `F2-L0-jsonschema`）。
- **反例**：如果只是 JSON Schema 的**执行**部分，已经在用 `jsonschema` crate（`已有依赖`）。本项保留的是**规则内容**。

### B4 `F2-L1-tokenize-fts`

- 形态：`cjk_grams` 2-gram + `CJK_BRIDGE` 确定性查表（`crates/search-engine/src/tokenizer.rs`，237 行）。
- 破坏点：`CJK_BRIDGE` 头注写明「同步自 `legacy/eri/eri_p2.py`，**数据非代码，勿自行增删**」——它是口径表不是算法。换成 jieba 会改变 FTS5 MATCH 的短语连续性假设（`query.rs` 的 full/relaxed 双短语分支依赖 gram 窗口）。同一仓的 `rtis-search` 已经在用 `jieba-rs`（`F2-L1-tokenize-jieba`，`已有依赖`）——**两套并存是有意的**：`rtis-search` 是混合打分通道，`search-engine` 是 FTS5 通道，两者的匹配语义不同。
- **反例**：如果要统一两套，必须先把 FTS5 的 phrase query 改成「按 jieba 词边界」，这是检索质量变更（要过 F7 回归），不是重构。

---

## C · 安全边界实现（4 项）

### 判据

「换库会不会**移除**一个显式的安全判定点」。会 → 保留自研。

这类代码的价值不在「功能」，在「它就是那条边界」。通用库通常把安全判定藏在内部（或干脆没有），换过去等于把「可审计的判定点」变成「库的黑盒行为」。

### C1 `F2-L1-doc-sniff`

- 破坏点：`sniff.rs:27-28` 记录的反例钉值——真实 xlsx 的首条目是 `docProps/app.xml`，任何「只看首个 ZIP 条目」的实现会误判成 `zip_other`。本仓必须扫条目找 `[Content_Types].xml`，测试 `:333-334` 锁这条。
- 更深一层：DI-2 ADR D1 的八签名（7z/WAV/AVI/MP4/WebM/Ogg/FLAC/ID3）是**裁决过的词表**，判定序本身是契约。通用库（`infer`）的签名表是它自己的版本节奏，会随升级变化。
- **反例**：如果哪天允许「嗅探不准就转人工」，通用库可用。

### C2 `F2-L1-doc-channel`

- 形态：`channel.rs` 全常量 argv 调宿主二进制（pdfinfo+pdftotext / soffice→PDF 级联 / magick / tesseract TSV / ffprobe+ffmpeg / 7z）。
- 破坏点：这是 **Host Software First 的编排层**，含预算、超帽拒跑、子 run 留证（`out/stdout.log`、`out/frame-NNN.png`）、`capability_ref` 绑定。任何「文档解析库」都不会做「把每次外部调用记成可核对的 ToolRun」这件事——那是本仓的治理面。
- **反例**：无（编排逻辑与治理绑定）。

### C3 `F2-L2-tool-exec`

- 形态：`tool-engine` 17312 行，双 adapter（native_rust / podman_host）+ `egress_proxy`。
- 破坏点：budget、超时、取消、进程回收、输出上限、`capability_ref` 绑定——这些是「工具执行」的安全边界。通用任务队列（如 `tokio::task`）只提供执行，不提供治理。
- **反例**：无。

### C4 `F2-L1-parse-dispatch`

- 形态：`DocumentParser` / `OCRProvider` 双 trait，各有 Podman 与 Host 两套实现（`parser.rs:405`/`:449` Podman，`:601`/`:748` Host）。
- 破坏点：双实现是隔离策略的落点——不可信文件进 Podman，可信的走 Host。换任何「统一解析库」会消灭这个选择权。
- **反例**：无。

---

## D · 领域语义无等价物（9 项）

### 判据

「有没有一个通用库，它的抽象**恰好**表达本仓的业务概念」。没有 → 保留自研。

这是最大的一类，也是最容易被误判的一类：看着像「CRUD」，实际每个字段都带业务语义。

### D1 `F2-L1-knowledge-graph`

关系写入带**有效性区间 + 复核决策 + 证据链**（`intel-db/src/knowledge_graph.rs` 12 个 pub fn，`decide_relation` / `project_stix_relationship_candidates` / `export_approved_stix_objects`）。与 `10-reuse-candidate-matrix.md` 的「Graph database → Do not add before load proof」一致：不引入图数据库。

**通用库缺什么**：「这条关系在什么时间区间内成立」「谁复核过、依据什么证据」——属性图模型表达不了「复核决策」这一层。

### D2 `F2-L1-memory-plane`

三条纪律：workspace fail-closed 过滤、`(space_id, content_sha256)` 幂等、`memory_revision` 只追加。头注还写明「不复用 `context-broker` 的 `WorkspaceId`，那会形成跨 crate 循环」。

**通用库缺什么**：「revision 只追加」是审计语义，通用 KV/文档库都是可覆盖写。

### D3 `F2-L3-verification`

`verification-engine` 7585 行，`matcher.rs:59 KnowledgeChannel` / `provider.rs:87 VerificationProvider`。判据匹配与证据校验。

### D4 `F2-L3-workflow-exec`

`workflow-engine` 10009 行：DSL、`validate`（三色环检测）、`exec`（`ToolRunDriver`/`AgentNodeDriver`）、`lease`、`state`、`collab`（claim/依赖/环）。恢复语义（lease/state/control）是本仓独有。

**通用库缺什么**：Temporal/Cadence 类有「工作流恢复」，但没有「节点是 ToolRun 或 AgentNode 两种驱动」「claim 依赖链深度帽 64 fail-closed」这些具体语义。

### D5 `F2-L3-agent-loop`

`agent-engine` 10342 行：`agent_loop.rs:133 Planner` / `broker_link.rs:19 IntentConfirmer` / `llm_planner.rs:39 ChatProvider` / `memory/` / `trace.rs` / `evidence.rs`。规划、意图确认、证据回写是产品差异化逻辑。

### D6 `F2-L3-research-engine`

`research-engine` 2961 行 + `capabilities/` 8 个能力（`citation`/`discovery`/`evaluator`/`extraction`/`planner`/`synthesis`/`verification`，1425 行）。`10-reuse-candidate-matrix.md` 第 6 行判 `Retain and realign`——保留，契约需向 L1 对齐（本卡不改）。

### D7 `F2-L2-kind-tool`

`tool-registry` 3548 + `tool-engine` 17312 行。第 1、2 行已判 `Retain`。

### D8 `F2-L2-kind-plugin`

`plugin-registry` 4471 + `plugin-runtime` 12254 + `plugin-orchestrator` 1721 行。`source/mod.rs:80 Source` 五类来源（local_dir/git/archive/mcp_server/http_api）各有 `verify`+`fetch`+`default_trust`——「五类来源各有不同的信任默认值」是业务语义。

### D9 `F2-L2-kind-workflow`

见 D4（同一实现体，两个盘点维度：D4 是执行面，D9 是注册类型）。

---

## E · 可复现性契约（2 项）

### 判据

「换库会不会让**历史结果不可复算**」。会 → 保留自研。

### E1 `F2-L1-embedding`

- 形态：`workers/python/embedding_worker.py` 双后端（`hashing-ngram-v1` 256 维 / `bge-small-zh-v1.5` ONNX 512 维，缺失时 `hash-fallback` 且标注 `backend` 字段）。
- 破坏点：`search_cache.rs` 按 `sha256(模型指纹 ‖ query)` 缓存。换库会改指纹口径 → **全部缓存失效**；更严重的是历史检索结果无法复算（当时用的是哪个 backend 没记录）。
- **反例**：如果加一层「backend 版本号进缓存键」，换库就可行。约束来自缓存键设计，不来自 embedding 本身。

### E2 `F2-L3-observability`

- 形态：读 `log.jsonl` / `PERF-PERCENTILES.md` / `SOAK-EVIDENCE.md` → Prometheus textfile。
- 破坏点：头注明写「刻意不做采集」——它只把**已经量过的数**渲染成监控能抓的样本，判据是「回归 → 1」。换通用 metrics 库（prometheus crate）会引入「实时采集」语义，与本仓「只导出量过的数」的口径冲突。
- **反例**：如果哪天改成实时采集，prometheus crate 就可用。但那时判据（回归 → 1）要重写。

---

## F · 已裁决的技术路线（2 项）

### 判据

「这个自研是不是**因为成熟方案被否决**才出现的」。是 → 保留自研，且必须把否决理由留在原地。

### F1 `F2-L3-ooxml-container`

- 形态：`report-engine/src/ooxml.rs` 256 行，手写 stored-ZIP（local file header + central directory + EOCD），CRC32 走 `crc32fast`。
- 否决理由（`Cargo.toml:126-135` 原文）：「`docx-rs` 于实施日停批撤除：其 0.4.22（crates.io latest）硬依赖 `zip ^8.6.0`，advisory DB 实测 6 条 vulnerability error 级 RUSTSEC（0367/0368/0369/0429/0545/0546）命中且 patched 全部 >=9.0.0 被 ^8.6.0 约束堵死，deny advisories 门不可达」。
- 为什么手写可接受：stored（无压缩）是 ZIP 规范**最小合法面**，Word/WPS 接受，且**零 flate2 依赖**。`qc_zip_entries` 已在对账 CRC32 与结构完整性。
- **反例**：如果哪天 `zip` 9.x 可用且 `docx-rs` 跟进，可重新评估。否决理由是**当时的 advisory 状态**，不是永久裁决。

### F2 `F2-L3-report-render`

- 形态：`render/` 六种格式（html 353 / markdown 272 / docx 262 / pdf 647 / sarif 199 / svg 127）+ `qc.rs` 721。
- 底层已全用成熟库：`comrak = "=1.1.0"`（markdown→HTML）、`pdf-writer`、`subsetter`、`skrifa`（字体）。
- 保留自研的是**渲染器消费 IR 并做结构校验**（severity 词表、id 前缀、hash 形状）这一层——它是契约实现，不是排版算法。
- **反例**：无。

---

## G · 契约先行（实现未落）（4 项）

### 判据

这一类不是「不能换」，而是「**还没实现，谈不上换**」。列在这里是为了防止 F4 把它们当成「已实现的自研」去评估替换。

### G1 `F2-L1-contracts`

`knowledge-contracts` 2361 行，12 个 `pub trait`。其中 **8 个零 impl**：`Version` / `Ingestion` / `Evaluation` / `Memory` / `Evidence` / `EntityRelation` / `KnowledgeGraph` / `Context`。

有生产 impl 的 4 个：`KnowledgeStoreV2`（`PostgresKnowledgeStoreV2` / `SqliteKnowledgeStoreV2`）、`IngestionEngineV2`（`PostgresIngestionEngine`）、`Retrieval`（`PostgresRetrieval` / `SearchEngine`）、`RetrievalV2`（`SearchEngine`）。`KnowledgeStore` 只在测试里有 `InMemoryStore`。

**风险**：8 个 trait 是「契约先行、实现未落」。转 F5 登记。本卡不改契约。

### G2 `F2-L2-kind-skill`

`rtis-kit/src/skill.rs` 249 行只读 125 个 `.md`；`grep "INSERT INTO skill" crates/` 为空——`skill` 表在 Rust 侧只有 SELECT。**读取与解析是真实现，但注册动作无代码路径。**

### G3 `F2-L2-kind-mcp-gateway`

`mcp-server` 5341 行（`rmcp = "=3.10.0"`）是完整的 MCP 协议面，但 `grep "McpGateway\|mcp_gateway" crates/mcp-server/src/ crates/tool-registry/src/` 为空——**没有代码把「这个 MCP 网关」写进 `registry_entry`**。

### G4 `F2-L2-kind-evaluator`

`research-engine/src/capabilities/evaluator.rs` 437 行是确定性六项结构检查 + 三项显式未评估。**但它不 impl L1 的 `Evaluation` trait**（`grep "Evaluation for" crates/` 为空），两套形态并存。

---

## 附：这个分类如何被 F4 使用

F4 复核时，对每一项只需问三个问题：

1. **它属于哪一类？** 查上表。
2. **该类判据是否成立？** 每类给了「换库会破坏什么」的具体机制。
3. **有没有反例成立？** 每项都给了「什么情况下可以换」。反例成立 → 从「保留自研」降级为「建议替换」。

**特别注意 G 类**：4 项里有 3 项（skill / mcp_gateway / evaluator）在 `02-registry-kinds.md` §2 里被判为「尚未实现」。两处结论不矛盾：`01-inventory.md` 判 `保留自研` 说的是「已有代码不该被换掉」，`02-registry-kinds.md` 判「尚未实现」说的是「注册动作没有代码路径」。**同一项可以同时是「实现保留」和「注册未接线」**——这是 a1 与 a2 两个不同视角。
