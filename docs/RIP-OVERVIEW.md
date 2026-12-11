# RIP 平台概览

| 项 | 值 |
| --- | --- |
| 状态 | 历史现状快照；不代表当前工作树实时状态 |
| 日期 | 2026-12-09 |
| 适用版本 | 历史快照 HEAD `46d81c33`；当前基线见 `RIP-CORE-IMPLEMENTATION-STATUS.md` |
| 相关 | `docs/RIP-DOC-IA-SPEC.md`、`docs/RIP-STATUS-LEDGER.md`、`docs/architecture-3.0/audit-f4/layers.json` |

## 一、这是什么

一句话定位：这是一套把「外部工具跑一次」变成「一条可追溯记录」的系统。它调度工具、留下原始字节、登记证据、生成报告，并在每一步记下是谁在什么权限下做的。

它解决的问题是留证与复算：一次扫描或一次解析出了什么结果，事后能不能用同一条命令重跑，能不能说清这条结论来自哪一次执行、哪一个文件、哪一行数据。

边界，本系统不做什么（边界条目统一写「本系统不做 X」，不写「X 由别处负责」）：

- 本系统不做目标发现与漏洞判定本身。判断「这个站点有没有 SQL 注入」的能力来自外部工具，本系统只负责调度它、限速它、留证它。
- 本系统不做攻击载荷的构造与投递。仓库里的 PoC 只作为只读知识条目被检索，不提供对外投递通道。
- 本系统不做生产就绪承诺。当前对外结论是 NOT PRODUCTION READY（见第四节），不能按已完成品对外介绍。
- 本系统不做知识的自动批准。任何一条知识从候选变正式，必须经过人工或服务侧审核，MCP 面直接拒绝批准动作。

名词口径（首次出现处给解释，后文直接使用）：

- RIP（本系统的代号，读作研究情报平台）。
- RTIS（本仓库前身的红队知识工具链，现已被 RIP 取代，仅作历史名与只读知识库路径保留）。
- ERI（更早一代平台名，只出现在历史归档路径与一致性对照测试里）。
- ToolRun（一次工具调用的完整记录，含输入、输出、状态与耗时）。
- Evidence（证据记录：一次执行产出的可追溯结果条目，不是文件本身）。
- Artifact（原始字节产物：执行落盘的文件，按内容哈希登记）。
- Trace（执行轨迹：一次运行内各步骤的时序记录）。
- 门禁（合入前必须全部通过的自动检查，任一失败即阻断合并）。
- 收口（一个阶段的代码、测试、文档三项都达到验收条件的状态，不等于功能完备）。
- 对账（用独立脚本重算关键计数并与库内数据比对，不一致即失败）。
- 落盘（把内存中的数据写成磁盘文件，强调已持久化）。
- 回填（把执行结果写回知识库或台账的动作）。

读法指引：要判断「这东西值不值得继续读」，读完本节与第四节即可停；要改其中一处代码，读到第三节并确认目标 crate 落在哪一层即可停；要评估复用与风险，读第四节与第六节，中间实现细节可跳。

## 二、怎么分层

分层数据取自 `docs/architecture-3.0/audit-f4/layers.json`（该文件自称唯一权威，改动等于改架构契约）。五个层从下往上：

- L0 基础：纯类型、纯仓储、纯检索内核，自身不依赖任何上层。
- L1 知识面：情报存储与知识契约，只被 L2 及以上调用。
- L2 能力面：工具、插件、检索、文档、报告、验证等可独立调用的能力，层内互相组合最多。
- L3 智能编排：智能体、工作流、插件编排，负责把 L2 能力串起来。
- L4 域与应用：对外入口与两个领域包，即 RTIS 知识栈与 WSW（Web 安全工坊）。

WSW（Web 安全工坊，浏览器扫描工作台的内部代号，`docs/` 内旧批次代号不再作叙述单位）。

文字版依赖方向，箭头指向被调用方：

```text
L4 域与应用   mcp-server  rp-mcp-parity  rp-eri-parity  rtis-kit  wsw-*
                 |            |              |             |        |
L3 智能编排   agent-engine  workflow-engine  plugin-orchestrator
                 |            |              |
L2 能力面     tool-*  plugin-*  search-engine  unified-search  document-router
              report-engine  research-engine  verification-engine
              context-broker  knowledge-orchestrator  registry-plane
                 |            |              |             |
L1 知识面     intel-db  knowledge-contracts  quality-engine  resource-engine
              audit-engine  registry-plane
                 |            |              |
L0 基础       domain  database  rtis-search
                 |
              无向上依赖
```

两条铁律（由 `scripts/arch_dep_check.py` 机器判定）：kernel 不依赖 domain，domain 不依赖 app。2026-12-09 21:44 实测：judged 123 条 crate 间依赖边、rule-violations 0、carried 0、new 0、exit 0。

## 三、crate 定位表

口径三条，先读再读表：

1. 数量：`cargo metadata --offline --no-deps` 实测 workspace member 32 个。`crates/` 目录 31 个，第 32 个是 `tests/Cargo.toml` 里的 `rp-eri-parity`，它算成员，因为它在 `Cargo.toml` 的 `members` 列表里且 `cargo test --workspace` 会跑到它。
2. 上游依赖数写成「直接 / 最长传递」两个数。直接数只算 workspace 内 path 依赖且排除 dev 依赖；最长传递深度按同一张图递归求最长链。两个数都给，是因为只用其中一个都会被读成另一个意思。复算脚本见第七节。
3. 层取自 `docs/architecture-3.0/audit-f4/layers.json` 的 `layer` 字段，不是按目录猜的。代码规模是 `crates/<name>/src` 下 `*.rs` 的文件数与行数；`rp-eri-parity` 不在 `crates/` 下，规模取 `tests/` 下全部 `*.rs`，即 5 个文件 833 行（`src/lib.rs` 218 行加四个集成测试文件）。

| crate | 层 | 上游依赖数（直接 / 最长传递） | 代码规模（文件 / 行） |
| --- | --- | --- | --- |
| `database` | L0 基础 | 0 / 0 | 9 / 3189 |
| `domain` | L0 基础 | 0 / 0 | 16 / 7267 |
| `rtis-search` | L0 基础 | 0 / 0 | 8 / 3380 |
| `audit-engine` | L1 知识面 | 2 / 1 | 1 / 348 |
| `intel-db` | L1 知识面 | 2 / 1 | 17 / 9678 |
| `knowledge-contracts` | L1 知识面 | 1 / 1 | 14 / 792 |
| `quality-engine` | L1 知识面 | 2 / 1 | 7 / 1657 |
| `registry-plane` | L1 知识面 | 3 / 2 | 9 / 3567 |
| `resource-engine` | L1 知识面 | 2 / 1 | 8 / 1422 |
| `context-broker` | L2 能力面 | 6 / 3 | 20 / 7258 |
| `document-router` | L2 能力面 | 3 / 3 | 6 / 3574 |
| `knowledge-orchestrator` | L2 能力面 | 10 / 4 | 13 / 7377 |
| `plugin-registry` | L2 能力面 | 1 / 2 | 13 / 4471 |
| `plugin-runtime` | L2 能力面 | 6 / 3 | 19 / 11800 |
| `report-engine` | L2 能力面 | 2 / 1 | 15 / 3571 |
| `research-engine` | L2 能力面 | 1 / 1 | 12 / 2961 |
| `runtime-gateway` | L2 能力面 | 3 / 3 | 3 / 789 |
| `search-engine` | L2 能力面 | 3 / 2 | 9 / 4478 |
| `tool-engine` | L2 能力面 | 3 / 2 | 21 / 15805 |
| `tool-registry` | L2 能力面 | 2 / 1 | 10 / 3548 |
| `unified-search` | L2 能力面 | 5 / 5 | 2 / 1060 |
| `verification-engine` | L2 能力面 | 5 / 3 | 13 / 7585 |
| `agent-engine` | L3 智能编排 | 7 / 4 | 17 / 10387 |
| `plugin-orchestrator` | L3 智能编排 | 9 / 4 | 3 / 1721 |
| `workflow-engine` | L3 智能编排 | 8 / 5 | 17 / 9706 |
| `mcp-server` | L4 域与应用 | 8 / 6 | 7 / 5323 |
| `rp-eri-parity` | L4 域与应用 | 6 / 3 | 5 / 833 |
| `rp-mcp-parity` | L4 域与应用 | 3 / 7 | 1 / 9 |
| `rtis-kit` | L4 域与应用 | 1 / 1 | 15 / 10350 |
| `wsw-message` | L4 域与应用 | 3 / 3 | 11 / 4677 |
| `wsw-poc` | L4 域与应用 | 0 / 0 | 1 / 255 |
| `wsw-runtime` | L4 域与应用 | 5 / 4 | 20 / 18085 |

读表注意三件事：

- `knowledge-orchestrator` 直接依赖 10 个，是全场最多，它是 2026-12 把 7 个上层引擎反向依赖从 `intel-db` 里拆出来后的承接方。
- `rp-mcp-parity` 直接依赖只有 3 个但传递深度 7，因为它的三个上游分别在 L3 与 L4，链最长。
- 规模最大的三个是 `wsw-runtime`、`tool-engine`、`plugin-runtime`，三者合计约 4.5 万行，占 `crates/*/src` 口径 16.6 万行（337 文件 / 166090 行）的四分之一以上；全 `crates/` 含测试目录为 476 文件 / 227421 行，两个口径都在第五节列出，不要混引。

## 四、已完成与未完成

三档的判据不同，不要混读：2.0 收口说的是「代码合入且阶段自述完成」，3.0 待收口说的是「阶段自述为部分完成或明确不完整」，已知债务说的是「有独立台账逐条编号的发布阻断项」。

对外最重要的一条结论先写在前面：当前整体状态是 NOT PRODUCTION READY，证据是 `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:4` 原文「P2/P3/P4/Evaluator/P6 remain partially complete」。

### 4.1 2.0 收口

| 条目 | 档位 | 证据路径 |
| --- | --- | --- |
| RIP 2.0 十阶段交付收口，队列 1 到 7 全勾销 | 2.0 收口 | `docs/HANDOVER-RIP3-CONTINUATION.md:20` |
| Phase 0 到 Phase 10 已全部交付收口 | 2.0 收口 | `docs/M8_READINESS.md:5` |
| Phase 10 收口后剩第 7 项自查与收尾 | 2.0 收口 | `docs/releases/RELEASE_2026-11-14_PHASE10.md:92` |
| 2.0 有独立剩余任务队列底账 | 2.0 收口 | `docs/HANDOVER-RIP2-CONTINUATION.md:66` |
| Phase 0 到 Phase 10 逐阶段完成登记（带 commit 短哈希） | 2.0 收口 | `docs/README.md:81` |
| RIP3 Phase 0 到 6 登记为完成（与状态文件冲突，见 6.1） | 2.0 收口 | `docs/README.md:97` |
| Phase 7 与 Phase 8 完成并推送（实为 RIP3 阶段进度） | 2.0 收口 | `docs/HANDOVER-RIP3-CONTINUATION.md:34` |

这七条全部是交接性断言，没有一条能靠重跑命令复算，`docs/RIP-STATUS-LEDGER.md` 对它们的判定一律是「需复验」。

### 4.2 3.0 待收口

| 条目 | 档位 | 证据路径 |
| --- | --- | --- |
| 阶段 0 基线收敛记为 DONE | 3.0 待收口 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:8` |
| 阶段 1 研究引擎记为 PARTIAL | 3.0 待收口 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:19` |
| 阶段 2 工具生态记为 PARTIAL | 3.0 待收口 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:70` |
| 阶段 3 知识扩充记为 PARTIAL | 3.0 待收口 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:98` |
| 阶段 4 知识图谱与技能集成记为 PARTIAL | 3.0 待收口 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:125` |
| 阶段 5 检索质量记为 PARTIAL | 3.0 待收口 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:192` |
| 阶段 6 Web 与生产面记为 PARTIAL | 3.0 待收口 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:214` |
| 评估器准确度维度 INCOMPLETE，缺独立 claim 级真值 | 3.0 待收口 | `docs/rip3/final-acceptance/EVALUATOR-ACCURACY-REPORT.md:4` |
| 评估器来源质量维度 INCOMPLETE，聚合与标定阈值未完成 | 3.0 待收口 | `docs/rip3/final-acceptance/EVALUATOR-SOURCE-QUALITY-REPORT.md:4` |
| 可复现性：采集与录制闭环，重放执行未实现 | 3.0 待收口 | `docs/rip3/final-acceptance/EVALUATOR-REPRODUCIBILITY-REPORT.md:10` |
| 三个维度缺口汇总，当前评估器不得称为三维完备 | 3.0 待收口 | `docs/rip3/EVALUATOR-QUALITY-GAP-REPORT-2026-12-01.md:61` |
| 整体 NOT PRODUCTION READY | 3.0 待收口 | `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:4` |
| 六条发布阻断在册：阶段 2 工具生态、阶段 3 源权利、阶段 4 图互操作、评估器、阶段 6 全生命周期、最终发布 | 3.0 待收口 | `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:58` |
| ATT&CK v20.1 对账完成：706 个活跃目录条目 | 3.0 待收口 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:137` |
| 隔离投影产出 2767 个 typed 实体、21663 条候选关系（2026-12-01 单次投影切片；全库现为 24752 实体、21987 关系） | 3.0 待收口 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:163` |
| 图导出通道已实现（与「未实现」旧表述冲突，见 6.3） | 3.0 待收口 | `crates/plugin-orchestrator/src/bin/rp-graph.rs:309` |
| 生产库 0 条 APPROVED 关系，导出返回 objects:0；知识卡另计 APPROVED 5 张（CANDIDATE 8 / DISCOVERED 6 / REJECTED 1） | 3.0 待收口 | `docs/rip3/final-acceptance/P6-API-E2E-REPORT.md:564` |
| 任务到报告的研究执行链路未验收 | 3.0 待收口 | `docs/rip3/final-acceptance/P6-API-E2E-REPORT.md:4` |
| 阶段 6 仍开放：打断真在跑的 ToolRun、技能调用（当前仅目录）、失败 provider 重试 | 3.0 待收口 | `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:62` |
| 浏览器端到端为 PARTIAL，其余业务场景仍开放 | 3.0 待收口 | `docs/rip3/final-acceptance/P6-BROWSER-E2E-REPORT.md:4` |
| ToolRun 界面仅验收「受限的本地 T0 工具切片」 | 3.0 待收口 | `docs/rip3/final-acceptance/P6-TOOLRUN-UI-REPORT.md:4` |
| 基线计数漂移：文档记 25 个 crate，实测 32 个 | 3.0 待收口 | `docs/architecture-3.0/00-executive-summary.md:25` |
| 迁移文件数漂移：文档记 33 个，实测 36 个 | 3.0 待收口 | `docs/architecture-3.0/00-executive-summary.md:26` |
| 工具清单数漂移：文档记 53 个文件，实测 62 个文件 | 3.0 待收口 | `docs/architecture-3.0/00-executive-summary.md:27` |
| 「56 个原生清单」无法用任一合理口径复算 | 3.0 待收口 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:72` |
| 工具行计数漂移：文档记 20，实测 22 | 3.0 待收口 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:100` |

### 4.3 已知债务

出处 `PRODUCTION-BLOCKERS.md`（仓库根目录，内容日期 2026-11-28）。PB-xxx 指生产阻断项（内部编号前缀 PB-，一条一条登记的发布阻断条目），下文直接简写。十二项里已关闭八项，发布后处理三项（PB-002、PB-005、PB-007），未关闭一项（PB-011）。PB-006 的 Owned/state 列写作 Optional 转 Closed 两段，按最终态计入已关闭，不重复计入发布后处理。

| 条目 | 档位 | 证据路径 |
| --- | --- | --- |
| PB-001 解析器真实多格式验收已关闭：41 份文档 8 格式 41/41 | 已知债务 | `PRODUCTION-BLOCKERS.md:15` |
| PB-002 解析语料扩充转发布后，非上线阻断 | 已知债务 | `PRODUCTION-BLOCKERS.md:16` |
| PB-003 知识质量重复与独立判定已关闭：12 卡 9/9 | 已知债务 | `PRODUCTION-BLOCKERS.md:17` |
| PB-004 检索人审真值已关闭：双轨强制，AI 行不得进人工轨 | 已知债务 | `PRODUCTION-BLOCKERS.md:18` |
| PB-005 备份策略已形式化，定时挂接随部署，未挂 | 已知债务 | `PRODUCTION-BLOCKERS.md:19` |
| PB-006 外部模型端到端已关闭：就绪脚本 10/10 | 已知债务 | `PRODUCTION-BLOCKERS.md:20` |
| PB-007 公网 HTTPS 工件就绪，实际切换取决于域名决策 | 已知债务 | `PRODUCTION-BLOCKERS.md:21` |
| PB-008 PoC 独立执行已闭合于非破坏性范围，破坏性执行不在范围 | 已知债务 | `PRODUCTION-BLOCKERS.md:22` |
| PB-009 进程与库中断演练已关闭：18/18 | 已知债务 | `PRODUCTION-BLOCKERS.md:23` |
| PB-010 候选批准与索引刷新已关闭，但证据路径已漂移（见 6.4） | 已知债务 | `PRODUCTION-BLOCKERS.md:24` |
| PB-011 工作区未与基线隔离，状态仍为未关闭（条目数是并发会话下的时点观察，2026-12-10 已从登记表删除，不再作判据） | 已知债务 | `PRODUCTION-BLOCKERS.md:25` |
| PB-012 MCP 知识发布已关闭：MCP 面永不批准 | 已知债务 | `PRODUCTION-BLOCKERS.md:26` |

PG 隔离集成测试结论引用 `docs/RIP-STATUS-LEDGER.md:274` 起的 6.3 节实跑记录：target 共 17 个，
第一轮 16 通过 1 失败（`plugin-orchestrator/stix_toolrun` 报 `stix_package_unavailable`），
补 pinned 包后第二轮 17 个全部通过、退出码 0。本轮未独立复跑，只做引用。

## 五、数据事实

采集时间分两段，按行归属，不要混用。

- 本表除 PostgreSQL 六项外的全部数字：2026-12-09 21:42 到 22:01。
- PostgreSQL 六项（public 表数、实体与关系、报告与任务、知识卡）：2026-12-09 22:31 之后实测。
  容器 `rip-m4-personal-pg` 在 22:31 才启动，21:42 到 22:03 那一轮采集时该端口记的是「未监听」。

两段都在仓库 HEAD `46d81c33` 上。命令全文见第七节，本节只给命令要点，便于当场复算。

| 项 | 值 | 采集命令或出处 |
| --- | --- | --- |
| 工作区成员数 | 32 | `cargo metadata --offline --no-deps` 数 workspace_members |
| crates 目录数 | 31 | `ls crates \| wc -l` |
| crates 下 rust 文件与行数（全 crates） | 476 / 227421 | `find crates -name '*.rs' \| wc -l` 与逐文件计行 |
| crates/*/src 下 rust 文件与行数 | 337 / 166090 | `find crates/*/src -name '*.rs'` 计数，行数同法逐文件累加 |
| 主库表与视图 | 74 表 / 1 视图 | `migrations/platform.db` 查 sqlite_master，排除 sqlite_ 内部表 |
| 主库迁移文件 | 36 | `ls migrations/*.sql \| wc -l` |
| 数据库迁移文件 | 25 | `ls migrations_pg/*.sql \| wc -l` |
| knowledge 条数 | 46 | `select count(*) from knowledge` |
| evidence 条数 | 700 | `select count(*) from evidence` |
| tool 条数 | 22 | `select count(*) from tool` |
| skill 条数 | 125 | `select count(*) from skill` |
| workflow 条数 | 13 | `select count(*) from workflow` |
| resource 条数 | 81 | `select count(*) from resource` |
| review 条数 | 165 | `select count(*) from review` |
| research_task 条数 | 42（SQLite 主库） | `select count(*) from research_task`；PG `research_tasks` 另计 7 |
| artifact 条数 | 0 | `select count(*) from artifact` |
| schema_version 条数 | 34 | `select count(*) from schema_version` |
| PostgreSQL public 表数 | 48 | `select count(*) from information_schema.tables where table_schema='public'` |
| PostgreSQL 实体与关系 | 24752 / 21987 | `select count(*) from knowledge_entity_refs` / `from knowledge_relations` |
| PostgreSQL 报告与任务 | 12 / 7 | `select count(*) from reports` / `from research_tasks` |
| PostgreSQL 知识卡 | 20 | `select count(*) from knowledge_cards`；状态列 `review_status` |
| 知识库表数 | 19 | `integrations/rtis/knowledge.db`，排除 sqlite_ 内部表 |
| 知识库 PoC 条数 | 14873 | `select count(*) from poc` |
| 知识库事件条数 | 1531 | `select count(*) from k_event` |
| 知识库反知识条数 | 30 | `select count(*) from k_negative` |
| 技能文档数 | 125 | `ls integrations/rtis/skills/*.md \| wc -l` |
| 工具清单文件数 | 62（45 json + 17 yaml） | `ls manifests/tools/*.json` 与 `*.yaml` 分别计数 |
| 工具唯一 id 数 | 46，其中 16 个 id 同时有 json 与 yaml | 文件名去扩展名后去重 |
| 插件清单条数 | 10 | `manifests/plugins/catalog.json` 的 entries 长度 |
| 测试套件数 | 244 | `cargo test --offline --workspace --no-fail-fast` 输出里 `test result:` 的行数 |
| 测试结果（2026-12-10 08:59 实跑） | 1791 passed / 0 failed / 6 ignored，退出码 0 | 同一命令全量输出逐行累加 |
| 硬门禁 | 默认 4 道全 PASS（退出码 0），门禁⑤ 文档结构规范可显式追加 | `python3 scripts/verify_gates.py`；加门禁⑤ 用 `--with-ia` 或 `--gate 5` |
| 依赖方向检查 | judged 123，violations 0，退出码 0 | `python3 scripts/arch_dep_check.py` |
| 域耦合检查 | 五条判据全 0 命中，退出码 0 | `python3 scripts/arch_domain_coupling_check.py` |

测试结果必须先解释再引用：三组历史基线（1525、1562、本轮 1791）来自不同时间点，不可直接比较；2026-12-10 修复轮把分类出的根因全部修掉后重跑，244 个套件 1791 通过 0 失败 6 跳过，退出码 0，根因与修法见 6.5。

## 六、已知缺口与待核实

这一节是坏消息专区，按「能不能当场复算」排序：能复算的在前，只能读文档的在后。

### 6.1 同仓两套口径互斥

`docs/README.md:97` 把 RIP3 阶段 0 到 6 一律登记为「完成」，`docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:19` 起把阶段 1 到 6 一律标 PARTIAL。同一件事两个结论，对外只能取 PARTIAL，因为状态文件带逐条缺口说明，README 那一列只有「完成」两个字。

同理，Rust 测试基线在两处不同：状态文件 `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:239` 记 1525，最终验收报告 `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:118` 记 1562。本轮实测是另一组数（见 6.5），三组数不可直接比较，引用时必须写清取自哪一次运行。

### 6.2 三个评估器维度未完成

准确度、来源质量、可复现性三维皆未闭环。代码侧判据可见 `crates/research-engine/src/capabilities/evaluator.rs:401`：只要存在未评估维度就返回 Incomplete，这条强判保证了「没真值就不给结论」，也意味着它不会随着时间自然变绿。

### 6.3 图导出：能力已实现，数据未批准

三份文档仍写「approved 图导出未实现」，与代码冲突。`crates/plugin-orchestrator/src/bin/rp-graph.rs:309` 是导出子命令，`crates/intel-db/src/knowledge_graph.rs:1487` 是导出实现，`crates/plugin-orchestrator/tests/stix_export.rs` 有覆盖测试。真实缺口是生产库 0 条 APPROVED 关系，因此导出结果为 objects:0。对外应写「导出通道已具备、待批准数据」，不写「未实现」。

### 6.4 证据路径漂移

`PRODUCTION-BLOCKERS.md:24` 与可复现性报告多处引用的 `crates/intel-db/tests/publication_replay.rs` 当前不存在，实际落在 `crates/knowledge-orchestrator/tests/publication_replay.rs`。同类漂移还涉及 run_manifest 与 run_pins 两个模块，已迁到 `crates/knowledge-orchestrator/src/run_manifest.rs`。按旧路径检索会落空，引用处必须补「已迁移至」。

### 6.5 本轮失败的根因

第一轮全量跑出十个失败，分三类，全部与环境或基线快照有关，没有一条指向产品逻辑；修完这三类后又在定向复跑里翻出三类派生红（栅栏未同步、工作区被并发会话改动），一并收口。现在全量 244 套件 1791 通过 0 失败：

| 失败套件 | 失败数 | 根因 | 判据 |
| --- | --- | --- | --- |
| document-router three_channel_e2e | 5 | 宿主 ImageMagick 从 7.1.2-35 升到 7.1.2-37，清单里钉的哈希不再匹配 | 见下一段 |
| registry-plane kernel_zero_touch | 2 | 内核基线快照 2026-12-05 生成，之后内核源码有提交，快照未同步 | 见下一段 |
| tool-engine first_batch_b5 与 context-broker rtis_source | 3 | 缺少 `integrations/rtis/rt` 可执行文件，工具链二进制未构建 | 见下一段 |

第一类：`manifests/tools/rip.doc.image.meta.json` 把二进制哈希钉死，实测宿主 `/usr/bin/magick` 现为 `c2253abd...`，清单钉的是 `ff050139...`，`crates/tool-engine/src/adapter/native_rust.rs:591` 按设计返回身份不匹配并以 POLICY_DENIED 分类，于是断言拿到拒绝而不是业务分类。这是 fail-closed 按设计工作。2026-12-10 已按宿主 7.1.2-37 重算清单哈希与 provenance 版本串。

第二类：`crates/registry-plane/tests/kernel_zero_touch.rs` 比对内核源码与 `docs/architecture-3.0/audit-f3/kernel-src-baseline.json` 的逐 blob 哈希。

该基线最后提交 2026-12-05 12:20，而 `crates/mcp-server/src/lib.rs` 与 `crates/tool-engine/src/adapter/native_rust.rs` 在 2026-12-09 有提交，快照因此过期。

这是门禁基线维护缺口，不是违规依赖。2026-12-10 已用 `git ls-tree -r HEAD` 重算快照，note 里逐个列出 12-09 的五个缺陷修复提交（f1f182bb / 2cf0f963 / 28b6067c / dd674ae4 / be015099），说明它们都不是注册面改动。

第三类：三个用例需要 RTIS 侧可执行文件，查找路径含 `RTIS_<BIN>_BIN`、kit 目录、上溯 target 目录，三者都没有。

补法不是 `bootstrap.sh`（那只重建 knowledge.db）：`rt`、`rtis-eri`、`rtis-task` 都是 workspace 里的 bin 目标，
`cargo build --offline -p rtis-kit --bin rt --bin rtis-eri --bin rtis-task` 产出 `target/debug/` 下三个可执行文件，
解析器会从 kit 目录上溯找到它们。2026-12-10 已构建。

`rtis-eri` 缺失当时表现为 `WORKER_HANDSHAKE_FAILED "worker stdout closed during handshake"`，
因为 worker 起不来时 stdout 先关闭，要先看 worker 的 stderr 才看到 `binary 'rtis-eri' not found`。

修完这三类之后，定向复跑又翻出三类，都是「判据比产品更旧」而非产品回退：

| 派生红 | 事实 | 处置 |
| --- | --- | --- |
| b5 例外资产摘要漂移 | `crates/rtis-kit/src/poc.rs` 与 `integrations/rtis/rtis_mcp.mjs` 在提交 46d81c33 被改（新增 `fts_refresh_v2` 写 `poc_fts_v2`；`skillRelations` 改走 `bridge().db()` 并给 60 秒 TTL），钉值未同步 | 重审该提交后重钉摘要并写日期理由，另外三个摘要未变 |
| b5 生产资产被改 | `integrations/rtis/pocs/.nuclei-index.json` 是 `git status` 里的 ` M `，它是 nuclei 模板的派生索引，仓库从无生成器 | 补 `scripts/rtis_nuclei_index.py`（`--check`/`--rebuild`），格式与既有文件逐字一致；树内保持已提交版本，刷新须随 PR 一起提交 |
| b2 门禁编排器被判为未审改动 | `scripts/verify_gates.py` 新增门禁⑤ 接线，而该判据只放行未跟踪文件与 `audited_rip3` 名单内的修改 | 按名单既有格式登记 `verify_gates.py` 并写理由，判据松紧未改 |

### 6.6 无法当场核实的两类数据

PostgreSQL 侧此前记为无法核实，本轮已连通可直算，六项计数移入第五节「数据事实」，本节只剩两类。

- 外部模型实调记录：需要 Provider 凭据，本轮无凭据，PB-006 的实调编号与「零编造」结论只能引原文。
- CI 运行号与十万文档、百万切片这类规模数：需要远端 CI 与生产数据，本地无基线可复算。

### 6.7 待核实清单

- `docs/RIP-MODULARIZATION.md` 在本文件成文时尚未落盘，本文件不引用其正文；`docs/RIP-CORE-EXTRACTION.md` 已于 2026-12-09 22:05 落盘（656 行），已可引用。
- 插件数为 10 是清单条数，与运行库里 plugin 表 0 行并存。两者不矛盾（清单是定义，表是实例），但对外写「插件数」必须说明取的是哪一个。
- `scripts/rip_doc_ia_check.py` 已入库（2026-12-10，与 `docs/RIP-DOC-IA-SPEC.md` 第六节参考实现同判据）；本文件与另两份对外文档的十四条判据现在由 `python3 scripts/verify_gates.py --gate 5` 直接判定，本轮实测 exit 0。

## 七、数字采集口径

复算全部第三节与第五节数字的三段脚本，可原样执行：

```bash
cd /media/emo/code/pensting/rip-core

# 1. crate 表：成员数、层、直接上游数与最长传递深度
python3 - <<'PY'
import json, subprocess
md = json.loads(subprocess.run(['cargo','metadata','--no-deps','--format-version','1','--offline'],
                               capture_output=True, text=True, check=True).stdout)
ws = set(md['workspace_members'])
name = {p['id']: p['name'] for p in md['packages']}
pkgs = [p for p in md['packages'] if p['id'] in ws]
lay = json.load(open('docs/architecture-3.0/audit-f4/layers.json'))['crates']
norm = {}
for p in pkgs:
    norm[p['name']] = {d['name'] for d in p['dependencies']
                       if d['kind'] is None and d['name'] in set(name.values())}
depth = {}
def calc(n):
    if n not in depth:
        depth[n] = 0 if not norm[n] else 1 + max(calc(m) for m in norm[n])
    return depth[n]
print('members', len(pkgs))
for n in sorted(norm, key=lambda x: (lay[x]['layer'], x)):
    print(n, lay[n]['layer'], len(norm[n]), calc(n))
PY

# 2. 文件规模
for d in crates/*/; do printf '%s ' "$(basename $d)"; \
  find "$d/src" -name '*.rs' | wc -l | tr '\n' ' '; \
  find "$d/src" -name '*.rs' -exec cat {} + | wc -l; done

# 3. 库与清单
for t in knowledge evidence tool skill workflow resource review research_task artifact; do
  printf '%s ' "$t"; sqlite3 "file:migrations/platform.db?mode=ro" "select count(*) from $t;"; done
sqlite3 "file:integrations/rtis/knowledge.db?mode=ro" \
  "select 'poc',count(*) from poc union all select 'k_event',count(*) from k_event \
   union all select 'k_negative',count(*) from k_negative;"
ls manifests/tools/*.json manifests/tools/*.yaml | wc -l
ls manifests/tools/*.* | xargs -n1 basename | sed -E 's/\.(json|yaml)$//' | sort -u | wc -l
```

判据自检（十四条可读性判据的可执行版本）：

```bash
python3 /tmp/ia_spec_check.py docs/RIP-OVERVIEW.md
```

该脚本正文在 `docs/RIP-DOC-IA-SPEC.md` 第六节，需先按该节说明提取。实测本文件十四条全通过，退出码 0。
