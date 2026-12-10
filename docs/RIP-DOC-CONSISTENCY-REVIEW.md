# RIP 两份交付文档交叉一致性复核

| 状态 | 日期 | 适用版本 | 相关 |
| --- | --- | --- | --- |
| 复核完成，7 项跨文档数字冲突与 5 项单文档自洽性错误待上游修 | 2026-12-09 | 仓库 HEAD `46d81c33edf777a61a85a99f906a3f660818fa9d` | `docs/RIP-OVERVIEW.md`、`docs/RIP-STATUS-LEDGER.md`、`docs/RIP-DOC-IA-SPEC.md` |

## 一、这是什么，解决什么问题，不做什么

这是什么：一份跨文档复核记录，把两份对外交付文档里的每个数字并排比对，把 IA 规范的 14 条判据逐条运行，把两者冲突处交给现场实测裁决。

解决什么问题：两份文档单独读都通顺，并排读会出现同一个量两个值、同一个词两个意思、一方有数一方无数，读者无法判断该信哪个。

不做什么：不修改任何一份正文。所有结论只落成待修清单，交给对应卡负责人改。查不到的写「待核实」并说明查证范围。

读法：先看第五节待修清单，要追依据再回正文对应小节。

本文用到的专有名词，沿用 `docs/RIP-DOC-IA-SPEC.md:180` 的统一写法：

- RTIS（本仓库前身的红队知识工具链，现已被 RIP 取代，仅作历史名与只读知识库路径保留）。
- ERI（更早一代平台名，只出现在历史归档路径与一致性对照测试里）。
- WSW（2026-11 的 Web 安全工坊批次内部代号）。
- ToolRun（一次工具调用的完整记录，含输入、输出、状态与耗时）。
- Evidence（证据记录：一次工具执行产出的可追溯结果条目，不是文件本身）。
- Artifact（原始字节产物：工具执行落盘的文件，按内容哈希登记）。
- Trace（执行轨迹：一次运行内各步骤的时序记录）。
- 门禁（合入前必须全部通过的一组自动检查，失败即阻断）。
- 收口（一个阶段的代码、测试、文档三项都达到验收条件的状态，不等于功能完备）。
- 对账（用独立脚本重新计算关键计数并与库内数据比对，不一致即失败）。
- 落盘（把内存中的数据写成磁盘文件，强调已持久化）。
- 回填（把执行结果写回知识库或台账的动作）。
- PB-（生产阻断项，内部编号前缀 PB-xxx）。

## 二、数字交叉核对

判定分三类：一致、冲突、只有一方给出。冲突项必须两侧都给 `path:line`，并给现场复算作第三方裁决。

### 2.1 一致项

| 量 | 值 | OVERVIEW 侧 | LEDGER 侧 | 裁决 |
| --- | --- | --- | --- | --- |
| workspace member 数 | 32 | `docs/RIP-OVERVIEW.md:77` | `docs/RIP-STATUS-LEDGER.md:110` | 一致，都是实测 32 |
| crates 目录数 | 31 | `docs/RIP-OVERVIEW.md:77` | `docs/RIP-STATUS-LEDGER.md:110` | 一致 |
| SQLite 迁移文件数 | 36 | `docs/RIP-OVERVIEW.md:202` | `docs/RIP-STATUS-LEDGER.md:111` | 一致 |
| 工具清单文件数 | 62（45 json + 17 yaml） | `docs/RIP-OVERVIEW.md:219` | `docs/RIP-STATUS-LEDGER.md:112` | 一致 |
| 工具唯一 id 数 | 46，16 对孪生 | `docs/RIP-OVERVIEW.md:220` | `docs/RIP-STATUS-LEDGER.md:112` | 一致 |
| tool 表条数 | 22 | `docs/RIP-OVERVIEW.md:206` | `docs/RIP-STATUS-LEDGER.md:114` | 一致 |
| knowledge 条数 | 46 | `docs/RIP-OVERVIEW.md:204` | `docs/RIP-STATUS-LEDGER.md:114` | 一致 |
| evidence 条数 | 700 | `docs/RIP-OVERVIEW.md:205` | `docs/RIP-STATUS-LEDGER.md:114` | 一致 |
| skill 条数 | 125 | `docs/RIP-OVERVIEW.md:207` | `docs/RIP-STATUS-LEDGER.md:114` | 一致 |
| research_task 条数（SQLite） | 42 | `docs/RIP-OVERVIEW.md:211` | `docs/RIP-STATUS-LEDGER.md:114` | 一致 |
| 隔离投影切片 | 2767 实体 / 21663 关系 | `docs/RIP-OVERVIEW.md:160` | `docs/RIP-STATUS-LEDGER.md:85` | 一致 |
| APPROVED 关系 | 0，导出 objects:0 | `docs/RIP-OVERVIEW.md:162` | `docs/RIP-STATUS-LEDGER.md:91` | 一致 |
| 图导出通道 | 已实现，与旧表述冲突 | `docs/RIP-OVERVIEW.md:161` | `docs/RIP-STATUS-LEDGER.md:146` | 一致 |
| 测试基线三组 | 1525 / 1562 / 1781 | `docs/RIP-OVERVIEW.md:223`、`:238` | `docs/RIP-STATUS-LEDGER.md:64`、`:77`、`:144` | 一致 |

### 2.2 冲突项

冲突一：PostgreSQL 是否可达。这是本卡最硬的一处矛盾。

- OVERVIEW 侧 `docs/RIP-OVERVIEW.md:270`：端口 55432 未监听，PG 侧全部计数只能引文档原文。
- LEDGER 侧 `docs/RIP-STATUS-LEDGER.md:6`：PG `rip_platform` @ `127.0.0.1:55432` 已连通，计数为现场实测。同文 `docs/RIP-STATUS-LEDGER.md:151` 还留了一段自我更正，说明初次复核把容器停机误判为库不存在。
- 第三方裁决（2026-12-09 22:12 现场）：`docker ps` 显示 `rip-m4-personal-pg` 已 Up 并映射 55432，`rip-pg17` 映射 5432。
  按 `rip-data/dev/rip-platform-dsn.env` 的 DSN 直连成功，取到 public 表 48、实体引用 24752、关系 21987、报告 12、研究任务 7、知识卡 20。
- 结论：LEDGER 正确。OVERVIEW 该句写于 21:42 至 22:03 之间，早于容器启动，属已过期陈述，须改写。

冲突二：实体总量 2,767 与 24,752 的关系未在 OVERVIEW 侧说明。

- OVERVIEW 侧 `docs/RIP-OVERVIEW.md:160` 只给 2767 个 typed 实体。
- LEDGER 侧 `docs/RIP-STATUS-LEDGER.md:7` 与 `docs/RIP-STATUS-LEDGER.md:200` 给全库 24752 实体，并明确 2767 是 2026-12-01 单次投影切片。
- 第三方裁决：现场实测全库 24752，与 LEDGER 一致。两数不矛盾，是切片与全库两个口径。
- 结论：不是数字错，是 OVERVIEW 缺口径说明。读者只看 OVERVIEW 会以为全库只有 2767 个实体，量级差一个数量级。

冲突三：关系总量 21,663 与 21,987 同样缺口径。

- OVERVIEW 侧 `docs/RIP-OVERVIEW.md:160` 给 21663 条候选关系。
- LEDGER 侧 `docs/RIP-STATUS-LEDGER.md:7`、`:201`、`:224` 给全库 21987，并列出三次导入叠加。
- 第三方裁决：现场实测 21987。三切片为 11-27 的 278 实体 / 319 关系、11-29 的 44 / 5、12-01 的 24430 / 21663，合计等于全库。
- 结论：OVERVIEW 须补一句切片条件，否则「2,767 / 21,663」会被读成过期数字。

冲突四：同一个词 APPROVED 指两个东西。

- OVERVIEW 侧 `docs/RIP-OVERVIEW.md:162` 只写「生产库 0 条 APPROVED 关系」。
- LEDGER 侧 `docs/RIP-STATUS-LEDGER.md:91` 写 0 条 APPROVED 关系，`docs/RIP-STATUS-LEDGER.md:219` 又写知识卡 APPROVED 5 张。
- 第三方裁决：现场实测关系表 APPROVED 0（CANDIDATE 21985、REJECTED 2），知识卡表 APPROVED 5（CANDIDATE 8、DISCOVERED 6、REJECTED 1）。
- 结论：两数都对，但 OVERVIEW 没给知识卡那一侧，读者会把「0 APPROVED」当成全库审查结论。

冲突五：Rust 代码规模在同一文档内两种口径并存。

- `docs/RIP-OVERVIEW.md:200` 写 476 文件 / 227421 行，取的是 `find crates -name '*.rs'`，包含测试目录。
- `docs/RIP-OVERVIEW.md:120` 写 crates 全部 16.6 万行、三大 crate 合计约 4.5 万行，取的是 `crates/<name>/src` 下 `*.rs`。
- 第三方裁决：全 crates 476 / 227421；仅 src 337 / 166090；三大 crate 分别为 18085、15805、11800，合计 45690。
- 结论：两个数各自都对，但同文未标口径差异，读者按 476 反推平均行长会算错。属同文档内口径冲突。

冲突六：research_task 同名不同库。

- OVERVIEW 侧 `docs/RIP-OVERVIEW.md:211` 写 42，出处是 SQLite `migrations/platform.db`。
- LEDGER 侧 `docs/RIP-STATUS-LEDGER.md:201` 写 7，出处是 PostgreSQL `research_tasks`。
- 第三方裁决：SQLite 侧 42，PG 侧 7，两者都是现场实测。
- 结论：表名近同、数值差 6 倍，两文都没标库名，须各自写明取的是哪个库。

冲突七：PG 隔离集成测试结论只有一方给出且与上游记载不同。

- OVERVIEW 全文无该数字，`docs/RIP-OVERVIEW.md:270` 反说集成测试结果只能引原文。
- LEDGER 侧 `docs/RIP-STATUS-LEDGER.md:157` 写文档声称 15/15 全通过，本轮实跑 target 17、16 ok、1 FAILED，失败项为 plugin-orchestrator 的 stix_toolrun 用例，原因是 target/attack-stix-package 不存在。
- 第三方裁决：本轮未复跑该套用例，无法独立确认 16/1 的分组。按 LEDGER 自述采纳，标注为单方实测。
- 结论：OVERVIEW 须引用这组数字，否则两份文档对「集成测试到底过没过」给出相反印象。

### 2.3 只有一方给出的数字

| 量 | 值 | 给出方 | 缺失方影响 |
| --- | --- | --- | --- |
| public schema 表数 | 48 | LEDGER `:201` | OVERVIEW 无数，读者无法核对 PG 规模 |
| 全库实体 / 关系 | 24752 / 21987 | LEDGER `:7`、`:200` | OVERVIEW 只有切片值，量级被低估 |
| 知识卡 20 张及四状态分布 | 20（5/8/6/1） | LEDGER `:219` | OVERVIEW 无，APPROVED 一词歧义无人解 |
| 报告行数 12 | 12 | LEDGER `:201` | OVERVIEW 无 |
| 迁移版本历史 | 24 条（v1 至 v24） | LEDGER `:160` | OVERVIEW 只给文件数 25，未给已应用版本 |
| 三切片时间账 | 278/44/24430 | LEDGER `:214` | OVERVIEW 无，切片结论无法自证 |
| 74 表 / 1 视图 | 74 / 1 | OVERVIEW `:201` | LEDGER 无 SQLite 表数 |
| 知识库 19 表、PoC 14873 | 19 / 14873 | OVERVIEW `:214`、`:215` | LEDGER 未记只读知识库规模 |
| k_event 1531、k_negative 30 | 1531 / 30 | OVERVIEW `:216`、`:217` | LEDGER 无 |
| 插件清单 10 条 | 10 | OVERVIEW `:221`、`:277` | LEDGER 无插件数字 |
| 测试套件数 244 | 244 | OVERVIEW `:222` | LEDGER 无 |
| schema_version 34、artifact 0 | 34 / 0 | OVERVIEW `:212`、`:213` | LEDGER 无 |

### 2.4 被复核文档内部的自洽性错误

这一类不是两份文档互相矛盾，是单份文档里分项相加对不上总数，或陈述与现场不符。逐条复算后命中的列在这里。

第一处，`docs/RIP-STATUS-LEDGER.md:222` 的实体差额写错。原文称全库比切片多出「244 实体 / 324 关系」。现场实测实体差额为 24752 减 24430 得 322，等于 278 加 44，与同段列出的两个早期切片数正好吻合；关系差额 324 正确。结论：324 对、244 错，应为 322。这一处要紧，因为同段正用它论证「口径差异而非数据漂移」，差额错了会削弱该论证。

第二处，`docs/RIP-OVERVIEW.md:175` 的 PB 分项相加超出总数。原文写「十二项里已关闭八项，发布后处理与可选项四项，唯一未关闭的是 PB-011」，8 加 4 加 1 得 13，而表内只有 12 项。按 `PRODUCTION-BLOCKERS.md:15-26` 的 Owner/state 列实测为 Closed 8、Post-launch 3、Open 1。

第三处，`docs/RIP-STATUS-LEDGER.md:138` 的同一组 PB 计数重复计入。原文给「Closed 9」「Post-launch/Optional 4」「Open 1」，9 加 4 加 1 得 14，超过 12。原因是 PB-002 同时算进 Closed 的自动化部分与 Post-launch，PB-006 同时算进 Closed 与 Optional 标注。按权威表应为 8 / 3 / 1。

第四处，`docs/RIP-OVERVIEW.md:276` 的落盘陈述已过期。原文称 `docs/RIP-MODULARIZATION.md` 与 `docs/RIP-CORE-EXTRACTION.md` 两者均未落盘。实测 `docs/RIP-CORE-EXTRACTION.md` 已于 22:05 落盘，656 行，指纹见第六节。该句只剩 MODULARIZATION 一侧成立。

第五处，`docs/RIP-STATUS-LEDGER.md:114` 的 Tool 计数。该格原文写「**Tool 20**」，同一格的复核栏又写「实测 22（文档 20）」并标「可能过期」。本表按格内最终复核值与 `docs/RIP-OVERVIEW.md:206` 的 22 判一致，但原始 20 与结论 22 并存于一格，读者容易只读前半句。属表述待收紧，不是数值错。


## 三、IA 判据逐条应用

### 3.1 适用范围声明

`docs/RIP-DOC-IA-SPEC.md:3` 把适用对象写成 `docs/RIP-OVERVIEW.md`、`docs/RIP-MODULARIZATION.md`、`docs/RIP-CORE-EXTRACTION.md` 三份，第三节的三个专章 `:120`、`:140`、`:160` 也只对这三份。

`docs/RIP-STATUS-LEDGER.md` 不在适用名单内，规范里没有它的专章。本卡要求把 14 条判据也应用到 LEDGER，依据只有 `docs/RIP-DOC-IA-SPEC.md:104` 的 3.1 通用硬性约束，该节自称三份都适用。

因此本节对 LEDGER 的判定属跨清单外推，结论只能读成「若 LEDGER 也纳入规范，则它会这样失分」，不构成对规范的违反指控。

`docs/RIP-MODULARIZATION.md` 尚未落盘，本轮不检，下一轮补检。

### 3.2 判据逐条结果

判据正文取自 `docs/RIP-DOC-IA-SPEC.md:202` 起的第四节，自检脚本取自 `docs/RIP-DOC-IA-SPEC.md:299` 起的 6.2 围栏。

| 判据 | 含义 | OVERVIEW | LEDGER |
| --- | --- | --- | --- |
| C1 | 首节三要素齐 | PASS | FAIL |
| C2 | H1 恰好 1 个 | PASS | PASS |
| C3 | 标题最深 H3 | PASS | PASS |
| C4 | 单元格不超过 120 字符 | PASS | FAIL |
| C5 | 单表不超过 6 列 | PASS | PASS |
| C6 | 术语首现带一句话解释 | PASS | FAIL |
| C7 | 无模糊词 | PASS | PASS |
| C8 | 裸批次代号不作叙述单位 | PASS | FAIL |
| C9 | 无破折号 | PASS | FAIL |
| C10 | 单行不超过 200 字符 | PASS | FAIL |
| C11 | 带行号引用不少于裸文件名 | PASS | PASS |
| C12 | 有独立缺口章节标题 | PASS | FAIL |
| C13 | 无占位词 | PASS | PASS |
| C14 | 首 45 行内有元信息表 | PASS | FAIL |

OVERVIEW 侧 14 条全过。判据成立的具体依据：最大单元格 57 字符，最长行 136 字符，破折号 0 个，术语表在 `docs/RIP-OVERVIEW.md:26` 至 `:36` 逐条带括号解释，`docs/RIP-OVERVIEW.md:175` 解释 PB- 前缀，缺口章节为 `docs/RIP-OVERVIEW.md:230`。

### 3.3 LEDGER 的 8 条 FAIL 逐条

C1 首节三要素 FAIL。前 2000 字符既无「这是什么」也无「不做什么」。结构是 `docs/RIP-STATUS-LEDGER.md:1` 的 H1，接 `:3` 至 `:7` 五条引用块，直接进 `:9` 的「一、档位定义与复核口径」。改法：在 H1 后加三行，写清这是什么表、解决什么问题、不做什么。

C4 单元格超长 FAIL。33 个单元格超 120 字符，涉及 27 行。
最长 685 字符在 `docs/RIP-STATUS-LEDGER.md:85`，其后为 `:100` 的 365、`:136` 的 354、`:86` 的 329、`:91` 的 299、`:135` 的 280、`:157` 的 277 与 232。
改法：把复核结果格里的取证细节降为脚注或附录，表格格内只留判定词与最短证据。

C8 裸批次代号 FAIL。命中 21 种：P0 至 P6 七个阶段号，PB-001 至 PB-012，以及合并写法 PB-001/003 与 PB-002/005。全文没有「批次代号」字样，读者无法知道 P6 指什么。改法：首现处补「批次代号」定义句，正文改用「日期 + 主题」叙述。

C9 破折号 FAIL。20 行共 26 个破折号字符。
集中在 `docs/RIP-STATUS-LEDGER.md:19` 至 `:25` 的复核方式清单，以及 `:29` 至 `:31`、`:44`、`:45`、`:98`、`:133`、`:145`、`:153`、`:157`、`:160`、`:179`、`:195`。
该字体例沿用 `docs/DOC-STANDARD.md:34` 的禁令。改法：破折号一律换成冒号或括号。

C10 单行超长 FAIL。33 行超 200 字符，最长 860 字符在 `docs/RIP-STATUS-LEDGER.md:85`，其后 `:100` 545、`:157` 544、`:86` 509、`:136` 499、`:135` 419、`:91` 402、`:138` 376。改法同上，长证据移出表格行。

C12 缺缺口章节 FAIL。全文 H2 与 H3 标题 14 个，命中「已知缺口」「已知限制」「未完成」「待核实」任一关键字的为 0 个。最接近的是 `docs/RIP-STATUS-LEDGER.md:149` 的「六、无法核实项与查证范围」，但「无法核实」不在判据词表内。改法：改标题为「已知缺口与待核实项」，或在第六章下加同名词二级标题。

C14 元信息表 FAIL。前 45 行没有含「状态」「日期」「适用版本」「相关」表头的表格，`docs/RIP-STATUS-LEDGER.md:11` 起是档位定义表，表头是档位、含义、谁在引用。改法：在 H1 后插一张四行元信息表。

C6 术语未解释 FAIL。未过的是 RTIS 与回填，同一句在 `docs/RIP-STATUS-LEDGER.md:133`：「模板回填 RTIS KB id 900065 verified=1」。全文 RTIS 首现即此处，回填首现亦此处，都无括号解释。改法：直接抄 `docs/RIP-DOC-IA-SPEC.md:180` 起的统一写法。

### 3.4 第三份文档 CORE-EXTRACTION 的判据结果

`docs/RIP-CORE-EXTRACTION.md` 不在本卡 resultDefinition 的两份范围内，但它已在册且被规范第九节点名，故一并跑一遍作为参照。

```
python3 /tmp/ia_spec_check.py docs/RIP-CORE-EXTRACTION.md   退出码 0，14 条全 PASS
```

它与两份文档的数字只在一处相交：`docs/RIP-CORE-EXTRACTION.md:655` 写 workspace member 共 32 个、`crates/` 目录 31 项、第 32 个是 `tests/Cargo.toml` 的 `rp-eri-parity`，与 `docs/RIP-OVERVIEW.md:77` 完全一致，无冲突。

它的缺口章节在 `docs/RIP-CORE-EXTRACTION.md:590`，采集口径章在 `:613`，两章齐备，故 C12 通过。

### 3.5 脚本与退出码


脚本从 `docs/RIP-DOC-IA-SPEC.md` 的 6.2 围栏原样提取，落在 `/tmp/ia_spec_check.py`，未改动判据逻辑。

复跑时间 2026-12-09 22:11，命令与退出码：

```
python3 /tmp/ia_spec_check.py docs/RIP-OVERVIEW.md        退出码 0，14 条全 PASS
python3 /tmp/ia_spec_check.py docs/RIP-STATUS-LEDGER.md   退出码 8，8 FAIL / 6 PASS
python3 /tmp/ia_spec_check.py docs/RIP-CORE-EXTRACTION.md  退出码 0，14 条全 PASS
python3 /tmp/ia_spec_check.py docs/RIP-DOC-CONSISTENCY-REVIEW.md  退出码 0，14 条全 PASS
```

LEDGER 的脚本尾部另打印一行「未解释术语: RTIS,回填」，与 C6 判定一致。

## 四、术语与失信写法扫描

### 4.1 术语首现解释

判据要求每份文档内首现处带一句话解释，不看全文是否曾有解释。

| 术语 | OVERVIEW 首现 | 是否解释 | LEDGER 首现 | 是否解释 |
| --- | --- | --- | --- | --- |
| RTIS | `:26` | 是 | `:133` | 否 |
| ERI | `:27` | 是 | `:128` | 否 |
| WSW | `:48` | 否（`:50` 才解释） | 未出现 | 不适用 |
| ToolRun | `:28` | 是 | `:93` | 否 |
| Evidence | `:29` | 是 | `:57` | 否 |
| Artifact | `:30` | 是 | 未出现 | 不适用 |
| Trace | `:31` | 是 | 未出现 | 不适用 |
| 门禁 | `:32` | 是 | 未出现 | 不适用 |
| 收口 | `:33` | 是 | `:3` | 否 |
| 对账 | `:34` | 是 | `:84` | 是 |
| 落盘 | `:30` | 是 | 未出现 | 不适用 |
| 回填 | `:36` | 是 | `:133` | 否 |
| PB- | `:175` | 是 | `:15` | 否 |

补充：脚本对 OVERVIEW 判 C6 通过，用的是全文任一处带括号即算过。若按首现判，WSW 在 `docs/RIP-OVERVIEW.md:48` 写作「WSW 浏览器安全工坊」，无括号形式解释，`docs/RIP-OVERVIEW.md:50` 才补足。属低危待修。

### 4.2 三类读者失信写法

第一类，新接手工程师，`docs/RIP-DOC-IA-SPEC.md:40` 列失信写法。OVERVIEW 未踩：有读法指引、有 path:line、有数字采集口径章。
LEDGER 踩两条：一是 C1 与 C14 双 FAIL，等于不给读法；二是表格用裸阶段号 P0 至 P6 作叙述单位，而 `docs/RIP-DOC-IA-SPEC.md:44` 明确把「用内部批次代号代替时间与版本」列为失信。

第二类，复用方负责人，`docs/RIP-DOC-IA-SPEC.md:61` 列失信写法。两份均未踩：全文百分比 0 处，「通用性好」「耦合低」类形容词 0 处，没有把「抽个 trait 就能复用」当结论。

第三类，安全合规审查者，`docs/RIP-DOC-IA-SPEC.md:82` 列失信写法。两份均无自我声明式合规。
检索「已符合要求」「无安全风险」「已完全」「全部符合」「无任何问题」，两份均为 0 处。
自我夸赞式表述「已收口」OVERVIEW 0 次、LEDGER 1 次，出现在 `docs/RIP-STATUS-LEDGER.md:3` 的用途说明里，属定义用法不算踩中。
LEDGER 另有一处「已闭环」在 `docs/RIP-STATUS-LEDGER.md:73`，同句自带「但 replay 执行未实现、不主张」的限定，按 `docs/RIP-DOC-IA-SPEC.md:86` 的判据不构成失信。
真正踩中的是坏消息无独立章节，即 C12 FAIL。

## 五、待修清单

「归谁改」栏写的是对应卡的负责人，不是本卡。本卡不改任何正文。

| 文档 | 行号 | 问题 | 建议改法 | 归谁改 |
| --- | --- | --- | --- | --- |
| OVERVIEW | `:270` | PG 55432 未监听，与现场相反 | 改写为已连通并引用 LEDGER 的现场实测数 | 玄策，卡 1 |
| OVERVIEW | `:160` | 切片值缺口径，被读成全库 | 补一句「2026-12-01 单次投影切片，全库为 24752 / 21987」 | 玄策，卡 1 |
| OVERVIEW | `:162` | APPROVED 只提关系不提知识卡 | 补「知识卡 APPROVED 5 张，另计」 | 玄策，卡 1 |
| OVERVIEW | `:120` | 与 `:200` 两种代码规模口径 | 两处各标口径：全 crates 与仅 src | 玄策，卡 1 |
| OVERVIEW | `:211` | research_task 42 未标库名 | 改为「SQLite 42，PG 另计 7」 | 玄策，卡 1 |
| OVERVIEW | `:48` | WSW 首现无括号解释 | 首现处补括号解释，抄 IA 规范 3.5 | 玄策，卡 1 |
| OVERVIEW | `:192` 起 | 缺集成测试 16/1 结论 | 增一行引用 LEDGER `:157` 的实跑结果 | 玄策，卡 1 |
| LEDGER | `:1` 后 | C1 无三要素，C14 无元信息表 | H1 后加三行说明与四行元信息表 | 观澜，卡 5 |
| LEDGER | `:85` 等 27 行 | C4 33 个超长单元格，最长 685 | 取证细节移入附录，格内只留判定与最短证据 | 观澜，卡 5 |
| LEDGER | `:85` 等 33 行 | C10 超长行，最长 860 | 长句拆行，每行 200 字符内 | 观澜，卡 5 |
| LEDGER | `:19` 至 `:25` 等 20 行 | C9 破折号 26 个 | 换冒号或括号 | 观澜，卡 5 |
| LEDGER | 全文 | C8 裸批次代号 21 种，无定义句 | 首现补「批次代号」定义，正文改日期加主题 | 观澜，卡 5 |
| LEDGER | `:149` | C12 缺口章节标题未命中词表 | 改标题为「已知缺口与待核实项」 | 观澜，卡 5 |
| LEDGER | `:133` | C6 RTIS 与回填未解释 | 抄 IA 规范 3.5 的统一写法 | 观澜，卡 5 |
| OVERVIEW | `:175` | PB 分项 8+4+1 得 13，表内只有 12 项 | 改为已关闭八项、发布后处理三项、未关闭一项 | 玄策，卡 1 |
| OVERVIEW | `:276` | 称 CORE-EXTRACTION 尚未落盘，该文件 22:05 已落盘 | 删去 CORE-EXTRACTION，只留 MODULARIZATION | 玄策，卡 1 |
| LEDGER | `:138` | Closed 9 加 Post-launch 4 加 Open 1 得 14，PB-002 与 PB-006 各计两次 | 按权威表改为 8 / 3 / 1，并注明两项跨档 | 观澜，卡 5 |
| LEDGER | `:222` | 称全库多出 244 实体，实测差额为 322 | 改为 322 实体 / 324 关系 | 观澜，卡 5 |
| LEDGER | `:114` | 同格内原始 20 与复核 22 并存 | 格内只留 22 并在注里写原值 20 | 观澜，卡 5 |

## 六、已知缺口与查证范围

缺口一：`docs/RIP-MODULARIZATION.md` 尚未落盘，本轮无法交叉核对，下一轮补检。该文档在 `docs/RIP-DOC-IA-SPEC.md:140` 有专章约束。

缺口二：PG 隔离集成测试 16 ok 与 1 FAILED 未独立复跑，采纳 LEDGER 自述。复跑需先执行 `scripts/security-intel/build_attack_stix_package.py` 生成 target/attack-stix-package，本轮未做。

缺口三：LEDGER 在复核期间被上游改写。开工时指纹为 49287 字节，22:07:42 变为 50260 字节，新增 `docs/RIP-STATUS-LEDGER.md:151` 的自我更正段与第六附节的 PG 实测输出。

本卡据此把复核基线 pin 到 sha256 `539f45306f91feaaff706c1d6368568e52b6313ca8c11fdeffd40fe3cd03bdf6`，落盘前复验仍与现场一致。所有对 LEDGER 的判定均针对该指纹。

缺口四：三切片的分时明细采纳 LEDGER 附节输出，本轮只复算了合计值 24752 与 21987，未逐切片复算。

缺口五：`docs/RIP-STATUS-LEDGER.md:157` 提到的 base 基线 15/15 出处原文本轮未打开核对，只核了 LEDGER 对它的转述。

查证范围：仓库 `/media/emo/code/pensting/rip-core`，HEAD `46d81c33`，本地 SQLite 两库只读打开，PG 走 `rip-data/dev/rip-platform-dsn.env` 的只读查询。未触碰远端 CI，未使用 Provider 凭据。
