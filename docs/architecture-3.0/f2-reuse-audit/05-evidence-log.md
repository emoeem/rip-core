# F2 · 取证台账（a1–a3）

每条结论背后的可复跑命令与原始输出。**所有输出都是在本 worktree（`REQ-2026-002-02-84e65879`，基线 `main @ 2518b001`）实测的**，不是引用别处文档。

复跑方式：`cd <worktree> && <命令>`。

---

## §1 a1 · 九类注册类型

### E1.1 九类词表（权威定义）

```
$ grep -c '"tool",\|"plugin",\|"skill",\|"workflow",\|"mcp_gateway",\|"connector",\|"parser",\|"model_provider",\|"evaluator",' crates/registry-plane/src/model.rs
19
```

19 = 9（`KINDS` 数组）+ 9（`as_str()` match 臂）+ 1（`parse()` 里 `KINDS.join("/")` 的错误文案引用）。九类确实在 `model.rs:74-84` 定义。

```
$ grep -c "'tool','plugin','skill','workflow'" migrations/035_registry_entry.sql
1
```

SQL CHECK 与 Rust 词表同源（`035:33-35`）。

### E1.2 九类的生产写入方

```
$ grep -rn "INSERT INTO workflow_definition" --include=*.rs crates/
crates/workflow-engine/src/store.rs:177
crates/workflow-engine/src/store.rs:471

$ grep -rn "INSERT INTO skill" --include=*.rs crates/
（空）

$ grep -rn "McpGateway\|mcp_gateway" --include=*.rs crates/mcp-server/src/ crates/tool-registry/src/
（空）

$ grep -rn "ModelProvider" --include=*.rs crates/ | grep -v registry-plane
（空）
```

### E1.3 connector 空壳

```
$ ls crates/registry-plane/src/connector/
mod.rs

$ grep -n "NoopTransport" crates/registry-plane/src/connector/mod.rs
14://! 一个 [`NoopTransport`]，让契约测试与 a5 的 round-trip 断言可执行。
285:pub struct NoopTransport;
287:impl ConnectorTransport for NoopTransport {

$ ls crates/registry-plane/src/connector/ | wc -l
1
```

### E1.4 evaluator 有实现但不 impl L1 trait

```
$ wc -l crates/research-engine/src/capabilities/evaluator.rs
437 crates/research-engine/src/capabilities/evaluator.rs

$ ls crates/research-engine/src/capabilities/
citation.rs  discovery.rs  evaluator.rs  extraction.rs  mod.rs  planner.rs  synthesis.rs  verification.rs

$ wc -l crates/research-engine/src/capabilities/*.rs | tail -1
 1425 总计

$ grep -rn "Evaluation for" --include=*.rs crates/
（空）
```

`evaluator.rs:1-25` 头注逐条列出六项结构检查 + 三项显式未评估（`accuracy` / `source_quality` / `reproducibility`）。

### E1.5 `035` 头注漂移

```
$ head -1 migrations/035_registry_entry.sql
-- 035_registry_entry.sql —— L2 Capability Plane 统一注册项（F3 提案稿，未入 migrations/）

$ ls migrations/035_registry_entry.sql
migrations/035_registry_entry.sql

$ ls migrations/*.sql | sed 's|migrations/||' | cut -c1-3 | tr '\n' ' '
001 002 ... 044 045
```

编号连续无缺，035 确已在 `migrations/`。

---

## §2 a2 · 盘点表与「保留自研」判据

### E2.1 47 行分层与结论分布（机器复算，非手写）

```
$ python3 - <<'PY'
import re
from collections import Counter
rows=[l for l in open('docs/architecture-3.0/f2-reuse-audit/01-inventory.md',encoding='utf-8') if l.startswith('| F2-L')]
c=Counter(); lay=Counter()
for r in rows:
    cells=[x.strip() for x in re.split(r'(?<!\\)\|', r) if x.strip()]
    c[cells[4].strip('`')]+=1
    lay[re.match(r'F2-(L[0-3])-',cells[0]).group(1)]+=1
print("rows",len(rows)); print(dict(c)); print(dict(sorted(lay.items())))
PY
rows 47
{'保留自研': 27, '已有依赖': 8, '建议替换': 4, '缺失': 5, '建议参考设计': 3}
{'L0': 8, 'L1': 15, 'L2': 17, 'L3': 7}
```

**这条输出的意义**：47 = 27+8+4+5+3，且 8+15+17+7 = 47。手写统计曾两次算错（v1 写 `已有依赖 7`、`保留自研 26`、`缺失 6`），改为机器复算后修正。**本文档里的所有计数都以此条命令为准。**

### E2.2 候选 crate 的 lock/vendor 实况

```
$ for c in text-splitter calamine petgraph backon fd-lock lol_html thiserror serde_yaml_ng; do
    printf "%-16s lock=%s vendor=%s\n" "$c" \
      "$(grep -c "name = \"$c\"" Cargo.lock)" "$(ls -d vendor/$c* 2>/dev/null | wc -l)"
  done
text-splitter    lock=0 vendor=0
calamine         lock=0 vendor=0
petgraph         lock=0 vendor=0
backon           lock=0 vendor=0
fd-lock          lock=0 vendor=0
lol_html         lock=0 vendor=0
thiserror        lock=2 vendor=4
serde_yaml_ng    lock=1 vendor=1
```

**结论**：4 个「建议替换」项里，`serde_yaml_ng` 与 `thiserror` **零依赖增量**（已在 lock + vendor），`petgraph` 与 `backon` **需要 vendor 增量**。这条直接决定了 `03-replacements.md` §6 的优先级排序。

### E2.3 thiserror 的来源

```
$ grep -A1 'name = "thiserror"' Cargo.lock | grep version
version = "1.0.69"
version = "2.0.21"

$ ls -d vendor/thiserror*
vendor/thiserror  vendor/thiserror-1.0.69  vendor/thiserror-impl  vendor/thiserror-impl-1.0.69

$ grep -m1 "^version" vendor/thiserror/Cargo.toml
version = "2.0.21"

$ grep -rn "thiserror" vendor/async-openai/Cargo.toml vendor/chromiumoxide/Cargo.toml
vendor/async-openai/Cargo.toml:56:    "dep:thiserror",
vendor/async-openai/Cargo.toml:310:    "dep:thiserror",
vendor/async-openai/Cargo.toml:445:[dependencies.thiserror]
vendor/chromiumoxide/Cargo.toml:177:[dependencies.thiserror]

$ grep -rn "thiserror" Cargo.toml crates/*/Cargo.toml workers/*/Cargo.toml
（空——workspace 内零直接声明）
```

`vendor/thiserror/Cargo.toml` 的 `[features]` 只有 `default = ["std"]` / `std = []`，无重型 feature 可剥。

### E2.4 手写错误 impl 规模

```
$ printf "Display=%s Error=%s files=%s\n" \
    "$(grep -rn 'impl std::fmt::Display for\|impl fmt::Display for' --include=*.rs crates/ | grep -v /tests/ | wc -l)" \
    "$(grep -rn 'impl std::error::Error for' --include=*.rs crates/ | grep -v /tests/ | wc -l)" \
    "$(grep -rln 'impl std::fmt::Display for\|impl fmt::Display for' --include=*.rs crates/ | grep -v /tests/ | wc -l)"
Display=109 Error=38 files=66
```

### E2.5 全仓 `pub trait` 数量（「不改契约」的基线）

```
$ grep -rn "pub trait " --include=*.rs crates/ | grep -v /tests/ | wc -l
42
```

42 个 `pub trait` 签名一处不动，是 `00-index.md` §4 第 2 条硬边界。

---

## §3 a3 · 四项替换的可验证前提

### E3.1 YAML：同 crate 已有 serde_yaml_ng

```
$ grep -n "serde_yaml" crates/rtis-kit/Cargo.toml
18:serde_yaml_ng = { workspace = true }

$ grep -rn "serde_yaml_ng::" --include=*.rs crates/rtis-kit/src/
crates/rtis-kit/src/task.rs:294
crates/rtis-kit/src/task.rs:1900

$ grep -A1 'name = "serde_yaml_ng"' Cargo.lock | head -2
name = "serde_yaml_ng"
version = "0.10.0"
```

### E3.2 YAML：手写实现会打破的那条测试输入确实是非法的

测试 `skips_indented_and_colonless_lines` 的输入含 `  nested: y` 与 `novalue`。用标准 YAML 解析器验证：

```
$ python3 -c "
import yaml
t='''name: x
  nested: y
novalue
role: recon
'''
try: print(yaml.safe_load(t))
except Exception as e: print('ERR:', type(e).__name__, str(e)[:200])
"
ERR: ScannerError mapping values are not allowed here
  in "<unicode string>", line 2, column 9:
      nested: y
            ^
```

**结论**：手写实现是**容错**的（跳过坏行），严格 YAML 解析会整体 `Err`。这直接决定了 `03-replacements.md` §1.5 必须给「方案 A（先 yaml 后回退手写）」而不是直接换。

### E3.3 图算法：三处的实际形态

```
$ grep -c "#\[test\]" crates/plugin-runtime/src/deps.rs
2
$ grep -c "#\[test\]" crates/workflow-engine/src/validate.rs
11

$ grep -n "fn cycle_detection_reports_closed_path_with_cycle_word\|fn self_loop_is_reported_as_cycle" crates/workflow-engine/src/validate.rs
427:    fn cycle_detection_reports_closed_path_with_cycle_word() {
459:    fn self_loop_is_reported_as_cycle() {

$ grep -n "fn self_dependency_is_cycle\|fn requires_entry_format_documented" crates/plugin-runtime/src/deps.rs
384:    fn requires_entry_format_documented() {
397:    fn self_dependency_is_cycle() {
```

`collab.rs:394 check_dependency_chain` 的递归 CTE（`WITH RECURSIVE chain(claim_id, dep, depth) ... WHERE chain.depth < 64`）**在 DB 内执行**，不读进内存 → 明确排除在 petgraph 替换范围外。

### E3.4 backoff：必须保留自研的三个接口

```
$ grep -n "pub fn \|pub async fn " crates/wsw-runtime/src/fuzz/backoff.rs
39:    pub fn new(base_delay_ms: u64, max_delay_ms: u64) -> Self
49:    pub fn is_disabled(&self) -> bool
54:    pub fn delay_for(&self, streak: u32, retry_after: Option<Duration>) -> Duration
74:    pub fn on_limited(&self, retry_after: Option<Duration>) -> Duration
97:    pub fn streak(&self) -> u32
102:    pub fn on_success(&self)
107:    pub fn remaining(&self) -> Duration
122:    pub async fn wait_ready(&self, cancel: &tokio::sync::watch::Receiver<bool>) -> bool

$ grep -c "#\[test\]" crates/wsw-runtime/src/fuzz/backoff.rs
5
```

`backon` 无 `remaining()`、无 `wait_ready(cancel)`、无「`not_before` 只推后不提前」的合并语义（`:88-95` 注释原文「只推后不提前：并发在途的多个 429 取最保守的那个」）。

---

## §4 机器检查器运行结果

```
$ cd docs/architecture-3.0/f2-reuse-audit && python3 verify/f2_inventory_check.py
[PASS] C1  9/9 类全部出现
[PASS] C2  47 行结论值全部合法
[PASS] C3  47 行 × 6 列；分层 {'L0': 8, 'L1': 15, 'L2': 17, 'L3': 7}
[PASS] C4  4/4 项在 03 有 crate + file + 行
[PASS] C5  27/27 项在 04 有判据
[PASS] C7  无伪编号引用
[PASS] C6  32 处 file:line 引用全部有效

7/7 passed
```

## §4.1 七条检查的变异负控（每条都证明能判红）

「跑通」不等于「检查有效」。下表对每条检查都做了一次**故意写坏**的变异，确认它 FAIL，再复原确认 PASS。原始输出见 `verify/f2-verify-result.txt`。

| 检查 | 变异动作 | 期望 | 实测 |
|---|---|---|---|
| C1 | `02-registry-kinds.md` 里把 `` `connector` `` 改成 `` `CONN_X` `` | FAIL，报缺 connector | `[FAIL] C1 缺 ['connector']` ✓ |
| C2 | 把 `F2-L0-sqlite-migrate` 行的结论单元格改成 `` `TBD` `` | FAIL，点名该行 | `[FAIL] C2 越界 [('TBD', 'F2-L0-sqlite-migrate')]` ✓ |
| C3 | 删掉 `F2-L3-observability` 整行 | FAIL，报 46≠47 | `[FAIL] C3 行数 46 != 47` ✓ |
| C4 | `03-replacements.md` 里把 `petgraph` 改成 `PETGRAPH_X` | FAIL，报未提 petgraph | `[FAIL] C4 03 未提 petgraph` ✓ |
| C5 | `04-self-built-rationale.md` 里把 `F2-L0-sqlite-pool` 改成 `F2-L0-REMOVED` | FAIL，点名缺失项 | `[FAIL] C5 04 缺 ['F2-L0-sqlite-pool']` ✓ |
| C6a | `deps.rs:347` → `deps.rs:99999`（行号越界） | FAIL，报文件行数 | `[FAIL] C6 deps.rs:99999 越界（文件 403 行）` ✓ |
| C6b | `sniff.rs:221` → `nosuch.rs:221`（文件不存在） | FAIL，报文件不存在 | `[FAIL] C6 文件不存在 crates/document-router/src/nosuch.rs` ✓ |
| C7 | `00-index.md` 末尾追加「见 F3-DEP-07 的结论」 | FAIL，报仍含伪编号 | `[FAIL] C7 00-index.md: 仍含 F3-DEP-` ✓ |

**7/7 条检查全部具备判别力。**

## §4.2 C6 曾经查漏一半，是变异测试发现的

C6 的第一版正则是 `` `(crates/...\.rs):(\d+)` ``——要求引用**以反引号收尾**。而盘点表里的实际形态大量是：

```
`crates/plugin-runtime/src/deps.rs:347 fn dfs`（`:343` 调用）
`crates/workflow-engine/src/validate.rs:279 fn dfs`（三色标记）
```

即「反引号内有函数名」。第一版正则只匹配到 14 处（全部是反引号紧跟行号的形态），**漏掉了另外 18 处**。

第一次变异（把 `deps.rs:347` 改成 `:99999`）**没有变红**——因为那处引用不在匹配范围内。这才暴露缺陷。

修正：去掉正则尾部的反引号约束，改为 `(crates/...\.rs):(\d+)(?:-(\d+))?`。匹配数从 14 → 32，再跑同一变异即变红。

**这条记在这里的意义**：如果只跑「全绿」就交付，C6 会以「32 处引用全部有效」的假象通过，而实际上有一半引用从未被验证过。变异负控是唯一能发现这种「检查器自身失效」的手段。

## §4.3 C7 的豁免规则

C7 检查 `F3-DEP-` / `F2-DEP-` 这类**在仓库其它文档里不存在的编号体系**。上一版文档里有 `F3-DEP-01` 到 `F3-DEP-11` 的引用，而 `grep -rn "F3-DEP" docs/` 除本目录外为空 → 属编造。

本版已全部删除，只在 `00-index.md` §2 的「更正」段落里以明示方式提到。C7 对含「更正」/「伪引用」/「已从全部文档删除」的行豁免，这样「记录自己犯过的错」不会被检查器判红。

---

## §5 一次必须记录的自我更正

本卡在 v1 犯过一个错，记在这里防止复发：

| 错误 | 事实 | 修正 |
|---|---|---|
| 引用 `F3-DEP-01…11` 作为 F3 的既有结论 | **第一次修正的判断本身是错的**：F3 的编号真实存在，见 §5.1 | 见 §5.1（改为保留分歧，交 F4） |
| 引用「F3 判 Cognee/Onyx/Dify 维度 1/4/12/13/14/18」 | 全仓 `grep -rln "Cognee\|Onyx\|Dify" docs/` 只命中 `SESSION-HANDOFF.md`、`AI-KNOWLEDGE-ARSENAL-READINESS-2026-11-27.md`、若干 nuclei JSON——没有「维度 1/4/12…」这套编号 | 删除 |
| 引用「F2-DEP 裁决」与「§4.3 的替代路线」 | 本文档集里没有 `F2-DEP` 章节，`00-index.md` 也没有 §4.3 | 改为指向实际存在的 `04-self-built-rationale.md` §3 |
| 统计写 `已有依赖 7 / 保留自研 26 / 缺失 6` | 机器复算为 `8 / 27 / 5`（§2.1） | 全部文档同步修正 |

**教训**：盘点类文档的每一个计数、每一个编号引用，都必须有一条能复跑的命令支撑。手写汇总数会漂。这就是 C6 + C7 两条检查器存在的原因。

### §5.1 第二次更正：第一次「伪编号」判定被推翻

第一次修正时我断言「`F3-DEP-xx` 是伪编号、F3 没有依赖候选清单」，并据此把 6 个库名改标成「本卡自己的建议」。**这个断言错了，现已撤回。**

错因是核查范围不够——我只在自己分支里查：

```bash
$ ls docs/architecture-3.0/            # 本卡 worktree
# ... audit-f1 audit-f3 audit-f4 audit-f5 audit-f7 audit-f8 f2-reuse-audit
$ grep -rn "F3-DEP" docs/              # 除本目录外为空
```

但 F2 与 F3 是**并行 worktree**，各自跑在独立分支上。F3 的产物在自己的分支：

```bash
$ git worktree list | grep REQ-2026-002-03
/media/emo/code/pensting/rip-core/.agents/worktrees/REQ-2026-002-03-3ee1eaf6  58910f1d [task/REQ-2026-002-03-3ee1eaf6]
$ ls /media/emo/code/pensting/rip-core/.agents/worktrees/REQ-2026-002-03-3ee1eaf6/docs/architecture-3.0/f3-benchmark/
00-index.md  01-matrix.md  02-cognee.md  03-onyx.md  04-dify.md  05-ragflow.md
06-ecosystem-candidates.md  07-boundary-rules.md  08-evidence-log.md  verify
$ grep -oE 'F3-DEP-[0-9]+' .../06-ecosystem-candidates.md | sort -u | wc -l
18
```

`F3-DEP-01` … `F3-DEP-18` 全部真实存在。18 条的裁决分布：**依赖 6**（text-splitter / calamine / petgraph / backon / fd-lock / lol_html）、**延后 3**（fastembed / camino / comrak 升级）、**拒绝 9**（sqlite-vec / usearch / oxigraph / fs2 / pulldown-cmark / scraper / tantivy / stix / fs4）。

**教训（比 §5 那条更硬）**：跨卡引用核实必须跨 worktree。并行开发的另一张卡的产物不在你的分支上，`ls` 自己的目录看不到它，「查不到」不等于「不存在」。我把「我这边查不到」直接推成「对方编造」，这是核查方法上的越界——否定一个引用之前，必须先确认自己看过对方真正的落盘位置。

### §5.2 撤回伪引用后，两处实质分歧仍保留

F3 判 `F3-DEP-03 petgraph` 与 `F3-DEP-07 backon` 为「依赖」，本卡判「倾向保留 / 倾向不实施」。分歧不是靠「谁引用谁」解决的，各有实测理由：

| 项 | F3 落点 | 本卡实测 | 处置 |
|---|---|---|---|
| `petgraph` | 「替换 `collab.rs:393-417` 的递归 CTE + 深度帽 64」 | `collab.rs:394 check_dependency_chain` 收 `&rusqlite::Connection`，判环在 SQL `WITH RECURSIVE ... WHERE chain.depth < 64` 内完成，**无 Rust 侧图结构**；换库需先把 `task_claim` 全量拉进内存重建图 | 该处不可换，详见 `03-replacements.md` §2.5。可换范围仅 `deps.rs:347`、`validate.rs:279` 两处 |
| `backon` | 「替换 `backoff.rs:150` 的 fuzz 专用实现」 | `backoff.rs` 共 209 行，`:138` 起是 `mod tests`，`:150` 是 `assert_eq!(g.delay_for(4, None), ...)` 测试断言；实现在 `:54 / :75 / :107 / :122` | 方向一致但落点指向测试；可换范围仅 `delay_for` 纯计算段，详见 `03-replacements.md` §3.5 |

两条分歧都写进正文并交 F4 打分裁决，不在文档里含糊带过。

### §5.3 C7 因这次更正被重写（判据从「禁止出现」改为「必须可解析」）

撤回伪引用后重跑检查器，C7 立刻报红：

```
[FAIL] C7  00-index.md: 仍含 F3-DEP-; 00-index.md: 仍含 F3-DEP-;
           01-inventory.md: 仍含 F3-DEP-; 03-replacements.md: 仍含 F3-DEP-;
           03-replacements.md: 仍含 F3-DEP-
```

这是判据本身错了，不是文档错了：C7 原逻辑是「文档里出现 `F3-DEP-` 就判红」（第一版以为这套编号是编造的）。既然编号真实存在，**正确的引用反被拦下**。

改成「必须可解析」：文中每个 `F3-DEP-NN` 都要能在 F3 的真实产物里找到，找不到才算伪引用。

```python
F3_CANDIDATES_REL = "docs/architecture-3.0/f3-benchmark/06-ecosystem-candidates.md"
F3_ID_RE = re.compile(r"F3-DEP-\d+")

def _f3_candidate_ids() -> set[str]:
    found: set[str] = set()
    candidates = [REPO / F3_CANDIDATES_REL]
    # 本卡可能就住在 .agents/worktrees/<card>/ 里，此时 worktree 根下没有
    # .agents/ 目录，需要沿父目录上溯找到主仓，再从主仓找并行 worktree。
    for ancestor in [REPO, *REPO.parents]:
        wt_root = ancestor / ".agents" / "worktrees"
        if wt_root.is_dir():
            candidates.extend(sorted(wt_root.glob(f"*/{F3_CANDIDATES_REL}")))
            break
    for p in candidates:
        if p.is_file():
            found |= set(F3_ID_RE.findall(p.read_text(encoding="utf-8")))
    return found
```

两处实现细节都是实测踩出来的：

1. **找不到清单要判红，不能判绿**。第一版只查 `REPO / F3_CANDIDATES_REL`，在 worktree 里跑时该路径不存在，`known` 为空集，于是「所有引用都无效」或「无引用可查」都容易被写成静默通过。现在显式 `check("C7", False, "找不到 F3 候选清单…")`——**校验器读不到被校验对象时必须失败**，这是 fail-closed。
2. **必须上溯找 `.agents/worktrees/`**。本卡 worktree 在 `.agents/worktrees/REQ-2026-002-02-84e65879/`，其自身根下没有 `.agents/`；`REPO.parents` 上溯才找到主仓，再 glob 到并行 worktree 的 F3 产物。

改后实测：

```
[PASS] C7  18 个 F3-DEP 编号可解析，引用全部有效
```

### §5.4 判据重写后必须重做变异负控（否则是假绿）

C7 判据变了，原来的变异用例（「追加 F3-DEP-07」）已不适用——`F3-DEP-07` 现在是合法引用，追加它当然不会红。**判据改了不重做负控，等于用旧证据给新代码背书。**

新负控：编造一个不存在的编号。

```
$ printf '\n> 见 F3-DEP-99 的裁决。\n' >> 00-index.md
[FAIL] C7  00-index.md:88 引用 F3-DEP-99 不在 F3 产物里
$ # 复原
[PASS] C7  18 个 F3-DEP 编号可解析，引用全部有效
```

同时把 C1–C6 全部重跑一遍，确认这次改动没碰坏别的判据（过程中我自己有两次变异选错了对象，记录在 §5.5）。

| 检查 | 变异动作 | 实测输出 |
|---|---|---|
| C1 | `02-registry-kinds.md` 里 `` `connector` `` → `` `CONN_X` `` | `[FAIL] C1 九类注册类型齐备；缺 ['connector']` |
| C2 | 首个结论单元格 → `` `TBD` `` | `[FAIL] C2 越界 [('TBD', 'F2-L0-sqlite-migrate')]` |
| C3 | 真删 `F2-L3-observability` 整行 | `[FAIL] C3 行数 46 != 47` |
| C4 | `03` 里 `petgraph` → `PETGRAPH_X` | `[FAIL] C4 03 未提 petgraph` |
| C5 | `04` 里 `F2-L0-sqlite-pool` → `F2-L0-REMOVED` | `[FAIL] C5 04 缺 ['F2-L0-sqlite-pool']` |
| C6a | `deps.rs:347` → `deps.rs:99999` | `[FAIL] C6 越界（文件 403 行）` |
| C6b | `validate.rs:279` → `nosuch.rs:279` | `[FAIL] C6 文件不存在 crates/workflow-engine/src/nosuch.rs` |
| C7 | 追加 `F3-DEP-99` | `[FAIL] 引用 F3-DEP-99 不在 F3 产物里` |

全部复原后 `7/7 passed`。

### §5.5 两次变异选错对象（记下来，因为它差点让我误判判据失效）

第一次跑 C1 负控时我把 `` `connector` `` 改在 `01-inventory.md`，结果 `[PASS]`。当时第一反应是「C1 判据退化了」，查实现才发现 C1 读的是 `02-registry-kinds.md`——**我改错了文件**。改到正确文件后立刻判红。

第二次跑 C3 负控时我只把行首 ID 改成 `F2-L3-OBS_X`，行还在，行数仍 47，所以 `[PASS]`。C3 判的是**行数**不是 ID 集合，必须真删一整行才触发。

**教训**：变异负控出绿时，先怀疑自己的变异选错了对象（文件错、维度错），再怀疑判据失效。两次都是我的操作错，判据本身没问题。但反过来说——如果我没查实现就直接下结论「判据坏了」并去改检查器，就会把一条好的检查改成假的。

## §6 全量检查器运行结果（C1–C8）

```bash
cd docs/architecture-3.0/f2-reuse-audit
python3 verify/f2_inventory_check.py
```

实测输出：

```
[PASS] C1  9/9 类全部出现
[PASS] C2  47 行结论值全部合法
[PASS] C3  47 行 × 6 列；分层 {'L0': 8, 'L1': 15, 'L2': 17, 'L3': 7}
[PASS] C4  4/4 项在 03 有 crate + file + 行
[PASS] C5  27/27 项在 04 有判据
[PASS] C7  18 个 F3-DEP 编号可解析，引用全部有效
[PASS] C8  9 个 F3 键全部对齐；映射到本表 13 个真实键 + 1 个无对应项
[PASS] C6  38 处 file:line 引用全部有效

8/8 passed
```

（C6 排在末尾输出，因为它在 `main()` 里以 `c6(a.verbose)` 单独调用、不在 `fns` 字典里。）

## §7 F3 键对齐：本卡欠 F3 的一次对齐（补做）

F3（`REQ-2026-002-03`，并行 worktree）在 `docs/architecture-3.0/f3-benchmark/01-matrix.md` §3 开头原文声明：

> `F2-<layer>-<slug>` 是本卡定义的**稳定键**。F2（`t-84e65879`）产出盘点表后按同一键对齐一次；若 F2 换了键名，以本表 `(crate, capability)` 二元组做对齐锚点，不依赖编号字面。

**本卡第一轮交付漏了这次对齐**：`00-index.md` §2 只写了「F3 回答『有什么』，本卡回答『现在是什么』」，没有处理键名映射。这不是 F3 的问题——它把对齐责任明确交给了 F2。

发现路径：F3 进入「待测试」后，其 a3 需要 F2 的键才能验证；按 F3 声明的键逐个 `grep` 才发现 9 个里 7 个对不上。

```bash
cd docs/architecture-3.0/f2-reuse-audit
for k in F2-L1-chunking F2-L1-parse F2-L2-workflow F2-L1-embedding \
         F2-L0-retry F2-L0-lock F2-L0-path F2-L1-retrieval F2-L1-stix; do
  printf "%-20s %s\n" "$k" "$(grep -c "| $k |" 01-inventory.md)"
done
```

实测（对齐前）：

```
F2-L1-chunking       1     ← 对得上
F2-L1-embedding      1     ← 对得上
F2-L1-parse          0
F2-L2-workflow       0
F2-L0-retry          0
F2-L0-lock           0
F2-L0-path           0
F2-L1-retrieval      0
F2-L1-stix           0
```

对齐结果写进 `06-f3-key-alignment.md`，9 个键映射到本表 **13 个真实键 + 1 个「无对应项」**，并新增 C8 固化。

### §7.1 手写数字与实测不符，第二次犯同类错误

`06-f3-key-alignment.md` 初稿我手写「映射到 11 个真实键」，机器复算是 **13**（`parse` 拆 3、`workflow` 拆 2、`retrieval` 拆 3 → 1+1+3+2+1+1+0+3+1=13）。按机器值改。

这与 §5 记录的错误同类：**手写统计量必须由机器复算覆盖**，否则数字自己会漂。C8 的输出里直接打真实键计数，就是为了让这个数永远由机器给出。

### §7.2 负控 A 第一次没变红：判据真漏了（与 §5.5 不同，这次是判据的问题）

第一版 C8 用严格正则 `F2-L[0-3]-[a-z0-9-]+` 提取真实键。注入 `F2-L1-parse-dispatch` → `F2-L1-NOSUCH` 后**判据返回 PASS**，计数只是从 13 悄悄降到 12。

根因：`NOSUCH` 含大写，严格正则匹配不到，该 token 被**静默忽略**——把写错的键当不存在，等于给错字开后门。

修法：在严格正则之外再跑一遍宽松正则 `F2-L[0-3]-[A-Za-z0-9_-]+`，任何 F2 形态的 token 只要不被严格正则完整覆盖，直接判红（`含不合规键`）。修完重跑同一变异 → 红。

四个负控实测（全部还原后复跑绿）：

| 轮 | 注入 | 实测输出 |
|---|---|---|
| A | `F2-L1-parse-dispatch` → `F2-L1-NOSUCH` | `[FAIL] §0 F2-L1-parse 行含不合规键 ['F2-L1-NOSUCH']; §0 声明 8 个键，应为 9; §0 漏 F3 键 ['F2-L1-parse']` |
| B | `F2-L1-chunking` → `F2-L1-nothere` | `[FAIL] §0 F2-L1-chunking → F2-L1-nothere 不在 01 盘点表` |
| C | 删掉 `F2-L1-stix` 整行 | `[FAIL] §0 声明 8 个键，应为 9; §0 漏 F3 键 ['F2-L1-stix']` |
| D | 「无对应项」行编 `F2-L0-phantom` | `[FAIL] §0 F2-L0-path → F2-L0-phantom 不在 01 盘点表` |

**与 §5.5 的区别**：§5.5 两次是我变异选错对象（改错文件、改错维度），判据本身是好的；这次是判据的字符集盲区，**判据真的漏了**。两种情况的表象一样（都出绿），处理方式相反——所以出绿时必须先查实现再定性。

**教训**：解析型判据的「抓不到」和「通过」长得一模一样。只测正例不够，必须测「错字也红」。

## §8 给 F3-DEP-12 camino 的实测裁决（路径处理无隐患）

F3 把 camino 标为「延后：仅当 F2 判『路径处理有隐患』时引入」。实测**无隐患**，故本表不为此新增能力项（`F2-L0-path` 无对应项）。

```bash
grep -rn "\.to_str()" --include=*.rs crates/ | grep -v "/tests/" | wc -l   # 53
```

53 处按失败模式分三类：

| 形态 | 处数 | 非 UTF-8 时行为 |
|---|---|---|
| `and_then(|e| e.to_str())` | 45 | 返回 `None`，调用处判否 → **跳过** |
| `ok_or_else(...)` | 4（1 处与 `and_then` 重叠） | 返回 `Err` → **报错** |
| 其余（两者都无） | 5 | 逐条核实，均 fail-closed |

复算：45 + 4 − 1 + 5 = 53 ✅

「其余 5 处」逐条：

1. `crates/tool-engine/src/adapter/native_rust.rs:1603` — `path.file_name()?.to_str()?.to_string()`，`?` 在 `filter_map` 内提前返回 `None`，该条目被跳过。
2. `crates/tool-engine/src/bin/rp-semgrep-guard.rs:51` — 位于 `#[cfg(not(unix))]` 分支，Linux 不参与编译；实际走 `:46-48` 的 `OsStrExt::as_bytes()` 逐字节。
3. `crates/tool-engine/src/bin/rp-semgrep-guard.rs:287` — `args[0].to_str() != Some("--output")`，命令行参数匹配，非路径。
4. `crates/wsw-runtime/src/listener/handler.rs:736`、`:770` — `v.to_str().unwrap_or("<binary>")`，JSON 值展示，非路径。

另有 40 处 `to_string_lossy()` 用于日志/JSON 输出，不参与文件定位与哈希。

**结论**：路径处理在「失败即跳过或报错」形态下闭合，无「静默返回错误路径」的位置 → camino 无收益，`F3-DEP-12` 判不引入。

## §9 C6 区间 start 盲区加固（测试环节补做，清单项 c4-e0e2）

§4.2 记过一次 C6 的漏（正则漏匹配一半引用）。这次是**同一判据的第二类漏**：匹配范围对了，但**校验维度少了一端**。

### §9.1 缺陷形态

```python
n  = sum(1 for _ in p.open("rb"))
hi = int(end) if end else start          # 只取末端
if start < 1 or hi > n:                  # start 只在 <1 时被拦
```

区间形态 `file.rs:START-END` 里，**START 越界而 END 合法**时两个条件都不成立：

- `start < 1` 不成立（999999 ≥ 1）
- `hi > n` 不成立（END=63 在 249 行内）

→ 直接放过。实测注入 `crates/rtis-kit/src/skill.rs:999999-63` 后 C6 判 `[PASS] 38 处 file:line 引用全部有效`，EXIT=0。

### §9.2 修法（一行 + 注释）

```diff
             n = sum(1 for _ in p.open("rb"))
             hi = int(end) if end else start
-            if start < 1 or hi > n:
+            # 区间形态 `file.rs:START-END` 必须同时校验两端：只校验 END 会放过
+            # START 越界而 END 合法的引用（如 skill.rs:999999-63），历史盲区。
+            if start < 1 or hi > n or start > hi:
                 problems.append(...)
```

`start > hi` 一并堵住「两端各自合法但顺序写反」（`:63-15`）——那种引用指向的区间是空的，同样是失锚。

### §9.3 六个变异负控（含一个跨文档证明）

| # | 注入位置 | 变异 | 实测 |
|---|---|---|---|
| 1 | `03-replacements.md` | `skill.rs:15-63` → `:999999-63`（**本次修的盲区**） | `[FAIL] C6 … skill.rs:999999-63 越界（文件 249 行）` ✓（加固前为 PASS） |
| 2 | `03-replacements.md` | `deps.rs:347` → `:99999`（单行越界） | `[FAIL] C6 … deps.rs:99999 越界（文件 403 行）` ✓ |
| 3 | `03-replacements.md` | `deps.rs:347` → `nosuch.rs:347`（文件不存在） | `[FAIL] C6 … 文件不存在 crates/plugin-runtime/src/nosuch.rs` ✓ |
| 4 | `03-replacements.md` | `skill.rs:15-63` → `:63-15`（start>end） | `[FAIL] C6 … skill.rs:63-15 越界（文件 249 行）` ✓ |
| 5 | `01-inventory.md` | `pool.rs:1-15` → `:99999-15`（跨文档，证明不只对 03 生效） | `[FAIL] C6  01-inventory.md: … pool.rs:99999-15 越界（文件 350 行）` ✓ |
| 6 | `06-f3-key-alignment.md` | `native_rust.rs:1603` → `:999999` | `[FAIL] C6  06-f3-key-alignment.md: … 越界（文件 1885 行）` ✓ |

六次变异全部就地复原；复原后全量 `8/8 passed` EXIT=0，`git status` 仅剩检查器与本文件两处改动。原始输出见 `verify/f2-verify-result.txt`。

### §9.4 为什么这次不是「修文档让它变绿」

被改的是**判据的判别力**，不是被检查的引用：文档里 38 处引用一个字符没动，加固前后都判绿——差别只在「将来有人补一条 `crates/x.rs:2000-10` 时会不会被抓到」。

这也解释了 §4.2 与 §9 的关系：C6 两次失效（第一次漏匹配、第二次漏维度）都是**只在变异下才暴露**。所以本目录的规矩是：**改判据必须重做变异负控**，正例全绿不构成证据。
