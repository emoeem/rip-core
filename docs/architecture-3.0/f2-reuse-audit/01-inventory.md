# F2 · L0–L3 全量盘点表

结论词表见 `00-index.md` §3（封闭五值）。每行都带**可复核的落点**：crate + 文件，或「grep 为空」这类可复跑的否定证据。

统计：**47 项** = `已有依赖` 8 · `保留自研` 27 · `建议替换` 4 · `建议参考设计` 3 · `缺失` 5。自研合计 34（27+4+3）。

> **证据纪律**：本表提到的每一个候选库，都是**本卡的独立技术判断**，标注为「待 F4 打分」。F3（`REQ-2026-002-03`，并行 worktree）确有依赖候选清单 `docs/architecture-3.0/f3-benchmark/06-ecosystem-candidates.md`（`F3-DEP-01` … `F3-DEP-18`），但本表**不把它当既有结论引用**：两卡判断口径不同，凡有分歧的地方（`petgraph` / `backon`）在下文逐条写明并保留分歧，交 F4 裁决。`10-reuse-candidate-matrix.md` 的表体 **10 行**结论才是既有事实，逐行对账见文末。

## L0 基础设施（8 项）

| ID | 能力项 | 落点 | 实现方式 | 结论 | 理由 |
|---|---|---|---|---|---|
| F2-L0-sqlite-migrate | SQLite 迁移执行器 | `crates/database/src/migrate.rs:34 discover_migrations` + `:76 apply` | 自研 | `保留自研` | 台账是 `PRAGMA user_version` + `NNN_name.sql` 文件名版本号，且 `crates/database/src/backup.rs:56` 与 `admin_cli.rs:126`（restore 的三重校验之一）都按 `user_version` 对账。换 refinery 会引入它自己的 schema history 表，备份清单的 `user_version` 字段立刻失去意义，`restore` 校验链断掉。**契约级**耦合，不是实现细节。 |
| F2-L0-pg-migrate | PG 迁移执行器 | `crates/intel-db/src/lib.rs:138`（`embed_migrations!`），`refinery 0.8` + `postgres` feature | 已有依赖 | `已有依赖` | 每文件事务 + checksum，`migrations_pg/` 当前 V0013。无需改动。 |
| F2-L0-sqlite-pool | SQLite 连接池 | `crates/database/src/pool.rs:1-15`（`Mutex<PoolState>` + `Condvar`，Drop 归还） | 自研 | `保留自研` | `DbPath::Memory` 语义是「`:memory:` 每连接独立 → 强制单连接池共享同一连接」。`r2d2` 的 `Pool::new` 抽象无法表达「池容量 1 且所有句柄是同一连接」这条硬约束；`r2d2_sqlite` 也不在 `vendor/`（511 个目录，`grep -c 'name = "r2d2_sqlite"' Cargo.lock` = 0）。 |
| F2-L0-pg-pool | PG 连接池 | `r2d2 = "0.8"` / `r2d2_postgres = "0.18"`（`Cargo.toml:102-103`） | 已有依赖 | `已有依赖` | 同步栈既定选型，无改动理由。 |
| F2-L0-hash | 字节哈希单点 | `crates/database/src/hash.rs::sha256_hex`；`crates/tool-registry/src/hash.rs` 薄转发 | 已有依赖 | `已有依赖` | 全仓唯一实现，`sha2 = "=0.10.9"`。头注已记录「原手写 FIPS 180-4 已替换为 RustCrypto，标准测试向量保留」。 |
| F2-L0-jsonschema | JSON Schema 校验 | `jsonschema` crate + `crates/database/src/jsonschema_lite.rs` 下沉门面 | 已有依赖 | `已有依赖` | 头注已记录「原手写声明子集校验器已按复用优先纪律替换为 `jsonschema` crate」。门面保留是为了让 100+ 调用方零改动。 |
| F2-L0-error-catalog | 跨 crate 错误码表 | `crates/error-codes/src/lib.rs` + `scripts/generate_error_catalog.py`（`--check` 模式） | 自研 | `保留自研` | 码空间 `rip.<域>.<枚举>.<变体>` 是**本仓协议**（永不复用、删除变体标记 retired），8 类 `Class` 到 HTTP 状态的映射也是本仓口径。这类码表是产品契约，没有成熟库可替。 |
| F2-L0-error-boilerplate | 错误类型样板 | 109 处 `impl fmt::Display for` + 38 处 `impl std::error::Error for`（`grep -v /tests/` 计数），workspace 内**零直接声明** `thiserror` | 自研 | `建议替换` | 纯样板。`thiserror` 已在 `Cargo.lock` 里（`1.0.69` 与 `2.0.21` 各一条，由 `vendor/async-openai`、`vendor/chromiumoxide`、`vendor/asn1-rs` 等传递引入）→ **vendor 增量 0**，不需要联网也不需要动 vendor 目录，只是把传递依赖提升为直接依赖。`#[error("...")]` 能逐字保留现有文案。代价是 109 个文件的一次性机械改动。见 `03-replacements.md` §2.4。**注意**：`crates/error-codes/src/lib.rs:5-7` 有一条既有裁决原文——「不改任何既有 crate 的错误类型（那些改动面太大且要一个个改 thiserror 的 Display，收益不成比例）」。本项与它**不冲突**：那条说的是「为了让错误码表统一而改」，本项说的是「纯样板消除」，且明确不改 `Display` 文案、不改 `pub trait`。但这条既有裁决的存在本身说明收益评估曾做过且被判不划算，故本项必须过 F4 打分，不能直接实施。 |

## L1 知识平面（15 项）

| ID | 能力项 | 落点 | 实现方式 | 结论 | 理由 |
|---|---|---|---|---|---|
| F2-L1-doc-sniff | 文件类型嗅探 | `crates/document-router/src/sniff.rs:221 sniff`（PDF/PNG/JPEG/ZIP-OOXML/7z/WAV/AVI/MP4/WebM/Ogg/FLAC/ID3 精确字节） | 自研 | `保留自研` | 两条领域约束压过通用库：① `sniff.rs:27-28` 记录的反例钉值——真实 xlsx 首条目是 `docProps/app.xml`，任何「只看首个 ZIP 条目」的实现都会误判成 `zip_other`，本仓必须扫条目找 `[Content_Types].xml`（测试 `:333-334` 锁这条）；② DI-2 ADR D1 的八签名是**裁决过的**词表，判定序本身是契约。 |
| F2-L1-doc-channel | 文档通道编排 | `crates/document-router/src/channel.rs`（pdfinfo+pdftotext / soffice→PDF 级联 / magick identify / tesseract TSV / ffprobe+ffmpeg / 7z），全常量 argv | 自研 | `保留自研` | 这是 **Host Software First 的编排层**（调用宿主已验证二进制），不是解析器实现。编排含预算、超帽拒跑、子 run 留证（`out/stdout.log`、`out/frame-NNN.png`）、`capability_ref` 绑定，任何库都替代不了。 |
| F2-L1-parse-dispatch | 解析器派发与 OCR 端口 | `crates/knowledge-orchestrator/src/parser.rs:167 DocumentParser` / `:173 OCRProvider`；`:405`/`:449` Podman 实现，`:601`/`:748` Host 实现 | 自研 | `保留自研` | 双实现（Podman / Host）是隔离策略的落点，trait 是 L1 已定契约。 |
| F2-L1-chunking | 文本分块 | `grep -rn "fn chunk\|chunk_id" crates/` 只命中 HTTP `chunked` 编解码与测试名；无分块模块 | 缺失 | `缺失` | 本仓当前**没有分块能力**。候选 `text-splitter`（`Cargo.lock` 无、`vendor/` 无）属**新增**，不是替换。 |
| F2-L1-xlsx-read | xlsx 原生读取 | `grep -rn "sheet1.xml\|sharedStrings" crates/` 空；`sniff.rs` 只判 subtype，`channel.rs:24` 走 soffice 转 PDF | 缺失 | `缺失` | 现状是「转 PDF 再抽文本」，丢单元格结构。候选 `calamine` 属**新增**。 |
| F2-L1-tokenize-fts | 检索侧中文切分 | `crates/search-engine/src/tokenizer.rs`（237 行：`cjk_grams` 2-gram + `CJK_BRIDGE` 确定性查表） | 自研 | `保留自研` | `CJK_BRIDGE` 头注写明「同步自 `legacy/eri/eri_p2.py`，**数据非代码，勿自行增删**」——它是口径表不是算法。换成 jieba 会改变 FTS5 MATCH 的短语连续性假设（`query.rs` 的 full/relaxed 双短语分支依赖 gram 窗口）。 |
| F2-L1-tokenize-jieba | RTIS 侧中文切分 | `crates/rtis-search/src/tokenize.rs:1`（`jieba-rs = "=0.7.4"`，`Cargo.lock` 命中 1） | 已有依赖 | `已有依赖` | 头注已记录「早期自造 bigram 词表 = 重新发明分词，已换 jieba-rs」。 |
| F2-L1-fts-bm25 | 词面检索与 bm25 | SQLite FTS5（`crates/search-engine/src/query.rs:83 search`，bm25 结果集内相对归一） | 已有依赖 | `已有依赖` | FTS5 是 SQLite 内置成熟实现；归一与混合权重是本仓口径（`weights.rs`）。 |
| F2-L1-hybrid-fusion | 混合检索融合 | `crates/retrieval-fusion/src/lib.rs:20 FusionHit`（544 行，workspace `exclude` 的独立 crate） | 自研 | `建议参考设计` | 实现保留（RRF/MMR 已在跑）。可抄的是**契约形态**：让「有哪些召回通道」成为可注册项而非硬编码。这是本卡建议，不是既有结论。不引一行代码。 |
| F2-L1-embedding | 向量化 | `workers/python/embedding_worker.py`（`hashing-ngram-v1` 256 维 + `bge-small-zh-v1.5` ONNX 512 维，缺失时 `hash-fallback` 标注） | 自研 | `保留自研` | 双后端 + 确定性回退 + `backend` 字段标注是**可复现性契约**（`search_cache.rs` 按模型指纹 + query 的 sha256 缓存）。换库会改指纹口径 → 缓存全失效。 |
| F2-L1-vector-store | 向量存储 | `pgvector = "0.4"`（`vector(512)` 列 ToSql/FromSql） | 已有依赖 | `已有依赖` | 列类型与索引都在 PG 侧，无改动理由。 |
| F2-L1-knowledge-graph | 实体/关系/复核/STIX | `crates/intel-db/src/knowledge_graph.rs`（12 个 pub fn：`add_entity_relation` / `decide_relation` / `project_stix_relationship_candidates` / `export_approved_stix_objects` …） | 自研 | `保留自研` | 关系写入带**有效性区间 + 复核决策 + 证据链**，STIX 投影是领域语义。与 `10-reuse-candidate-matrix.md` 的「Graph database → Do not add before load proof」一致：不引入图数据库。 |
| F2-L1-graph-algo | 图算法（环检测/可达） | 手写 DFS：`crates/plugin-runtime/src/deps.rs:347 fn dfs`（`:343` 调用）、`crates/workflow-engine/src/validate.rs:279 fn dfs`（三色标记）；递归 CTE：`crates/workflow-engine/src/collab.rs:393-417`（深度帽 64 判环，`max_depth >= 64` → `CycleDetected`，fail-closed） | 自研 | `建议替换` | 三处各自实现同一类算法，且都有深度帽/三色这类**容易写错**的细节。候选 `petgraph`（`Cargo.lock` 无、`vendor/` 无 → 属新增依赖）提供 `toposort`/`is_cyclic_directed`/`Dfs`。见 `03-replacements.md` §2.2。**注意**：这是「新增依赖换掉三处手写」，收益依赖 F4 打分；`collab.rs` 那条是 SQL 递归 CTE（在 DB 内判环），**不在**替换范围内。 |
| F2-L1-contracts | L1 契约面 | `crates/knowledge-contracts/src/`（12 个 `pub trait`，2361 行） | 自研 | `保留自研` | 契约本身就是本卡不能动的东西（`00-index.md` §4.2）。**风险登记**：`Version` / `Ingestion` / `Evaluation` / `Memory` / `Evidence` / `EntityRelation` / `KnowledgeGraph` / `Context` 8 个 trait 在 `crates/` 内**零 impl**（`grep "impl <T> for" crates/ \| grep -v tests` 全空），只有 `KnowledgeStoreV2`/`IngestionEngineV2`/`Retrieval`/`RetrievalV2` 有生产实现。属「契约先行、实现未落」，不是自研冗余，转 F5 风险项。 |
| F2-L1-memory-plane | 分层记忆 | `crates/memory-plane/src/`（1281 行：`RuntimeMemory` / `DocumentsSource` / `SpaceSource`，`memory_revision` 只追加） | 自研 | `保留自研` | 三条纪律（workspace fail-closed 过滤、`(space_id, content_sha256)` 幂等、revision 只追加）是领域契约。头注还写明「不复用 `context-broker` 的 `WorkspaceId`，那会形成跨 crate 循环」——依赖方向已被裁决过。 |

## L2 能力平面（17 项，含全部 9 类注册类型）

| ID | 能力项 | 落点 | 实现方式 | 结论 | 理由 |
|---|---|---|---|---|---|
| F2-L2-kind-tool | 注册类型 · Tool | 原表 `tool` / `tool_version`；`authority='external'` | 自研 | `保留自研` | `tool-registry` 3548 行 + `tool-engine` 17312 行；manifest 校验、`content_hash`、budget/cancel、双 adapter 全是领域实现。 |
| F2-L2-kind-plugin | 注册类型 · Plugin | 原表 `plugin`；`authority='external'` | 自研 | `保留自研` | 三个 crate 合计 18446 行；`plugin-registry/src/source/mod.rs:80 Source` 五类来源（local_dir/git/archive/mcp_server/http_api）各有 `verify`+`fetch`+`default_trust`。 |
| F2-L2-kind-skill | 注册类型 · Skill | 原表 `skill`（`migrations/001_init.sql:322`）；`authority='external'` | 自研 | `保留自研` | `crates/rtis-kit/src/skill.rs`（249 行）读 125 个 `<name>.md` 的 YAML front-matter。**风险**：`grep "INSERT INTO skill" crates/` 为空——`skill` 表在 Rust 侧只有读，没有写方（写入走 ETL/迁移脚本）。转 F5 登记。 |
| F2-L2-kind-workflow | 注册类型 · Workflow | 原表 `workflow` / `workflow_definition`；`authority='external'` | 自研 | `保留自研` | `workflow-engine` 10009 行：DSL、`validate`（三色环检测）、`exec`（`ToolRunDriver`/`AgentNodeDriver`）、`lease`、`state`、`collab`（claim/依赖/环）。 |
| F2-L2-kind-mcp-gateway | 注册类型 · MCP Gateway | 无原表（`authority='registry_entry'`）；`crates/registry-plane/src/model.rs:116` 认词形 | 自研 | `保留自研` | 协议面已落地：`crates/mcp-server` 5341 行，`rmcp = "=3.10.0"`。**但注册项无生产写入**：`grep "McpGateway\|mcp_gateway" crates/mcp-server/src/ crates/tool-registry/src/` 为空。协议面保留自研，注册项接线转 F5。 |
| F2-L2-kind-connector | 注册类型 · Connector | 无原表；`crates/registry-plane/src/connector/mod.rs`（该目录**只有 `mod.rs`**） | 自研 | `缺失` | `:276 ConnectorTransport` 唯一实现是 `NoopTransport`（`:287`），测试 `:412`。生产侧无真实传输 → 按词表归 `缺失`。 |
| F2-L2-kind-parser | 注册类型 · Parser | 无原表；`owner_crate = document-router`（`model.rs` doc 注释） | 自研 | `建议参考设计` | 无独立 parser crate：`document-router` 是通道编排，解析端口在 `knowledge-orchestrator`。可抄的是「按扩展名分派 + 扩展名清单即节点清单」这种契约形态。不引代码。 |
| F2-L2-kind-model-provider | 注册类型 · Model Provider | 无原表；`crates/agent-engine/src/llm_planner.rs:39 ChatProvider` | 已有依赖 | `已有依赖` | 客户端是 `async-openai = "=0.43.0"`（`rustls`+`chat-completion`），DeepSeek/Moonshot/本地兼容端点走 base URL + 环境变量。**风险**：`grep ModelProvider crates/ \| grep -v registry-plane` 为空——注册项无实现，模型清单靠配置不靠注册面。转 F5。 |
| F2-L2-kind-evaluator | 注册类型 · Evaluator | 无原表；实现 `crates/research-engine/src/capabilities/evaluator.rs`（437 行）；契约 `crates/knowledge-contracts/src/evaluation.rs:24 Evaluation` | 自研 | `保留自研` | 实现是**确定性六项结构检查**（`completeness` / `evidence_coverage` / `citation_integrity` / `provenance_coverage` / `consistency` / `freshness`）+ 三项**显式声明未评估**（`accuracy` / `source_quality` / `reproducibility`，理由写在头注：需要本能力拿不到的权威面）。这种「能评什么、不能评什么」的边界划分本身就是契约，无成熟库可替。**风险**：它**不 impl** L1 的 `Evaluation` trait（`grep "Evaluation for" crates/` 为空），两套形态并存（`EvaluatorInput`/`EvaluatorVerdict` vs trait 的 `score`/`grade`/`evaluate_dimensions`）。转 F5 登记，本卡不改。 |
| F2-L2-registry-plane | 注册面（九类元数据/生命周期/灰度/对账） | `crates/registry-plane/src/`（3628 行：`model`/`contract`/`store`/`rollout`/`authz`/`reconcile`/`connector`） | 自研 | `保留自研` | `migrations/035_registry_entry.sql` 的 `authority` 二分（`registry_entry` 5 类无原表 / `external` 4 类有原表，业务字段禁止复制进来）+ `reconcile` 四类漂移（Missing/Version/Dangling/Rollout）是本仓防止「第二套事实体系」的核心机制。头注明写「不是执行面、不是第二套事实体系」。 |
| F2-L2-manifest-validate | Manifest 校验 | `crates/tool-registry`（3548 行）+ jsonschema 门面 | 自研 | `保留自研` | `10-reuse-candidate-matrix.md` 第 1 行已判 `Retain`；`schemas/registry-entry/v1.json` 是契约本体。 |
| F2-L2-tool-exec | 工具执行 | `crates/tool-engine`（17312 行：`adapter/native_rust.rs` / `adapter/podman_host.rs` / `adapter/egress_proxy.rs` / `runner.rs:34 RunDriver` / `capability.rs`） | 自研 | `保留自研` | budget、超时、取消、进程回收、输出上限、`capability_ref` 绑定全是本仓治理面。第 2 行已判 `Retain`。 |
| F2-L2-capability-catalog | 能力目录与 `can_invoke` | `crates/tool-engine/src/capability.rs:836 CapabilityProvider`（`:1302 StaticCatalogProvider` 唯一 impl） | 自研 | `建议参考设计` | 实现保留（`StaticCatalogProvider` 是当前唯一提供者），可抄的是 capability 叶子模块的划分形态。不引代码。 |
| F2-L2-retry-backoff | 重试退避 | `crates/wsw-runtime/src/fuzz/backoff.rs`（`BackoffGate::delay_for`：指数增长、上限裁剪、`Retry-After` 覆盖、shift 封顶 16 防溢出） | 自研 | `建议替换` | 四个语义（指数、cap、`Retry-After` 优先且受 cap、极端 streak 不溢出）候选 `backon`（`Cargo.lock` 无 → 属新增）可覆盖，且有 4 条单测正在锁这些行为（`exponential_growth_then_cap` / `retry_after_overrides_and_is_capped` / `disabled_gate_never_waits` 等）。替换需保持这 4 条测试**原样**通过。见 `03-replacements.md` §2.3。 |
| F2-L2-cross-proc-lock | 跨进程互斥锁 | `grep -rn "flock\|LOCK_EX\|fs2\|fd_lock" crates/` 只命中**进程内** `Condvar`（`crates/tool-engine/src/adapter/podman_host.rs:179 try_locked`） | 缺失 | `缺失` | 现状是进程内族级限流（`Mutex`+`Condvar`），**没有跨进程锁**。候选 `fd-lock` 属新增。`fs2`（2018 年后未更新）、`fs4`（与 fd-lock 功能重叠）本卡不建议。 |
| F2-L2-html-rewrite | HTML 重写/净化 | `crates/report-engine/src/escape.rs`（21 行，五字符穷举转义）；`grep "lol_html" crates/` 空 | 缺失 | `缺失` | 现有只有**转义**，没有**结构化重写**。不可信正文的收口走 `crates/report-engine/src/untrusted.rs`（248 行：截断 + 控制字符剥离 + 动态 fence + 来源指纹），刻意不做 HTML 解析。候选 `lol_html` 属新增。 |
| F2-L2-yaml-frontmatter | YAML front-matter 解析 | `crates/rtis-kit/src/skill.rs:15 parse_front_matter`（48 行手写：只认首尾 `---`、跳过缩进行、剥成对引号） | 自研 | `建议替换` | **同一个 crate 已经依赖 `serde_yaml_ng`**（`crates/rtis-kit/Cargo.toml:18`），且 `task.rs:294` / `:1900` 已在用它解析 YAML → **零新增依赖**。手写解析器按「行内 `:` 切分」处理，对含 `:` 的值、块标量、转义一无所知。见 `03-replacements.md` §2.1。 |

## L3 智能编排（7 项）

| ID | 能力项 | 落点 | 实现方式 | 结论 | 理由 |
|---|---|---|---|---|---|
| F2-L3-agent-loop | Agent 循环与规划 | `crates/agent-engine/src/`（10342 行：`agent_loop.rs:133 Planner` / `broker_link.rs:19 IntentConfirmer` / `llm_planner.rs:39 ChatProvider` / `memory/` / `trace.rs` / `evidence.rs`） | 自研 | `保留自研` | 第 4 行已判 `Retain`。规划、意图确认、证据回写是产品差异化逻辑。 |
| F2-L3-research-engine | 研究编排契约 | `crates/research-engine/src/`（2961 行：`capabilities/mod.rs:24 CapabilityExec`） | 自研 | `保留自研` | 第 6 行已判 `Retain and realign`——保留，契约需向 L1 对齐（本卡不改）。 |
| F2-L3-workflow-exec | 工作流执行与恢复 | `crates/workflow-engine/src/exec/`（`ToolRunDriver:112` / `AgentNodeDriver:100` / `DEFAULT_NODE_TIMEOUT_MS`） | 自研 | `保留自研` | 第 5 行已判 `Retain`；恢复语义（lease/state/control）是本仓独有。 |
| F2-L3-verification | 验证与知识通道 | `crates/verification-engine/src/`（7585 行：`matcher.rs:59 KnowledgeChannel` / `provider.rs:87 VerificationProvider`） | 自研 | `保留自研` | 判据匹配与证据校验是领域逻辑，无通用库可替。 |
| F2-L3-report-render | 报告渲染 | `crates/report-engine/src/render/`（html 353 / markdown 272 / docx 262 / pdf 647 / sarif 199 / svg 127）+ `qc.rs` 721 | 自研 | `保留自研` | 第 7 行已判 `Retain`。渲染器消费 IR 并做结构校验（severity 词表、id 前缀、hash 形状），是契约实现。底层已全用成熟库（`comrak` / `pdf-writer` / `subsetter` / `skrifa`）。 |
| F2-L3-ooxml-container | DOCX 容器字节 | `crates/report-engine/src/ooxml.rs`（256 行：stored-ZIP local header + central directory + EOCD，CRC32 走 `crc32fast`） | 自研 | `保留自研` | **全仓唯一「自己写 ZIP 字节」的地方，但换库会踩回已裁决的坑**：`docx-rs 0.4.22` 因硬依赖 `zip ^8.6.0` 被 6 条 RUSTSEC（0367/0368/0369/0429/0545/0546，patched 全 ≥9.0.0）判停批（`Cargo.toml:126-135`）。stored（无压缩）是 ZIP 规范最小合法面，Word/WPS 接受，且**零 flate2 依赖**。保留自研 + 把边界写成契约（`qc_zip_entries` 已在对账 CRC32 与结构完整性）。 |
| F2-L3-observability | 指标导出 | `crates/observability/src/lib.rs`（1353 行：读 log.jsonl / PERF-PERCENTILES.md / SOAK-EVIDENCE.md → Prometheus textfile） | 自研 | `保留自研` | 头注明写「刻意不做采集」——它只把**已经量过的数**渲染成监控能抓的样本。这是流程契约（判据是「回归 → 1」），不是通用指标库能替代的。 |

## 与 `10-reuse-candidate-matrix.md` 的逐行对账

| 10 号文档原行 | 原结论 | 本表对应 | 本表结论 | 是否修订 |
|---|---|---|---|---|
| Manifest validation → `tool-registry` + jsonschema-lite | Retain | F2-L2-manifest-validate | `保留自研` | 否 |
| Tool execution → `tool-engine` + Podman/native adapters | Retain | F2-L2-tool-exec | `保留自研` | 否 |
| Context assembly → `context-broker` | Retain | F2-L3-agent-loop（context 面） | `保留自研` | 否 |
| Agent execution → `agent-engine` | Retain | F2-L3-agent-loop | `保留自研` | 否 |
| Workflow recovery → `workflow-engine` | Retain | F2-L3-workflow-exec | `保留自研` | 否 |
| Research contracts → `research-engine` | Retain and realign | F2-L3-research-engine | `保留自研` | 否（realign 仍是后续卡） |
| Report and citations → `report-engine` | Retain | F2-L3-report-render | `保留自研` | 否 |
| STIX mapping → Existing domain model; no direct platform import | POC after model definition | F2-L1-knowledge-graph | `保留自研` | 否（模型已定义，`export_approved_stix_objects` 已在） |
| Graph database → PostgreSQL relational/recursive queries | Do not add before load proof | F2-L1-knowledge-graph | `保留自研` | 否 |
| Mixed retrieval → Existing unified search/BM25/vector/RRF/MMR | Extend, do not replace | F2-L1-fts-bm25 + F2-L1-hybrid-fusion | `已有依赖` + `建议参考设计` | 否（Extend 与本表「保留实现 + 抄注册表形态」同义） |
| **（本表新增 37 行）** | — | — | — | 扩写，非修订 |

**修订计数 = 0。**
