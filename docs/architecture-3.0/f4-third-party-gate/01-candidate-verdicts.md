# F4 · 18 条候选逐条裁定

- 判据：`00-intake-standard.md`（G1–G8 八道硬门）
- 基准日 **2026-12-13**，活跃度线 **2026-06-13**
- 取证原始输出：`02-evidence-log.md`
- 机器检查：`verify/f4_intake_check.py`

## 0. 结论分布

| 结论 | 条数 | 编号 |
|---|---:|---|
| `依赖` | **5** | 01 text-splitter、02 calamine、03 petgraph、07 backon、18 fs4 |
| `依赖(升级)` | 0 | — |
| `延后` | **3** | 04 fastembed、12 camino、14 comrak |
| `拒绝` | **10** | 05 sqlite-vec、06 usearch、08 oxigraph、09 fd-lock、10 fs2、11 lol_html、13 pulldown-cmark、15 scraper、16 tantivy、17 stix |
| 合计 | **18** | — |

**与 F3 的差异（4 条翻转 + 1 条口径纠正）**：

| 编号 | F3 裁决 | F4 裁决 | 翻转原因 |
|---|---|---|---|
| 09 fd-lock | 依赖 | **拒绝** | G2 双条都不通过（发版 643 天前、仓库提交 2025-04-23）—— F3 自己写的「≤6 个月」它也不满足 |
| 18 fs4 | 拒绝（与 09 重复） | **依赖** | 09 因 G2 被拒后，文件锁槽位只剩 18；18 八门全过 |
| 11 lol_html | 依赖 | **拒绝** | G1 传递闭包：`selectors 0.37` / `cssparser 0.36` / `cssparser-macros 0.6.1` / `dtoa-short 0.3.5` 全 **MPL-2.0**，`cargo deny` 退出码 4 |
| 06 usearch | 拒绝（第二套向量索引） | **拒绝**（改判到 G4） | 真正硬伤是 `cxx` / `cxx-build` / `link-cplusplus` → 需 C++ 工具链，不能离线 vendored 编译；G3 理由保留为次因 |
| 15 scraper | 拒绝（ISC 不在白名单） | **拒绝**（改判到 G1 传递闭包） | `deny.toml` 的 allow **含 ISC**，F3 的拒因是错的；真实拒因是 `cssparser 0.38` / `selectors 0.41` / `cssparser-macros 0.7.1` / `dtoa-short 0.3.5` 的 MPL-2.0 |

---

## 1. 主表（18 行 × 八门）

门取值：`✓` 通过 / `✗` 不通过 / `–` 不适用（前门已否决，后续门未评）。
「拒因」列只对 `拒绝` 必填，写明卡在哪一门 + 实测证据。

| 编号 | crate | 版本 | 许可证 | 发版日 | 仓库提交 | G1 | G2 | G3 | G4 | G5 | G6 | G7 | G8 | 结论 | 拒因（卡在哪一门 + 证据） |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| F3-DEP-01 | text-splitter | 0.33.6 | MIT | 2026-11-22 | 2026-12-10 | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | **依赖** | — |
| F3-DEP-02 | calamine | 0.40.0 | MIT | 2026-12-07 | 2026-12-07 | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | **依赖** | — |
| F3-DEP-03 | petgraph | 0.8.3 | MIT OR Apache-2.0 | 2025-09-30 | 2026-11-14 | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | **依赖** | —（G2a 不达标、G2b 达标 → 按 G2 分流必须 exact 钉 `=0.8.3`） |
| F3-DEP-04 | fastembed | 7.8.2 | Apache-2.0 | 2026-12-09 | 2026-12-09 | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✗ | – | **延后** | G7②：无需求驱动（本地嵌入需求未出现）；且会把 `tokenizers` 0.21.4→0.23.2 强行跃迁（workspace 在用） |
| F3-DEP-05 | sqlite-vec | 0.1.10-alpha.4 | MIT/Apache-2.0 | 2026-05-18 | 2026-05-18 | ✓ | ✗ | – | – | – | – | – | – | **拒绝** | **G2**：发版 2026-05-18（距基准日 209 天，早于 2026-06-13 线）；仓库最新提交同为 2026-05-18 → G2a/G2b 双不通过。另：版本号仍是 `alpha` |
| F3-DEP-06 | usearch | 2.26.6 | Apache-2.0 | 2026-10-25 | 2026-12-12 | ✓ | ✓ | ✓ | ✗ | – | – | – | – | **拒绝** | **G4**：闭包含 `cxx@1.0.206` / `cxx-build@1.0.206` / `link-cplusplus@1.0.12` → 需 C++ 工具链，`vendor/` 离线不可编。次因 G3：与 PG+pgvector 构成第二套向量索引（`crates/intel-db/src/candidate_semantic.rs:14` 已是 `pgvector::Vector`） |
| F3-DEP-07 | backon | 1.7.0 | Apache-2.0 | 2026-12-02 | 2026-12-11 | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | **依赖** | — |
| F3-DEP-08 | oxigraph | 0.5.14 | MIT OR Apache-2.0 | 2026-12-09 | 2026-12-12 | ✓ | ✓ | ✗ | – | – | – | – | – | **拒绝** | **G3**：RDF 图**存储**（自带持久化 + SPARQL 查询语言 + 21 个传递 crate），与 `docs/architecture-3.0/10-reuse-candidate-matrix.md`「Graph database → Do not add before load proof」冲突；本仓无 RDF 存储需求 |
| F3-DEP-09 | fd-lock | 4.0.4 | MIT OR Apache-2.0 | 2025-03-10 | 2025-04-23 | ✓ | ✗ | – | – | – | – | – | – | **拒绝** | **G2**：发版 2025-03-10（643 天前）、仓库最新提交 2025-04-23（`yoshuawuyts/fd-lock`）→ G2a/G2b 双不通过。**F3 自己的「≤6 个月」判据它也过不了**，F3 却给了「依赖」 |
| F3-DEP-10 | fs2 | 0.4.3 | MIT/Apache-2.0 | 2018-01-06 | 2018-01-06 | ✓ | ✗ | – | – | – | – | – | – | **拒绝** | **G2**：发版与仓库提交同为 2018-01-06（8 年前）→ 双不通过 |
| F3-DEP-11 | lol_html | 3.0.3 | BSD-3-Clause | 2026-10-28 | 2026-11-12 | ✗ | ✓ | – | – | – | – | – | – | **拒绝** | **G1**：自身 BSD-3 合规，但**传递闭包**含 `selectors 0.37.0` / `cssparser 0.36.0` / `cssparser-macros 0.6.1` / `dtoa-short 0.3.5` 全 **MPL-2.0**（不在 allow 10 项内）→ `cargo-deny check licenses` 退出码 **4**。F3 只查了候选自身 license，漏了闭包 |
| F3-DEP-12 | camino | 1.2.6 | MIT OR Apache-2.0 | 2026-09-15 | 2026-09-15 | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✗ | – | **延后** | G7②：F2 未判「路径处理有隐患」，当前无需求驱动 |
| F3-DEP-13 | pulldown-cmark | 0.13.6 | MIT | 2026-10-30 | 2026-11-30 | ✓ | ✓ | ✗ | – | – | – | – | – | **拒绝** | **G3**：与在用 `comrak = { version = "=1.1.0" }`（`Cargo.toml:133`）重复，构成第二套 Markdown 解析器生命周期 |
| F3-DEP-14 | comrak（升级） | 1.1.0 → 1.4.0 | BSD-2-Clause | 2026-12-09 | 2026-12-12 | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✗ | – | **延后** | G7③：升级形态要求全量回归 + golden 复验，本卡只出标准不做升级；`NEW=0`、`BUMP=1`（仅 comrak 自身），技术面已确认可行 |
| F3-DEP-15 | scraper | 0.29.0 | ISC | 2026-10-21 | 2026-11-16 | ✗ | ✓ | ✓ | – | – | – | – | – | **拒绝** | **G1**：自身 ISC **在** allow 内（F3 拒因「ISC 不在白名单」错误），但闭包含 `cssparser 0.38.0` / `cssparser-macros 0.7.1` / `selectors 0.41.0` / `dtoa-short 0.3.5` 全 **MPL-2.0** → 退出码 **4**。次因 G3：DOM 选择能力与 11 同源 |
| F3-DEP-16 | tantivy | 0.27.0 | MIT | 2026-10-17 | 2026-12-11 | ✓ | ✓ | ✗ | – | – | – | – | – | **拒绝** | **G3**：与 `crates/search-engine`（SQLite FTS5）+ PG BM25 重复，且引入第二套索引生命周期；`NEW=39` 传递 crate、`BUMP=3`（darling 0.20.11→0.24.1） |
| F3-DEP-17 | stix | 0.3.0 | MIT | 2021-04-16 | 2024-01-22 | ✓ | ✗ | – | – | – | – | – | – | **拒绝** | **G2**：发版 2021-04-16、仓库提交 2024-01-22 → 双不通过。次因 G3：STIX 导出已自研（`crates/intel-db/src/knowledge_graph.rs:1487 export_approved_stix_objects`） |
| F3-DEP-18 | fs4 | 1.1.1 | MIT OR Apache-2.0 | 2026-12-02 | 2026-12-02 | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | **依赖** | —（文件锁槽位在 09 被 G2 拒后由本条承接；`default-features=false` 只留 `sync`，不启 async-std/smol/tokio/fs-err） |

---

## 2. 五条 `依赖` 的引入形态（研发开工包输入）

| 编号 | crate | workspace 声明 | feature | vendor 增量 | 可回退点 |
|---|---|---|---|---|---|
| 01 | text-splitter | `text-splitter = { version = "0.33", default-features = false }` | 不启 `tokenizers` / `tiktoken-rs` / `code` / `markdown` | `NEW=9`（含 `icu_segmenter 2.4.0` 三件 + `auto_enums`/`core_maths`/`derive_utils`/`libm`）、`BUMP=1`（itertools 0.14→0.15） | 删 1 行 + `cargo vendor` 反向 + 调用点回退到 `workers/python/parsing_worker.py:271 parse_text_tokens` |
| 02 | calamine | `calamine = { version = "0.40", default-features = false }` | **不得写 `features = ["xlsx","xls"]`**——0.40.0 的 feature 只有 `chrono`/`dates`/`default`/`picture`，写了直接 `failed to select a version ... does not have that feature` | `NEW=19`（含 `zip 9.9.0`、`quick-xml 0.42.0`、`nix 0.32.0`、`zlib-rs`、`zopfli`）、`BUMP=0` | 删 1 行 + 回退到「转 PDF 再解析」路径；调用点回退到 `crates/document-router/src/sniff.rs:145`（现有只有嗅探） |
| 03 | petgraph | `petgraph = { version = "=0.8.3", default-features = false, features = ["graphmap","stable_graph"] }` | **exact 钉**（G2a 不达标，按 G2 分流强制） | `NEW=2`（petgraph 0.8.3 + fixedbitset 0.5.9）、`BUMP=2`（foldhash 0.2.0→0.1.5、hashbrown 0.15.5） | 删 1 行 + 回退到 `crates/workflow-engine/src/collab.rs:395 check_dependency_chain`（递归 CTE + 深度帽 64，**保留不删**） |
| 07 | backon | `backon = { version = "1.7", default-features = false, features = ["tokio-sleep"] }` | 不启 `gloo-timers-sleep` / `embassy-sleep` / `futures-timer-sleep` | `NEW=1`（仅 backon 自身）、`BUMP=0` | 删 1 行 + 回退到 `crates/wsw-runtime/src/fuzz/backoff.rs:26 BackoffGate`（**保留**） |
| 18 | fs4 | `fs4 = { version = "1.1", default-features = false, features = ["sync"] }` | 只留 `sync`；不启 `async-std`/`smol`/`tokio`/`fs-err2`/`fs-err3` | `NEW=1`（仅 fs4 自身）、`BUMP=2`（windows-sys 0.101.0、windows-link 0.101.0，Windows 目标才编） | 删 1 行 + 回退到 `crates/tool-engine/src/adapter/podman_host.rs:172 try_acquire`（进程内 slot，**保留**） |

**共同约束（G8）**：
- 版本只在 `[workspace.dependencies]` 单点声明，成员 crate 一律 `= { workspace = true }`；`grep -n '<crate> = ' crates/*/Cargo.toml` 应为 0。
- 每条候选 = **一个可 `git revert` 的 commit**（`Cargo.toml` + `vendor/` 增量 + 调用点同 commit）。
- 第三方类型不得进 `pub` 面（G6）：`petgraph::*` / `calamine::*` / `fs4::*` / `backon::*` / `text_splitter::*` 只允许出现在私有模块内。
- 引入后必须复验：干净环境 `cargo build --workspace --offline` + `cargo deny check licenses advisories` 退出码 0。

---

## 3. 三处「F3 写错、F4 已实测纠正」的硬事实

### 3.1 calamine 的 feature 名不存在（会让研发第一天就编译失败）

F3 `06` §2 写 `features = ["xlsx","xls"]`。实测 `crates.io /api/v1/crates/calamine` 的 `versions[0].features` = `chrono`、`dates`、`default`、`picture` —— **没有 `xlsx`、没有 `xls`**。
按 F3 原文写会得到：`error: failed to select a version for 'calamine' ... does not have that feature`。
→ 正确写法 `default-features = false`（xlsx/xls 读取本就是无 feature 的默认能力）。

### 3.2 F3 的 6 个月判据被它自己违反了两次

F3 `06` §0 写死「最近一次发布 ≤ 6 个月（基准日 2026-12-13 → 2026-06-13 之后）」，同表 §1 却给两条越线候选判了「依赖」：
- `petgraph 0.8.3` 发版 **2025-09-30**（439 天）
- `fd-lock 4.0.4` 发版 **2025-03-10**（643 天）

F4 的 G2 拆成 G2a/G2b 后才有可判的语义：petgraph 仓库 `master` 最新提交 **2026-11-14T22:37:41Z**（29 天前，活跃）→ 过；fd-lock 仓库 `master` 最新提交 **2025-04-23T15:00:13Z**（仓库也停）→ 不过。**这就是「发版停滞 ≠ 仓库停滞」的判别价值。**

### 3.3 F3 的许可证白名单与仓库实装不一致，导致 scraper 拒因写错

F3 `06` 头声明白名单只有 `Apache-2.0 / MIT / BSD-2 / BSD-3` 四项，据此把 scraper 的 `ISC` 判为「不在白名单」。
实读 `deny.toml`：`allow` 共 **10** 项，`ISC` 在列（注释写明「WSW-0 POC 批 vendor 增量补录（2026-11-18 评审修订）」并指向 `docs/rip3/wsw/04-ADR.md §四.3`）。
→ scraper 的真实拒因是**传递闭包 MPL-2.0**（与 lol_html 同源），不是 ISC。同理 lol_html 的「依赖」裁决也因闭包 MPL-2.0 被推翻。

> MPL-2.0 是否要加进 `deny.toml` 的 `allow`，属**合规面变更**，不在本卡范围。若将来要引 `lol_html`/`scraper`/任何 `cssparser` 系 DOM 库，必须单独立项裁决 MPL-2.0（其文件级 copyleft 与 BSD-3 的商业友好度不同），不能顺手加。

---

## 4. 同槽位排序（仅在两个候选都过八门时使用）

本卡唯一实际发生的槽位竞争是**文件锁**：09 fd-lock（G2 拒）vs 18 fs4（全过）→ 09 出局，18 无需打分即胜出。

若将来 09 复活（上游恢复发版），按 `00` §3 排序分复算：09 依赖面 `NEW=1`（25 分）、18 `NEW=1`（25 分）；下载量 09 = 79,767,155（20 分）、18 = 90,188,976（20 分）；活跃度按当时实测。当前 09 被 G2 卡死，**分数无意义**——这条正好演示「排序分不得推翻硬门」。

Markdown 解析槽位：13 pulldown-cmark（G3 拒）vs 14 comrak（延后）→ 13 出局。13 的 `NEW=1`（依赖面更干净）也救不了它，因为 G3 是硬门。

---

## 5. 交付给下游的三句话

1. **能引的只有 5 条**：text-splitter / calamine / petgraph / backon / fs4；其中 petgraph 必须 exact 钉，calamine 不得写 `xlsx`/`xls` feature。
2. **F3 的 6 条「依赖」里有 2 条被推翻**（fd-lock→拒、lol_html→拒），F3 的 9 条「拒绝」里有 1 条被翻正（fs4→依赖）。净变化：5 依赖 / 3 延后 / 10 拒绝。
3. **任何 DOM/CSS 选择器类库**（cssparser 系）在当前 `deny.toml` 下都过不了 G1，这是 MPL-2.0 的系统性限制，不是个案。
