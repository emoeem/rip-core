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
| 引用 `F3-DEP-01…11` 作为 F3 的既有结论 | `docs/architecture-3.0/audit-f3/` 只有 `proposal-A-registry-plane.md`、`proposal-B-files-first.md`、`kernel-manifest-baseline.json`、`kernel-src-baseline.json`、`proposals/`、`verify/`。`grep -rn "F3-DEP" docs/` 除本目录外为空 | 删除全部伪引用，候选库标注「本卡建议，待 F4 打分」 |
| 引用「F3 判 Cognee/Onyx/Dify 维度 1/4/12/13/14/18」 | 全仓 `grep -rln "Cognee\|Onyx\|Dify" docs/` 只命中 `SESSION-HANDOFF.md`、`AI-KNOWLEDGE-ARSENAL-READINESS-2026-11-27.md`、若干 nuclei JSON——没有「维度 1/4/12…」这套编号 | 删除 |
| 引用「F2-DEP 裁决」与「§4.3 的替代路线」 | 本文档集里没有 `F2-DEP` 章节，`00-index.md` 也没有 §4.3 | 改为指向实际存在的 `04-self-built-rationale.md` §3 |
| 统计写 `已有依赖 7 / 保留自研 26 / 缺失 6` | 机器复算为 `8 / 27 / 5`（§2.1） | 全部文档同步修正 |

**教训**：盘点类文档的每一个计数、每一个编号引用，都必须有一条能复跑的命令支撑。手写汇总数会漂。这就是 C6 + C7 两条检查器存在的原因。
