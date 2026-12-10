# RIP 引用语义审计（第四轮）：`crates/` 与 `docs/` 之外的全部引用

## 一、这是什么 / 不做什么

**这是什么**：前两轮抽样集中在 `crates/*.rs` 的函数符号与 `docs/**` 的互引，
四份文档里指向 `apps/`、`workers/`、`scripts/`、`schemas/`、`manifests/`、`migrations*/`、
`integrations/`、`tests/` 与根级文件的引用**从未被系统抽样**。本轮把这批全部过一遍。

**为什么值得单做一轮**：这类引用有独立的失效方式——Python 与 Node 侧没有编译器兜底，
改名、挪目录、改分层都不会有人报错；`schemas/` 与 `manifests/` 是跨语言契约，
漂移了只有读文档的人才会发现。

**不做什么**：不改任何文档与代码；不重跑需要 PG 或网络的验证（本轮唯一的重跑是
`scripts/arch_dep_check.py`，纯本地只读）；不判被引文档的结论对不对。

## 二、范围与口径

- 被审对象：`docs/RIP-OVERVIEW.md`、`RIP-CORE-EXTRACTION.md`、`RIP-STATUS-LEDGER.md`、
  `RIP-MODULARIZATION.md`，四份 sha256 前 8 位依次 `1beac623` / `3600e609` / `8634276e` / `03b019e1`。
- 取数方式：正则抽全部 `path[:line]` 形态的代码 span，再剔除 `crates/` 与 `docs/` 开头的，
  得 244 处命中；按「同一个被引对象只审一次」去重，得 **27 个条目**。
- 裸文件名（`lib.rs`、`Cargo.toml`、`run_manifest.rs`）按上下文归属；归属不明的单列为一条。
- 判定沿用四类：语义相符 / 行号漂移 / 引错对象 / 已被代码反超；路径不存在记为路径失效。
- 额外单开一节记「形式面」：反引号包裹位置错误导致渲染错乱，会直接影响引用能否被正确复制。

## 三、逐条结果

| # | 文档:行 | 引用目标 | 回读 | 判定 |
|---|---|---|---|---|
| 1 | OVERVIEW:71 | `scripts/arch_dep_check.py` | 重跑：judged=123、violations=0、carried=0、new=0、exit 0 | 语义相符 |
| 2 | OVERVIEW:77 / CORE:655 | `tests/Cargo.toml` 的 `rp-eri-parity` 是第 32 成员 | name 即 `rp-eri-parity`；`cargo metadata` packages=32 | 语义相符 |
| 3 | OVERVIEW:79 | `tests/` 下 5 个 `*.rs` 共 833 行 | 218+149+105+155+206=833，恰 5 个 | 语义相符 |
| 4 | MODULARIZATION:113-127 | 12 行模块表及档位 | 12 个路径全存在；档位与 `pythonTiers` 12/12 一致 | 语义相符 |
| 5 | MODULARIZATION:225 | 给 `parsing_worker.py` 加 `import tls_inspect_worker` | 现文件 0 处 `tls`；负控表「回滚后」列写 PASS exit 0 | 语义相符 |
| 6 | MODULARIZATION:259 | 各 crate `src/lib.rs` 的文档注释 | 裸路径，指「各 crate 的」，上下文明确 | 语义相符 |
| 7 | LEDGER:238 | `crates/intel-db/` 下四个文件 | 仅 `run_pins.rs` 在该目录；另三个在 `knowledge-orchestrator` | 引错对象 |
| 8 | LEDGER:539 | `apps/server/rp_server.py:5789` | `"""GET /api/graph/export：已批准图谱切片 → 经校验的 STIX 2.1 Bundle。` | 语义相符 |
| 9 | LEDGER:539 | `apps/server/rp_server.py:5663` | `"""GET /api/research/reports：报告台账（摘要，不携带 report_ir）。` | 语义相符 |
| 10 | LEDGER:538 | `apps/server/rp_server.py:8878` | `"/api/graph/export": handle_graph_export,` | 语义相符 |
| 11 | LEDGER:538 | `apps/server/test_graph_api.py:368` | `def test_export_route_is_registered`，断言在 `:369` | 语义相符 |
| 12 | LEDGER:557-564 | 7 个 `apps/server/selftest_*.sh` | 7 个全部实存，无一改名 | 语义相符 |
| 13 | LEDGER:325 | `migrations_pg/V0025__research_run_manifest_immutability.sql` | 实存 | 语义相符 |
| 14 | LEDGER:278 | `manifests/plugins/knowledge.attack-stix.json` | 实存 47 行 | 语义相符 |
| 15 | CORE:114 / CORE:485 | `schemas/tool-manifest/v1.json` 13 族枚举 | `enum` 恰 13 项，含 `source_code` 与 `utility` | 语义相符 |
| 16 | CORE:108 | `manifests/tools/rip.kb.rtis.json`、`rip.kb.eri.json` | 实存 134 / 127 行 | 语义相符 |
| 17 | CORE:413 | `search-engine/src/neutral.rs` 246 行 | 246 行，行数精确到个位 | 语义相符 |
| 18 | CORE:450 | `migrations/017_workflow_run.sql` 三张表、只追加 | 三表齐；`ALTER/DROP/UPDATE/DELETE` 计数 0 | 语义相符 |
| 19 | CORE:609 | `integrations/rtis/pocs/.nuclei-index.json` 被副产物改写 | 2.0 MB 单行 JSON，`built_at` = 2026-12-09 20:44，mtime 同 | 语义相符 |
| 20 | MODULARIZATION:5 / 44 / 98 / 603 | `arch_three_way_check.py`、`three_way_baseline.json`、`arch_dep_check.py` | 316 / 219 / 579 行，全实存 | 语义相符 |
| 21 | OVERVIEW:294 | `scripts/rip_doc_ia_check.py` | 249 行实存 | 语义相符 |
| 22 | OVERVIEW:279 | `audit-f3/kernel-src-baseline.json` | 104 行实存 | 语义相符 |
| 23 | MODULARIZATION:140 / 565 | `audit-f1/04-dependency-graph.md`、`audit-f4/01-layering-rules.md` | 264 / 217 行实存 | 语义相符 |
| 24 | OVERVIEW:212 / 229 | `migrations/platform.db`、`integrations/rtis/knowledge.db` | 均实存（二进制） | 语义相符 |
| 25 | OVERVIEW:236 / 277 / 281 | `catalog.json`、`rip.doc.image.meta.json`、`bootstrap.sh` | 157 / 143 / 50 行实存 | 语义相符 |
| 26 | CORE:655 | 工具清单 45 json + 17 yaml、16 组同名 | 实测 45 / 17 / 16，三个数全对 | 语义相符 |
| 27 | CORE:114 / MODULARIZATION:481 | 根 `Cargo.toml` 的 `members` 列表 | 190 行实存，含 `tests` 成员 | 语义相符 |

## 四、分类计数

| 判定 | 条数 | 占比 | 编号 |
|---|---|---|---|
| 语义相符 | 26 | 96% | 除 #7 外全部 |
| 引错对象 | 1 | 4% | #7 |
| 行号漂移 | 0 | — | — |
| 已被代码反超 | 0 | — | — |
| 路径失效 | 0 | — | — |
| 合计 | 27 | 100% | — |

**结论**：`crates/` 与 `docs/` 之外的这批引用质量明显高于前两轮的结论——
26 条语义相符，其中 #1 是**今天重跑脚本逐字复现**、#3 与 #26 是**行数/计数精确到个位**。
唯一硬缺陷是 #7，与第三轮 A-58 是同一个错的两个落点。

## 五、唯一的硬缺陷：`LEDGER:238`

原文：「`crates/intel-db/` 下的 `run_manifest.rs`、`run_pins.rs`、`rp-manifest.rs` 与
`tests/publication_replay.rs`」。

实测四个文件的实际位置：

| 文件名 | 实际路径 | 是否在 `crates/intel-db/` |
|---|---|---|
| `run_pins.rs` | `crates/intel-db/src/run_pins.rs` | 是 |
| `run_manifest.rs` | `crates/knowledge-orchestrator/src/run_manifest.rs` | 否 |
| `rp-manifest.rs` | `crates/knowledge-orchestrator/src/bin/rp-manifest.rs` | 否 |
| `tests/publication_replay.rs` | `crates/knowledge-orchestrator/tests/publication_replay.rs` | 否 |

一个 `crates/intel-db/` 前缀管了四个文件名，其中三个不在该前缀下，且 `run_manifest.rs`
**同时存在两份**（`src/` 与 `tests/` 各一），原文没说指哪份。

这一条的危害不是「地址打不开」，而是**它会让人去错的 crate 里找东西**：
按原文去 `crates/intel-db/tests/` 查 `publication_replay.rs` 找不到，会得出「文档引用失效」
的结论；而真实情况是 `knowledge-orchestrator` 的发布回放测试一直存在。
第三轮 A-58 报的是 A 编号表里的同一处；本节补的是**正文**里的同一处——
两处都要改，只改一处会留下另一半。

## 六、两条正面证据（本轮新增）

1. **`arch_dep_check.py` 今天重跑逐字一致**。OVERVIEW:71 记「judged 123 条 crate 间依赖边、
   rule-violations 0、carried 0、new 0、exit 0」，实测输出 `packages=32 crate-edges=120
   py-edges=11 byKind={'normal':123,'dev':8} judged=123`、`violations=0 carried=0 new=0`、
   `exit=0`。隔了一天、代码未动，数字一位不差——这条可以当作「数字来源表可信」的样本。

2. **负控回滚是干净的**。MODULARIZATION:225 记「给 `parsing_worker.py` 加一行
   `import tls_inspect_worker`」，我 grep 该文件 `tls` 命中 **0**。第一反应像文档撒谎，
   但同节表头写着「故意造一个应该失败的输入，确认它会变红，**然后回滚**」，
   末列「回滚后 = PASS，exit 0」。所以 0 命中恰恰证明回滚到位。
   这也是本轮唯一一条**需要读上下文才能判对**的条目——只做 grep 会误判成缺陷。

## 七、形式面：17 处反引号错位（只在台账）

台账有 17 行的 `path:line` 反引号包错了位置，形如 `` `docs/...md`:19` ``：
路径在代码 span 内，`:19` 掉到 span 外，尾部多一个反引号。渲染时这个多余反引号会与
**本行后面的下一个反引号**配对，把「出处日期 | 行号命中 | 命中」这段正文吞成等宽代码。

分布：`RIP-STATUS-LEDGER.md` 17 行（`:515` 起的 A 编号表连续多行）；另三份文档 **0 行**。
这说明它是一次局部改写引入的，不是全仓习惯。

影响：读者复制 `` `docs/...md`:19` `` 去搜，会带上多余反引号；更要紧的是正文被吞成代码块后，
出处日期这类关键信息在渲染视图里不再可读。

## 八、可复算命令

在 `/media/emo/code/pensting/rip-core` 下：

```bash
python3 scripts/arch_dep_check.py                     # judged=123 / violations=0 / exit 0
find tests -name '*.rs' | xargs wc -l | tail -1        # 833
cat tests/Cargo.toml | head -5                         # name = "rp-eri-parity"
python3 -c "import json;b=json.load(open('scripts/three_way_baseline.json'));print(len(b['pythonTiers']))"   # 12
grep -c tls workers/python/parsing_worker.py           # 0（负控已回滚）
find . -name 'run_manifest.rs' -o -name 'rp-manifest.rs' -o -name 'publication_replay.rs'
ls apps/server/selftest_*.sh | wc -l                   # 40
grep -nE 'CREATE TABLE' migrations/017_workflow_run.sql # 3 张
python3 -c "import json;d=json.load(open('schemas/tool-manifest/v1.json'));print(len(d['properties']['family']['enum']))"   # 13
grep -cE '`[^`[:space:]]+\.(rs|toml|json|py|sh|sql|md)`:([0-9])+[0-9,-]*`' docs/RIP-STATUS-LEDGER.md   # 17
```

## 九、边界

- 只覆盖 `crates/` 与 `docs/` 之外、且被四份文档显式写成 `path[:line]` 的引用；
  `manifests/tools/` 下 62 个 JSON/YAML 的内容正确性、`web/src` 与 `apps/` 其余 Python 文件的
  引用仍未抽样（四份文档目前没有指向 `web/src` 的引用）。
- 不判 `apps/server/rp_server.py` 9932 行里的实现是否正确，只验引用指向的那几行说的事对不对。
- 本轮对文档与代码零写入；已验收四份文档的 sha256 与第三轮开工时一致。
