# F3 键对齐（F3 `01-matrix.md` §3 的 9 个 `F2-*` 键 → 本表真实键）

> **本文档是 F3 明确交给 F2 的活**。F3（`REQ-2026-002-03`，并行 worktree）在
> `docs/architecture-3.0/f3-benchmark/01-matrix.md` §3 原文写：
>
> > `F2-<layer>-<slug>` 是本卡定义的**稳定键**。F2（`t-84e65879`）产出盘点表后按同一键对齐一次；
> > 若 F2 换了键名，以本表 `(crate, capability)` 二元组做对齐锚点，不依赖编号字面。
>
> 本文档执行这次对齐。**9 个键里 2 个本来就对得上，7 个对不上**，逐个给映射与理由。
> 对齐结果由检查器 C8 固化（负控可红）。

## 0. 结论表

| F3 声明键 | 本表是否存在 | 本表真实键 | 对齐性质 |
|---|---|---|---|
| `F2-L1-chunking` | ✅ 存在 | `F2-L1-chunking`（`01-inventory.md:29`） | 键名一致，结论一致（`缺失`） |
| `F2-L1-embedding` | ✅ 存在 | `F2-L1-embedding`（`01-inventory.md:35`） | 键名一致，结论一致（`保留自研`） |
| `F2-L1-parse` | ❌ 不存在 | `F2-L1-parse-dispatch`（`:28`）+ `F2-L1-xlsx-read`（`:30`）+ `F2-L2-html-rewrite`（`:61`） | **1 键拆 3 项**（F3 把「解析」当一个能力，本表按端口/结构化读取/HTML 重写拆开） |
| `F2-L2-workflow` | ❌ 不存在 | `F2-L2-kind-workflow`（`:49`）+ `F2-L3-workflow-exec`（`:70`） | **1 键拆 2 项**（注册类型 vs 执行与恢复） |
| `F2-L0-retry` | ❌ 不存在 | `F2-L2-retry-backoff`（`:59`） | 同名异层：本表按实现落点归 L2，不归 L0 |
| `F2-L0-lock` | ❌ 不存在 | `F2-L2-cross-proc-lock`（`:60`） | 同名异层，同上 |
| `F2-L0-path` | ❌ 不存在 | **无对应项** | 本表判「路径处理无隐患」，见 §2 |
| `F2-L1-retrieval` | ❌ 不存在 | `F2-L1-fts-bm25`（`:33`）+ `F2-L1-hybrid-fusion`（`:34`）+ `F2-L1-vector-store`（`:36`） | **1 键拆 3 项**（词面 / 融合 / 向量存储） |
| `F2-L1-stix` | ❌ 不存在 | `F2-L1-knowledge-graph`（`:37`） | 本表把 STIX 投影并入知识图谱，不单列 |

统计：**9 个 F3 键 → 本表 13 个真实键 + 1 个「无对应项」**（`F2-L0-path`）。逐行复算：1+1+3+2+1+1+0+3+1 = 13。

> 口径更正：本表初稿手写「11 个」，机器复算为 **13**（`01` 拆 3、`workflow` 拆 2、`retrieval` 拆 3）。手写数与检查器不一致，按机器值改，并把计数写成可复算形式——这是本卡第二次犯「手写数字与实测不符」的同类错误（第一次见 `05-evidence-log.md` §5）。

## 1. 逐候选对齐（F3 18 条 → 本表结论）

F3 的 18 条候选里 14 条在 `01-matrix.md` §3 有 F2 键映射（`F3-DEP-05/06/08/10` 四条拒绝项没有映射，F3 未给键）。逐条对齐：

| F3-DEP | crate | F3 声明键 | 本表真实键 | 本表结论 | 与 F3 是否一致 |
|---|---|---|---|---|---|
| 01 | text-splitter | `F2-L1-chunking` | `F2-L1-chunking` | `缺失` | ✅ 一致（F3「新增能力」） |
| 02 | calamine | `F2-L1-parse` | `F2-L1-xlsx-read` | `缺失` | ✅ 一致（F3「新增能力」） |
| 03 | petgraph | `F2-L2-workflow` | `F2-L1-graph-algo` | `建议替换` | ⚠️ **分歧**：F3 说替换 `collab.rs:393-417`，本表实测该处是 SQL 递归 CTE，不在可换范围 |
| 04 | fastembed | `F2-L1-embedding` | `F2-L1-embedding` | `保留自研` | ⚠️ 口径差异：F3「延后」= 本轮不引，本表「保留自研」= 现有实现不动。**动作一致**（都不引入），理由不同 |
| 07 | backon | `F2-L0-retry` | `F2-L2-retry-backoff` | `建议替换` | ⚠️ **分歧**：F3 指向 `backoff.rs:150`（测试断言行），本表实测实现在 `:54/:75/:107/:122`，且缺三个语义 |
| 09 | fd-lock | `F2-L0-lock` | `F2-L2-cross-proc-lock` | `缺失` | ✅ 一致（F3「新增能力」） |
| 11 | lol_html | `F2-L1-parse` | `F2-L2-html-rewrite` | `缺失` | ✅ 一致（F3「新增能力」） |
| 12 | camino | `F2-L0-path` | **无对应项** | — | ✅ 一致（F3 写「仅当 F2 判路径处理有隐患时」，本表判无隐患 → 不引入，见 §2） |
| 13 | pulldown-cmark | `F2-L1-parse` | `F2-L3-report-render`（`comrak` 在用处） | `保留自研` | ✅ 一致（F3「拒绝：与 comrak 重复」） |
| 14 | comrak 升级 | `F2-L1-parse` | `F2-L3-report-render` | `保留自研` | ✅ 一致（F3「延后」） |
| 15 | scraper | `F2-L1-parse` | `F2-L2-html-rewrite` | `缺失` | ✅ 一致（F3「拒绝：ISC 不在白名单」；本表该项本来就 `缺失`，两卡都不建议用 scraper 补） |
| 16 | tantivy | `F2-L1-retrieval` | `F2-L1-fts-bm25` | `已有依赖` | ✅ 一致（F3「拒绝：与 search-engine 重复」） |
| 17 | stix | `F2-L1-stix` | `F2-L1-knowledge-graph` | `保留自研` | ✅ 一致（F3「拒绝：2021 未更新」） |
| 18 | fs4 | `F2-L0-lock` | `F2-L2-cross-proc-lock` | `缺失` | ✅ 一致（F3「拒绝：与 DEP-09 取一」） |

**14 条映射中 12 条一致、2 条实质分歧（DEP-03 / DEP-07）、1 条口径差异（DEP-04）**。两处分歧的技术理由在 `03-replacements.md` §2.5 与 §3.5 已写明，交 F4 裁决。

## 2. `F2-L0-path` 为什么没有对应项（给 F3-DEP-12 camino 的实测裁决）

F3 把 camino 标为「延后：仅当 F2 判『路径处理有隐患』时引入」。本表实测**路径处理无隐患**，因此该项不进盘点表：

全仓 `crates/`（排除 `tests/`）共 **53 处** `.to_str()`，按失败模式分三类：

| 形态 | 处数 | 非 UTF-8 时的行为 | 是否丢信息 |
|---|---|---|---|
| `and_then(\|e\| e.to_str())` | 45 | 返回 `None` → 调用处 `!= Some(..)` 判否 | **跳过**，不损坏 |
| `ok_or_else(...)` | 4（其中 1 处同时含 `and_then`） | 返回 `Err` | **报错**，不静默 |
| 其余（两者都无） | 5 | 见下 | 逐条核实，均 fail-closed |

复算：45 + 4 − 1（重叠） + 5 = 53 ✅

「其余 5 处」逐条核实：

1. `crates/tool-engine/src/adapter/native_rust.rs:1603` — `path.file_name()?.to_str()?.to_string()`，`?` 在 `filter_map` 闭包内提前返回 `None`，该条目**被跳过**，不会产生错误文件名。
2. `crates/tool-engine/src/bin/rp-semgrep-guard.rs:51` — 位于 `#[cfg(not(unix))]` 分支（`:49`）；Linux 构建**不参与编译**，走 `:46-48` 的 `OsStrExt::as_bytes()` 逐字节路径。
3. `crates/tool-engine/src/bin/rp-semgrep-guard.rs:287` — `args[0].to_str() != Some("--output")`，命令行参数匹配，非路径处理。
4. `crates/wsw-runtime/src/listener/handler.rs:736`、`:770` — `v.to_str().unwrap_or("<binary>")`，是 JSON 值的展示，非路径。

另有 40 处 `to_string_lossy()` 用于**日志/JSON 输出**（`plugin-runtime/src/bin/rp-plugin.rs`、`paths.rs`、`upgrade.rs` 等），不参与文件定位与哈希，替换字符只会出现在展示文本里。

**结论**：路径处理在「失败即跳过或报错」的形态下闭合，没有「静默返回错误路径」的位置。camino 引入无收益 → `F3-DEP-12` 判**不引入**，且本表不为此新增能力项。

## 3. 这个缺口是怎么产生的（诚实记录）

F3 与 F2 是**并行 worktree**，两张卡同时开工，F3 在写 `01-matrix.md` 时 F2 的盘点表还不存在，所以 F3 自建了一套键名并声明「F2 产出后对齐一次」。

本卡（F2）第一轮交付时**没有做这次对齐**——`00-index.md` §2 只写了「与 F3 的分工：F3 回答『有什么』，本卡回答『现在是什么』」，没有处理键名映射。这是本卡的漏项，不是 F3 的问题。F3 的声明是明确的，且把对齐责任交给了 F2。

发现路径：F3 进入「待测试」后，其 a3「每个『可作为依赖引入』的候选都对应到 F2 中的具体自研项编号」需要 F2 的键才能验证；按 F3 声明的键逐个 `grep` 才发现 7 个对不上。

## 4. 机器检查（C8）

`verify/f2_inventory_check.py` 的 C8 固化本对齐表：

- C8 读本文档 §0 结论表，逐行校验「本表真实键」列里的每个 `F2-*` 键**在 `01-inventory.md` 真实存在**（`| 键 |` 精确匹配）。
- 「无对应项」行豁免，但必须写明理由（§2）。
- 校验 §0 声明的 9 个 F3 键与 F3 产物 `01-matrix.md` §3 的键集合**完全一致**——F3 改键则 C8 判红。

实测：

```
$ python3 verify/f2_inventory_check.py --only C8
[PASS] C8  9 个 F3 键全部对齐；映射到本表 13 个真实键 + 1 个无对应项
1/1 passed
```

### 4.1 四个变异负控（每条都证明能判红）

| 轮 | 注入 | 实测输出 | 结论 |
|---|---|---|---|
| A | `F2-L1-parse-dispatch` → `F2-L1-NOSUCH` | `[FAIL] §0 F2-L1-parse 行含不合规键 ['F2-L1-NOSUCH']; §0 声明 8 个键，应为 9; §0 漏 F3 键 ['F2-L1-parse']` | 红 ✅ |
| B | `F2-L1-chunking` → `F2-L1-nothere`（合法形态但盘点表没有） | `[FAIL] §0 F2-L1-chunking → F2-L1-nothere 不在 01 盘点表` | 红 ✅ |
| C | 删掉 `F2-L1-stix` 整行（9→8） | `[FAIL] §0 声明 8 个键，应为 9; §0 漏 F3 键 ['F2-L1-stix']` | 红 ✅ |
| D | 「无对应项」行编一个 `F2-L0-phantom` | `[FAIL] §0 F2-L0-path → F2-L0-phantom 不在 01 盘点表` | 红 ✅ |

四轮均 `cp` 还原后复跑绿。

### 4.2 负控 A 第一次没变红，是判据真漏了（记下来）

第一版 C8 用严格正则 `F2-L[0-3]-[a-z0-9-]+` 提取真实键。注入 `F2-L1-NOSUCH` 后**判据返回 PASS**——因为 `NOSUCH` 是大写，严格正则匹配不到，该 token 被**静默忽略**，计数只是从 13 悄悄降到 12，没有任何报错。

这是「判据失效」而不是「变异选错对象」：把写错的键当不存在，等于给错字开了后门。修法是在严格正则之外再跑一遍**宽松正则** `F2-L[0-3]-[A-Za-z0-9_-]+`，任何 F2 形态的 token 只要不被严格正则完整覆盖，就直接判红（`含不合规键`）。修完重跑同一变异 → 红。

**教训**：解析型判据的「抓不到」和「通过」长得一模一样。只测「正例通过」不够，必须测「错字也红」——否则正则的字符集就是判据的盲区。

