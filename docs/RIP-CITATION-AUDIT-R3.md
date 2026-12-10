# RIP 引用语义审计（第三轮）：台账「可能过期」池逐条复核

## 一、这是什么 / 不做什么

**这是什么**：对 `docs/RIP-STATUS-LEDGER.md` 里 21 处标了「可能过期」的行做逐条复核，
回答一件事——那些被台账怀疑过期的断言，**今天还成不成立**。

**解决什么问题**：前两轮（`docs/RIP-CITATION-AUDIT-SEMANTIC.md`）按文档分层抽样，
台账 21 处「可能过期」标记恰好落在抽样之外，只被当作线索、没有被逐条验证。
本文件补这一块空白。

**不做什么**：不判断被引文档的结论对不对（那是领域评审的事）；不改任何既有文档；
不新增对四份交付文档的判定；不碰 `crates/**` 与任何已验收产物。

## 二、范围与口径

- 被审对象：`docs/RIP-STATUS-LEDGER.md`，573 行，sha256 前 8 位 `8634276e`（#16 修后基线）。
- 池子怎么来的：`grep -n '可能过期' docs/RIP-STATUS-LEDGER.md` 命中 22 行，
  其中 `:46` 是词表定义行（解释这个标记是什么意思），实际标记 21 行。
- 去重口径：21 行标记分两处出现——第二节汇总表 9 行、第五节 A 编号表 12 行，
  前 9 个编号在第五节重复出现。按 A 编号去重得 **12 个条目**。
- 每条复核三件事：① 引用的 path:line 还指不指得到；② 五行内能否回读到台账复述的那句原文；
  ③ 台账标注的「实测值」今天复算还是不是那个数。
- 判定只有四类：**引用相符** / **路径失效** / **数字被反超** / **无法复核**。
- 只读：本轮对 `docs/`、`crates/`、`PRODUCTION-BLOCKERS.md` 零写入。

## 三、逐条结果

### 3.1 逐条结果表

| 编号 | 台账行 | 引用目标 | 回读结果 | 判定 |
|---|---|---|---|---|
| A-06 | `:512`、`:87` | `docs/README.md:97-103` | 命中 Phase 0 到 Phase 6 共 7 行，状态列全写「完成」 | 引用相符 |
| A-26 | `:532` | `docs/rip3/RIP3-FINAL-ACCEPTANCE-REPORT-2026-12-01.md:3` | 命中 `Status: **NOT FINAL / NOT PRODUCTION READY**` | 引用相符 |
| A-29 | `:535`、`:127` | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:183-188` | 命中「P4 remains PARTIAL until … approved RIP graph export」 | 引用相符 |
| A-31 | `:537`、`:129` | `docs/rip3/final-acceptance/P4-STIX-INTEROPERABILITY-REPORT.md:4` | 命中「generic typed graph import and approved graph export remain」 | 引用相符 |
| A-32 | `:538`、`:130` | `docs/rip3/final-acceptance/P4-RELATION-MAPPING-REPORT.md:4` | 命中「approved-state STIX export and the browser review surface remain」 | 引用相符 |
| A-43 | `:549`、`:151` | `docs/architecture-3.0/00-executive-summary.md:25` | 命中「Rust crates: 25」；实测 32 个包、`crates/` 31 目录 | 数字被反超 |
| A-44 | `:550`、`:152` | `docs/architecture-3.0/00-executive-summary.md:26` | 命中「SQLite migration files: 33」；实测 36 | 数字被反超 |
| A-45 | `:551`、`:153` | `docs/architecture-3.0/00-executive-summary.md:27` | 命中「31 JSON + 22 YAML」；实测 45 JSON + 17 YAML 共 62 文件／46 唯一 id | 数字被反超 |
| A-46 | `:552` | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:72` | 命中「56 native JSON/YAML manifests」；62／46／53 三个口径都不等于 56 | 数字被反超 |
| A-47 | `:553` | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:100-102` | 命中「Tool 20」；本轮 PG 不可达，无法复算 | 无法复核 |
| A-58 | `:564`、`:177` | `PRODUCTION-BLOCKERS.md:24` 引 `crates/intel-db/tests/publication_replay.rs` | 该路径不存在；实测在 `crates/knowledge-orchestrator/tests/` | 路径失效 |
| A-59 | `:565`、`:178` | `PRODUCTION-BLOCKERS.md:25`「28 modified + 9 untracked」 | `git status --short` 实测 25 项，与 37 项也不符 | 数字被反超 |

### 3.2 分类计数

| 判定 | 条数 | 编号 |
|---|---|---|
| 引用相符 | 5 | A-06、A-26、A-29、A-31、A-32 |
| 无法复核 | 1 | A-47 |
| 数字被反超 | 5 | A-43、A-44、A-45、A-46、A-59 |
| 路径失效 | 1 | A-58 |
| 合计 | 12 | — |

**结论一句话**：12 条里 6 条「台账说得对但现状更糟或现状查不了」，
6 条「台账的怀疑今天依然成立」，**没有一条是台账误报**。
也就是说这 21 处标记的判读质量是可靠的，问题在于它们只是标记、没被落成修订。

## 四、本轮新增发现（台账这四处该补）

前两轮没有覆盖到、本轮才量出来的四件事：

1. **A-45 的分项方向反了**。台账只写合计「53 → 62」，没写分项：文档说 31 JSON + 22 YAML，
   实测 45 JSON + 17 YAML。JSON 涨 14、YAML 跌 5，净增 9。只报合计会让读者以为是净增，
   实际是结构变了（YAML 在退、JSON 在进），这条该在台账里补分项。

2. **A-46 的「56」不是口径问题，是来源不明**。文档写「56 native JSON/YAML manifests」，
   而 62（文件数）、46（唯一 id）、53（旧口径 31+22）三个合理口径都算不出 56。
   台账判「口径不可复现」成立，本轮补一条：连旧口径 53 也对不上，所以不能解释为「用了另一套口径」。

3. **A-47 出现了一类前两轮没有的判定：复核前提失效**。台账写「Tool 实测 22（文档 20）」，
   本轮复算不了——`127.0.0.1:55432` 连接被拒，`5432` 上 `rip`／`postgres`／`rp` 三个用户名
   密码校验均失败。引用本身命中，数字无法确认。这类条目在台账里应单列，
   不能与「已复算确认」混在一起。

4. **A-59 的时点快照已被再次反超**。台账记录了两次读数（5 项、8 项），说明「同一工作树有并发
   会话在写」。本轮实测 25 项。三次读数 5 → 8 → 25 都是真的，说明这条债务的**描述已经彻底
   失去信息量**：任何具体数值写进去当天就会过期。该行应改成「工作树持续被并发会话写入，
   项数不可作为判断依据，只保留 state=Open 这一条」，不再写数字。

## 五、无法复核项与查证范围

| 项 | 卡在哪 | 查证范围 |
|---|---|---|
| A-47 的 Tool 计数 | PG 不可达 | 试过 55432（拒连）与 5432（三个用户名均密码失败）；未尝试读取 `migrations/platform.db` 的 SQLite 侧副本 |
| A-29／A-31／A-32 的「代码已实现导出」 | 未复核 | 本轮只复核「引用是否命中」，不判代码与文档谁对；代码侧上一轮已由他人取证（`rp-graph.rs:309`、`knowledge_graph.rs:1487`），本轮未重跑 |
| A-06 的「两套口径谁为准」 | 属业务判断 | 只确认两处原文同时存在且互相矛盾，不裁定以哪份为准 |

本轮开工与收尾各取一次只读文件 sha256，前 8 位全部一致：`RIP-STATUS-LEDGER.md` `8634276e`、
`RIP-OVERVIEW.md` `1beac623`、`RIP-CORE-EXTRACTION.md` `3600e609`、`RIP-MODULARIZATION.md` `03b019e1`、
`docs/RIP-CITATION-AUDIT-SEMANTIC.md` `a5a3f3ac`。除本文件外零新增、零修改。

## 六、可复算命令

在 `/media/emo/code/pensting/rip-core` 下逐条跑：

```bash
grep -n '可能过期' docs/RIP-STATUS-LEDGER.md | wc -l          # 22 行（含 :46 词表定义）
sed -n '97,103p' docs/README.md                               # Phase 0..6 全「完成」
grep -n 'Status: PARTIAL' docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md   # 6 处
sed -n '72p;100,102p;183,188p' docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md
sed -n '3p' docs/rip3/RIP3-FINAL-ACCEPTANCE-REPORT-2026-12-01.md
sed -n '4p' docs/rip3/final-acceptance/P4-STIX-INTEROPERABILITY-REPORT.md
sed -n '4p' docs/rip3/final-acceptance/P4-RELATION-MAPPING-REPORT.md
sed -n '24,25p' PRODUCTION-BLOCKERS.md
sed -n '25,27p' docs/architecture-3.0/00-executive-summary.md
cargo metadata --no-deps --offline --format-version 1 | python3 -c \
  'import json,sys; print(len(json.load(sys.stdin)["packages"]))'   # 32
ls -d crates/*/ | wc -l                                             # 31
ls migrations/*.sql | wc -l                                         # 36
ls manifests/tools/ | wc -l                                         # 62
ls manifests/tools/*.json | wc -l; ls manifests/tools/*.yaml | wc -l # 45 / 17
ls crates/intel-db/tests/ ; ls crates/knowledge-orchestrator/tests/publication_replay.rs
git status --short | wc -l                                          # 25
```

## 七、与前两轮的关系与边界

- 第二轮 `docs/RIP-CITATION-AUDIT-SEMANTIC.md`（371 行 `a5a3f3ac`）做的是**分层抽样 30 条**，
  覆盖四份文档的 crate 档位、函数符号、数字来源表、跨文档互引四类；
  本文件做的是台账**自身怀疑清单**的逐条验证，两者不重叠。
- 本文件的产出形态是「台账该补哪四处」，不是「被引文档该改哪几行」——
  改被引文档属于台账与文档作者，本文件只提供可复算的读数。
- 边界：只复核了 12 个条目、21 行标记，台账其余约 40 条断言行未在本轮范围内；
  `crates/` 之外的 `apps/`、`workers/`、`web/` 下的引用仍未做过系统抽样。
