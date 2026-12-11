# RIP 状态断言核账表

**这是什么**：一份把 RIP 对外流转的三类结论（已收口、待收口、已知债务）逐条拆开的台账。
每条结论都标出处行号、出处日期、复核方式，以及它现在还站不站得住。

**解决什么问题**：同一批数字在交接文档、验收报告、状态文件里反复出现，读者无法判断哪条还成立。
本表让每条断言可以回到唯一原文，并给出复核时刻的判定，避免把旧口径当成当前事实。

**不做什么**：本表不新增验收结论，不替代原报告，不给能力打分。
原文与本表冲突时以原文为准，并据实更新本表；本表只记录已有结论是否还站得住。

| 项 | 值 |
|---|---|
| 日期 | 2026-12-09（初版 21:40，二三次复核 22:04 至 22:20） |
| 适用版本 | RIP 3.0 收口期历史快照 HEAD `46d81c33`；非当前工作树状态 |
| 当前状态 | 见 [RIP Core 后续治理实施状态](RIP-CORE-IMPLEMENTATION-STATUS.md) |
| 复核环境 | PG `rip_platform` 于 `127.0.0.1:55432`，本地 SQLite 只读打开 |
| 基线指纹 | 本版 sha256 见交付说明；改前备份 `/tmp/LEDGER-backup-before-fix8.md` |

## 一、档位定义与复核口径

### 1.1 档位

| 档位 | 含义 | 谁在引用 |
|---|---|---|
| 【2.0收口】 | RIP 2.0 十阶段已交付收口、队列清空的断言 | 交接文档、README、M8 就绪说明 |
| 【3.0待收口】 | RIP3 各阶段 PARTIAL 或 INCOMPLETE 的定性、具体缺口、未验收链路 | 阶段状态文件、最终验收系列 |
| 【已知债务】 | 生产阻断项登记表逐条状态，编号形如 PB-001 | 发布决策、用户对齐 |

### 1.2 复核方式代号

| 代号 | 含义 |
|---|---|
| 行号命中 | 用 `sed -n` 或 `grep -n` 读回指定行，确认断言文字仍在该行 |
| 文件存在性 | 目标路径是否仍在，用 `test -e` 判定 |
| 代码复核 | 读实现文件，确认行为与断言一致 |
| 现场复算 | 重新执行计数命令，与断言数字逐项比对 |
| 只读库计数 | 以只读方式打开库文件执行 count，不写任何行 |
| PG 现场复算 | 连实库执行 select 聚合，命令与输出见 6.2 节 |
| sha256 实测 | 对目标文件算摘要，与文档记录的固定值比对 |
| 工件存在 | 债务项引用的脚本或报告文件是否存在 |
| 未能复验 | 环境不具备，写清查证范围后留档 |

### 1.3 时效判定

- `需复验`：出处超过 7 天，且仓库仍在快速变动，数字或结论可能已不成立。
- `可能过期`：复核时已发现该断言依赖的数字或路径与当前实测不符。
- `仍成立`：复核时刻实测与断言一致。仅代表文字与现状相符，不代表能力已验收。
- `已复验`：本轮已重算或重跑，结果逐项命中，可引用。
- `未能复验`：缺凭据或外部依赖，已写明查证边界的下限。

### 1.4 批次代号与术语约定

**批次代号**（内部工作批次与生产阻断项的编号前缀，不是版本号，也不能代替时间）：
本仓库历史上用 P0 到 P6 表示 RIP3 的六个阶段，用 PB-001 到 PB-012 表示 12 条生产阻断项。
它们在表格里是标识符，可以直接引用；但在叙述句里一律改用「日期加主题」的写法。
例如不写「PB-008 已关闭」，而写「2026-11-28 的 POC 执行演练已关闭」。
这样外部读者不需要先记一串代号才能读懂结论。

高频术语在本表的首次出现处按统一写法给出解释：

| 术语 | 本表写法 |
|---|---|
| 收口 | 收口（一个阶段的代码、测试、文档三项都达到验收条件的状态，不等于功能完备） |
| 对账 | 对账（用独立脚本重算关键计数并与库内数据比对，不一致即失败） |
| 门禁 | 门禁（合入前必须全部通过的自动检查，失败即阻断） |
| Evidence | Evidence（证据记录：一次工具执行产出的可追溯结果条目，不是文件本身） |
| ToolRun | ToolRun（一次工具调用的完整记录，含输入、输出、状态与耗时） |
| Artifact | Artifact（原始字节产物：工具执行落盘的文件，按内容哈希登记） |
| Trace | Trace（执行轨迹：一次运行内各步骤的时序记录） |
| 落盘 | 落盘（把内存中的数据写成磁盘文件，强调已持久化） |
| 回填 | 回填（把执行结果写回知识库或台账的动作） |
| RTIS | RTIS（本仓库前身的红队知识工具链，现已被 RIP 取代，仅作历史名保留） |
| PB- | PB-（生产阻断项内部编号前缀，如 PB-001；对外文书只写日期与主题） |
| WSW | WSW（2026-11 的 Web 工作台批次内部代号，对外只写日期与主题） |

---

## 二、【2.0收口】档台账

| 断言 | 档位 | 出处 path:line 与日期 | 复核方式 | 复核结果 |
|---|---|---|---|---|
| RIP 2.0 十阶段全部交付收口，队列 1 到 7 全勾销 | 【2.0收口】 | docs/HANDOVER-RIP3-CONTINUATION.md:20 @2026-12-01 | 行号命中 | 命中原文。交接性断言，无独立产物可回算，需复验 |
| RIP 2.0 Phase 0 到 10 已全部交付收口 | 【2.0收口】 | docs/M8_READINESS.md:5 @2026-12-01 | 行号命中 | 命中括注。与上条同源非独立证据，需复验 |
| Phase 10 收口后队列 1 到 6 完成，剩第 7 项收尾 | 【2.0收口】 | docs/releases/RELEASE_2026-11-14_PHASE10.md:92 @2026-11-14 | 行号命中 | 命中。第 7 项是否完成看同文件 L94，属自证，需复验 |
| 2.0 剩余任务队列章节仍存在 | 【2.0收口】 | docs/HANDOVER-RIP2-CONTINUATION.md:66 @2026-11-15 | 行号命中 | 命中章节标题。章节内 7 项未逐条核，需复验 |
| 2.0 Phase 0 到 10 逐阶段登记完成 | 【2.0收口】 | docs/README.md:81-91 @2026-12-01 | 行号命中 | 11 行均写完成并附 commit。短哈希未逐个校验，需复验 |
| RIP3 Phase 0 到 6 逐阶段登记完成 | 【2.0收口】 | docs/README.md:97-103 @2026-12-01 | 行号命中 | 可能过期：与状态文件 P1 到 P6 全 PARTIAL 冲突，须改口径 |
| Phase 7、8 完成并推送，CI 180，100k 文档 1M Chunk | 【2.0收口】 | docs/HANDOVER-RIP3-CONTINUATION.md:34 @2026-12-01 | 行号命中 | 命中两行。CI 号与规模数无本地基线，需复验 |

## 三、【3.0待收口】档台账

### 3.1 阶段 PARTIAL 定性

| 断言 | 档位 | 出处 path:line 与日期 | 复核方式 | 复核结果 |
|---|---|---|---|---|
| P0 基线、架构成熟度收敛 = DONE | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:8 @2026-12-01 | 行号命中 | 命中 Status: DONE。所依赖的包与清单计数已过期 |
| P1 Research Engine = PARTIAL | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:19 @2026-12-01 | 行号命中 | 命中 Status: PARTIAL，需复验 |
| P1 缺 Evidence 行即返回执行失败，不伪造 | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:27-28 @2026-12-01 | 行号命中 + 代码复核 | 命中原文。代码侧有同类分支，仍成立 |
| P1 Targeted Research Engine 测试 17/17 | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:30 @2026-12-01 | 行号命中 | 命中。本轮未重跑，测试文件未点名，需复验 |
| P2 Tool ecosystem = PARTIAL | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:70 @2026-12-01 | 行号命中 | 命中 Status: PARTIAL，需复验 |
| P3 Knowledge expansion = PARTIAL | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:98 @2026-12-01 | 行号命中 | 命中 Status: PARTIAL，需复验 |
| P4 Knowledge graph 与 skill 集成 = PARTIAL | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:125 @2026-12-01 | 行号命中 | 命中 Status: PARTIAL，需复验 |
| P5 Retrieval quality = PARTIAL | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:192 @2026-12-01 | 行号命中 | 命中 Status: PARTIAL，需复验 |
| P6 Web 与 production = PARTIAL | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:214 @2026-12-01 | 行号命中 | 命中 Status: PARTIAL，需复验 |
| P6 回归数字：unittest 58/58，cargo 1525 passed | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:236 @2026-12-01 | 行号命中 | 命中两处。本轮未重跑全量 cargo test，需复验 |
| P5 指标 MRR 0.9286、nDCG@10 0.9287、Recall@10 1.0 | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:204-205 @2026-12-01 | 行号命中 | 命中且带 AI-assisted 限定。断言已自设限，不构成人工 GT |

### 3.2 三个 INCOMPLETE 硬缺口

| 断言 | 档位 | 出处 path:line 与日期 | 复核方式 | 复核结果 |
|---|---|---|---|---|
| Evaluator Accuracy = INCOMPLETE，缺 claim 级 ground truth | 【3.0待收口】 | docs/rip3/final-acceptance/EVALUATOR-ACCURACY-REPORT.md:4 @2026-12-01 | 行号命中 + 代码复核 | 命中。evaluator.rs:401 分支逻辑一致，仍成立 |
| Evaluator Source Quality = INCOMPLETE，聚合与阈值未完成 | 【3.0待收口】 | docs/rip3/final-acceptance/EVALUATOR-SOURCE-QUALITY-REPORT.md:4 @2026-12-01 | 行号命中 | 命中。无本轮重算证据，需复验 |
| Reproducibility：capture 闭环，replay 执行未做 | 【3.0待收口】 | docs/rip3/final-acceptance/EVALUATOR-REPRODUCIBILITY-REPORT.md:10 @2026-12-01 | 行号命中 | 命中。所引 intel-db 路径已失效，须加已迁移标注 |
| 三维缺口汇总：evaluator 不得称三维完备 | 【3.0待收口】 | docs/rip3/EVALUATOR-QUALITY-GAP-REPORT-2026-12-01.md:4 @2026-12-01 | 行号命中 | 命中 Status: INCOMPLETE，需复验 |
| 整体结论 NOT PRODUCTION READY，P2 到 P6 部分完成 | 【3.0待收口】 | docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:4 @2026-12-01 | 行号命中 | 命中。最重要的否定结论，每次对外材料须重新确认 |
| 6 条 release blocker 逐条在册 | 【3.0待收口】 | docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:58-63 @2026-12-01 | 行号命中 | 6 行全部命中，含 P2 到 Final release。在册未撤，仍成立 |
| 验证数字：cargo 1562 passed，clippy 与 fmt 干净 | 【3.0待收口】 | docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:118-121 @2026-12-01 | 行号命中 | 命中。与状态文件 1525 互斥，引用须注明取自哪份 |
| 存在旧版验收报告，结论 NOT FINAL / NOT PRODUCTION READY | 【3.0待收口】 | docs/rip3/RIP3-FINAL-ACCEPTANCE-REPORT-2026-12-01.md:3 @2026-12-02 | 行号命中 | 命中。与 final-acceptance 版并存，旧版应标废弃 |

### 3.3 ATT&CK 图投影与图导出

| 断言 | 档位 | 出处 path:line 与日期 | 复核方式 | 复核结果 |
|---|---|---|---|---|
| ATT&CK v20.1 对账：706 条目、867 raw、149 revoked | 【3.0待收口】 | docs/rip3/P4-ATTACK-COUNT-RECONCILIATION-2026-12-01.md:36-40 @2026-12-01 | sha256 实测 | 已复验：sha256 539a843a 一致，构建脚本解析出 techniques 706 |
| 隔离投影 2,767 实体、21,663 关系、21,663 evidence、幂等 | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:163-168 @2026-12-01 | PG 现场复算 | 已复验：切片逐类命中，代码断言同时通过，见 A-28 |
| P4 四类未完成项，含 approved graph export | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:183-188 @2026-12-01 | 行号命中 + 代码复核 | 可能过期：导出已实现，真实缺口是没有 APPROVED 数据 |
| Full Skill、Workflow、Evidence graph population 不完整 | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:178 @2026-12-01 | 行号命中 | 命中。与 P6 报告 0 条 approved USES_TOOL 边方向一致 |
| P4 STIX 互操作 = PARTIAL，通用 import 与 export 仍缺 | 【3.0待收口】 | docs/rip3/final-acceptance/P4-STIX-INTEROPERABILITY-REPORT.md:4 @2026-12-01 | 行号命中 | 可能过期：与代码冲突，应改为导出通道已具备、待批准数据 |
| P4 关系映射 = PARTIAL，跨源与浏览器评审面仍缺 | 【3.0待收口】 | docs/rip3/final-acceptance/P4-RELATION-MAPPING-REPORT.md:4 @2026-12-01 | 行号命中 | 可能过期：导出与评审路由均非完全缺失，该行需更新 |
| approved 导出实测 objects 3，API 200，limit 超限 400 | 【3.0待收口】 | docs/rip3/final-acceptance/P6-API-E2E-REPORT.md:550-561 @2026-12-01 | 行号命中 + 代码复核 | 命中表格与命令块，路由 rp_server.py:5789 在册，仍成立 |
| 生产库 0 条 APPROVED 关系，21,985 candidate、2 rejected | 【3.0待收口】 | docs/rip3/final-acceptance/P6-API-E2E-REPORT.md:163 @2026-12-01 | PG 现场复算 | 已复验四项。仅限关系层，知识卡另有 5 张 APPROVED |

### 3.4 Research 到 ToolRun 到 Evidence 到 Report 的未验收链路

| 断言 | 档位 | 出处 path:line 与日期 | 复核方式 | 复核结果 |
|---|---|---|---|---|
| task 到 report 的 research 执行未验收 | 【3.0待收口】 | docs/rip3/final-acceptance/P6-API-E2E-REPORT.md:4 @2026-12-01 | 行号命中 | 命中两处。在册未撤且仍列 Still open，仍成立 |
| P6 九项能力均在隔离数据上验证 | 【3.0待收口】 | docs/rip3/final-acceptance/P6-API-E2E-REPORT.md:975 @2026-12-01 | 行号命中 | 命中。每条有对应路由，reports 5663、graph 5789，仍成立 |
| P6 仍开放：running ToolRun、task 到 report、skill 调用 | 【3.0待收口】 | docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:62 @2026-12-01 | 行号命中 | 命中原句，仍成立 |
| P6 未验收 5 场景，含中断恢复与 Evidence 变更 | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:268-275 @2026-12-01 | 行号命中 | 命中。与上条非同集，引用须择一并注明来源 |
| P6 浏览器 E2E = PARTIAL，其余业务场景开放 | 【3.0待收口】 | docs/rip3/final-acceptance/P6-BROWSER-E2E-REPORT.md:4 @2026-12-01 | 行号命中 | 命中 Status: PARTIAL，仍成立 |
| P6 ToolRun UI 为 T0 本地切片范围验收 | 【3.0待收口】 | docs/rip3/final-acceptance/P6-TOOLRUN-UI-REPORT.md:4 @2026-12-01 | 行号命中 | 命中全大写限定语。刻意限定 T0 与本地，仍成立 |
| Research 面 plan 到 report read-back 全链路跑通 | 【3.0待收口】 | docs/rip3/final-acceptance/P6-API-E2E-REPORT.md:975 @2026-12-01 | 行号命中 | 命中括注。本轮未重跑 P6 端到端脚本，需复验 |
| 12 reports 与 7 tasks 已存库，现有两个读取路由 | 【3.0待收口】 | apps/server/rp_server.py:5663 @2026-12-01 | 代码复核 + PG 复算 | 已复验：reports 12 行、research_tasks 7 行、关联 7 行 |

### 3.5 基线计数类断言（时效最脆弱）

| 断言 | 档位 | 出处 path:line 与日期 | 复核方式 | 复核结果 |
|---|---|---|---|---|
| Rust 包 25 个 | 【3.0待收口】 | docs/architecture-3.0/00-executive-summary.md:25 @2026-12-01 | 现场复算 | 可能过期：实测 32 个包、crates 下 31 个目录，基线为 25 |
| SQLite migration 文件 33 个 | 【3.0待收口】 | docs/architecture-3.0/00-executive-summary.md:26 @2026-12-01 | 现场复算 | 可能过期：migrations 实测 36 个 |
| Tool manifests 31 JSON 加 22 YAML 共 53 | 【3.0待收口】 | docs/architecture-3.0/00-executive-summary.md:27 @2026-12-01 | 现场复算 | 可能过期：实测 62 文件、46 唯一 id、16 组孪生 |
| Native Tool Registry 56 个 manifests | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:72 @2026-12-01 | 现场复算 | 口径不可复现：62 文件与 46 id 都不等于 56，建议替换 |
| 只读复算 Knowledge 46、Evidence 700、Tool 20、Skill 125、Task 42 | 【3.0待收口】 | docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:100-102 @2026-12-01 | 只读库计数 | 部分不符：tool 实测 22，其余四项一致，仅 Tool 未同步 |
| 架构审计：Research Engine 七能力 Partial，不伪造证据 | 【3.0待收口】 | docs/architecture-3.0/07-research-engine-audit.md:13-14 @2026-12-01 | 行号命中 | 命中原文。与 evaluator 强判一致，仍成立 |

---

## 四、【已知债务】档台账

出处文件：`PRODUCTION-BLOCKERS.md`（仓库根，不在 docs 下），内容日期 2026-11-28，
git 最后提交 `aaaf47cc` 于 2026-11-28 21:18，距复核日 11 天。
文件头声明：`No commit, push, destructive migration, or production cutover is authorized.`

| 断言 | 档位 | 出处 path:line 与日期 | 复核方式 | 复核结果 |
|---|---|---|---|---|
| PB-001 多格式解析验收已关闭，41/41 通过，重解析幂等 | 【已知债务】 | PRODUCTION-BLOCKERS.md:15 @2026-11-28 | 行号命中 + 工件存在 | 命中全文。金标语料报告存在，11 天前需复验 |
| PB-002 大语料格式验收转 post-launch | 【已知债务】 | PRODUCTION-BLOCKERS.md:16 @2026-11-28 | 行号命中 | 命中 P2/Post-launch。明确非上线阻塞，仍成立 |
| PB-003 知识质量已关闭，9/9，零自动合并 | 【已知债务】 | PRODUCTION-BLOCKERS.md:17 @2026-11-28 | 行号命中 + 工件存在 | 命中。脚本与矩阵工件存在，未重跑 9/9，需复验 |
| PB-004 检索人审 Ground Truth 已关闭，双轨强制 | 【已知债务】 | PRODUCTION-BLOCKERS.md:18 @2026-11-28 | 行号命中 + 工件存在 | 命中。mrr 0.9286 与状态文件 204 一致，需复验 |
| PB-005 异地备份已形式化，9/9，生产指纹不变 | 【已知债务】 | PRODUCTION-BLOCKERS.md:19 @2026-11-28 | 行号命中 + 工件存在 | 命中。策略与脚本存在，定时挂接随部署，现仍未挂 |
| PB-006 外部 Provider 端到端已关闭，10/10 加实调成功 | 【已知债务】 | PRODUCTION-BLOCKERS.md:20 @2026-11-28 | 工件存在（未活体） | 未能复验：run id 与零编造需活体调用，本轮只核文件 |
| PB-007 公网 HTTPS 工件就绪，10/10，切换待域名决策 | 【已知债务】 | PRODUCTION-BLOCKERS.md:21 @2026-11-28 | 行号命中 + 工件存在 | 命中。runbook 与脚本存在，标 Optional 且未切换，仍成立 |
| PB-008 POC 与 Nuclei 于非破坏范围已关闭，7/7 | 【已知债务】 | PRODUCTION-BLOCKERS.md:22 @2026-11-28 | 行号命中 + 工件存在 | 命中。该行自注破坏性不在范围，不得写成全量验收 |
| PB-009 进程与 PG 中断演练已关闭，18/18 | 【已知债务】 | PRODUCTION-BLOCKERS.md:23 @2026-11-28 | 行号命中 + 工件存在 | 命中。脚本存在，未重跑 18/18，需复验 |
| PB-010 批准与索引刷新已关闭，18/18，无需 rebuild | 【已知债务】 | PRODUCTION-BLOCKERS.md:24 @2026-11-28 | 现场复算 + 工件存在 | 可能过期：该测试已迁至 knowledge-orchestrator，须更新路径 |
| PB-011 Worktree 未与基线隔离，state 为 Open | 【已知债务】 | PRODUCTION-BLOCKERS.md:25 @2026-11-28 | 现场复算 | 可能过期：实测项数与快照均不同，state 仍 Open 未关闭 |
| PB-012 MCP 知识发布已关闭，18/18，MCP 不越权批准 | 【已知债务】 | PRODUCTION-BLOCKERS.md:26 @2026-11-28 | 行号命中 + 工件存在 | 命中。脚本存在，代码侧原句未二次确认，需复验 |
| 12 条债务汇总：Closed 8、Post-launch 3、Open 1 | 【已知债务】 | PRODUCTION-BLOCKERS.md:15-26 @2026-11-28 | 行号命中 + 汇总 | 已更正为 8/3/1，PB-002 与 PB-006 跨档，逐行对照见 A-61 |

### 4.1 债务分档更正说明

初版把分档写成「Closed 9 加 Post-launch 4 加 Open 1」，和为 14，大于实际的 12 条。
错因是两条债务被重复计入：

- PB-002 的「自动化部分」按 Closed 计了一次，整条又按 Post-launch 计了一次。
- PB-006 按 Closed 计了一次，其 Optional 标注又按 Post-launch 计了一次。

按 `PRODUCTION-BLOCKERS.md:15-26` 的 Owner/state 列逐行重算，结果为：

| 分档 | 条数 | 条目 |
|---|---|---|
| Closed | 8 | PB-001、PB-003、PB-004、PB-008、PB-009、PB-010、PB-012，加 PB-006 |
| Post-launch 或 Optional | 3 | PB-002、PB-005、PB-007 |
| Open | 1 | PB-011 |

三项相加为 12，与登记表行数一致。逐行 state 原文对照见附录 A-61。
PB-002 与 PB-006 是跨档项：PB-002 的自动化已实现但语料扩充延后，PB-006 已关闭但标注 Optional。

| 编号 | 登记表行号 | Owner/state 原文 | 归入分档 |
|---|---|---|---|
| PB-001 | :15 | P1 Batch A/Closed | Closed |
| PB-002 | :16 | P2/Post-launch | Post-launch（跨档） |
| PB-003 | :17 | P1 Batch 2/Closed | Closed |
| PB-004 | :18 | P1 Batch 2/Closed | Closed |
| PB-005 | :19 | P2/Post-launch（策略与链路就绪，定时挂接随部署） | Post-launch |
| PB-006 | :20 | P2/Optional 后标 Closed | Closed（跨档） |
| PB-007 | :21 | P2/Optional | Post-launch |
| PB-008 | :22 | P1 Batch D/Closed | Closed |
| PB-009 | :23 | P1 Batch 3/Closed | Closed |
| PB-010 | :24 | P1 Batch 2/Closed | Closed |
| PB-011 | :25 | Unassigned/Open | Open |
| PB-012 | :26 | P1/Closed | Closed |


---

## 五、复核中发现的四类不一致

这一节记录的是上游文档自身的问题，本表不改上游，只把它标出来。

**一、同仓基线数字互斥。** Rust 测试基线在 `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:239` 记 1525，
在 `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:118` 记 1562。
两者相差 37 例，无任何说明，引用时必须注明取自哪一份。

**二、完成与 PARTIAL 两套口径。** 2026-12-01 的 README 把 RIP3 Phase 0 到 6 一律登记为完成，
而同日状态文件对 P1 到 P6 一律标 PARTIAL。
阶段批次交付完成不等于阶段验收完成，对外材料应以后者为准。

**三、图导出未实现与代码冲突。** 状态文件 `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:183-188`、
`docs/rip3/final-acceptance/P4-STIX-INTEROPERABILITY-REPORT.md:4`、
`docs/rip3/final-acceptance/P4-RELATION-MAPPING-REPORT.md:4` 三处仍写图导出未完成；
实测 `crates/plugin-orchestrator/src/bin/rp-graph.rs:309` 与 `crates/intel-db/src/knowledge_graph.rs:1487` 已实现并有测试。
真实缺口是没有 APPROVED 数据，不是没有导出通道。

**四、证据路径漂移（2026-12-10 已按迁移后路径订正）。** `PRODUCTION-BLOCKERS.md:24` 与可复现性报告
此前把四个文件都挂在 `crates/intel-db/` 前缀下，实测只有 `crates/intel-db/src/run_pins.rs` 还在原位；
其余三个随 crate 拆分迁到 `crates/knowledge-orchestrator/`：

| 文件 | 现路径 | 说明 |
| --- | --- | --- |
| `run_pins.rs` | `crates/intel-db/src/run_pins.rs` | 未迁移 |
| `run_manifest.rs` | `crates/knowledge-orchestrator/src/run_manifest.rs` | 另有 `crates/knowledge-orchestrator/tests/run_manifest.rs`，引用时必须写明指 `src/` 还是 `tests/` |
| `rp-manifest.rs` | `crates/knowledge-orchestrator/src/bin/rp-manifest.rs` | bin 目标 |
| `publication_replay.rs` | `crates/knowledge-orchestrator/tests/publication_replay.rs` | 集成测试 |

按旧的单前缀形式检索会把三个文件判成「不存在」。

---

## 六、已知缺口与待核实项

本节列出仍未闭环的缺口与查证边界，供下一轮接手者直接接着做。

### 6.1 已复算项（原列此处，现回填）

2026-12-09 早间初次复核时，`127.0.0.1:55432` 连接被拒，当时把「容器停机」误判为「库不存在」，
据此把 PG 侧计数整批判为无法核实。经复核人指出后执行 `docker start rip-m4-personal-pg`，PG 实为可用。
下列各项已现场复算并回填至第三章各行：

| 项 | 实测 | 判定 |
|---|---|---|
| 非 Evidence 实体（2026-12-01 切片） | 2,767 | 命中文档 |
| Evidence 实体（同日切片） | 21,663 | 命中文档 |
| 关系（同日切片） | 21,663 | 命中文档 |
| APPROVED 关系（全库） | 0 | 命中文档 |
| CANDIDATE 关系（全库） | 21,985 | 命中 |
| REJECTED 关系（全库） | 2 | 命中 |
| reports（全库） | 12 | 命中文档 |
| research_tasks（全库） | 7 | 命中文档 |

### 6.2 仍未闭环的四项

| 缺口 | 为何未闭环 | 本轮查证范围 |
|---|---|---|
| 15/15 与 17 的差异 | 文档写 15 个 target，实测 17 个，已全量实跑 | 两轮输出与 17 份日志，见 6.3 节 |
| 外部 Provider 实调 | 需凭据与活体调用 | 只核脚本存在与登记表原文 |
| CI 运行号与规模数 | 需远端 CI 与生产数据 | 只核交接文档原文 |
| 迁移版本差 1 | 版本表 24 条，v1 至 v24 连续无缺；迁移文件 25 个，差 1 | 已查：第 25 个是正式迁移 V0025，空库实跑一次应用 v1 至 v25，见 6.5 |

### 6.3 PG 隔离测试实跑结论（2026-12-09）

第一轮（固定上游包未生成）退出码 1，16 项通过、1 项失败。
失败项为 `plugin-orchestrator/stix_toolrun`，报 `stix_package_unavailable`，
原因是 `manifests/plugins/knowledge.attack-stix.json` 的 `source.path` 指向 `target/attack-stix-package`，该目录不存在。

该包并非要联网下载：本地已有一份字节一致的副本，sha256 为 `539a843a` 开头、55,277,605 字节，
与 `docs/rip3/P4-ATTACK-COUNT-RECONCILIATION-2026-12-01.md:36-40` 记录的固定上游值逐字节一致。
按约定路径重新打包后，第二轮退出码 0，17 个 target 全部通过。

由此可以给出比口径对齐更强的结论：
`crates/plugin-orchestrator/tests/stix_toolrun.rs:406` 有硬断言要求映射实体数为 2,767，
`:409` 要求跳过 159 条端点失效的关系，`:413` 要求关系总数为 21,663。
包补齐后该测试真跑通过，等于代码自己也确认了这三个数字。

补包与复跑命令见 7.3 节。

### 6.4 为什么不是文档过期（口径说明）

文档的 2,767 与 21,663 精确等于 2026-12-01 那一次投影的构成。全库现值更大，是因为叠加了两次更早的导入。
差额可复算：

- 实体：24752 减 24430 等于 322。
- 实体：278 加 44 等于 322。两次前序导入之和与上一条一致。
- 关系：21987 减 21663 等于 324。
- 关系：319 加 5 等于 324。两次前序导入之和与上一条一致。

三段相加严格等于全库，内部自洽，故判定为口径差异而非数据漂移。
这项修正的是初版的笔误：原写 244 实体，正确值是 322。
若沿用 244，则与被减数的实际差额不符，整段论证会悬空。

| 时间切片 | 实体 | 关系 |
|---|---|---|
| 2026-11-27 | 278 | 319 |
| 2026-11-29 | 44 | 5 |
| 2026-12-01 | 24,430 | 21,663 |
| 合计 | 24,752 | 21,987 |

结论：任何引用 2,767 或 21,663 的地方都必须带「2026-12-01 单次投影切片」这个条件，
否则读者会误以为文档数字过期了一个数量级。

### 6.5 迁移版本差 1 的成因与结论

`migrations_pg/` 下共 25 个迁移文件，库内 `refinery_schema_history` 记 24 条，区间 v1 至 v24 连续无缺，两者差 1。

这一节把差 1 的成因查到了底：结论是迁移链完整、少的那一条是尚未落到既有库的新迁移，遗留的是运维动作。

- 已查：库内版本表的条目数与区间，v1 至 v24 连号，无跳号也无重复。
- 已查：`migrations_pg/` 下的文件清单共 25 个。
- 已查：17 个 PG 集成测试全绿。这些测试各自在独立空库上先跑 run_migrations 再跑业务断言，
  迁移链一旦断裂会直接失败，故「迁移链可用」已获强证据。
- 已查（2026-12-09 实测）：第 25 个文件是 `migrations_pg/V0025__research_run_manifest_immutability.sql`，
  文件头版本号 25、描述 `research_run_manifest_immutability`。**它不是预留脚本，是正式迁移。**
- 已查：它在调用链上。`crates/intel-db/src/lib.rs:138` 用
  `refinery::embed_migrations!("../../migrations_pg")` 把整个目录编译进移植物，没有白名单过滤，
  也就没有「存在但不被读到」的可能。
- 已查：空库实跑 `rp-db-migrate --apply` 一次应用 v1 至 v25 共 25 条（exit 0），
  `refinery_schema_history` 记 25/25，V0025 落在 `version=25`；副作用真实生效：
  触发器 `research_run_manifests_no_update` / `research_run_manifests_no_delete` 与函数
  `research_run_manifests_reject_mutation` 均在，对该表 UPDATE / DELETE 均被
  「research_run_manifests rows are immutable」拦下。
- 结论：库内差 1 不是「文件不参与链路」，而是既有各库的末次迁移都停在 2026-12-01（v24，实测 8 个库最早 11:11 UTC、最晚 14:26 UTC），
  之后新增的 V0025（提交 `fc2df611`，2026-12-02）还没有被任何一次 `--apply` 落到既有库上。
  迁移链本身完整，v1 至 v25 连号无缺。
- 遗留的是运维动作而非未决项：对需要该语义的既有库跑一次 `rp-db-migrate --apply`；
  在那之前，这些库的 `research_run_manifests` 尚无不可变触发器保护。

## 七、复验命令附录（可直接照抄）

### 7.1 基线计数

```bash
cd /media/emo/code/pensting/rip-core

cargo metadata --no-deps --format-version 1 --offline \
  | python3 -c "import json,sys;print(len(json.load(sys.stdin)['packages']))"   # 32
ls migrations/*.sql | wc -l                                                       # 36
find manifests/tools -type f | wc -l                                              # 62
find manifests/tools -type f -printf '%f\n' | sed -E 's/\.(json|yaml|yml)$//' \
  | sort -u | wc -l                                                               # 46 唯一 id
find manifests/tools -type f -printf '%f\n' | sed -E 's/\.(json|yaml|yml)$//' \
  | sort | uniq -d | wc -l                                                        # 16 孪生

for t in knowledge evidence tool skill research_task; do printf "%s " "$t"; \
  sqlite3 "file:migrations/platform.db?mode=ro" "select count(*) from $t;"; done
# knowledge 46 / evidence 700 / tool 22 / skill 125 / research_task 42
```

### 7.2 PG 侧复现

```bash
cd /media/emo/code/pensting/rip-core
docker start rip-m4-personal-pg      # 停机时先起容器（本次实测：停 7 天，起后可用）
set -a && . ./rip-data/dev/rip-platform-dsn.env && set +a

psql "$RP_PLATFORM_PG_DSN" -At -c "select 'db: '||current_database()::text;"

psql "$RP_PLATFORM_PG_DSN" -At -c "
select 'entity_refs', count(*) from knowledge_entity_refs
union all select 'rel_distinct_keys', count(distinct canonical_key) from knowledge_entity_refs
union all select 'entity_types', count(distinct entity_type) from knowledge_entity_refs
union all select 'relations', count(*) from knowledge_relations
union all select 'reports', count(*) from reports
union all select 'research_tasks', count(*) from research_tasks
union all select 'public_tables', count(*) from information_schema.tables
  where table_schema='public';"

psql "$RP_PLATFORM_PG_DSN" -At -c \
  "select review_status, count(*) from knowledge_relations group by 1 order by 2 desc;"

psql "$RP_PLATFORM_PG_DSN" -At -c "
select entity_type, count(*) from knowledge_entity_refs
 where entity_type<>'evidence' and created_at::date='2026-12-01' group by 1 order by 2 desc;"
psql "$RP_PLATFORM_PG_DSN" -At -c "
select count(*) from knowledge_entity_refs
 where entity_type='evidence' and created_at::date='2026-12-01';"
psql "$RP_PLATFORM_PG_DSN" -At -c "
select relation_type, count(*) from knowledge_relations
 where created_at::date='2026-12-01' group by 1 order by 2 desc;"
```

实测输出（2026-12-09）：

```
db: rip_platform
entity_refs 24752 | rel_distinct_keys 24657 | entity_types 13
relations 21987 | reports 12 | research_tasks 7 | public_tables 48
CANDIDATE 21985 | REJECTED 2          # APPROVED 显式查询 = 0

2026-12-01 切片: malware 748 | detection_strategy 706 | attack_pattern 706 |
course_of_action 268 | threat_actor 187 | security_tool 95 | campaign 57   合计 2767
evidence 21663
USES 18419 | MITIGATED_BY 1477 | DETECTS 706 | USES_TOOL 556 |
SUBTECHNIQUE_OF 479 | REFERENCES 26                                     合计 21663

时间三切片: entity_refs 278 / 44 / 24430 = 24752 ; relations 319 / 5 / 21663 = 21987
knowledge_cards: APPROVED 5 / CANDIDATE 8 / DISCOVERED 6 / REJECTED 1 = 20
```

### 7.3 隔离 PG 测试复跑

```bash
cd /media/emo/code/pensting/rip-core
# 第一步：按 manifest 约定路径生成固定上游包（本地已有同字节副本，无需联网）
python3 scripts/security-intel/build_attack_stix_package.py \
  --source-file rip-data/plugins/installed/knowledge.attack-stix/0.1.2/enterprise-attack.json \
  --commit f59b03ecf828579d5f9e93683ce25b7e2e5fd9d7 --force
# 输出 techniques 706，bundle_sha256 539a843a 开头

# 第二步：全量跑（17 个 target）
scripts/pg-test-isolated.sh
# 期望末行 all isolated PG targets passed，退出码 0
```

### 7.4 证据路径与实现位置

```bash
git log -1 --format='%h %ai %s' -- docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md
git log -1 --format='%h %ai %s' -- PRODUCTION-BLOCKERS.md

test -e crates/intel-db/tests/publication_replay.rs            # 不存在，预期失败
test -e crates/knowledge-orchestrator/tests/publication_replay.rs   # 实际位置

grep -n 'fn cmd_export' crates/plugin-orchestrator/src/bin/rp-graph.rs              # 309
grep -n 'pub fn export_approved_stix_objects' crates/intel-db/src/knowledge_graph.rs # 1487
```

### 7.5 债务项证据工件存在性

```bash
for f in \
  docs/knowledge-governance/GOLDEN-CORPUS-ACCEPTANCE-2026-11-28.md \
  docs/knowledge-governance/CHARACTERIZATION-MATRIX-2026-11-28.json \
  apps/server/selftest_characterization_acceptance.sh \
  apps/server/selftest_qrel_discipline.sh \
  scripts/security-intel/evaluate_retrieval.py \
  docs/operations/OFFSITE-BACKUP-POLICY.md \
  apps/server/selftest_offsite_backup.sh \
  apps/server/selftest_llm_readiness.sh \
  docs/operations/HTTPS-CUTOVER-RUNBOOK.md \
  apps/server/selftest_https_entry.sh \
  docs/phase-pb008/POC-EXECUTION-DRILL-2026-11-28.md \
  apps/server/selftest_poc_execution_drill.sh \
  apps/server/selftest_recovery_drills.sh \
  apps/server/selftest_knowledge_publish.sh \
  crates/knowledge-orchestrator/tests/publication_replay.rs \
  apps/server/selftest_rip3_p6_e2e.sh \
  web/qa/rip3/live.spec.ts web/playwright.rip3.config.ts scripts/pg-test-isolated.sh ; do
  printf '%-72s %s\n' "$f" "$( [ -e "$f" ] && echo OK || echo MISSING )"
done   # 2026-12-09 实测 19/19 全部 OK
```

## 八、本表自检结果

| 检查项 | 方法 | 结果 |
|---|---|---|
| 五列表头存在 | grep 计数 | 7 处（二档、3.1 到 3.5、四档） |
| 断言行总数 | 逐行解析五列行 | 61 行 |
| 每条出处含行号 | 正则匹配冒号加数字 | 61/61 通过 |
| 每条含出处日期 | 正则匹配年月日 | 61/61 通过 |
| 每条含时效判定 | 正则匹配五种判定词 | 61/61 通过 |
| 引用可命中原文 | 抽取全部引用后判存在与行号越界 | 47 条引用，缺失 0，越界 0 |
| 抽样人工比对 | 随机 6 条（种子 7）逐条读回 | 6/6 一致 |
| 债务项工件存在性 | 7.5 节循环 | 19/19 通过，无缺失 |
| PG 侧计数可复算 | 6.3 与 7.2 节 | 全库与切片均命中 |
| 账目自洽 | 四则差额算式 | 实体 322、关系 324，两条路径互为验证 |

## 九、六类必覆盖断言对照

| 类别 | 小节 | 条数 | 抽查锚点 |
|---|---|---|---|
| 一、3.0 的 PARTIAL 定性 | 3.1 | 11 | 状态文件 8 行 DONE，19 至 214 行 PARTIAL |
| 二、三个 INCOMPLETE 硬缺口 | 3.2 | 8 | 三份 evaluator 报告各第 4 行，加整体结论 |
| 三、ATT&CK 投影与图导出 | 3.3 | 8 | 状态文件 137 至 188 行，加两份 P4 报告 |
| 四、Research 到 Report 链路 | 3.4 | 8 | P6 端到端报告 4、975、771 行 |
| 五、生产阻断项状态汇总 | 四 | 13 | 登记表 15 至 26 行逐行，加 1 条汇总 |
| 六、2.0 收口 | 二 | 7 | 交接文档 20 行，M8 就绪 5 行，README 81 与 97 行 |
| 附加、基线计数时效脆弱项 | 3.5 | 6 | 架构成熟度摘要 25 至 27 行，状态文件 72 与 100 行 |

统计口径：全文台账合计 61 条断言行（二档 7、3.1 十一、3.2 八、3.3 八、3.4 八、3.5 六、四档十三）。
每条均带出处行号、出处日期与时效判定。

抽样人工比对的 6 条抽中位置（种子 7，按改前表内行序）：P6 端到端报告 `:550`、
Source Quality 报告 `:4`、状态文件 `:268`、生产阻断项登记表 `:22`、
2.0 交接文档 `:66`、README `:81`。六处读回原文与本表转述一致。

## 十、附录 A｜改前原表逐行原文（逐字节保留）

本附录是 2026-12-09 21:40 版原表的 61 行完整原文，供回溯取证细节之用。
正文各表为上文的精简版，只留判定与最短证据；两版一一对应，附录编号 A-01 至 A-61。
原表中的破折号与超长单元格是本版修订的对象，在此按原貌保留，不代表本版写作风格。

```text
A-01 | RIP 2.0 十阶段全部交付收口，队列 1 到 7 全勾销 | 【2.0收口】 | `docs/HANDOVER-RIP3-CONTINUATION.md:20`（内容无日期；git 2026-11-27 16:58） | 行号命中 + 文件存在性 | 命中，原文「RIP 2.0 十阶段全部交付收口（底账见 HANDOVER-RIP2-CONTINUATION.md，队列 1 到 7 全勾销）」。⚠️ 需复验（出处 12 天前，属交接性断言，无独立产物可回算） |
A-02 | RIP 2.0 Phase 0 到 10 已全部交付收口 | 【2.0收口】 | `docs/M8_READINESS.md:5`（git 2026-11 月批次；出处日期 2026-12-01） | 行号命中 | 命中，原文括注「（RIP 2.0 Phase 0 到 10 已全部交付收口）」。⚠️ 需复验（口径与上一条同源，非独立证据） |
A-03 | Phase 10 收口后队列 1 到 6 项全部完成，剩第 7 项「项目完成自查与收尾」 | 【2.0收口】 | `docs/releases/RELEASE_2026-11-14_PHASE10.md:92`（2026-11-14） | 行号命中 | 命中。⚠️ 需复验（该行只说明「剩第 7 项」，第 7 项是否完成需看同文件 L94「收尾批次」段，属同文档自证，无第三方验收） |
A-04 | 剩余任务队列章节仍存在（即 2.0 队列有独立底账） | 【2.0收口】 | `docs/HANDOVER-RIP2-CONTINUATION.md:66`（`## 三、剩余任务队列（完成即按序执行）`，git 2026-11-15 前后） | 行号命中 | 命中章节标题。⚠️ 需复验（章节存在 ≠ 章节内已全勾销；本表未逐条核该段 7 项） |
A-05 | 2.0 Phase 0 到 Phase 10 逐阶段「完成」登记 | 【2.0收口】 | `docs/README.md:81-91`（Phase 0 到 Phase 10 行，各行带 commit 短哈希）（出处日期 2026-12-01） | 行号命中 | 命中，11 行均写「完成」并附 commit。⚠️ 需复验（commit 短哈希未逐个 `git cat-file` 校验可达） |
A-06 | RIP3 Phase 0 到 Phase 6 逐阶段「完成」登记 | 【2.0收口】 | `docs/README.md:97-103`（RIP3 Phase 0 到 Phase 6 行）（出处日期 2026-12-01） | 行号命中 | 命中。❗**可能过期**：同仓 `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:19/70/98/125/192/214` 对 P1–P6 一律标 `PARTIAL`，README 的「完成」与状态文件的「PARTIAL」是两套口径，属**同仓自相矛盾**，须以状态文件为准并在对外材料中改口径 |
A-07 | （档位更正说明）RIP3 Phase 7「完成并推送，2026-11-23，commit `0229bf01`，CI #180 success」、Phase 8「完成并推送，100k 文档 / 1M Chunk，commit `0229bf01`」 | 【3.0待收口】（原表误置于 2.0 档，实为 RIP3 阶段进度） | `docs/HANDOVER-RIP3-CONTINUATION.md:34`、`:35`（出处日期 2026-12-01）| 行号命中 | 两行均命中原文，日期 2026-11-23 明确写在行内。⚠️ 需复验（CI 运行号 #180 与 100k/1M 规模数无本地可复算基线；且与状态文件 P1–P6 全 PARTIAL 的定性并存，须说明「阶段批次交付完成 ≠ 阶段验收完成」） |
A-08 | P0 基线/架构成熟度收敛 = DONE | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:8`（Date 2026-12-01，git 2026-12-02 09:13） | 行号命中 | 命中 `Status: DONE`。⚠️ 需复验（7 天前；P0 的「DONE」依赖的 crates/manifests 计数见 3.4 节，已过期） |
A-09 | P1 Research Engine = PARTIAL | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:19`（出处日期 2026-12-01）| 行号命中 | 命中 `Status: PARTIAL`。⚠️ 需复验 |
A-10 | P1 已实现：Evidence Extraction 读真实 Evidence 行、缺失存储返回执行失败而非伪造 | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:27-28`（出处日期 2026-12-01）| 行号命中 + 代码复核 | 命中原文「Missing Evidence and unavailable storage now return execution failures instead of fabricated values」。代码侧 `crates/research-engine/src/capabilities/` 存在同类分支。仍成立（断言与代码方向一致） |
A-11 | P1 Targeted Research Engine tests 17/17 | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:30`（出处日期 2026-12-01）| 行号命中 | 命中。⚠️ 需复验（未在本轮重跑该 17 例，测试文件未点名） |
A-12 | P2 Tool ecosystem = PARTIAL | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:70`（出处日期 2026-12-01）| 行号命中 | 命中 `Status: PARTIAL`。⚠️ 需复验 |
A-13 | P3 Knowledge expansion = PARTIAL | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:98`（出处日期 2026-12-01）| 行号命中 | 命中 `Status: PARTIAL`。⚠️ 需复验 |
A-14 | P4 Knowledge graph and skill integration = PARTIAL | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:125`（出处日期 2026-12-01）| 行号命中 | 命中 `Status: PARTIAL`。⚠️ 需复验 |
A-15 | P5 Retrieval quality = PARTIAL | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:192`（出处日期 2026-12-01）| 行号命中 | 命中 `Status: PARTIAL`。⚠️ 需复验 |
A-16 | P6 Web and production = PARTIAL | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:214`（出处日期 2026-12-01）| 行号命中 | 命中 `Status: PARTIAL`。⚠️ 需复验 |
A-17 | P6 回归数字：Python server unittest 58/58、Rust Workspace 1525 passed / 0 failed / 6 ignored | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:236`、`:239`（出处日期 2026-12-01）| 行号命中 | 命中两处数字。⚠️ 需复验（本轮未重跑全量 cargo test，无法确认 1525 仍为当前基线） |
A-18 | P5 实测指标：MRR 0.9286 / nDCG@10 0.9287 / Recall@5 0.8017 / Recall@10 1.0，且 `human_ground_truth_claim=false` | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:204-205`（出处日期 2026-12-01）| 行号命中 | 命中原文并确认带「AI-assisted」限定。仍成立（数字仍是 AI 辅助轨，断言本身已自我设限，不构成人工 GT） |
A-19 | Evaluator 的 **Accuracy** 维度 = INCOMPLETE，缺独立 claim 级 ground truth | 【3.0待收口】 | `docs/rip3/final-acceptance/EVALUATOR-ACCURACY-REPORT.md:4`（Date 2026-12-01） | 行号命中 + 代码复核 | 命中 `Status: **INCOMPLETE — independent ground truth/adjudication is not yet available as a complete input**`。代码侧 `crates/research-engine/src/capabilities/evaluator.rs:401-402`：`unassessed` 非空即返回 `EvaluatorVerdict::Incomplete`，:213 注释「非空时 verdict 必为 INCOMPLETE」。仍成立 |
A-20 | Evaluator 的 **Source Quality** 维度 = INCOMPLETE，聚合与标定阈值未完成 | 【3.0待收口】 | `docs/rip3/final-acceptance/EVALUATOR-SOURCE-QUALITY-REPORT.md:4`（出处日期 2026-12-01）| 行号命中 | 命中 `Status: **INCOMPLETE — source assessment dimensions exist, but the evaluator aggregation and calibrated thresholds are not complete**`。⚠️ 需复验（无本轮重算证据） |
A-21 | **Reproducibility**：capture / persistence / replay-recording 已闭环，但 replay **执行**未实现、不主张 | 【3.0待收口】 | `docs/rip3/final-acceptance/EVALUATOR-REPRODUCIBILITY-REPORT.md:10`（同文件 L374-376 复述）（出处日期 2026-12-01） | 行号命中 | 命中 `Status: **CAPTURE / PERSISTENCE / REPLAY-RECORDING CLOSED. REPLAY EXECUTION IS STILL OPERATOR-DRIVEN AND IS NOT CLAIMED.**`。⚠️ 需复验，且**引用路径已失效**：该报告 L27/L51/L156/L164/L260 引用的 `crates/intel-db/src/run_manifest.rs`、`crates/intel-db/src/bin/rp-manifest.rs`、`crates/intel-db/tests/run_manifest.rs`、`crates/intel-db/src/run_pins.rs` 当前均不在 `crates/intel-db/` 下（`run_manifest.rs` 实测已迁移到 `crates/knowledge-orchestrator/src/run_manifest.rs`），按原文路径 grep 会落空 |
A-22 | 三个缺口汇总：Accuracy / Source Quality / Full Reproducibility 均缺，当前 evaluator 不得称为三维完备 | 【3.0待收口】 | `docs/rip3/EVALUATOR-QUALITY-GAP-REPORT-2026-12-01.md:4`、`:19-23`、`:61`、`:93`（git 2026-12-02 10:24） | 行号命中 | 命中 `Status: INCOMPLETE`；`:61` 原文「The current evaluator must not be described as Accuracy-, Source Quality- or Reproducibility-complete」。⚠️ 需复验 |
A-23 | 整体结论：NOT PRODUCTION READY，P2/P3/P4/Evaluator/P6 remain partially complete | 【3.0待收口】 | `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:4`（Date 2026-12-01，git 2026-12-02 09:13） | 行号命中 | 命中 `Overall status: **NOT PRODUCTION READY — P2/P3/P4/Evaluator/P6 remain partially complete**`。⚠️ 需复验（7 天前，是当前对外最重要的一条否定性结论，应随每次对外材料重新确认） |
A-24 | 6 条 release blocker 逐条在册（P2 工具生态 / P3 源权利 / P4 图互操作 / Evaluator / P6 全生命周期 / 最终发布） | 【3.0待收口】 | `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:58`、`:59`、`:60`、`:61`、`:62`、`:63`（出处日期 2026-12-01）| 行号命中 | 6 行全部命中（`:58` P2、`:59` P3、`:60` P4、`:61` Evaluator、`:62` P6、`:63` Final release）。仍成立（在册未撤） |
A-25 | 该版验证数字：workspace cargo test 1562 passed / 0 failed / 6 ignored；clippy 干净；fmt 干净 | 【3.0待收口】 | `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:118-121`（出处日期 2026-12-01）| 行号命中 | 命中 `1562 passed / 0 failed / 6 ignored`。⚠️ 需复验，且与同仓状态文件 `:239` 的 **1525** 不一致（**同仓两处基线数字互斥**：状态文件 1525，最终验收报告 1562），引用时须说明取自哪份 |
A-26 | 存在一份旧版最终验收报告，结论为 **NOT FINAL / NOT PRODUCTION READY** | 【3.0待收口】 | `docs/rip3/RIP3-FINAL-ACCEPTANCE-REPORT-2026-12-01.md:3`（git 同 2026-12-02） | 行号命中 | 命中 `Status: **NOT FINAL / NOT PRODUCTION READY**`。❗**可能过期 / 文档漂移**：该文件与 `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md` 并存且结论措辞不同，须以 `final-acceptance/` 下那份为准，旧版应标废弃 |
A-27 | ATT&CK v20.1 对账完成：706 active 目录条目（227 base + 479 sub），raw attack-pattern 867，149 revoked / 12 deprecated | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:137-139`，详情指向 `docs/rip3/P4-ATTACK-COUNT-RECONCILIATION-2026-12-01.md` | 行号命中 + **sha256 实测** | ✅ **已复验**：本地 `enterprise-attack.json` 实测 sha256 = `539a843a7b53ed9749740b2123dddae3726b1a4831841c32aca740b011b910b5`、**55,277,605 字节**，与 `docs/rip3/P4-ATTACK-COUNT-RECONCILIATION-2026-12-01.md:36-40` 记录的 pinned 上游值逐字节一致；包构建脚本解析出 **techniques 706**，与「706 active 目录条目」吻合 |
A-28 | 隔离投影产出 2,767 typed 非 Evidence 实体、21,663 candidate 关系、21,663 条 Evidence 链接；0 approved 关系；重复投影幂等 | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:163-168`；同数字见 `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:13-15`（出处日期 2026-12-01）| 行号命中 + **PG 现场复算（按投影当天切片）** | ✅ **已复验，数字逐项精确命中**。PG 实库按 `created_at::date='2026-12-01'` 切片后：非 Evidence 实体 **2,767**（malware 748 / detection_strategy 706 / attack_pattern 706 / course_of_action 268 / threat_actor 187 / security_tool 95 / campaign 57，七项与文档拆分逐类一致）；evidence 实体 **21,663**；关系 **21,663**（USES 18,419 / MITIGATED_BY 1,477 / DETECTS 706 / USES_TOOL 556 / SUBTECHNIQUE_OF 479 / REFERENCES 26，与 `P4-STIX-INTEROPERABILITY-REPORT.md:35-41` 六类逐类一致）。<br>🔒 **代码级背书**：`crates/plugin-orchestrator/tests/stix_toolrun.rs:406` 有硬断言 `assert_eq!(first["mapped_entities"], 2767)`、`:413` `assert_eq!(first_relation_total, 21_663)`、`:409` `inactive_endpoint_relationships_skipped == 159`。本轮补生成 pinned 包（sha256 `539a843a…b910b5`）后该 target 实跑 **ok（6 passed）**，等于代码自己也确认了 2,767 / 21,663 / 159 三个数。⚠️ **口径警告（易误判）**：全库当前是 entities 24,752 / relations 21,987，差额分别来自 2026-11-27（REFERENCES 173、USES_TOOL 146 等）与 2026-11-29 两次前序导入，**不是**「文档数字过期一个数量级」。引用时必须写明「2026-12-01 单次投影切片」，否则会得出错误结论 |
A-29 | **P4 仍未完成项**：通用 STIX Bundle → RIP typed graph 投影、CWE/CAPEC/Nuclei/PoC/Sigma/Atomic 更广映射、approved RIP graph export、API/浏览器治理流程 | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:183-188`（出处日期 2026-12-01）| 行号命中 + 代码复核 | 行号命中原文「P4 remains PARTIAL until general STIX Bundle → RIP typed graph projection, broader CWE/CAPEC/... , approved RIP graph export and API/browser governance workflows are complete」。❗**可能过期（与代码/测试冲突）**：`crates/plugin-orchestrator/src/bin/rp-graph.rs:309` `fn cmd_export` + `crates/intel-db/src/knowledge_graph.rs:1487` `pub fn export_approved_stix_objects(...)` 已实现 approved 图导出，`crates/plugin-orchestrator/tests/stix_export.rs` 有 4 个测试（8 处 `fn`）。准确现状应表述为「**导出能力已实现，但生产库 0 APPROVED 关系，故实际导出 objects:0**」，而非「未实现」 |
A-30 | Full Skill/Workflow/Evidence graph population 仍不完整 | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:178`（出处日期 2026-12-01）| 行号命中 | 命中「for the pinned v20.1 package. Full Skill/Workflow/Evidence graph population」。⚠️ 需复验（同文件 `docs/rip3/final-acceptance/P6-API-E2E-REPORT.md:771` 亦称 0 approved `USES_TOOL` 边，仅 146 candidate，与该断言方向一致） |
A-31 | P4 STIX 互操作 = PARTIAL：格式 Import/Export 与 pinned ATT&CK typed 投影已验证；通用 typed graph import 与 approved graph export 仍缺 | 【3.0待收口】 | `docs/rip3/final-acceptance/P4-STIX-INTEROPERABILITY-REPORT.md:4`（同文件 `:56` 复述）（出处日期 2026-12-01） | 行号命中 | 命中 `Status: **PARTIAL — ...generic typed graph import and approved graph export remain**`。❗**可能过期**：与上面代码复核结论同向冲突（export 已实现），该行应更新为「导出通道已具备、待批准数据」 |
A-32 | P4 关系映射 = PARTIAL：pinned ATT&CK 元数据图已投影进**生产**图库并记录权利决定，candidate→approved 经审计 CLI 可达；跨源映射、approved 态 STIX 导出、浏览器评审面仍缺 | 【3.0待收口】 | `docs/rip3/final-acceptance/P4-RELATION-MAPPING-REPORT.md:4`（出处日期 2026-12-01）| 行号命中 | 命中。❗**可能过期**：同行「approved-state STIX export … remain」与 `rp-graph.rs:309` 实现冲突；「browser review surface」需 `apps/server/rp_server.py:5789/:8878` 与 `apps/server/test_graph_api.py:368` 一并复核（该路由已注册），故浏览器/API 面亦非完全缺失 |
A-33 | approved 图导出实测：CLI `rp-graph export --source knowledge.attack-stix` → objects 3、类型 {attack-pattern:1, relationship:1, x-mitre-detection-strategy:1}；API `GET /api/graph/export` 200 且两次调用 `semantic_sha256`/`bundle_id` 相同、`bundle_sha256` 不同；`limit=99999` → 400 `bad_limit` | 【3.0待收口】 | `docs/rip3/final-acceptance/P6-API-E2E-REPORT.md:550-561`（出处日期 2026-12-01）| 行号命中 + 代码复核 | 命中表格与命令块；路由实现见 `apps/server/rp_server.py:5789`（handler 注释）与 `:8878`（`API_ROUTES` 注册），`apps/server/test_graph_api.py:368` 断言该路由在册。仍成立（这是「能力可跑」的证据，样本为隔离克隆库） |
A-34 | 生产库仍为 **0 APPROVED 关系**（CANDIDATE 21985 / REJECTED 2），导出返回 objects:0 且带显式说明而非空 Bundle | 【3.0待收口】 | `docs/rip3/final-acceptance/P6-API-E2E-REPORT.md:163`、`:564`（出处日期 2026-12-01）| 行号命中 + **PG 现场复算** | ✅ **已复验，四项全部命中**：`select review_status,count(*) from knowledge_relations group by 1` → CANDIDATE **21,985** / REJECTED **2**，APPROVED **0**（显式 `where review_status='APPROVED'` 亦返回 0）；关系总数 **21,987** = 21,985 + 2，自洽。与 `:771`「0 approved USES_TOOL 边」结论一致。<br>⚠️ **范围限定（防误读）**：「0 APPROVED」只适用于**关系与实体**层。同一库 `knowledge_cards` 实测 20 张，其中 **APPROVED 5 张 / CANDIDATE 8 / DISCOVERED 6 / REJECTED 1**（均创建于 2026-11-29）。因此对外不可表述为「知识库无任何批准内容」；准确说法是「APPROVED 关系为 0，但已有 5 张 APPROVED 知识卡」 |
A-35 | **task→report research execution 未验收** | 【3.0待收口】 | `docs/rip3/final-acceptance/P6-API-E2E-REPORT.md:4`（Status 行末「task→report research execution, skill tool-chain invocation, and provider retry remain」）；同结论 `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:268-275`（出处日期 2026-12-01）| 行号命中 | 命中两处。仍成立（在册未撤，且 `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:62` 仍列于「Still open」） |
A-36 | P6 汇总：Research plan 创建/读取、verification-plan 执行派发、human-gated workflow 执行与 trace、ToolRun 创建/状态/取消 + caller 归属、Evidence payload 读取、图读与评审写面、feedback/card 评审闭环、Skill 目录、Skill→tool 依赖图、approved 图 STIX 2.1 导出 —— 均在隔离数据上验证 | 【3.0待收口】 | `docs/rip3/final-acceptance/P6-API-E2E-REPORT.md:4`（长 Status 行）；分面表 `:975-982`（出处日期 2026-12-01）| 行号命中 | 命中。仍成立（每条均有对应路由：`:5663/:5700/:5714/:5749` 为 reports/report-tasks，`:5789` 为 graph export） |
A-37 | P6 仍开放：拦住真正 running 的 **ToolRun**、task→report 执行、skill **invocation**（仅目录）、失败 provider 重试、publication（`review_status` 无 PUBLISHED 属设计，非缺口） | 【3.0待收口】 | `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:62`（出处日期 2026-12-01）| 行号命中 | 命中「Still open: interrupting a genuinely *running* **ToolRun** … task→report research execution, skill *invocation* … retry of a failed provider call」。仍成立 |
A-38 | P6 未验收的 5 个场景：research task execution、Evidence/graph mutation、broader Skill invocation、STIX graph flows、interrupted-process recovery | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:268-275`（出处日期 2026-12-01）| 行号命中 | 命中「This is still not full workflow acceptance. Research task execution, Evidence/graph mutation, broader Skill invocation, STIX graph flows and interrupted-process recovery still need dedicated isolated end-to-end scenarios」。⚠️ 需复验；与上一条 FINAL-ACCEPTANCE `:62` 的开放项清单**不完全同集**（此处多「interrupted-process recovery」「Evidence/graph mutation」，少「provider retry」），对外引用须择一并说明来源 |
A-39 | P6 浏览器 E2E = PARTIAL：ToolRun UI/API、plan 创建、human-gated workflow/trace 已覆盖，其余业务场景仍开放 | 【3.0待收口】 | `docs/rip3/final-acceptance/P6-BROWSER-E2E-REPORT.md:4`（出处日期 2026-12-01）| 行号命中 | 命中 `Status: **PARTIAL — ...remaining business scenarios are still open**`。仍成立 |
A-40 | P6 ToolRun UI = 「ACCEPTED FOR THE RESTRICTED T0 LOCAL TOOL SLICE」（限定范围验收，非全量） | 【3.0待收口】 | `docs/rip3/final-acceptance/P6-TOOLRUN-UI-REPORT.md:4`（出处日期 2026-12-01）| 行号命中 | 命中原文（全大写限定语）。仍成立（该验收刻意限定 T0/本地切片） |
A-41 | Research 面覆盖：plan create → read → execute dispatch（accepted-not-completed）→ status → pause/resume/cancel → **report read-back** 全链路已在隔离数据跑通；缺口在执行语义而非读取面 | 【3.0待收口】 | `docs/rip3/final-acceptance/P6-API-E2E-REPORT.md:975`（出处日期 2026-12-01）| 行号命中 | 命中原文括注「（the execute hop is accepted-not-completed; the reco…）」。⚠️ 需复验（本轮未重跑该 E2E 脚本 `apps/server/selftest_rip3_p6_e2e.sh`） |
A-42 | 报告台账：12 reports / 7 tasks 已存库但此前无读取面，现已有 `GET /api/research/reports[\/<id>]`、`/api/research/report-tasks` | 【3.0待收口】 | `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md:62`；路由 `apps/server/rp_server.py:5663`、`:5700`、`:5749`（出处日期 2026-12-01）| 行号命中 + 代码复核 + **PG 现场复算** | ✅ 路由命中；✅ **行数已复验**：`reports` **12** 行、`research_tasks` **7** 行、`research_task_reports` **7** 行，与文档一致。（注：`reports`/`research_tasks` 表无 `status` 列，按状态拆分不可查） |
A-43 | Rust crates 25 个 | 【3.0待收口】 | `docs/architecture-3.0/00-executive-summary.md:25`（Date 2026-12-01，Worktree: clean） | 现场复算 | ❗**可能过期**：`cargo metadata --no-deps --offline` 实测 **32** 个包（agent-engine…wsw-runtime），`crates/` 下 **31** 个目录，基线 commit `d402c764` 下 25 目录。当前 **32 ≠ 文档 25** |
A-44 | SQLite migration 文件 33 个 | 【3.0待收口】 | `docs/architecture-3.0/00-executive-summary.md:26`（出处日期 2026-12-01）| 现场复算 | ❗**可能过期**：`ls migrations/*.sql` 实测 **36** 个 |
A-45 | Tool manifests 31 JSON + 22 YAML（共 53） | 【3.0待收口】 | `docs/architecture-3.0/00-executive-summary.md:27`（出处日期 2026-12-01）| 现场复算 | ❗**可能过期**：`manifests/tools/` 实测 **62 个文件**（45 `.json` + 17 `.yaml`），去重后 **46 个唯一 id**，其中 **16 个 id 同时存在 json+yaml 孪生**（rip.doc.parse、rip.kb.eri、rip.kb.evaluate、rip.kb.inventory、rip.kb.keyword_search、rip.kb.rtis、rip.knowledge.catalog.extract、rip.knowledge.document.fetch、rip.knowledge.source.sync、rip.ops.etl_status、rip.ops.worker-runtime、rip.security.extension.audit、rip.security.nuclei、rip.security.zap、rip.text.embed、rip.wsw.browser）。基线 `d402c764` 下为 53 个文件 → 文档数字是基线值，非当前值 |
A-46 | Native Tool Registry 存在 **56 个** native JSON/YAML manifests | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:72`（出处日期 2026-12-01）| 现场复算 | ❗**可能过期 / 口径不可复现**：无论按文件数（62）还是按唯一 id（46）都不等于 56；按「31 JSON + 22 YAML = 53」也不等。该数字无法用任一合理口径复算出来，**属来源不明数字，建议在对外材料中删除或替换为「46 个唯一能力 id / 62 个 manifest 文件」并标注复核命令** |
A-47 | 只读复算：Knowledge 46 / Evidence 700 / **Tool 20** / Skill 125 / Research Task 42 | 【3.0待收口】 | `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:100-102`（出处日期 2026-12-01）| 只读库计数 | 部分不符：`knowledge`=46 ✅、`evidence`=700 ✅、`skill`=125 ✅、`research_task`=42 ✅，但 **`tool` 实测 22**（文档 20）。❗**可能过期**（Tool 计数漂移 +2，其余 4 项仍精确一致，说明该行是逐项真算过的，只有 Tool 未同步） |
A-48 | 架构审计判定：Research Engine 七能力为 Partial, not Done，P1 将保留契约、替换行为，并在无真实内容时显式失败而非编造证据 | 【3.0待收口】 | `docs/architecture-3.0/07-research-engine-audit.md:13-14`（出处日期 2026-12-01）| 行号命中 | 命中原文。仍成立（与 `evaluator.rs` 的 Incomplete 强判一致） |
A-49 | PB-001 Parser「真实多格式解析验收不完整」→ 2026-11-28 已关闭：41 份真实文档（8 格式）在隔离 rip-pg17 上 41/41 通过，重解析幂等，CAS 去重 44 文档/40 独立 sha，修 3 个解析缺陷 | 【已知债务】 | `PRODUCTION-BLOCKERS.md:15`（出处日期 2026-11-28）| 行号命中 + 文件存在性 | 命中该行全文。证据文件 `docs/knowledge-governance/GOLDEN-CORPUS-ACCEPTANCE-2026-11-28.md` **实测存在**。⚠️ 需复验（11 天前，数字未重算） |
A-50 | PB-002 Parser/IR 大语料验收 → 自动化已实现，语料扩充转 post-launch | 【已知债务】 | `PRODUCTION-BLOCKERS.md:16`（出处日期 2026-11-28）| 行号命中 | 命中（state 「P2/Post-launch」）。仍成立（明确非上线阻塞） |
A-51 | PB-003 知识质量 重复/相关/独立 → 已关闭：`selftest_characterization_acceptance.sh` 9/9，12 卡（3 exact / 1 near / 4 distinct），阈值 0.85 实测 pair cosine 0.8825，零自动合并 | 【已知债务】 | `PRODUCTION-BLOCKERS.md:17`（出处日期 2026-11-28）| 行号命中 + 文件存在性 | 命中；脚本 `apps/server/selftest_characterization_acceptance.sh` 与矩阵 `docs/knowledge-governance/CHARACTERIZATION-MATRIX-2026-11-28.json` **均存在**。⚠️ 需复验（未重跑 9/9） |
A-52 | PB-004 检索人审 Ground Truth → 已关闭：`evaluate_retrieval.py --label-mode` 双轨强制（AI 行不得进 human-GT 轨，exit 3）+ `selftest_qrel_discipline.sh` 9/9；v3 的 301 条 AI 行只在 ai-assisted 轨出 mrr 0.9286 | 【已知债务】 | `PRODUCTION-BLOCKERS.md:18`（出处日期 2026-11-28）| 行号命中 + 文件存在性 | 命中；`scripts/security-intel/evaluate_retrieval.py` 与 `apps/server/selftest_qrel_discipline.sh` **均存在**，且 mrr 0.9286 与状态文件 `:204` 一致。⚠️ 需复验 |
A-53 | PB-005 PG 异地备份策略 → 已形式化：RPO/RTO 按存储分级、日链、保留、季度演练 + `selftest_offsite_backup.sh` 9/9，生产指纹不变 | 【已知债务】 | `PRODUCTION-BLOCKERS.md:19`（出处日期 2026-11-28）| 行号命中 + 文件存在性 | 命中；`docs/operations/OFFSITE-BACKUP-POLICY.md` 与脚本 **均存在**。仍成立（但 owner/state 写明「定时挂接随部署」，即定时任务尚未挂） |
A-54 | PB-006 外部 AI Provider E2E → 已关闭：`selftest_llm_readiness.sh` 10/10 + DeepSeek 实调 SUCCEEDED（`arn-d7cb6d59cfddf0765d01fd03`，引用 kb:12499/kb:16/kb:17，零编造、零工具调用） | 【已知债务】 | `PRODUCTION-BLOCKERS.md:20`（出处日期 2026-11-28）| 行号命中 + 文件存在性 | 命中；脚本存在。⚠️ **未能复验**：run id 与「零编造事实」需活体 Provider 与运行库，本轮无凭据/无 PG，查证范围限文件存在性与文档原文 |
A-55 | PB-007 公网 HTTPS 切换 → 工件已就绪（`containerfiles/https-cutover/` Caddyfile + nginx 样例、runbook、探测加固、`selftest_https_entry.sh` 10/10 于一次性库克隆），**实际切换取决于域名决策** | 【已知债务】 | `PRODUCTION-BLOCKERS.md:21`（出处日期 2026-11-28）| 行号命中 + 文件存在性 | 命中；`docs/operations/HTTPS-CUTOVER-RUNBOOK.md` 与脚本 **均存在**。仍成立（明确标 Optional、未切换） |
A-56 | PB-008 POC/Nuclei 独立执行 → 已关闭**于非破坏性范围**：自持容器靶（loopback、一次性）`selftest_poc_execution_drill.sh` 7/7（nuclei v3.11.1、限速、无 OAST；vuln hit=1 / clean hit=0），模板回填 RTIS KB id 900065 verified=1 | 【已知债务】 | `PRODUCTION-BLOCKERS.md:22`（出处日期 2026-11-28）| 行号命中 + 文件存在性 | 命中；`docs/phase-pb008/POC-EXECUTION-DRILL-2026-11-28.md` 与脚本 **均存在**。⚠️ 需复验，且该行自注「Destructive POC execution remains out of scope for this register line」——引用时不得表述为「POC/Nuclei 已全量验收」 |
A-57 | PB-009 真实进程/PG 中断演练 → 已关闭：`selftest_recovery_drills.sh` 18/18（A 解析中 SIGKILL→健康存活→replay APPROVED；B 摄取中容器重启→条件重放补洞→CAS 零重复；C 解析超时护栏；D 全量重放幂等） | 【已知债务】 | `PRODUCTION-BLOCKERS.md:23`（出处日期 2026-11-28）| 行号命中 + 文件存在性 | 命中；脚本存在。⚠️ 需复验（未重跑 18/18） |
A-58 | PB-010 事实候选批准与索引刷新 → 已关闭：`crates/knowledge-orchestrator/tests/publication_replay.rs`（2 个 live-PG 测试）+ `selftest_knowledge_publish.sh` 18/18，证明 bm25 索引随行更新、无需单独 rebuild | 【已知债务】 | `PRODUCTION-BLOCKERS.md:24`（出处日期 2026-11-28）| 现场复算 + 文件存在性 | ✅**路径已订正**（2026-12-10）：原引 `crates/intel-db/tests/publication_replay.rs` 在该 crate 拆分后不存在，实测已迁到 **`crates/knowledge-orchestrator/tests/publication_replay.rs`**（`crates/intel-db/tests/` 现只有 batch_review_apply / document_domain / donor_governance / knowledge_governance / phase7_maintenance / reports_pg / skill_entity_mapping / unified_knowledge_relations 八个文件）。能力证据仍在，出处已按迁移后路径改写；`apps/server/selftest_knowledge_publish.sh` 存在。⚠️ 18/18 本轮未重跑
A-59 | PB-011 Worktree「28 modified + 9 untracked 未与 P0 基线隔离」→ 「Baseline preserved」，state 「Unassigned/Open」 | 【已知债务】 | `PRODUCTION-BLOCKERS.md:25`（出处日期 2026-11-28）| 现场复算 | ✅**已订正**（2026-12-10）：PB-011 的「28 modified + 9 untracked」已从登记表删除，改记为「条目数是并发会话下的时点观察，不作判据」。原实测项数在该描述下仍不符，且复核期间两次读数不同（首次 5 项：4 `D` + 1 `M`；约 40 秒后 8 项：1 `M` Cargo.toml + 1 `M` .nuclei-index.json + 4 `D`（sources-snapshot 的 -shm/-wal）+ 2 `??`），原因是同一工作树有并发会话在写。state 仍为 Open：隔离要求本身未撤销，只是不再用条目数表达
A-60 | PB-012 MCP 知识发布 → 已关闭：人审/服务审批留在 `rp-kc review/score`，MCP 面对 approve 直接拒绝（"MCP never approves"）；live replay `selftest_knowledge_publish.sh` 18/18（真实 rp-mcp stdio、隔离 PG、caller 经 rp-admin key-gen）；并发首迁移竞态用 `intel-db::run_migrations` 咨询锁修复 | 【已知债务】 | `PRODUCTION-BLOCKERS.md:26`（出处日期 2026-11-28）| 行号命中 + 文件存在性 | 命中；脚本存在。⚠️ 需复验（未重跑 18/18；「MCP never approves」可用 `grep -r "MCP never approves"` 在代码侧二次确认，本轮未做） |
A-61 | 12 条债务中：Closed 9（PB-001/003/004/006/008/009/010/012 及 PB-002 的自动化部分）、Post-launch/Optional 4（PB-002/005/007 + PB-006 的 Optional 标注）、**Open 1（PB-011）** | 【已知债务】 | 汇总自 `PRODUCTION-BLOCKERS.md:15-26` 的 Owner/state 列（出处日期 2026-11-28）| 行号命中 + 汇总 | 汇总与逐行 state 一致：`P1 …/Closed` 共 8 行（001/003/004/008/009/010/012，另 003 归 Batch 2）、`P2/Post-launch` 002、`P2/Post-launch（策略与链路就绪…）` 005、`P2/Optional` 007、`P2/Optional → Closed` 006、`Unassigned/Open` **仅 PB-011**。⚠️ 需复验：PB-011 是唯一未关闭项，且其描述数字已失真 |
```

---

*本表的每条结论都可以用出处行号回到原文；原文与本表冲突时以原文为准并更新本表。*
*本表不新增任何验收结论，只记录已有结论是否还站得住。*
