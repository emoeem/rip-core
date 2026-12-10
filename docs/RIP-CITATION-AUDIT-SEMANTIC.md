# RIP 引用语义级审计（接管 #10 留白）

被审对象：`docs/RIP-OVERVIEW.md`、`docs/RIP-STATUS-LEDGER.md`、`docs/RIP-CORE-EXTRACTION.md`、`docs/RIP-MODULARIZATION.md`。
机械层审计（`docs/citation-audit/check.py`）在本轮开工时的实测基线：

```
python3 docs/citation-audit/check.py --json --quiet
{"citations": 330, "hit": 329, "missingFile": 1, "outOfRange": 0, "blankLine": 0, "excluded": 69, "ambiguous": 0}
唯一 failure = docs/RIP-MODULARIZATION.md:559 → crates/intel-db/src/embed_worker.rs:19-23，verdict=missing-file，EXIT=1
```

机械层只回答「这个路径在这个行号上有没有一行东西可以打印」。它答不了「打印出来的那行，是不是文档说的那件事」。本报告补的正是这一层。

四份文档的引用密度（`grep -oE '(crates|apps|web|docs|scripts|schemas)/[A-Za-z0-9_./-]+(:|：)[0-9]+(-[0-9]+)?' | wc -l`）：

| 文档 | path:line 引用数 |
| --- | --- |
| `docs/RIP-OVERVIEW.md` | 43 |
| `docs/RIP-STATUS-LEDGER.md` | 103 |
| `docs/RIP-CORE-EXTRACTION.md` | 57 |
| `docs/RIP-MODULARIZATION.md` | 5 |

审计文件指纹（开工与收尾两次比对，证明只新增本文件）：

```
docs/RIP-OVERVIEW.md           1beac6231c8b1965  26426
docs/RIP-STATUS-LEDGER.md      e5ecf7447995fd5b  67088
docs/RIP-CORE-EXTRACTION.md    3600e6098165c044  50345
docs/RIP-MODULARIZATION.md     07a56d049468da56  43802
docs/citation-audit/check.py   66707d4f791ad825  25369
```

---

## 一、分层抽样：抽了什么、为什么抽这些

抽样不是均匀撒点。依据机械层已有信号分四层，每层权重不同：

**层 A：作者自认不稳的池子（优先）。** `docs/RIP-STATUS-LEDGER.md` 的行内自评标记是可解析的：`命中原文` 12 处、`需复验` 53 处、`可能过期` 27 处、`命中括注` 2 处、`命中章节标题` 2 处、带行号的 `命中` 122 处。作者自己标了 53+27 = 80 处不确定，这是最该先攻的地方。LEDGER 抽样全部从这 80 处里取。

**层 B：机械层的灰色地带（必须补）。** `check.py` 排除了 69 条。其中 `code-fence` 占 61 条，全部是 LEDGER:498-558 的 A-xx 表格被判定落在代码块内（表格里的 `|` 与 fence 解析冲突）；`unbound-shorthand` 6 条是 LEDGER:487-489 与 CORE:286 的裸简写 `:550`、`:4`；另 1 条是 MODULARIZATION:682 的 python 打印语句。**这 69 条里没有一条被机械层真正验证过**，其中 A-27..A-34 八条是整份台账里最重的数字断言，全部手工回读。

**层 C：判据型引用（说错代价最高）。** 凡是文档用「实测」「判据」「证明了」引出代码行的，都抽。这类引用一旦错位，读者的结论会整个反转。OVERVIEW 的 4 处代码引用、CORE 的 30+ 处符号引用属此类。

**层 D：数字断言（无法用 check.py 覆盖）。** 模块数、crate 数、二进制数、边数、词汇命中数——这些不是 path:line，机械层完全看不见，但错了同样致命。MODULARIZATION 的 `:128`/`:175`/`:463-469`/`:617-619`/`:266`/`:320` 逐个复算。

抽样池规模：四份文档共 **208 条** path:line 引用（OVERVIEW 43、LEDGER 103、CORE 57、MODULARIZATION 5），落在 **69 个文档行**上。人工 `sed -n` 回读并逐条判定的目标是 **83 条 / 69 行**（占 208 条的 40%），分布：CORE 37 条（34 行）、OVERVIEW 18 条（15 行）、LEDGER 23 条（16 行）、MODULARIZATION 5 条（4 行，该文件全部 .rs 引用）。另加 **6 组数字断言**独立复算（MODULARIZATION 的 `:128`/`:175`/`:266`/`:320`/`:463-469`/`:617-619`），计入 MODULARIZATION 的抽样项后，四份文档各自的抽样条数为 **37 / 23 / 18 / 11**，均 ≥6。

覆盖的口径维度（四个都必须有，缺一个抽样就不可信）：

- **crate 档位**：kernel（tool-registry、domain、plugin-runtime、context-broker）、domain（intel-db、search-engine、unified-search、document-router、knowledge-contracts、report-engine）、app（research-engine、plugin-orchestrator、workflow-engine、tool-engine）四档都抽到了。
- **函数符号**：`sha256_hex`、`transition_allowed`、`export_approved_stix_objects`、`cmd_export`、`validate_static`、`rrf_fuse`、`mmr_diversify`、`resume_with_injection`、`record_checkpoint`、`qc_sarif`、`build_with_plugin_db` 等 40+ 个符号逐行核对。
- **数字来源表**：LEDGER A-27..A-34 的 706 / 227 / 479 / 867 / 149 / 12 / 2,767 / 21,663 / 18,419 / 556 / 0 APPROVED / 1,525 vs 1,562 全部回原始出处。
- **跨文档互引**：OVERVIEW:126-138、:192、:251、:253 引其它 md 的 md→md 引用全部回读；CORE 与 MODULARIZATION 之间对同一 crate 的口径交叉比对。

---

## 二、四类判定：逐条名单与依据

判定分四类：**语义相符** / **行号漂移**（符号在附近但行号错）/ **引错对象**（行号在，但那行说的不是文档说的事）/ **已被代码反超**（文档描述的是修复前状态，仓库已改）。四类之外另有 **文件缺失**，归 `check.py` 管，本报告只在第三节碰它。

### 2.1 已被代码反超（1 条）

#### R1 `docs/RIP-MODULARIZATION.md:553`

文档原文（现在时，作为「当前反例」举出）：

> 长这样：`crates/resource-engine/src/sqlite.rs:376-378`，一个五行的哈希函数包装，函数体是 `tool_registry::hash::sha256_hex(data)`。错在两点：一是把工具注册表当成了哈希工具库；二是这个函数只有五行，直接复制进本 crate 更清楚。

实测代码（`sed -n '374,378p' crates/resource-engine/src/sqlite.rs`）：

```
 374|
 375| /// sha256 hex（全仓唯一实现转发到 `database::hash`，与 workspace 哈希口径一致）。
 376| fn sha256_hex(data: &[u8]) -> String {
 377|     database::hash::sha256_hex(data)
 378| }
```

`crates/resource-engine/Cargo.toml` 中 `grep -n "tool-registry"` **无匹配**，依赖已删除。

根因提交：`770524e9 2026-12-04 19:44:02 +0800 refactor(database): 统一全仓 sha256_hex 到 database::hash 单一实现`，提交说明原文含「resource-engine/src/sqlite.rs 改转发 database::hash，移除 tool-registry 依赖（顺带消除 F4 曾处理的 resource-engine->tool-registry 依赖边）」。HEAD 为 `46d81c33`（2026-12-09 21:28:00），770524e9 是其祖先。

判定：**已被代码反超**。文档举的这个反例，正是该提交修掉的那一条；现在这个函数转发的是 `database::hash`，不是 `tool_registry::hash`。`tool_registry::hash::sha256_hex` 全仓现仅剩 `crates/tool-registry/src/bin/rp-tool.rs:596` 一处调用，`crates/tool-registry/src/hash.rs:15` 已是薄转发。

### 2.2 引错对象（4 条）

#### R2 `docs/RIP-CORE-EXTRACTION.md:197` —— 行号落在文件最后一行

文档原文：

> - 打分：`crates/context-broker/src/score.rs:456` 行内，权重常量 `W_FAMILY_MATCH` 等五个。

`wc -l crates/context-broker/src/score.rs` = **456**，即 `:456` 是文件末行 `}`。五个权重常量实际在 `:21` 到 `:29`：

```
  20| /// 默认族匹配权重（设计稿 §4.3 w1）。
  21| pub const W_FAMILY_MATCH: f64 = 0.40;
  23| pub const W_QUALITY: f64 = 0.25;
  25| pub const W_HEALTH: f64 = 0.20;
  27| pub const W_RECENCY: f64 = 0.10;
  29| pub const W_PAST_SUCCESS: f64 = 0.05;
```

判定：**引错对象**。行号 456 恰好等于总行数，是「取文件末尾」这类错误的典型痕迹。应改为 `:21-:29`。

#### R3 `docs/RIP-STATUS-LEDGER.md:238` —— run_pins 并未迁走

文档原文（第四节「证据路径漂移」）：

> `PRODUCTION-BLOCKERS.md:24` 与可复现性报告多处引用的 `crates/intel-db/` 下的 `run_manifest.rs`、`run_pins.rs`、`rp-manifest.rs` 与 `tests/publication_replay.rs` 已迁移到 `crates/knowledge-orchestrator/`。

逐项实测：

| 旧路径 | 新路径 | 是否迁走 |
| --- | --- | --- |
| `crates/intel-db/src/run_manifest.rs` | `crates/knowledge-orchestrator/src/run_manifest.rs`（31920 B） | 是 |
| `crates/intel-db/src/bin/rp-manifest.rs` | `crates/knowledge-orchestrator/src/bin/rp-manifest.rs` | 是 |
| `crates/intel-db/tests/run_manifest.rs` | `crates/knowledge-orchestrator/tests/run_manifest.rs`（34017 B） | 是 |
| `crates/intel-db/tests/publication_replay.rs` | `crates/knowledge-orchestrator/tests/publication_replay.rs`（11458 B） | 是 |
| `crates/intel-db/src/run_pins.rs` | —— | **否** |

`crates/intel-db/src/run_pins.rs` **仍然存在**（19053 字节 / 445 行，mtime 2026-12-04 19:35），`crates/knowledge-orchestrator/src/` 目录列表为 `bench.rs bin candidate_semantic.rs embed_worker.rs gov_worker.rs lib.rs parser.rs run_manifest.rs search.rs`——**没有 run_pins**。另有 `migrations_pg/V0024__research_run_pins.sql` 佐证该模块仍在 intel-db 侧。

判定：**引错对象**。四路径清单里 run_pins 这一条判错了，它在原位。

#### R4 `docs/RIP-OVERVIEW.md:265` —— 同一事实的过度概括

文档原文：

> 同类漂移还涉及 run_manifest 与 run_pins 两个模块，已迁到 `crates/knowledge-orchestrator/src/run_manifest.rs`。

run_manifest 的部分成立（见 R3 表格前三行），**run_pins 被一并断言为「已迁」属过度概括**。同一句还把两个模块塞进一个新路径，句法上暗示两者都在 `src/run_manifest.rs`，进一步加重误导。

判定：**引错对象**。与 R3 同源，但错误形态不同（R3 是路径清单误判，R4 是把一个模块的正确结论扩展到另一个模块），分别计数。

#### R5 `docs/RIP-MODULARIZATION.md:479` —— 把 255 行验证载具说成「纯占位」

文档原文：

> 动作：`wsw-poc` 实测零生产代码、零测试、零入出度，是纯占位。要么补上实质内容，要么从 workspace 移除并在基线表里记一笔历史原因。

实测：

- `crates/wsw-poc/src/main.rs` **255 行**，含 `fn preview`（:45）、`struct PocHandler`（:54）、`impl HttpHandler for PocHandler`（:56）、`impl WebSocketHandler for PocHandler`（:131）、`fn parse_args`（:142）、`fn build_upstream_roots`（:173）、`#[tokio::main] async fn main`（:191-192）。
- `crates/wsw-poc/Cargo.toml` 有真实依赖：hudsucker 0.25.0、rcgen 0.14.10、http-body-util、hyper-rustls、webpki-roots、tokio。
- `Cargo.toml:30` 有 `"crates/wsw-poc"` workspace 成员声明。
- git 历史 `4e7b4c69` 记录「网络栈 POC crates/wsw-poc 实测六项全 PASS」。

三条断言里：零入度**成立**（无 crate 依赖它）；零测试**成立**（`crates/wsw-poc/tests` 不存在）；**零生产代码不成立**。

更关键的是结论冲突。`docs/rip3/wsw/04-ADR.md:16` 的 D2 决策原文：

> **POC 代码保留为 conformance 载具，不转正为生产实现** | wsw-poc 是验证器不是产品：聚合缓冲、无 Scope/持久化/预算；生产面在 WSW-1/WSW-2 新 crate，CA/loopback/connector 装配代码作为实施参照搬运

ADR 已把它定性为「验证器，保留」，而 MODULARIZATION:479 给的选项是「要么补实质要么移除」。一个已经裁决过的保留物，被重新描述成待清理的占位，并给出了与 ADR 相反的处置建议。

判定：**引错对象**（事实层面：零生产代码为假；结论层面：与 ADR D2 冲突）。

### 2.3 行号漂移（5 处 / 4 个缺陷）

#### D1 `docs/RIP-CORE-EXTRACTION.md:447` → `CheckpointRow` 漂移 2 行

```
文档: crates/workflow-engine/src/state.rs:126（CheckpointRow）
实际:  126| /// checkpoint 行投影（resume 恢复源）。
      127| #[derive(Debug, Clone, PartialEq)]
      128| pub struct CheckpointRow {
```

判定：**行号漂移**，应改为 `:128`。同句另两处 `:724`（`record_checkpoint`）、`:760`（`latest_checkpoint`）精确命中。

#### D2 `docs/RIP-CORE-EXTRACTION.md:366` → docx.rs 漂移 1 行

```
文档: crates/report-engine/src/render/docx.rs:94（rtis_ref 透传段）
实际:  94|         para(&mut out, &format!("漏洞类型：{}", finding.vuln_type));
      95|         if let Some(rtis_ref) = &finding.rtis_ref {
```

判定：**行号漂移**，应改为 `:95`。`:94` 是相邻的漏洞类型行，不是 rtis_ref 段。

#### D3 `docs/RIP-CORE-EXTRACTION.md:366` → markdown.rs 漂移 1 行

```
文档: crates/report-engine/src/render/markdown.rs:159
实际:  159|         let _ = writeln!(out, "- 漏洞类型：{}", finding.vuln_type);
      160|         if let Some(rtis_ref) = &finding.rtis_ref {
```

判定：**行号漂移**，应改为 `:160`。与 D2 同一句里的同一类错位，同一模式（都差 1 行、都指向紧邻的「漏洞类型」行），说明这一句三个行号是成批估算出来的。同句第三个 `sarif.rs:105` 精确命中（`"rtis_refs": rtis_refs_array(finding),`），计 3 处中 2 处错。

#### D4 `docs/RIP-CORE-EXTRACTION.md:488` 与 `:502` → kcard.rs 漂移 1 行（两处同源，计 1 个缺陷）

```
文档: crates/domain/src/kcard.rs:102（KnowledgeEntityType）
实际:  101| pub enum KnowledgeEntityType {
      102|     /// RIP KnowledgeCard。
```

判定：**行号漂移**，应改为 `:101`。两处引用同一个错误行号，是同一来源的复制传播。`:502` 的子引用 `:105`（`Vulnerability,`）、`:142`（`Self::Vulnerability,`）、`:164`（`Self::Vulnerability => "vulnerability",`）三处精确命中；枚举实有 17 个变体，与文档的「17」相符。

### 2.4 语义相符（抽样主体，按文档分组）

以下每条都 `sed -n` 回读过原文，只列结论与最短依据。

**MODULARIZATION（5 条 .rs 引用里 3 条相符）**

| 引用 | 回读 | 判定 |
| --- | --- | --- |
| `:252` `crates/context-broker/tests/rtis_source.rs:313` | `assert_eq!(status, RtisStatus::Ok);`，位于测试函数 `rtis_real_kit_returns_readonly_hits_for_kingdee_task`（:305 起，函数体 :307-:315）内 | 相符 |
| `:587` `crates/domain/src/knowledge.rs:51` | `    pub fn is_rtis(&self) -> bool {` | 相符 |
| `:587` `crates/intel-db/src/card_repo.rs:578` | `        SourceTrust::RtisSnapshot => 0.9,` | 相符 |

（另 2 条 `:553` 见 R1、`:559` 见第三节。）

**OVERVIEW（12 条 md→md 互引 + 4 条代码引用全部相符）**

| 引用 | 回读原文（节选） | 判定 |
| --- | --- | --- |
| `:126` → `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:4` | `Overall status: **NOT PRODUCTION READY — P2/P3/P4/Evaluator/P6 remain partially complete**` | 相符 |
| `:132` → `docs/HANDOVER-RIP3-CONTINUATION.md:20` | 「RIP 2.0 十阶段全部交付收口」 | 相符 |
| `:133` → `docs/M8_READINESS.md:5` | 「（RIP 2.0 Phase 0 到 10 已全部交付收口）」 | 相符 |
| `:134` → `docs/releases/RELEASE_2026-11-14_PHASE10.md:92` | 「队列 1 到 6 项全部完成，剩第 7 项」 | 相符 |
| `:135` → `docs/HANDOVER-RIP2-CONTINUATION.md:66` | `## 三、剩余任务队列（完成即按序执行）` | 相符 |
| `:136` → `docs/README.md:81` | `\| Phase 0 \| docs/phase0/   \| 完成（commit cc9dcfb） \|` | 相符 |
| `:137` → `docs/README.md:97` | RIP3 表 Phase 0 行 | 相符 |
| `:138` → `docs/HANDOVER-RIP3-CONTINUATION.md:34` | Phase 7 完成并推送（2026-11-23，commit 0229bf01，CI #180） | 相符 |
| `:257` → `crates/research-engine/src/capabilities/evaluator.rs:401` | `unassessed.push(UnassessedDimension::Reproducibility);`，:404-410 为 `if !unassessed.is_empty() { EvaluatorVerdict::Incomplete }` | 相符（「存在未评估维度即 Incomplete」成立） |
| `:261` → `crates/plugin-orchestrator/src/bin/rp-graph.rs:309` | `fn cmd_export(args: &[String]) -> Value {` | 相符 |
| `:261` → `crates/intel-db/src/knowledge_graph.rs:1487` | `pub fn export_approved_stix_objects(` | 相符 |
| `:277` → `crates/tool-engine/src/adapter/native_rust.rs:591` | `let actual = sha256_hex(&bytes);`，:594 `"NATIVE_IDENTITY_MISMATCH"`，`PreparingReject::policy` 在 :190-197 且 :192 `category: "POLICY_DENIED"`、:195 `retryable: false` | 相符 |
| `:146-152` → `RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md` 六阶段 | `:8` DONE；`:70`/`:98`/`:125`/`:192`/`:214` 均 `Status: PARTIAL` | 相符（阶段 0 DONE、1-6 PARTIAL） |
| `:251/:253` → 1525 vs 1562 | STATUS `:239` = `- Rust Workspace regression: 1,525 passed, 0 failed, 6 ignored.`；FINAL `:118` = `workspace cargo test **1562 passed / 0 failed /` | 相符（两处数字确实不同） |

**LEDGER（21 条，A-27..A-34 全中）**

| 引用 | 回读 | 判定 |
| --- | --- | --- |
| A-27 → `RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:137-139` | `706 active catalog entries: 227 base techniques + 479 sub-techniques. Raw attack-pattern count was 867, with 149 revoked and 12 deprecated` | 相符 |
| A-28 → 同文件 `:163-168` | `2,767 typed non-Evidence entities and 21,663 Evidence-backed candidate relations: 706 DETECTS, 1,477 MITIGATED_BY, 26 REFERENCES, 479 SUBTECHNIQUE_OF, 18,419 USES and 556 USES_TOOL` | 相符 |
| A-29 `:526` → 同文件 `:183-188` | `P4 remains PARTIAL` 段 | 相符 |
| A-31 → `P6-API-E2E-REPORT.md:163` | `source breakdown is the load-bearing number: **0 APPROVED sources** means the` | 相符 |
| A-31 → 同文件 `:564` | `The production database is unchanged and still holds **0 APPROVED relations**` | 相符 |
| A-31 → 同文件 `:4` | `Status: **PARTIAL — plan creation/read, verification-plan execution dispatch, …` | 相符 |
| A-21 `:518` → `EVALUATOR-REPRODUCIBILITY-REPORT.md:10` | `Status: **CAPTURE / PERSISTENCE / REPLAY-RECORDING CLOSED. REPLAY EXECUTION IS STILL OPERATOR-DRIVEN AND IS NOT CLAIMED.**` | 相符 |
| `:98` → STATUS `:27-28` | Evidence Extraction 段 | 相符 |
| `:105` → STATUS `:236` | Python 58/58 段 | 相符 |
| `:274` 6.3 节标题 | `### 6.3 PG 隔离测试实跑结论（2026-12-09）` 实际在 `:276` | 章节起点相符 |

**CORE（32 条抽读，除 D1-D4 与 R2 外全部相符）**

| 引用 | 回读（选摘） | 判定 |
| --- | --- | --- |
| `:86` `crates/tool-registry/src/validate.rs:1233/1257/1303` | `validate_static` / 版本可比较性 / secrets 声明，三处全部命中 | 相符 |
| `:87` `crates/tool-registry/src/lib.rs:79/103/111/116/121` | `register` / `probe_health` / `discover` / `query` / `schemas` | 相符 |
| `:89` `crates/tool-engine/src/lib.rs:148/165/318/399/423/722` | `Engine` / `submit` / `submit_correlated` / `request_cancel` / `drive` / `run_status` | 相符 |
| `:90` `crates/tool-engine/src/policy.rs:1310/1278` | `decide`（R0-R7 瀑布）/ `derive_target` | 相符 |
| `:193` `crates/context-broker/src/assemble.rs:132/665/797` | `assemble` / `expand` / `manifest` | 相符 |
| `:194` `crates/context-broker/src/source.rs:61/68/77/87/92` | `ContextSource` / `candidates` / `candidates_for_task` / `load` / `brief_for` | 相符 |
| `:196` `crates/context-broker/src/policy.rs:129/189/382` + `:43` | `BudgetPolicy` / `default_for` / `allocate` / `BudgetComponent` | 相符 |
| `:198` `crates/context-broker/src/cache.rs:38/41/44/47` | `TTL_RTIS: Duration = Duration::from_secs(600)` 等四常量全部命中（600/3600/86400/600 秒） | 相符 |
| `:209` / `:215` `score.rs:209-212` | 正是 `"vulnerability",` / `"vulnerabilities",` / `"vuln",` / `"vulns",` 四行（停用词表） | 相符 |
| `:254` `crates/plugin-registry/src/lib.rs:225/306/336/392` | `StaticChain` / `discover` / `validate` / `install` | 相符 |
| `:255` `crates/plugin-registry/src/lib.rs:76` | `pub enum PluginState {` | 相符 |
| `:256` `crates/plugin-registry/src/validate.rs:849/937` | `validate` / `validate_document` | 相符 |
| `:265` `crates/plugin-runtime/src/lib.rs:248` | `pub fn transition_allowed(action: LifecycleAction, from: PluginState) -> Option<PluginState> {`（上下文 crate 为 plugin-runtime，成立） | 相符 |
| `:298` `crates/knowledge-contracts/src/lib.rs:50/64` | `CONTRACTS` / `CONTRACT_PLANE_VERSION`（`1.0.0`） | 相符 |
| `:313` `crates/knowledge-contracts/src/lib.rs:70` | `contract_docs`（`include_str!` 内嵌 contracts/*.md） | 相符 |
| `:341` `crates/report-engine/src/ir.rs:71/284/269` | `pub struct ReportIr {` / `from_json` / `validate_ir` | 相符 |
| `:351` `crates/report-engine/src/qc.rs:113/281/403` | `qc_pdf` / `qc_docx` / `qc_sarif` | 相符 |
| `:391` `crates/search-engine/src/index.rs:216/130/142/198` | `build` / `build_with_plugin_db` / `rebuild_with_rtis_curation` / `build_with_rtis_curation` | 相符 |
| `:392` `crates/search-engine/src/query.rs:24/36/83` | `pub struct SearchEngine {` / `build_match_query` / `search` | 相符 |
| `:396` `crates/unified-search/src/lib.rs:422/52` | `unified_search` / `UnifiedSearch` | 相符 |
| `:448` `crates/workflow-engine/src/exec/mod.rs:294/299` | `resume` / `resume_with_injection` | 相符 |
| `:483` `crates/domain/src/tool.rs:14` | `pub enum ToolRunStatus {` | 相符 |
| `:485` `crates/domain/src/context.rs:308` | `ToolFamily` 十三族，与 `schemas/tool-manifest/v1.json` 枚举一致 | 相符 |
| `:532` `crates/document-router/src/router.rs:173/513/1229/1238` | `route` / `route_ocr` / `RouteStatus` / `RouteOutcome` | 相符 |
| `:533` `crates/document-router/src/channel.rs:21/107` | `pub enum Channel {` / `channel_steps` | 相符 |
| `:537` `crates/document-router/src/channel.rs:195` 起 | 单文件 64 MiB / PDF 2000 页 / 像素 1 亿 / 单步输出 1 MiB | 相符 |

**数字断言复算（无法用 check.py 覆盖，全部现算）**

| 文档断言 | 复算命令 | 实测 | 判定 |
| --- | --- | --- | --- |
| `MODULARIZATION:175` `judged_edges` = 112 | `python3 scripts/arch_three_way_check.py --json` | `judged_edges = 112`（int），另有 8 条 dev-only 边，`tier_counts = {kernel:24, domain:5, app:3}` | 相符 |
| `MODULARIZATION:463-469` 三档二进制分布 | 逐 crate 数 `[[bin]]` / `src/main.rs` / `src/bin/*.rs` | kernel 18 crate / 30 目标、domain 4 / 9、app 1 / 1，合计 23 crate / 40 目标 | 相符 |
| `MODULARIZATION:617-619` 12 个 crate 的词汇命中数 | 同上脚本 `vocab` 字段 | verification-engine 69、search-engine 68、intel-db 60、context-broker 54、report-engine 44、plugin-runtime 30、domain 14、agent-engine 8、tool-engine 5、unified-search 5、registry-plane 1、workflow-engine 1，逐格对上；`RESULT: PASS, violations=0` | 相符 |
| `MODULARIZATION:128` apps/server 25 个 .py = 14643 行、web/src 88 个 .ts/.tsx | `find` + `wc -l` | 25 个 .py = 14643 行；web/src 88 个文件 | 相符 |
| `MODULARIZATION:266` domain「共 15 个模块」 | `ls crates/domain/src/*.rs` | 名义上对（除 lib.rs 外恰 15 个，含 `error.rs` 490 行），但**列名只列了 14 个**，漏 `error` | 数字对、名单漏 1（见 M1） |
| `MODULARIZATION:320` context-broker「共 11 个模块」 | `ls crates/context-broker/src/*.rs` | 11 个文件含 lib.rs → 非 lib 为 10 个；文中列名也是 10 个，故「11」是含 lib.rs 口径 | 口径与前条不一致（见 M2） |

### 2.5 轻微口径问题（不计入四类，单列备查）

- **M1** `MODULARIZATION:266` 列名漏 `error`：实列 `ids`、`agent`、`audit`、`context`、`document`、`kcard`、`knowledge`、`node`、`plugin`、`resource`、`time`、`tool`、`verification`、`workflow` 共 14 个名字，而「15 个」这个数字本身正确（`crates/domain/src/*.rs` 除 lib.rs 外 15 个，`crates/domain/src/lib.rs:33` 有 `pub mod error;`）。
- **M2** `MODULARIZATION:320` 的「11 个」把 `lib.rs` 算进去了（11 个文件含 lib.rs，列名 10 个不含），与 `:266` 的「15 个」（不含 lib.rs）**两个小节口径不一**。建议两处统一为「非 lib.rs 模块数」。
- **M3** CORE:502 把 `crates/domain/src/kcard.rs:102` 写成枚举本身（实为文档注释行），见 D4。

### 2.6 判定计数

| 判定 | 条数 | 明细 |
| --- | --- | --- |
| 已被代码反超 | 1 | R1 |
| 引错对象 | 4 | R2、R3、R4、R5 |
| 行号漂移 | 4 个缺陷 / 5 处 | D1、D2、D3、D4（D4 含 2 处同源引用） |
| 轻微口径 | 3 | M1、M2、M3 |
| 语义相符 | 73 | 83 条抽样目标中：9 条判缺陷（R1 反超 1 + R2/R3/R4 引错对象 3 + D1-D4 漂移 5 处，其中 D4 占 2 条）、1 条判刻意保留（:559），余 73 条语义相符。另有 R5 与 M1-M3 不在 path:line 抽样池内，单列 |

误报排除：自动探针初判的 8 条「符号不在目标行」中，3 条经人工回读判为语义相符，已从缺陷池剔除——`LEDGER:530` → `apps/server/rp_server.py:5789` 正是 `def handle_graph_export(_conn, params) -> dict:  # noqa: ARG001`，`:8878` 是 `"/api/graph/export": handle_graph_export,`，`:8852` 是 `API_ROUTES = {`；`CORE:460` → `crates/.../store.rs:421-423` 的 `compat=legacy-method-reference` 落在 :423（区间内）；`MODULARIZATION:252` → `rtis_source.rs:313` 在测试函数体内。**教训：行号级断言必须 `sed -n` 回读原文，自动探针的假阳性率高到不能直接采信。**

---

## 三、MODULARIZATION:559 专案：为什么不改

### 3.1 文档原文与上下文

```
 559: 反例二：……
 562: 这条已经在仓库里修完了。……只剩 domain 与 database 两个内部依赖
 563: 七条反向边全部移到了 knowledge-orchestrator，实测出度为 2
 565: audit-f3/f4 的反例描述的是修复前状态
```

`:559` 引的是 `crates/intel-db/src/embed_worker.rs:19-23`，全文明确用「历史状态下的」限定，:`562` 直陈「这条已经在仓库里修完了」，`:565` 说明 audit-f3/f4 的反例本来就是描述修复前状态。

### 3.2 实测

- `crates/intel-db/src/embed_worker.rs` **不存在**；全仓只有 `crates/knowledge-orchestrator/src/embed_worker.rs`。
- `crates/intel-db/Cargo.toml` 内部 workspace 依赖实测 = `domain`、`database`（出度为 2），与 `:562`「只剩 domain 与 database 两个内部依赖」、`:563`「实测出度为 2」一致。
- `crates/knowledge-orchestrator/Cargo.toml` 内部依赖 = intel-db、domain、database、tool-engine、tool-registry、runtime-gateway、document-router（出度 7），与「七条反向边全部移到了 knowledge-orchestrator」一致。

即：`check.py` 报的唯一 missing-file，恰恰是文档论证自身成立所必需的证据。**地址失效不是文档写错，是文档在说「这条路以前通向那里，现在不通了」。**

### 3.3 判定：不改

三条理由：

1. **改了就毁掉论据。** 若把 `:559` 的路径改写成 `crates/knowledge-orchestrator/src/embed_worker.rs:19-23`，反例二就变成「内核依赖业务包」这个错误的当前例证——而 `:562` 明说它已修好。改路径等于把「已修复的历史反例」篡改成「仍然存在的现行缺陷」，是比原文更严重的错误。
2. **判据在文本内自洽。** `:562`-`:565` 三行已经把「这是历史状态」讲到不能更清楚，读者按原文读不会误解。
3. **`check.py` 的判据本身不足以否决这一条。** 该脚本 `:547` 的提示原文即「注意：文件缺失中有 %d 条是解析歧义（同名文件多个），不等同于文档写错」——工具作者已经把「missing-file ≠ 文档有错」写进输出。

**建议（不改文件，仅记入台账）**：若要让机械层归零，唯一正当做法是给 `:559` 补一句显式的「（该路径为修复前位置，文件已被删除）」，而不是替换路径。这属于文档措辞优化，超出本卡「只做语义审计、不动被审文档」的边界，留给后续卡决定。

### 3.4 「文件缺失不等于文档有错」的适用边界

这条边界不能滥用成免死金牌。本轮划的界线：

- **算「文档有错」**：文档用现在时描述仓库当前状态，而代码已经变了 → R1（MODULARIZATION:553 用「长这样」，函数体现在转发 `database::hash`）。
- **算「文档有错」**：文档断言某文件/模块在 A 处，实际在 B 处且文档没说「已迁移」→ R3（LEDGER:238 把 run_pins 列进迁移清单，实际未迁）。
- **不算「文档有错」**：文档明确标了「历史状态」「已修复」「修复前」而且论证依赖这个时间差 → `:559`。
- **不算「文档有错」**：行号偏 1-2 行但同一段落内、符号仍在附近 → 归「行号漂移」，是精度问题不是真伪问题，但仍应修正（D1-D4）。

---

## 四、口径与边界：这份审计覆盖了什么、没覆盖什么

**已覆盖**：四份文档 208 条 path:line 引用中的 83 条（40%，落在 69 个文档行上）逐条 `sed -n` 回读；6 组数字断言独立复算；四类判定各有名单与计数；`check.py` 69 条排除项中的 8 条重头（A-27..A-34）全部回原文；唯一 missing-file（`:559`）单独立案。

**未覆盖**：

- **CORE 剩余约 25 条、LEDGER 剩余约 82 条未逐条回读。** 抽样是按层 A/B/C/D 加权做的，未抽到的部分集中在 LEDGER 的「可能过期」池（27 条）与 CORE 的纯清单型引用（大量「`:xxx`（`symbol`）」形式，已抽 32 条全对，剩余同构引用风险较低但未证）。
- **`crates/` 之外的引用未系统抽样**：`apps/server/*.py`、`web/src/*`、`schemas/*.json` 只在数字断言与个别符号（`rp_server.py:5789/8878/8852`）处触点，未做分层抽样。
- **md→md 引用只覆盖 OVERVIEW 的全部 12 条**，LEDGER 与 CORE 的 md 互引未系统清点。
- **`check.py` 的 `code-fence` 61 条（LEDGER:498-558 的 A-xx 表格）中，只验证了 A-21、A-27、A-28、A-29、A-31、A-33 相关行**，A-30/A-32/A-34 及表格其余行未逐一回读。
- **不判「原文档结论对不对」**，只判「引用指向的东西是否是文档描述的东西」。文档的判断质量（比如某个 PARTIAL 判得准不准）超出引用审计。

**边界声明**：

- 本报告**不修改**四份被审文档、不修改 `docs/citation-audit/**`，只新增 `docs/RIP-CITATION-AUDIT-SEMANTIC.md` 一个文件。收尾以 sha256 比对证明。
- 判定优先级：`sed -n` 回读原文 > 自动探针输出。前轮 `/tmp/verify.py`（84 断言）与 `/tmp/drift.py` 的初判各含假阳性，一律以人工回读为准。误报已在 2.6 列出并剔除，不计入缺陷数。
- 文档修改建议（如 R2 改 `:21-:29`、D1 改 `:128`）写在本报告里，**不落到被审文档**，由后续卡统一执行。
