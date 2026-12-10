# 四份交付文档 path:line 引用全量核验报告

**核验对象**：`docs/RIP-OVERVIEW.md`、`docs/RIP-STATUS-LEDGER.md`、`docs/RIP-CORE-EXTRACTION.md`、`docs/RIP-MODULARIZATION.md`
**核验器**：`docs/citation-audit/check.py`
**核验时间**：2026-12-09 22:43（真实执行，退出码见第 1 节）

## 指纹绑定

本报告针对下面这组指纹。文件变更后重跑 `check.py` 即可，报告结构不用改。

| 文档 | sha256 前 8 位 | 行数 | 引用数 |
| --- | --- | --- | --- |
| `docs/RIP-OVERVIEW.md` | `1beac623` | 347 | 56 |
| `docs/RIP-STATUS-LEDGER.md` | `e5ecf744` | 564 | 88 |
| `docs/RIP-CORE-EXTRACTION.md` | `3600e609` | 656 | 181 |
| `docs/RIP-MODULARIZATION.md` | `07a56d04` | 708 | 5 |

`check.py` 自己也会在扫描前后各取一次指纹：若某份文档在扫描过程中被改动（本卡进行期间 `RIP-OVERVIEW.md` 与 `RIP-STATUS-LEDGER.md` 正被 #9 改写，指纹分别变过 4 次和 1 次），会标 `unstable: true` 并在 JSON 里给出前后两个指纹，那条结果不可作数。本次四份全部 `unstable: false`。

## 一、怎么跑

```bash
cd /media/emo/code/pensting/rip-core
python3 docs/citation-audit/check.py
```

真实退出码（**不经管道，直接取 `$?`**）：

```
$ python3 docs/citation-audit/check.py; echo "EXIT=$?"
...
合计                              330    329        1        0      0       69        0
自洽校验：命中 329 + 缺失 1 + 越界 0 + 空行 0 = 330，引用数 330 → 一致
EXIT=1
```

退出码约定：`0` = 零失效项；`1` = 存在至少一条文件缺失/行号越界/空行；`2` = 脚本自身错误（如仓库根识别失败）。

机器可读模式：

```bash
python3 docs/citation-audit/check.py --json > /tmp/audit.json
```

JSON 结构：`perDoc[]`（每份文档的 `sha8`/`unstable`/`lines`/`citations`/`hit`/`missingFile`/`outOfRange`/`blankLine`/`excluded`/`ambiguous`）、`totals`、`failures[]`（含 `src`/`srcLine`/`ref`/`verdict`/`detail`）、`bindings`（短引用绑定依据与置信度）。同一份文档两次运行输出逐字节相同，可作 CI 断言。

## 二、总体统计

| 文档 | 引用数 | 命中 | 文件缺失 | 行号越界 | 空行 | 已排除 | 其中歧义 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `RIP-OVERVIEW.md` | 56 | 56 | 0 | 0 | 0 | 0 | 0 |
| `RIP-STATUS-LEDGER.md` | 88 | 88 | 0 | 0 | 0 | 67 | 0 |
| `RIP-CORE-EXTRACTION.md` | 181 | 181 | 0 | 0 | 0 | 1 | 0 |
| `RIP-MODULARIZATION.md` | 5 | 4 | 1 | 0 | 0 | 1 | 0 |
| **合计** | **330** | **329** | **1** | **0** | **0** | **69** | **0** |

自洽校验：命中 329 + 文件缺失 1 + 行号越界 0 + 空行 0 = 引用数 330 → 一致。脚本运行时自动打印这一行并在不等时以退出码 2 退出。

「已排除」= 不计入四类判定的引用，两类来源：①代码块（```）内的示例文本，共 67 条，属演示用路径；②前后 12 行内找不到任何「带路径的锚点」的孤立 `:NNN`，共 2 条。**代码块内那 67 条虽被排除，仍另行逐条判过一遍：78 条显式引用全部命中，没有藏在代码块里的失效。**

## 三、失效清单

只找到 1 条。

| 源文档 | 源行号 | 被引用的 path:line | 失效类型 | 建议改法 |
| --- | --- | --- | --- | --- |
| `docs/RIP-MODULARIZATION.md` | 559 | `crates/intel-db/src/embed_worker.rs:19-23` | 文件缺失 | 该文件已迁至 `crates/knowledge-orchestrator/src/embed_worker.rs`。原文语境是「历史状态下的…」，属描述已迁移路径。建议改为 `crates/knowledge-orchestrator/src/embed_worker.rs:19-23`（并在句中加「现已迁至」），或改写为不含行号的现状描述 |

### 该条的两侧取证

脚本判定：

```
docs/RIP-MODULARIZATION.md:559 -> crates/intel-db/src/embed_worker.rs:19-23 | missing-file | 目标文件不存在
```

人工回读源文档原文：

```
$ sed -n '559p' docs/RIP-MODULARIZATION.md
长这样：历史状态下的 `crates/intel-db/src/embed_worker.rs:19-23`，直接 `use tool_engine::adapter::{...}`
与 `use tool_registry::{Options, Registry}`，让仓储层反向依赖了执行层与注册层。
```

人工确认目标不存在、且全仓唯一同名文件在别处：

```
$ ls crates/intel-db/src/embed_worker.rs
ls: 无法访问 'crates/intel-db/src/embed_worker.rs': 没有那个文件或目录
$ ls crates/intel-db/src/*.rs | wc -l
13
$ find . -name embed_worker.rs -not -path './target/*' -not -path './rip-data/pg17/*'
./crates/knowledge-orchestrator/src/embed_worker.rs
```

迁移后的文件在 19-23 行正是原文描述的违规 import：

```
$ sed -n '19,23p' crates/knowledge-orchestrator/src/embed_worker.rs
use tool_engine::adapter::{
    execute_container_via_engine, ContainerCall, PodmanHostAdapter, PodmanHostConfig,
};
use tool_engine::Engine;
use tool_registry::{Options, Registry};
```

**判定**：文档真错（指向已迁移路径），脚本判定正确，不是工具误判。

## 四、抽检：命中项回读

抽 4 条判为「命中」的引用，用 `sed -n` 回读被引行，证明判定不是空转。

### 4.1 `docs/RIP-CORE-EXTRACTION.md:298` → `crates/knowledge-contracts/src/lib.rs:50` 与 `:64`

```
$ sed -n '298p' docs/RIP-CORE-EXTRACTION.md
- 十个契约的注册表：`crates/knowledge-contracts/src/lib.rs:50`（`CONTRACTS`），`:64`（`CONTRACT_PLANE_VERSION`，当前 `1.0.0`）。
$ sed -n '50p' crates/knowledge-contracts/src/lib.rs
pub const CONTRACTS: &[ContractSpec] = &[
$ sed -n '64p' crates/knowledge-contracts/src/lib.rs
pub const CONTRACT_PLANE_VERSION: &str = "1.0.0";
```

符号名、版本号 `1.0.0` 三项都对得上。

### 4.2 `docs/RIP-CORE-EXTRACTION.md:392` → `crates/search-engine/src/query.rs` 三个行号

```
$ sed -n '392p' docs/RIP-CORE-EXTRACTION.md
- 查询：`crates/search-engine/src/query.rs:24`（`SearchEngine`），`:36`（`build_match_query`），`:83`（`search`）。
$ sed -n '24p' crates/search-engine/src/query.rs
pub struct SearchEngine {
$ sed -n '36p' crates/search-engine/src/query.rs
pub fn build_match_query(keywords: &[String]) -> Result<String, SearchError> {
$ sed -n '83p' crates/search-engine/src/query.rs
    pub fn search(&self, query: &SearchQuery) -> Result<Hits, SearchError> {
```

同句两条省略文件名的 `:36`、`:83` 都正确绑定到 `query.rs`。

### 4.3 `docs/RIP-CORE-EXTRACTION.md:449` → `crates/workflow-engine/src/lib.rs:37` 到 `:44`

```
$ sed -n '449p' docs/RIP-CORE-EXTRACTION.md
- 图定义与校验：`crates/workflow-engine/src/validate.rs`、`crates/workflow-engine/src/dsl.rs`（模块声明在 `crates/workflow-engine/src/lib.rs:37` 到 `:44`）。
$ sed -n '37,44p' crates/workflow-engine/src/lib.rs
pub mod collab;
pub mod control;
pub mod dsl;
pub mod error;
pub mod exec;
pub mod state;
pub mod store;
pub mod validate;
```

八行正好八个模块声明，区间引用吻合。

### 4.4 `docs/RIP-CORE-EXTRACTION.md:427` → 两条省略文件名的 `:160`、`:340`

这条最能说明省略文件名的 `:NNN` 为什么必须消歧 —— 同节第 1 点提到 `crates/search-engine/src/tokenizer.rs`，距离更近，但 `tokenizer.rs` 只有 237 行，`:340` 对不上：

```
$ sed -n '426,427p' docs/RIP-CORE-EXTRACTION.md
2. `vector_search`（`:160`）当「找相似画面」：…
   缓存键那段的注释（`:340` 附近）记录了漏 query 导致召回从 0.54 掉到 0.04 的实测…
$ wc -l crates/search-engine/src/tokenizer.rs
237 crates/search-engine/src/tokenizer.rs
$ grep -rn "fn vector_search" crates/ --include=*.rs
crates/knowledge-orchestrator/src/search.rs:160:pub fn vector_search(
$ sed -n '160p;334p;340p;357p' crates/knowledge-orchestrator/src/search.rs
pub fn vector_search(
///（title Jaccard 0-1）压倒相关性项，基准实测 hybrid Recall@10 从 0.54
pub fn hybrid_search(
    // 后续查询全部命中首查询缓存，hybrid Recall@10 从 0.54 掉到 0.04）。
```

`:160` 是 `vector_search` 定义；`:340` 附近（334 与 357）两条注释里都写着 `0.54`。数字对照成立。脚本最终靠**符号名唯一定位**（`vector_search` 全仓只此一处）把锚点从 `tokenizer.rs` 纠正到 `search.rs`，判为命中。

## 五、口径与边界

### 5.1 只做弱判定

本核验器只判三件事：**目标文件存在 / 行号不越界 / 该行非空**。**不核语义**：行号指到了真实存在的一行，但那一行是否真的是文档说的那个函数、那个常量、那个决定，脚本不知道。

语义正确的上限由第 4 节的抽样回读兜底，不由脚本保证。

### 5.2 行号漂移

行号引用是脆的：被引文件加一行注释，后面的行号全部偏移。本卡进行期间 `RIP-OVERVIEW.md` 就从 331 行涨到 347 行、`RIP-STATUS-LEDGER.md` 从 547 涨到 564。

所以：

- 报告绑指纹不绑时刻（见开头表格）。重跑 `check.py` 即得新结论，报告结构不用改。
- `check.py` 自带漂移检测：扫描前后各取 `sha8`，不一致则 `unstable: true`。
- 建议的长期做法：正文引用尽量带**符号名**（如 `` `vector_search`（`crates/…/search.rs:160`） ``），符号名可以让脚本在被引文件漂移后仍能重新定位；只写行号的引用在漂移后只能人工修。

### 5.3 省略文件名的 `:NNN` 怎么处理

四份文档共有 136 条只写 `:133` 不写文件名的引用（LEDGER 55 条、CORE 123 条中的短引用部分、其余 0），它们是本核验最难的部分。三个来源：

1. **同句前文已给文件**：`` `crates/x/y.rs:24`（`A`），`:36`（`B`） ``。这种用「同一行或相邻行内的带路径引用」作锚点。
2. **本节前文给过文件**：小节开头写了「路径前缀都是 `crates/knowledge-contracts/src/`」，后文只给文件名。这种用「本节锚点集合」作候选。
3. **前文给了符号名**：`` `vector_search`（`:160`） ``。这种**符号名优先**，在全仓 `fn` 定义索引里查唯一匹配，把对应文件并入候选集。

算法：遇到 `:NNN` 时，取当前小节内累积的锚点候选集，按「符号名唯一定位 > 与锚点同行/相邻 > 本节唯一锚点」的优先级选，取第一个能命中的行号；候选都不命中才报失效。到达新标题（`^#{2,4} `）时清空候选集，避免跨节串味。锚点距离上限 12 行，超出则排除该短引用（本次共排除 2 条）。

**本次 136 条绑定分布**（脚本输出）：符号名唯一定位 5 条、本节仅以一个文件为锚 63 条、与锚点同行或相邻行 68 条；全部判为高置信。JSON 的 `bindings[]` 里每条都带 `confidence` 与 `basis`，可逐条复核。

### 5.4 已知边界（不是缺陷，但要知道）

- **就近回退会让个别变异不红**。拿真实文档做变异负控时，把某个具体锚点的文件名改错（如把 `ingest.rs` 改成 `vanished.rs`），同一节里还有别处显式写了 `crates/plugin-runtime/src/ingest.rs`，那 7 条 `:NNN` 仍能就近绑上、继续判命中，只是 `confidence` 降为 `low`。这是「尽量不误报」的代价：宁可降置信度，也不因为一个锚点坏掉就报一串假失效。复核低置信项即可发现。
- **同名文件歧义**。全仓 `lib.rs` 550 个、`mod.rs` 1737 个。带目录的路径直接精确定位，不认识就报缺失（**绝不按同名回退**——早期版本曾把 `crates/intel-db/src/embed_worker.rs` 按同名回退「洗白」成命中了 `knowledge-orchestrator` 下的同名文件，那正是本卡要找的真错）。只有**不带目录**的文件名才允许同名唯一匹配，仍不唯一则判 `ambiguous` 并在报告里列出候选。
- **人工消歧表**。仅 3 条需要人工消歧，理由与依据都写在 `check.py` 的 `MANUAL_RESOLUTIONS` 里：
  - `RIP-STATUS-LEDGER.md:112` 的 `evaluator.rs` → `crates/research-engine/src/capabilities/evaluator.rs`（该行 401 是 `unassessed.push(UnassessedDimension::Reproducibility);`；另一候选 `crates/verification-engine/src/evaluator.rs` 仅 379 行，没有 401 行）
  - `RIP-CORE-EXTRACTION.md:226` 的 `policy.rs` → `crates/context-broker/src/policy.rs`（该行 105 是 `pub fn default_shares() -> Self {`；`crates/tool-engine/src/policy.rs:105` 是 `pub fn as_str(self)`）
  - `RIP-CORE-EXTRACTION.md:265` 的 `lib.rs` → `crates/plugin-runtime/src/lib.rs:248`。
- **畸形写法**。LEDGER 有 17 处把反引号写在了冒号后面（`` `docs/rip3/RIP3-…md`:19 ``），这类仍能被解析（正则容忍冒号两侧的引号），但排版上不一致，建议 #8 顺手统一成 `` `path:19` ``。
- **裸路径不在本卡统计内**。只给路径不给行号的引用（如「`crates/intel-db/src/embed_worker.rs`」）不计入 330。附录 A 给出这类路径的存在性盘点，供后续卡取用。

## 六、关于 NO-TOUCH 门禁的实际状态（必须说明）

本卡写作用域只有 `docs/RIP-CITATION-AUDIT.md` 与 `docs/citation-audit/`，四份被扫描文档全程只读。但「四份文档 sha256 与本卡开工时一致」这一条**无法成立**，原因不在本卡：

| 文档 | 本卡开工时 | 本报告绑定的版本 | 变化原因 |
| --- | --- | --- | --- |
| `docs/RIP-OVERVIEW.md` | `f322a444` 331 行 | `1beac623` 347 行 | #9 正在改写，进行中变过 4 次 |
| `docs/RIP-STATUS-LEDGER.md` | `b76612b0` 547 行 | `e5ecf744` 564 行 | #8 正在改写 |
| `docs/RIP-CORE-EXTRACTION.md` | `3600e609` 656 行 | `3600e609` 656 行 | 未变 |
| `docs/RIP-MODULARIZATION.md` | `07a56d04` 708 行 | `07a56d04` 708 行 | 未变 |

所以本卡把门禁读成：**报告绑定的那份指纹，等于 `check.py` 实际扫描的那一份**（脚本自己会打印，并在扫描期间发生改动时标 `unstable`）。本次四份都是 `unstable: false`，报告数字与扫描内容严格对应。#8/#9 收工后重跑一次即可刷新。

## 附录 A：无行号裸路径的存在性盘点（不计入 330）

同一套解析器跑裸路径，结果如下。多数是「文档已在上下文明写前缀或迁移说明」，不是错；列出来是为了让后续卡一眼看到哪几条需要补全。

| 源文档:行 | 裸路径 | 状态 | 说明 |
| --- | --- | --- | --- |
| `RIP-OVERVIEW.md:79` | `src/lib.rs` | 不唯一 | 本意是 `tests/src/lib.rs`（实测 218 行），原文「`src/lib.rs` 218 行加四个集成测试文件」数字吻合。建议写全 `tests/src/lib.rs` |
| `RIP-OVERVIEW.md:265` | `crates/intel-db/tests/publication_replay.rs` | 不存在 | 文档同句已自陈「当前不存在，实际落在 `crates/knowledge-orchestrator/tests/publication_replay.rs`」，非错 |
| `RIP-OVERVIEW.md:294` | `scripts/rip_doc_ia_check.py` | 不存在 | 文档同句已自陈「未入库，自检用的是 `docs/RIP-DOC-IA-SPEC.md` 第六节内联脚本」，非错 |
| `RIP-STATUS-LEDGER.md:17` | `tmp/LEDGER-backup-before-fix8.md` | 不存在 | 临时备份路径，非仓库文件，合理 |
| `RIP-STATUS-LEDGER.md:238` | `run_manifest.rs` 等 | 同名 2 处 | 原文已明写「已迁移到 `crates/knowledge-orchestrator/`」 |
| `RIP-CORE-EXTRACTION.md:187` | `lib.rs` | 同名 550 处 | 小节语境是 audit-engine，指 `crates/audit-engine/src/lib.rs` |
| `RIP-CORE-EXTRACTION.md:304/306/307/309/312` | `ingestion.rs`/`evidence.rs`/`knowledge_graph.rs`/`context.rs`/`evaluation.rs` | 同名多处 | 同节 299 行已明写「路径前缀都是 `crates/knowledge-contracts/src/`」，五个文件实测全部存在 |
| `RIP-MODULARIZATION.md:140` | `docs/architecture-3.0/audit-f1/04-cargo-topology.md` | 不存在 | 实测该目录下是 `04-dependency-graph.md`，其 §2.2「dev-dep 反向边（必须登记，但不是缺陷）」正是原文所引的定案。建议改文件名 |
| `RIP-MODULARIZATION.md:259` | `src/lib.rs` | 同名 550 处 | 泛指各 crate 的 lib.rs，非精确引用 |

## 附录 B：怎么自证脚本不是空转

本卡做了两轮负控，命令与结果如下，可复跑。

**静态负控**（造一份已知全坏的文档）：

| 造的引用 | 脚本判定 |
| --- | --- |
| `crates/search-engine/src/query.rs:36` | `hit` |
| `crates/search-engine/src/query.rs:99999` | `out-of-range`（行号越界：请求 99999，文件共 771 行） |
| `crates/nonexist-nope/src/ghost.rs:1` | `missing-file` |
| `crates/intel-db/src/embed_worker.rs:19-23` | `missing-file` |
| `evaluator.rs:401` | `missing-file`（解析歧义：同名文件 ambiguous(2)） |

**变异负控**（拿真实文档副本，只改一个字，看是否从绿变红）。基线：CORE 181 命中、0 失效。

| 变异 | 结果 |
| --- | --- |
| `crates/search-engine/src/query.rs:24` → `:99999` | 180 hit + 1 `out-of-range` ✅ |
| `` `SearchEngine`），`:36` `` → `:88888` | 180 hit + 1 `out-of-range` ✅ |
| `crates/workflow-engine/src/lib.rs:37` → `crates/workflow-engine/src/gone.rs:37` | 180 hit + 1 `missing-file` ✅ |
| `` `RTIS_CONTENT_KINDS` 常量（`:71` `` → `:99999` | 180 hit + 1 `out-of-range` ✅ |
| 锚点 `ingest.rs` → `vanished.rs` | 181 hit，不红 —— 见 5.4 第一条，就近回退所致 |

## 附录 C：交回的三条清单

按卡面「发现的失效引用写成清单交回，不要自己去改别人文档」，本卡只读四份文档，未作任何修改。交回三条：

1. **必修**：`docs/RIP-MODULARIZATION.md:559` 的 `crates/intel-db/src/embed_worker.rs:19-23` 指向已迁移路径（见第三节），文件已不在该目录，建议改成 `crates/knowledge-orchestrator/src/embed_worker.rs:19-23`。
2. **建议修**：`docs/RIP-MODULARIZATION.md:140` 引的 `docs/architecture-3.0/audit-f1/04-cargo-topology.md` 不存在，实际文件名是 `04-dependency-graph.md`，其 §2.2 就是原文所引的 dev-dep 定案。
3. **排版**：`docs/RIP-STATUS-LEDGER.md` 有 17 处反引号写在冒号后的畸形引用（`` `path`:19 ``），建议统一成 `` `path:19` ``，便于后续机器化核验与编辑器跳转。
