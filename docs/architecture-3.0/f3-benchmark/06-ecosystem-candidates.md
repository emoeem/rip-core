# 06 · 生态基础库候选（18 条，F3-DEP-01..18）

- 采集：2026-12-13，crates.io API（`User-Agent: rip-core-arch-audit`），取 `versions[0]` 的 `license` / `created_at` 与 `crate.downloads`
- 许可证白名单（F4 口径，与 `07-boundary-rules.md` G1 同一集合）：**Apache-2.0 / MIT / BSD-2-Clause / BSD-3-Clause 之外一律视为不通过**
- 机器检查：`verify/f3_matrix_check.py` 校验编号连续、每条有裁决、拒绝项必须有理由

## 0. 判据（写死，供 F4 复核）

| 判据 | 通过条件 | 不通过 |
|---|---|---|
| 活跃度 | 最近一次发布 ≤ 6 个月（本表基准日 2026-12-13 → 2026-06-13 之后） | 早于基准日 |
| 许可证 | Apache-2.0 / MIT / BSD-2 / BSD-3 | 其它 |
| 能力重复 | 与现有 crate 不重叠，或重叠但有明确替换收益 | 纯重复 |
| 引入成本 | 无 C 依赖或 vendored 可编译；无 tokio 之外的重运行时 | 引入第二套运行时 |
| 红线 | 不含 `reqwest`（`crates/wsw-runtime/Cargo.toml:116` 双检词形 + `crates/wsw-message/Cargo.toml:15` 红线 6） | 触碰红线 |

## 1. 候选总表

| 编号 | crate | 版本 | 许可证 | 发布日 | 下载量 | 裁决 | 理由（一句话） |
|---|---|---|---:|---|---:|---|---|
| F3-DEP-01 | text-splitter | 0.33.6 | MIT | 2026-11-22 | 3,116,400 | **依赖** | 分块算法，补 `workers/python/parsing_worker.py:271` 之后缺失的长度预算切分 |
| F3-DEP-02 | calamine | 0.40.0 | MIT | 2026-12-07 | 23,109,971 | **依赖** | 原生 xlsx/xls 结构化读取，替代「转 PDF 再解析」 |
| F3-DEP-03 | petgraph | 0.8.3 | MIT OR Apache-2.0 | 2025-09-30 | 680,857,497 | **依赖** | 图算法（拓扑序/环检测），替换 `crates/workflow-engine/src/collab.rs:393-417` 的递归 CTE + 深度帽 64 |
| F3-DEP-04 | fastembed | 7.8.2 | Apache-2.0 | 2026-12-09 | 6,942,138 | **延后** | 本地 ONNX 嵌入/重排；与现有容器化 rerank（`knowledge-orchestrator/src/search.rs:487`）重复，等本地化需求出现再引 |
| F3-DEP-05 | sqlite-vec | 0.1.10-alpha.4 | MIT OR Apache-2.0 | 2026-05-18 | 4,848,589 | **拒绝** | 只有 alpha 版，不适合作为 L1 存储契约的底座 |
| F3-DEP-06 | usearch | 2.26.6 | Apache-2.0 | 2026-10-25 | 1,939,117 | **拒绝** | 引入第二套向量索引；PG+pgvector 已满足（`crates/intel-db/src/candidate_semantic.rs:14-15`） |
| F3-DEP-07 | backon | 1.7.0 | Apache-2.0 | 2026-12-02 | 137,129,123 | **依赖** | 通用退避，替换 `crates/wsw-runtime/src/fuzz/backoff.rs:150` 的 fuzz 专用实现 |
| F3-DEP-08 | oxigraph | 0.5.14 | MIT OR Apache-2.0 | 2026-12-09 | 1,144,451 | **拒绝** | RDF 图存储，违反 `10-reuse-candidate-matrix.md`「Graph database → Do not add before load proof」 |
| F3-DEP-09 | fd-lock | 4.0.4 | MIT OR Apache-2.0 | 2025-03-10 | 79,767,155 | **依赖** | 跨进程文件锁，补 `crates/tool-engine/src/adapter/podman_host.rs:174` 只有进程内 slot 的缺口 |
| F3-DEP-10 | fs2 | 0.4.3 | MIT/Apache-2.0 | **2018-01-06** | — | **拒绝** | 2018 年后未更新，活跃度判据不通过；同能力用 F3-DEP-09 |
| F3-DEP-11 | lol_html | 3.0.3 | **BSD-3-Clause** | 2026-10-28 | 8,495,824 | **依赖** | 流式 HTML 重写，补 `parsing_worker.py:206 parse_html_tokens` 的 Rust 侧对位 |
| F3-DEP-12 | camino | 1.2.6 | MIT OR Apache-2.0 | 2026-09-15 | — | **延后** | UTF-8 路径类型；仅当 F2 判「路径处理有隐患」时引入 |
| F3-DEP-13 | pulldown-cmark | 0.13.6 | MIT | 2026-10-30 | 242,400,286 | **拒绝** | 与在用 `comrak=1.1.0` 重复，不维护两套 Markdown 解析器 |
| F3-DEP-14 | comrak（升级） | 1.1.0 → 1.4.0 | BSD-2-Clause | 2026-12-09 | 11,971,821 | **延后** | 已在用；升级需过 F4 活跃度与全量回归，非本卡范围 |
| F3-DEP-15 | scraper | 0.29.0 | **ISC** | 2026-10-21 | 41,563,065 | **拒绝** | ISC 不在白名单；DOM 选择需求可由 F3-DEP-11 覆盖 |
| F3-DEP-16 | tantivy | 0.27.0 | MIT | 2026-10-17 | 24,625,066 | **拒绝** | 全文索引与 `crates/search-engine`（SQLite FTS5）+ PG BM25 重复，且引入第二套索引生命周期 |
| F3-DEP-17 | stix | 0.3.0 | — | **2021-04-16** | 7,099 | **拒绝** | 2021 年后未更新；STIX 映射本仓已自研（`crates/intel-db/src/knowledge_graph.rs` 的 `export_approved_stix_objects`） |
| F3-DEP-18 | fs4 | 1.1.1 | MIT OR Apache-2.0 | 2026-12-02 | 90,188,976 | **拒绝** | 与 F3-DEP-09 同能力，二者取一；选 `fd-lock`（更小、无 `async` feature 面） |

> **编号口径**：18 条均为独立候选，无别名、无占位。`08` = oxigraph（拒绝，图存储），`17` = stix（拒绝，不活跃），`18` = fs4（拒绝，与 09 重复）。

## 2. 六条 `依赖` 的引入形态

| 编号 | workspace 落点 | 最小 feature | vendored 影响 |
|---|---|---|---|
| 01 | `[workspace.dependencies] text-splitter = "0.33"` | `default-features = false`（不启 `tiktoken`） | 纯 Rust，无 C |
| 02 | `calamine = "0.40"` | `default-features = false, features = ["xlsx","xls"]` | 纯 Rust，无 C |
| 03 | `petgraph = "0.8"` | `default-features = false, features = ["graphmap","stable_graph"]` | 纯 Rust，无 C |
| 07 | `backon = "1.7"` | `default-features = false, features = ["tokio-sleep"]` | 纯 Rust |
| 09 | `fd-lock = "4.0"` | 默认 | 依赖 `rustix`，纯 Rust（无 libc 直绑） |
| 11 | `lol_html = "3.0"` | 默认 | 依赖 `cfgrammar`/`selectors`，纯 Rust |

全部需走增量 `cargo vendor`（AGENTS.md「成熟库优先」第 2 条），并在干净环境复验 `--offline` 构建。

## 3. 取证方法学备注（供复核）

- **crates.io 的 `crate.license` 字段为空**，许可证必须从 `versions[0].license` 取。直接读 `crate.license` 会得到 `null`，从而误判「许可证未知」→ 这是本卡采集过程中实际踩到的坑，写进 `08-evidence-log.md`。
- 下载量取 `crate.downloads`（累计），不作为质量判据，只作「生态活跃度旁证」。
- 发布日取 `versions[0].created_at`（最新版）。对 `fs2` / `stix` 这类「最新版就是 2018/2021 年」的 crate，这一条直接判死不活跃。
- 本表**不含**已引入且无需变更的 crate（`rmcp` / `jsonschema` / `comrak` / `pgvector` / `rusqlite` / `tokenizers` / `serde_yaml_ng` / `pdf-writer`），它们的现状见 `01-matrix.md` 第 11/19 行与 `08-evidence-log.md` §3。
