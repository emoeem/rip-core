# RIP 交付文档第二轮交叉一致性复核

| 状态 | 日期 | 适用版本 | 相关 |
| --- | --- | --- | --- |
| 复核完成，19 条逐条落地判定 + 2 份新文档判据实跑 | 2026-12-09（22:40 起跑，23:05 定稿） | HEAD `46d81c33`，工作树 `main` | `docs/RIP-DOC-IA-SPEC.md`、`docs/RIP-DOC-CONSISTENCY-REVIEW.md` |

## 一、这是什么，不做什么

这是什么：补 `docs/RIP-DOC-CONSISTENCY-REVIEW.md`（下称第一轮）第六章明文留白的第二轮。第一轮只核了当时已落盘的两份，并写明「`docs/RIP-MODULARIZATION.md` 尚未产出，下一轮补检」。本文把两份新文档（MODULARIZATION 708 行、CORE-EXTRACTION 656 行）接进来做同一套交叉核对，同时把第一轮交出的 19 条待修清单逐条复核是否真的落地。

不做什么：不修改任何其他文件，不重新设计三档切分，不替业务方裁决口径冲突。本文只给证据与判定，改法写进第五节待修清单，交回对应负责人。

### 1.1 本轮基线指纹

开工时（22:40）与定稿前（23:00、23:05）各测一次，三次完全相同，可据此核验 NO-TOUCH 成立。

| 文件 | sha256 前 8 位 | 行数 |
| --- | --- | --- |
| `docs/RIP-OVERVIEW.md` | `1beac623` | 347 |
| `docs/RIP-STATUS-LEDGER.md` | `e5ecf744` | 564 |
| `docs/RIP-CORE-EXTRACTION.md` | `3600e609` | 656 |
| `docs/RIP-MODULARIZATION.md` | `07a56d04` | 708 |
| `docs/RIP-DOC-IA-SPEC.md` | `4165e9e1` | 432 |
| `docs/RIP-DOC-CONSISTENCY-REVIEW.md` | `1981f2f4` | 302 |
| `PRODUCTION-BLOCKERS.md` | `a4cf233e` | 33 |
| `docs/RIP-CITATION-AUDIT.md` | `ca5fad3b` | 280 |
| `docs/citation-audit/check.py` | `66707d4f` | 553 |

### 1.2 术语与代号

本文用到以下内部代号，首次出现即在此处外部化解释，后文直接用。

| 代号 | 一句话解释 |
| --- | --- |
| RTIS（红队知识库子系统，本地 POC 与知识卡检索） | 仓库 `integrations/rtis/` 下的知识侧组件 |
| ERI（外部资源接入层，`rp-eri-parity` 对应的运行时） | 与 `rp-mcp-parity` 同族的对外接口包 |
| WSW（Web 安全工坊，浏览器扫描工作台） | `wsw-` 前缀五个 crate 的业务来源 |
| PB-（生产阻断项，编号前缀，`PRODUCTION-BLOCKERS.md` 登记） | 一条一条登记的发布阻断条目 |
| 落盘（写入磁盘并成为可引用文件） | 本文用它区分「口头结论」与「已成文件」 |
| 回填（把结论写回上游台账或知识库） | 与「只读复算」相对 |
| 收口（把一组结论确认到可交接状态） | 台账里分「已收口 / 待收口 / 已知债务」三档 |
| 对账（把同一数字在多个来源间逐项比对） | 本文第一节做的就是这件事 |
| 门禁（可执行的自动检查，退出码即结论） | 如 `scripts/verify_gates.py` |
| 批次代号（如 `P1 Batch 2`、`f3`，标识一次交付波次） | 台账里用它指代历史批次 |
| ToolRun / Evidence / Artifact / Trace（运行时四类实体） | 工具执行记录及其挂载的证据、产物、链路 |
| Context Broker（上下文代理，内核档 crate） | 承担上下文拼装与检索调度 |

## 二、数字交叉核对

四份正文（OVERVIEW / LEDGER / CORE-EXTRACTION / MODULARIZATION）加 `PRODUCTION-BLOCKERS.md` 共有的数字逐项并排。判定分四类：一致、冲突、只有一方给出、单文档自洽性错误。

### 2.1 一致项（12 项，全部现场复算通过）

| 数字 | 文档位置 | 实测命令与值 |
| --- | --- | --- |
| workspace member 32 | `docs/RIP-OVERVIEW.md:77`、`:208`、`docs/RIP-CORE-EXTRACTION.md:655` | `cargo metadata --offline --no-deps` 数 workspace_members 得 32 |
| crates 目录 31 | `docs/RIP-OVERVIEW.md:209`、`docs/RIP-CORE-EXTRACTION.md:655` | `ls crates \| wc -l` 得 31 |
| 三档分布 24/5/3 | `docs/RIP-MODULARIZATION.md:16-18`、`:149` | `scripts/arch_three_way_check.py` 输出 `kernel=24 domain=5 app=3` |
| 三档表 32 行 | `docs/RIP-MODULARIZATION.md:57` 起 2.2 节表 | 正则数表行得 32，与 `scripts/three_way_baseline.json` 的 `tiers` 长度 32 相同 |
| rs 476 文件 / 227421 行 | `docs/RIP-OVERVIEW.md:210` | `find crates -name '*.rs'` 得 476，累加行数 227421 |
| rs 337 文件 / 166090 行 | `docs/RIP-OVERVIEW.md:211`、`:120` | `find crates/*/src -name '*.rs'` 得 337，累加行数 166090 |
| 主库迁移 36 | `docs/RIP-OVERVIEW.md:213` | `find migrations -maxdepth 1 -name '*.sql'` 得 36 |
| PG 迁移 25 | `docs/RIP-OVERVIEW.md:214`、`docs/RIP-STATUS-LEDGER.md:317` | `find migrations_pg -maxdepth 1 -name '*.sql'` 得 25 |
| 工具 62 文件 / 46 唯一 id | `docs/RIP-OVERVIEW.md:234-235`、`docs/RIP-CORE-EXTRACTION.md:656` | 45 个 json 加 17 个 yaml 得 62 文件，去扩展名去重得 46 |
| 插件 10 / 技能 125 | `docs/RIP-OVERVIEW.md:233`、`:236` | `manifests/plugins/catalog.json` 的 entries 长度 10；`ls integrations/rtis/skills/*.md` 得 125 |
| PG 六项 48/24752/21987/12/7/20 | `docs/RIP-OVERVIEW.md:225-228`、`docs/RIP-STATUS-LEDGER.md:390-391` | psql 实测 `48\|24752\|21987\|12\|7\|20`，退出码 0 |
| SQLite 五数 46/700/22/125/42 | `docs/RIP-STATUS-LEDGER.md:350` | sqlite 只读查询实测 `46\|700\|22\|125\|42` |
| PB 分项 8/3/1 合计 12 | `docs/RIP-OVERVIEW.md:175`、`docs/RIP-STATUS-LEDGER.md:180`、`:193-198` | `PRODUCTION-BLOCKERS.md:15-26` 十二行逐行 state 归并得 Closed 8 / Post-launch 3 / Open 1 |

补充核对：`docs/RIP-OVERVIEW.md:120` 称三个最大 crate 合计约 4.5 万行、占 16.6 万行口径的四分之一以上。实测 `wsw-runtime` 18085 加 `tool-engine` 15805 加 `plugin-runtime` 11800 得 45690，占 166090 的 27.51%，「四分之一以上」成立。

补充核对：`docs/RIP-OVERVIEW.md` 三节 crate 定位表用正则数 `| \`crate\` | L` 开头的行得 32 行，与三档 32 自洽。

### 2.2 冲突项（9 项，每项两侧位置与实测裁决）

| 编号 | 冲突内容 | 甲侧位置与原文 | 乙侧位置与原文 | 第三方裁决 |
| --- | --- | --- | --- | --- |
| N-1 | 编译单元数 40 与 44 | `MODULARIZATION.md:9` 写「40 个（32 加 8 个非 Rust）」 | 同文 `:109` 标题写「八个」、`:111` 正文写「12 个」，2.4 表实测 12 行 | `pythonTiers` 12 项（6/6），32 加 12 得 44。注意 `:463` 的「40 个二进制目标」是另一个 40（实测 bin target 40 个分布 23 crate），勿混 |
| N-2 | 测试套件数 244 与 194 | `docs/RIP-OVERVIEW.md:237` 记 244，出处写 `cargo test --offline --workspace --no-fail-fast` 的输出 | `docs/RIP-MODULARIZATION.md:208` 记 194 个套件汇总，命令为同一命令加 8 个 exclude | 两者命令不同（后者排除 8 个 crate），可以是不同的数；但两侧都未写明口径差异，读者会当成同一件事。属「口径未点明」级 |
| N-3 | 依赖边 123 与 112 | `MODULARIZATION.md:44` 写「实测 123 条依赖边 0 违规」，`OVERVIEW.md:241` 写「judged 123」 | `MODULARIZATION.md:150`、`:171`、`:175`、`:687` 都写 112 条 normal 边 | `arch_dep_check.py` 实测 `crate-edges=120 py-edges=11 byKind={'normal':123,'dev':8}`；`arch_three_way_check.py` 实测 112 条。差 11 即 python 边，两数都真但同文并列未点明 |
| N-4 | PB 分项 8/3/1 与 9/4/1 | `LEDGER.md:180`、`:193-198` 写 8/3/1 | 附录 `:558`（A-61，在 `:497-559` 围栏内）写 9 与 4，同格右侧却自列「共 8 行」 | `PRODUCTION-BLOCKERS.md:15-26` 逐行归并得 8/3/1，合计 12。A-61 左侧 9 与自身右侧矛盾 |
| N-5 | 1525 的来源行号 | `docs/RIP-STATUS-LEDGER.md:105` 写来源 `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md:236` | 该文件 `:236` 实测是 Python 那条「unittest discovery 58/58」，1525 在 `:239`「Rust Workspace regression: 1,525 passed」 | 行号错位，应为 `:239`。`docs/RIP-OVERVIEW.md:253` 已写对为 `:239` |
| N-6 | 引用不存在的文件 | `docs/RIP-MODULARIZATION.md:140` 引 `docs/architecture-3.0/audit-f1/04-cargo-topology.md` §2.2 | 该路径 `ls` 报无此文件；同目录实际是 `04-dependency-graph.md`，其 `:60` 才是「### 2.2 dev-dep 反向边」 | 文件名错，应改为 `04-dependency-graph.md:60` |
| N-7 | 引用已删除的文件 | `docs/RIP-MODULARIZATION.md:559` 引 `crates/intel-db/src/embed_worker.rs:19-23` | 该文件不存在；`git log --diff-filter=D` 唯一删除提交 `70fb553c`；现文件在 `crates/knowledge-orchestrator/src/embed_worker.rs` | 原文 `:557` 已写「历史状态下的」，`:562` 写「这条已经在仓库里修完了」，`:565` 点明另两份文档描述修复前状态。语义正确，但读者按路径找会扑空，建议加现路径 |
| N-8 | PG 端口是否监听 | `docs/RIP-MODULARIZATION.md:634` 写「全部在 55432 口，本轮该端口未监听」 | `ss -ltn` 实测 `127.0.0.1:55432 LISTEN`，`docker ps` 见 `rip-m4-personal-pg Up About an hour`，psql 退出码 0 | 写文档当时确实未监听（`docs/RIP-OVERVIEW.md:202` 记 22:31 才启动），但结论留在正文会误导。建议加时间限定 |
| N-9 | MODULARIZATION 是否落盘 | `docs/RIP-OVERVIEW.md:292` 写「`docs/RIP-MODULARIZATION.md` 在本文件成文时尚未落盘，本文件不引用其正文」 | 该文件现 708 行、`07a56d04`，且 OVERVIEW 已在 `:120` 等处实质引用其结论 | 前半句已过期（同句后半句关于 CORE-EXTRACTION 的部分已在第一轮修好）。建议整句改写 |

### 2.3 只有一方给出（4 项，不构成冲突，但引用时缺对照）

| 数字 | 唯一出现位置 | 说明 |
| --- | --- | --- |
| rs 两套口径 476/227421 与 337/166090 | `docs/RIP-OVERVIEW.md:210-211`、`:120` | MODULARIZATION 与 CORE-EXTRACTION 全文零命中，无对照可核 |
| 1525 / 1562 / 1781 三组测试基线 | 1781 见 `docs/RIP-OVERVIEW.md:238`、`:243`、`docs/RIP-MODULARIZATION.md:213`；1525 见 `docs/RIP-OVERVIEW.md:253`、`docs/RIP-STATUS-LEDGER.md:105`、`:223`、`:514`；1562 见 `docs/RIP-OVERVIEW.md:253`、`docs/RIP-STATUS-LEDGER.md:118`、`:224`、`:522` | 三组数来自三次不同运行，OVERVIEW `:253` 与 LEDGER `:223-224` 都已写明不可直接比较 |
| 迁移 36 与 25 | `docs/RIP-OVERVIEW.md:213-214` | 另两份正文未提 |
| 三档词汇命中 12 个 crate 的逐项计数 | `docs/RIP-MODULARIZATION.md:617-619` | 其余三份未交叉 |

### 2.4 本轮新增可结案的两条

第一，`LEDGER.md:325` 的「未定：第 25 个文件是否为尚未启用的预留」与 `:327` 的「未查：第 25 个文件的版本语义」，本轮已查清，结论是「不是预留，是已落盘但从未应用的补充迁移」。文件为 `migrations_pg/V0025__research_run_manifest_immutability.sql`，头部注释说明 V0024 的 pins 未用触发器强制 append-only，本文件建 `research_run_manifests_reject_mutation()` 与 `research_run_manifests_no_update` 两个触发器。

本轮独立取证：`refinery_schema_history` 24 条、区间 v1 至 v24、最高已应用 `24 | research_run_pins | 2026-12-01T11:11:07Z`；`pg_trigger` 查 `research_run_manifests_no_update` 得 0，而 `research_run_pins` 已有同名触发器。

第二，`docs/RIP-STATUS-LEDGER.md:329` 给的「下一轮最小动作」本轮已完成，可直接结案。

### 2.5 任务点名、需单独交代的两项口径

这两项数字本身不矛盾，但「四份是否都说清了」的答案是「没有全部说清」，单列出来。

**（一）crate 31 与 workspace member 32 的差额来源，只有两份说清。**

- 说清的：`docs/RIP-OVERVIEW.md:77` 写「workspace member 32 个，`crates/` 目录 31 个，第 32 个是 `tests/Cargo.toml` 的 `rp-eri-parity`」，是四份里唯一把差额归因写完的；`docs/RIP-CORE-EXTRACTION.md:655` 同样写清。
- 没说清的：`docs/RIP-STATUS-LEDGER.md:151` 只并列「实测 32 个包、crates 下 31 个目录」，未说第 32 个在哪；`docs/RIP-MODULARIZATION.md` 全文未提目录 31，只在 `:59` 说「32 个 crate 逐一登记」、`:94` 表内列该包。
- 实测：`cargo metadata` workspace_members 32，`ls crates` 31，`tests/Cargo.toml` 的包名确为 `rp-eri-parity`。

**（二）工具 62 文件 / 46 唯一 id / 53 三个数字的关系。**

53 是旧基线（31 JSON 加 22 YAML），出处 `docs/architecture-3.0/00-executive-summary.md:27`，登记在 `docs/RIP-OVERVIEW.md:169` 与 `docs/RIP-STATUS-LEDGER.md:153`、`:542`（A-45），两处都判「可能过期」。实测现为 45 JSON 加 17 YAML 共 62 文件、去重 46 个 id（16 组同名双格式）。三数关系能对上。缺口在于 62 与 46 谁都没给出「45 加 17 减 16」这行算式，`docs/RIP-OVERVIEW.md:234-235` 只并列两行，读者需自行推导。

## 三、第一轮 19 条待修清单的落地复核

第一轮第五节共 19 条（该文件 302 行，第五节为「待修清单」，本次复核按内容逐条比对，不以行号索引为准）。逐条给改后位置、落地状态与实测证据。

| 序 | 第一轮问题 | 改后位置 | 落地状态 | 实测证据 |
| --- | --- | --- | --- | --- |
| 1 | OVERVIEW 记 PG 端口未监听未说明时间 | `docs/RIP-OVERVIEW.md:202` | 已落地 | 原文改为「容器 `rip-m4-personal-pg` 在 22:31 才启动，21:42 到 22:03 那一轮采集时该端口记的是「未监听」」，`:200-201` 另按两段分时 |
| 2 | OVERVIEW 切片数字缺口径 | `docs/RIP-OVERVIEW.md:160` | 已落地 | 写「2026-12-01 单次投影切片；全库现为 24752 实体、21987 关系」，与 psql 实测一致 |
| 3 | OVERVIEW 只提关系不提知识卡 | `docs/RIP-OVERVIEW.md:162` | 已落地 | 写「知识卡另计 APPROVED 5 张（CANDIDATE 8 / DISCOVERED 6 / REJECTED 1）」，合计 20 与实测一致 |
| 4 | OVERVIEW 两种代码规模口径未点明 | `docs/RIP-OVERVIEW.md:120` | 已落地 | 写「两个口径都在第五节列出，不要混引」，`:210-211` 给出两行 |
| 5 | OVERVIEW research_task 42 未标库名 | `docs/RIP-OVERVIEW.md:222` | 已落地 | 写「42（SQLite 主库）…；PG `research_tasks` 另计 7」，两侧实测吻合 |
| 6 | OVERVIEW WSW 首现无解释 | `docs/RIP-OVERVIEW.md:50` | 已落地 | 写「WSW（Web 安全工坊，浏览器扫描工作台的内部代号…）」 |
| 7 | OVERVIEW 缺集成测试 16/1 结论 | `docs/RIP-OVERVIEW.md:192-193` | 已落地 | 写「target 共 17 个，第一轮 16 通过 1 失败（`plugin-orchestrator/stix_toolrun` 报 `stix_package_unavailable`）」，并指向 LEDGER `:274` 起 6.3 节 |
| 8 | LEDGER 缺三要素与元信息表 | `docs/RIP-STATUS-LEDGER.md:3-10`、`:12-17` | 已落地 | 三要素三段齐全，元信息表四行（日期 / 适用版本 / 复核环境 / 基线指纹） |
| 9 | LEDGER C4 超长单元格 | 全文 | 已落地 | 判据实跑 C4 PASS，最长单元格 78 |
| 10 | LEDGER C10 超长行 | 全文 | 已落地 | 剔代码后最长行 192，判据 PASS |
| 11 | LEDGER C9 破折号 | 全文 | 已落地 | 剔代码后 dash 计数 0，判据 PASS |
| 12 | LEDGER C8 裸批次代号 | 全文 | 已落地 | 判据 PASS，文中已有「批次代号」定义 |
| 13 | LEDGER C12 缺口章节标题 | `docs/RIP-STATUS-LEDGER.md:244` | 已落地 | 「## 六、已知缺口与待核实项」，判据 PASS |
| 14 | LEDGER C6 RTIS 与回填未解释 | 全文 | 已落地 | 判据 PASS，无未解释术语输出 |
| 15 | OVERVIEW PB 分项 8+4+1 得 13 | `docs/RIP-OVERVIEW.md:175` | 已落地 | 改为「已关闭八项，发布后处理三项（PB-002、PB-005、PB-007），未关闭一项（PB-011）」，另注 PB-006 按最终态计 |
| 16 | OVERVIEW 称 CORE-EXTRACTION 未落盘 | `docs/RIP-OVERVIEW.md:292` | 落地但已过期 | 同句前半关于 CORE-EXTRACTION 的部分已修（写「已于 2026-12-09 22:05 落盘（656 行）」），但整句仍称 MODULARIZATION 未落盘，该文件现 708 行 |
| 17 | LEDGER Closed 9 + Post-launch 4 + Open 1 得 14 | `docs/RIP-STATUS-LEDGER.md:180`、`:184`、`:193-198` | 已落地 | 汇总行改 8/3/1，`:184` 自陈初版错因，`:186-188` 列出两条被双计项，`:193-198` 给三档条目名。附录 A-61 未同步，见 N-4 |
| 18 | LEDGER 称多出 244 实体实测 322 | `docs/RIP-STATUS-LEDGER.md:296-298`、`:302-303` | 已落地 | 写「24752 减 24430 等于 322」「278 加 44 等于 322」，`:302` 明写原 244 是笔误。实测 24752 减 24430 得 322，且 278 加 44 得 322 自洽 |
| 19 | LEDGER 同格内原始 20 与复核 22 并存 | `docs/RIP-STATUS-LEDGER.md:114`、`:155` | 已落地（口径已拆） | `:114` 现为 Reproducibility 行，原并存已不存在；`:155` 断言列仍写「Tool 20」，判定列写「部分不符：tool 实测 22，其余四项一致，仅 Tool 未同步」。这是台账应有的「原文与判定分列」，不算并存 |

小结：19 条中 18 条已落地，第 16 条属「已落地但已过期」，需重开一条（见第五节）。第 4、9、10、11、12、13、14 条由判据实跑而不是肉眼确认，证据见第四节。

## 四、IA 判据逐条应用

`docs/RIP-DOC-IA-SPEC.md` 6.2 节给了一份可执行脚本（源行 317 至 381）。按该节 `:301` 的要求「先提取再执行」，把它提取到 `/tmp/ia_spec_check.py`（65 行，`py_compile` 通过），对两份新文档各跑一遍。脚本退出码等于不通过条数，本节所有退出码均不经管道直接取，是真退出码。

### 4.1 MODULARIZATION

```
$ python3 /tmp/ia_spec_check.py docs/RIP-MODULARIZATION.md
docs/RIP-MODULARIZATION.md  C2 H1=1                PASS
docs/RIP-MODULARIZATION.md  C3 depth<=3            PASS
docs/RIP-MODULARIZATION.md  C4 cell<=120           PASS
docs/RIP-MODULARIZATION.md  C5 cols<=6             PASS
docs/RIP-MODULARIZATION.md  C7 no vague            PASS
docs/RIP-MODULARIZATION.md  C8 batch codes         PASS
docs/RIP-MODULARIZATION.md  C9 no dash             PASS
docs/RIP-MODULARIZATION.md  C10 line<=200          PASS
docs/RIP-MODULARIZATION.md  C11 path:line>=bare    PASS
docs/RIP-MODULARIZATION.md  C12 gap section        PASS
docs/RIP-MODULARIZATION.md  C13 no placeholder     PASS
docs/RIP-MODULARIZATION.md  C14 meta in head       PASS
docs/RIP-MODULARIZATION.md  C1 first triple        PASS
docs/RIP-MODULARIZATION.md  C6 terms explained     PASS
REAL_EXIT=0
```

14 条全 PASS。独立测量的原始值：剔代码后 619 行、最长行 165、最长单元格 40、dash 0；原文 708 行、最长行 195、围栏 18 个。

### 4.2 CORE-EXTRACTION

```
$ python3 /tmp/ia_spec_check.py docs/RIP-CORE-EXTRACTION.md
docs/RIP-CORE-EXTRACTION.md  C2 H1=1                PASS
docs/RIP-CORE-EXTRACTION.md  C3 depth<=3            PASS
docs/RIP-CORE-EXTRACTION.md  C4 cell<=120           PASS
docs/RIP-CORE-EXTRACTION.md  C5 cols<=6             PASS
docs/RIP-CORE-EXTRACTION.md  C7 no vague            PASS
docs/RIP-CORE-EXTRACTION.md  C8 batch codes         PASS
docs/RIP-CORE-EXTRACTION.md  C9 no dash             PASS
docs/RIP-CORE-EXTRACTION.md  C10 line<=200          PASS
docs/RIP-CORE-EXTRACTION.md  C11 path:line>=bare    PASS
docs/RIP-CORE-EXTRACTION.md  C12 gap section        PASS
docs/RIP-CORE-EXTRACTION.md  C13 no placeholder     PASS
docs/RIP-CORE-EXTRACTION.md  C14 meta in head       PASS
docs/RIP-CORE-EXTRACTION.md  C1 first triple        PASS
docs/RIP-CORE-EXTRACTION.md  C6 terms explained     PASS
REAL_EXIT=0
```

14 条全 PASS。独立测量的原始值：剔代码后 656 行、最长行 155、最长单元格 56、dash 0；原文 656 行、最长行 200（C10 的阈值正好 200，卡在边界）、围栏 0 个。

### 4.3 判据本身有辨别力的证明

一个永远返回 PASS 的脚本不构成证据，故本轮另跑了 4 条变异负控。每条先断言锚点存在再落文件，避免「锚在代码块内或字符串不存在」导致的假绿。

| 负控 | 变异内容 | 期望红 | 实测输出 | 真退出码 |
| --- | --- | --- | --- | --- |
| 1 | MODULARIZATION `## 三、依赖方向铁律与实跑验证` 降为 `####` | C3 | `C3 depth<=3 FAIL` | 1 |
| 2 | CORE-EXTRACTION 在「本文未做编译验证」后加 `TBD` | C13 | `C13 no placeholder FAIL` | 1 |
| 3 | `MODULARIZATION.md:175` 插入 em dash 并接一个 C7 禁词表内的模糊词 | C7 与 C9 | 两条同时 FAIL | 2 |
| 4 | MODULARIZATION 2.2 表 domain 行测试数列换 140 个字符 | C4 | `C4 cell<=120 FAIL` | 1 |

第 3 条同时触发 2 条，退出码为 2，说明退出码确实等于不通过条数，而不是布尔折平。

### 4.4 判据覆盖不到的地方（如实记录）

先说适用面：这 14 条判据的适用对象是三份对外交付文档（`docs/RIP-DOC-IA-SPEC.md:3` 明列 OVERVIEW / MODULARIZATION / CORE-EXTRACTION，`:9` 另列不适用项）。本文档与 `docs/RIP-CITATION-AUDIT-SEMANTIC.md`、`docs/RIP-KERNEL-TRANSPLANT-EXPERIMENT.md` 属内部审计与实验报告，读者是本仓库维护者而非外部接手人，不在其内，故不对自身强制适用；本文自跑一遍只是自检，不作为规范符合性结论。

C8 与 C11 按 `docs/RIP-DOC-IA-SPEC.md:228` 是仅有的两条允许人工复核的判据。本轮两条都机器 PASS，但要注意 C11 只比「带行号引用数」与「裸文件名数」的大小关系，不校验被引用的文件是否真实存在。所以 N-6 与 N-7 两个死链，判据是绿的。这是判据设计上的已知盲区，不是本轮漏检。

## 五、待修清单

按第一轮同样的五列格式。凡涉及正文的都不在本卡 writeScopes 内，交回对应负责人。

| 文档 | 行号 | 问题 | 建议改法 | 归谁改 |
| --- | --- | --- | --- | --- |
| `docs/RIP-MODULARIZATION.md` | 9 | 写「40 个编译单元（32 加 8 个非 Rust）」，实测 32 加 12 得 44 | 改为「44 个编译单元（32 个 Rust crate 加 12 个非 Rust 模块）」 | MODULARIZATION 负责人 |
| `docs/RIP-MODULARIZATION.md` | 109 | 标题「非 Rust 侧的八个模块」，表内实为 12 行 | 改为「非 Rust 侧的十二个模块」 | 同上 |
| `docs/RIP-MODULARIZATION.md` | 44 与 150 | 同文并列 123 与 112 两个边数，未点明差 11 条 python 边 | 在 `:150` 后加一句「112 为 Rust normal 边；`arch_dep_check.py` 的 123 另含 11 条 python 边」 | 同上 |
| `docs/RIP-MODULARIZATION.md` | 208 与 `docs/RIP-OVERVIEW.md`:237 | 套件数 194 与 244 并存，未标命令差 | 两处各加一句命令差异（后者排除 8 个 crate） | 两侧负责人 |
| `docs/RIP-MODULARIZATION.md` | 140 | 引 `04-cargo-topology.md` §2.2，该文件不存在 | 改为 `docs/architecture-3.0/audit-f1/04-dependency-graph.md:60` | MODULARIZATION 负责人 |
| `docs/RIP-MODULARIZATION.md` | 559 | 引已删除的 `crates/intel-db/src/embed_worker.rs` | 保留历史引用，补一句「现文件在 `crates/knowledge-orchestrator/src/embed_worker.rs`」 | 同上 |
| `docs/RIP-MODULARIZATION.md` | 634 | 称 55432 未监听，现实测 LISTEN 且 psql 通 | 加时间限定「成文当时未监听，22:31 后已通」 | 同上 |
| `docs/RIP-STATUS-LEDGER.md` | 558 | 附录 A-61 写 Closed 9 / Post-launch 4，与其自身右侧「共 8 行」及正文 `:180` 的 8/3/1 冲突 | 附录是逐字节保留的原文，宜在 `:558` 后加一行「本行左侧为改前原值，正确值见正文 `:180` 的 8/3/1」 | LEDGER 负责人 |
| `docs/RIP-STATUS-LEDGER.md` | 105 | 1525 来源写成 `:236`，真实在 `:239` | 改为 `:239` | 同上 |
| `docs/RIP-STATUS-LEDGER.md` | 325 与 327 | 「未定」「未查」两条已查清（#13 与本轮双证） | 改为「已查清：V0025 不是预留，是已落盘未应用的补充迁移，下次 run_migrations 会把它应用」 | 同上 |
| `docs/RIP-STATUS-LEDGER.md` | 329 | 给的下一轮最小动作已完成 | 改为已完成并指向本文 2.4 节 | 同上 |
| `docs/RIP-OVERVIEW.md` | 292 | 仍称 MODULARIZATION 未落盘，该文件现 708 行 | 删去前半句，或改为「已于 2026-12-09 落盘（708 行）」 | OVERVIEW 负责人 |
| `docs/RIP-MODULARIZATION.md` | 638 | 称「没有在另一个仓库里真的搬过去编译一次」，该缺口已由 `docs/RIP-KERNEL-TRANSPLANT-EXPERIMENT.md` 填上 | 改为「已由该实验补齐（338 目标 41.4 秒、退出码 0）；前提是三根资产目录 29 条编译期引用必须一起搬」 | MODULARIZATION 负责人 |
| `docs/RIP-DOC-IA-SPEC.md` | 9 | 「不适用」栏只列了阶段批次报告与会话交接，未列内部审计与复核类报告 | 补一句「内部审计、复核与实验报告不适用本规范，其判据自检结果不构成规范符合性结论」 | IA 规范负责人 |
| `docs/RIP-DOC-IA-SPEC.md` | 6.2 节 | C11 只比数量不校验目标存在，死链可通过 | 若要把死链纳入门禁，需新增一条「被引文件存在性」判据 | IA 规范负责人 |

## 六、已知缺口与待核实

本轮明确没做的，写明查证范围，供下一轮接手。

1. PG 侧隔离集成测试未独立复跑。`docs/RIP-STATUS-LEDGER.md:274` 起 6.3 节结论为「第一轮 16 通过 1 失败，补 pinned 包后第二轮 17 个 target 全绿」，本文采纳该结论并标注为单方实测，未在独立空库上重跑。原因是重跑需要固定的上游包，本轮时间预算不允许。
2. 三切片分时明细未逐切片复算。只核了 `docs/RIP-STATUS-LEDGER.md:296-298` 的减法（24752 减 24430 得 322，278 加 44 得 322）与 psql 总量，三段各自的 created_at 归属未逐行重算。
3. `docs/RIP-STATUS-LEDGER.md:558` 附录 A-61 的其它 60 行未逐行比对。该附录按设计是「改前原表逐字节保留」，与正文的差异属预期，本文只点了 A-61 这一条因为它涉及数字冲突。
4. `docs/RIP-MODULARIZATION.md` 的五层映射列未逐 crate 复核。本轮只核了三档列与 `scripts/three_way_baseline.json` 的一致性（32 项逐条相同、差异为空），五层列（L0 到 L4）未与 `docs/architecture-3.0/audit-f4/layers.json` 交叉。
5. CORE-EXTRACTION 的编译验证结论未实测。`docs/RIP-CORE-EXTRACTION.md:598` 自陈「本文未做编译验证」，本文沿用该自陈，未真的删代码跑 `cargo build`。可参照的是 `docs/RIP-MODULARIZATION.md:185-200` 的实验一（排除 8 个 domain/app crate 后 `cargo check` 通过，17.83 秒，退出码 0），但那证明的是「摘掉业务层仍可编译」，与「每个复用单元单独摘掉仍可编译」不是同一命题。

## 七、复算脚本

本文所有数字均可用以下命令复现，均在 `/media/emo/code/pensting/rip-core` 下执行。

```bash
# 规模与计数
cargo metadata --offline --no-deps --format-version 1 | python3 -c "import json,sys;print(len(json.load(sys.stdin)['workspace_members']))"
ls crates | wc -l
find crates -name '*.rs' | wc -l ; find crates -name '*.rs' -exec cat {} + | wc -l
find crates/*/src -name '*.rs' | wc -l ; find crates/*/src -name '*.rs' -exec cat {} + | wc -l
find migrations -maxdepth 1 -name '*.sql' | wc -l
find migrations_pg -maxdepth 1 -name '*.sql' | wc -l

# 两条检查器（边数口径差 11 条 python 边）
python3 scripts/arch_dep_check.py        # 期望 judged=123
python3 scripts/arch_three_way_check.py  # 期望判定依赖边 112 条

# IA 判据
python3 /tmp/ia_spec_check.py docs/RIP-MODULARIZATION.md
python3 /tmp/ia_spec_check.py docs/RIP-CORE-EXTRACTION.md
```

PG 六项与 SQLite 五数的命令见 `docs/RIP-STATUS-LEDGER.md:332` 起的第七节，本文复核时逐条照抄，结果一致。
