# 01 · 前后两次执行一致性（a1）

> 契约版本：1.0.0 · 验收条件 a1「前后两次执行结果一致，或差异有逐条解释」
> 实测 HEAD `64057c7627b4584a0d604e7a5bc50038506a816f` · 实测于 2026-12-13

## 一、a1 到底要求什么

a1 的原句是「前后两次执行结果一致，**或**差异有逐条解释」。这句话有两个容易做错的方向：

- **做成恒绿**：只比 `passed` 总数。那 `--no-fail-fast` 与否、跑没跑全 workspace 都看不出来。
- **做成恒红**：把 `cargo test` 的原始输出逐行比。并行调度顺序与耗时每次都变，这条判据永远红，于是没人再看它。

本文的口径是第三条路：**把「一致」拆成四层，前一层是后一层的前提；顺序与耗时差异不算差异，但差异必须能被「仅顺序 / 仅耗时」解释**。四层都过才算一致，任一层不过就必须在 §四逐条解释。

## 二、四层判据

| 层 | 判什么 | 不过时的含义 |
|---|---|---|
| **L0 工作树前提** | 两份日志各自记录的 `HEAD`、`git status --porcelain \| sha256sum`、执行命令必须一致（含每份日志内 before/after 自比） | **基线不可比**，不进入 L1/L2/L3 |
| L1 结构层 | suite 数、`passed`/`failed`/`ignored` 合计 | 有 suite 增删或结果数变了 |
| L2 集合层 | 剥掉 `finished in <t>` 后的 `test result` 多重集 | 有 suite 的结果分布变了（不是顺序问题） |
| L3 序列层 | 原始行序列 | 允许不同；但归一化多重集必须相同 |
| 失败面 | 失败 suite 集合 + 失败用例集合 | 「唯一那条已知红」换人了 |

### 为什么 L0 必须是独立一层，而不是塞进 L1

这一层不是理论洁癖，是本卡实测撞出来的三件事：

**第一件：同一 commit，不同工作树状态给出不同答案。** 同一个 `64057c76`，本 worktree（干净）跑 `f3_acceptance_probe.py all` → `35 passed / 0 failed`；主仓 `main`（`296ab3c3`，43 个已跟踪文件被改、1054 插入 / 286 删除）跑同一命令 → `34 passed / 1 failed`，红的是 `a3.kernel-zero-diff` —— 它判的就是 `git status --porcelain` 在这 7 个 `crates/*/src` 上是否为空。两份日志如果取自这两个树，L1/L2/L3 会全 PASS 而代码根本不是同一份。**那是判据看不见的假绿。**

**第二件：同一棵树，不同命令给出不同 suite 数。** `cargo test --offline --workspace` → 105 suite / 714 passed / 1 failed / 2 ignored（首个失败即停）；加 `--no-fail-fast` → 295 suite / 2091 passed / 1 failed / 12 ignored。两份日志命令不同时 L1 会红，但报的是「suite 295 vs 105」—— **归因错误**，看报告的人会去查代码而不是查命令。所以命令一致性必须在 L0 拦下，且报错文案要直接点名「命令不同」。

**第三件：采集脚本自己会弄脏树。** `cargo test` 里有用例写 `target/`、写临时库；`git status` 在跑前跑后可能不同。所以 L0 要求每份日志同时记录 before 与 after，并自比一次 —— 不一致说明「这次执行本身改动了工作树」，那份日志不能用。

### L0 未记录时怎么办

`f6_baseline_compare.py` 对无 L0 标记的日志判 `ok=None`，打印 `SKIP`，不参与 `all_ok`。理由：老日志（本卡之前采集的）没有标记，硬判红会让历史证据全部作废。门禁里应当加 `--require-l0`，那时「未记录」直接判红 —— 门禁不接受来路不明的基线。

## 三、实测：两次执行逐层比对

### 3.1 采集方式

```bash
# 采集脚本（每次执行前记录 L0 前提，执行后复记一次）
/tmp/f6/run_baseline.sh C
/tmp/f6/run_baseline.sh D
```

脚本内容（`/tmp/f6/run_baseline.sh`）：

```bash
LABEL="$1"; LOG="/tmp/f6/run${LABEL}.log"
CMD='cargo test --offline --workspace'
{
  echo "=== L0 before run ${LABEL} ==="
  echo "HEAD=$(git rev-parse HEAD)"
  echo "STATUS_SHA=$(git status --porcelain | sha256sum | cut -d' ' -f1)"
  echo "STATUS_LINES=$(git status --porcelain | wc -l)"
  echo "CMD=${CMD}"
} > "$LOG" 2>&1
timeout 900 cargo test --offline --workspace >> "$LOG" 2>&1
echo "CARGO_EXIT=$?" >> "$LOG"
{ echo "=== L0 after run ${LABEL} ==="; ...同上三条... } >> "$LOG" 2>&1
```

**为什么必须先落 L0 再跑**：`cargo test` 会写 `target/`、会改测试用的临时库；如果先跑后取 L0，取到的「前」状态已经不是执行前的状态。

### 3.2 比对结果（a1 的正式证据）

a1 要求的是「**前后**两次执行一致」——「前」= 诊断前，「后」= 交付前。所以正式证据取 **runC（诊断前）vs runE（交付前）**，而不是同一时段的两次采样：

```bash
python3 docs/architecture-3.0/f6-no-regression-gate/verify/f6_baseline_compare.py \
  docs/architecture-3.0/f6-no-regression-gate/verify/evidence/baseline-runC.txt \
  docs/architecture-3.0/f6-no-regression-gate/verify/evidence/baseline-runE.txt
```

```
PASS  L0_worktree  HEAD 64057c7627b4 / 工作树状态 eddf9a17a33f，命令 `cargo test --offline --workspace` 两次一致
PASS  L1_structure  suite 105 vs 105; passed 714 vs 714; failed 1 vs 1; ignored 2 vs 2
PASS  L2_multiset  归一化 test result 多重集完全一致
PASS  L3_sequence  原始行序列不同（耗时/调度顺序），但归一化多重集相同 → 非基线漂移
PASS  failed_surface  失败 suite ['mcp-server::native_rust_dispatch'] vs [同];
                      失败用例 ['native_rust_tool_outside_channel_table_dispatched_directly'] vs [同]
== 两次基线一致（或差异已解释） ==
   （原始行序列不同，累计耗时差 -0.44s；归一化后逐行相同；已按归一化多重集判定，非漂移）
```

三次采样全部保留，各自证明不同的事：

| 采样 | 时点 | 作用 | 与 runC 的耗时差 |
|---|---|---|---|
| `baseline-runC.txt` | 诊断前（19:12） | **基准**，a1 的「前」 | — |
| `baseline-runD.txt` | 诊断前（19:13） | 同状态**重复性**控制：证明「同状态两次采样本来就绿」，不是碰巧 | -0.99s |
| `baseline-runE.txt` | 交付前（19:24） | **a1 的「后」** | -0.44s |

**为什么要 D**：只拿 C vs E 全绿，读者无法区分「本卡没改坏」与「判据对这类输入本来就不敏感」。D 是同一脏度下的第二次采样，它绿说明判据在**同一状态**上稳定；E 绿说明**跨时点**也没漂。两者缺一，a1 的「一致」就只能证明一半。

**证据文件**：`verify/evidence/baseline-runC.txt`、`baseline-runD.txt`、`baseline-runE.txt`（各 123 行 = 4 行剥离头 + 保留 119 行；10929 / 10929 / 10979 字节，约 11 KB；从 1373 行原始日志按白名单剥离；**扩展名是 `.txt` 不是 `.log`** —— `.gitignore:56` 是 `*.log`，用 `.log` 会让证据在干净 clone 上根本不存在（兄弟分册 `audit-f3/verify/f3-verify-result.txt` 同款规避），只保留判据读取的行；剥离后复跑仍五层全 PASS，见 §3.3）。

### 3.3 证据剥离必须可复跑（否则证据是照片不是证据）

原始日志 1373 行 / 189 KB 不适合入库。剥离时踩过一个坑，记在这里：

**剥离器自己的缩进敏感规则会丢证据。** `failures:` 段里的失败用例名是 4 空格缩进的；若先把行 `strip()` 再匹配 `^    name$`，该规则**永远不命中**，失败用例集合被静默清空 —— 而 `failed_surface` 仍然 PASS（因为两边都空），判据看起来是绿的，证据却是假的。修正：缩进敏感的规则用原行匹配（`KEEP_RAW`），其余用 `strip()` 后匹配（`KEEP_STRIPPED`）。

剥离器已入库（`verify/f6_strip_log.py`），带 `--verify` 模式直接做这件事：对同一对原始日志，分别跑「原始」与「剥离后」两条判定路径，逐层比对，不同即 exit 1。

```bash
python3 docs/architecture-3.0/f6-no-regression-gate/verify/f6_strip_log.py --verify \
  /tmp/f6/runC.log /tmp/f6/runD.log
```

```
原始  runC.log / runD.log
剥离  保留 119 / 119 行

OK    L0_worktree      原始=PASS  剥离后=PASS（detail 逐字相同）
OK    L1_structure     原始=PASS  剥离后=PASS（detail 逐字相同）
OK    L2_multiset      原始=PASS  剥离后=PASS（detail 逐字相同）
OK    L3_sequence      原始=PASS  剥离后=PASS（detail 逐字相同）
OK    failed_surface   原始=PASS  剥离后=PASS（detail 逐字相同）

== 剥离前后五层判定与证据逐层相同 ==
```

**判据**：剥离前后五层**结论与 detail 都**必须逐层相同。只剥离「逐用例 `... ok` 行」这类判据完全不读的内容。

### 为什么 `--verify` 必须比 detail，不能只比布尔

第一版 `--verify` 只比 `ok` 布尔。实测发现它有个盲区：**当剥离器把两边的同一份证据都丢掉时，两侧判定同时变绿，布尔比较报 OK。**

构造：把 `KEEP_RAW` 也改成 `strip()` 后匹配（即「统一 strip()」这个错误写法），跑 `--verify`：

```
原始  runC.log / runD.log
剥离  保留 118 / 118 行

OK    L0_worktree      原始=PASS  剥离后=PASS
...
OK    failed_surface   原始=PASS  剥离后=PASS        ← 布尔比不出来

== 剥离前后五层判定逐层相同 ==        ← 报绿，RC=0
```

而实际证据已经空了：

```
原始 failed_cases: ['native_rust_tool_outside_channel_table_dispatched_directly']
剥离 failed_cases: []                                                   ← 用例名丢了
```

判据自己没错（它确实在两侧都读到「没有失败用例」），错的是 `--verify` 的问法。改成连 detail 一起比之后，同一变异立刻被抓：

```
DIFF  failed_surface   原始=PASS  剥离后=PASS
        原始 detail: ... 失败用例 ['native_rust_tool_outside_channel_table_dispatched_directly'] vs [同]
        剥离 detail: ... 失败用例 [] vs []

== 剥离改变了 1 层的判定或证据 → 剥离器在丢证据，必须修 ==
RC=1
```

这是本卡第三次撞到同一个形状：**「两侧都空」在布尔判据上与「两侧都有且相同」完全同形**。前两次是 L0 的 `STATUS_SHA` 缺失（§五 负控 K/L/M），这次是 detail 为空。修法一样：判据要读**内容**，不能只读**结论**。

`f6_strip_log.py` 里把缩进坑写成代码注释：缩进敏感的规则走 `KEEP_RAW`（原行匹配），其余走 `KEEP_STRIPPED`（`strip()` 后匹配）。若统一 `strip()`，`failures:` 段的 4 空格用例名规则永不命中。

## 四、差异逐条解释

本次两次执行**没有任何未解释差异**。以下三类差异出现但都被判为非漂移，逐条给理由：

| 差异 | 是否算漂移 | 解释 |
|---|---|---|
| 原始行序列顺序不同 | 否 | `cargo test` 并行跑，suite 完成顺序天然不确定。L3 只要求归一化多重集相同 |
| 各 suite `finished in` 之和 71.02s vs 70.03s（差 -0.99s） | 否 | 同一台机器同一命令的常规抖动；本次只比结构不比耗时 |
| 单个 suite 的 `finished in` 不同 | 否 | 归一化时剥掉；保留在 `raw_sequence` 里供人查看 |

**唯一一条红**（两次都红，不是漂移）：`crates/mcp-server/tests/native_rust_dispatch.rs:566` 的 `native_rust_tool_outside_channel_table_dispatched_directly`，`code=NATIVE_IDENTITY_MISMATCH`。根因是 `manifests/tools/rip.knowledge.document.fetch.json` 的 `binary_sha256` 与本地 `target/release/rp-knowledge-fetch` 不符（manifest 钉 `2729a81db0f7a08b…`，实际 `cc4ff84c05f97ec8…`）；`target/` 不入库，干净 clone 走 `NATIVE_BINARY_MISSING` 能过。**已知环境红，不在 F6 修** —— 归属 BL-03（见 `02-impact-annotations.md` 与 `docs/architecture-3.0/f5-optimization-backlog/01-backlog.md`）。两次基线在这一点上完全一致，正是 a1 要的「同一条已知红」而不是「红的位置在漂」。

## 五、判据自身有辨别力（17 组变异负控）

```bash
python3 docs/architecture-3.0/f6-no-regression-gate/verify/f6_baseline_compare.py --selftest
# == selftest: 17/17 符合预期 ==
```

| # | 变体 | 期望 | 钉住什么 |
|---|---|---|---|
| 正控A | 仅耗时不同 | 绿 | 耗时抖动不判红 |
| 正控B | 仅顺序不同 | 绿 | 并行调度顺序不判红 |
| 负控C | suite 数变化 | 红 | 少一个 suite 必须红 |
| 负控D | passed 数变化 | 红 | 通过数变了必须红 |
| 负控E | 失败面变化 | 红 | 一条红消失必须红 |
| 正控F | L0 标记一致 | 绿 | 同 HEAD 同树状态 + 仅耗时不同 |
| 负控G | L0 HEAD 不同 | 红 | 两份日志取自不同 commit |
| 负控H | L0 树状态不同 | 红 | 同 commit 但脏度不同 |
| 负控I | 单份日志内树被改动 | 红 | 执行本身弄脏了树 |
| 负控J | 执行命令不同 | 红 | 命令不同导致的 suite 数差异 |
| 负控K | `STATUS_SHA` 63 位（少一位） | 红 | 正则拒收 → 字段缺失不得当「无差异」 |
| 负控L | 完全没有 `STATUS_SHA` 行 | 红 | 整行漏写同样不得当「无差异」 |
| 负控M | 两份日志都缺 `STATUS_SHA` | 红 | 两侧都缺时旧写法判绿（空==空） |
| 负控O | 交付前日志缺 `CMD` 行 | 红 | 命令整行漏写 → 命令根本没被核过 |
| 负控P | 两份日志都缺 `CMD` 行 | 红 | 两侧都缺时旧写法判绿（缺==缺） |
| 负控Q | `STATUS_SHA` 残缺但 `CMD` 两侧齐全 | 红 | **隔离**验证 STATUS 判据，不被 CMD 判据掩蔽 |
| 正控N | 标记完整且 `STATUS_LINES` 变化 | 绿 | 脏文件数只作提示，不判红 |

**正控为什么必需**：只有负控无法区分「判据正确」与「判据太严以致正确输入也红」。正控 A/B/F/N 就是「正确输入必须绿」的那一半。

**负控 J 为什么必需**：它是本卡真实撞到的坑（105 vs 295）。只钉「能红」不钉「归因正确」，判据会红但把责任推给代码。

**负控 K/L/M 为什么必需（评审实测补入）**：初版 L0 比对写的是「两侧都有才比」

```python
if ba.get(field) and bb.get(field) and ba[field] != bb[field]:   # ← 旧写法
```

这行代码在**字段缺失时短路成通过**。评审构造了三种残缺标记实测：

```
q_good(64 位) vs q_short(63 位)   → EXIT=0  PASS 工作树状态 两次一致
q_good(64 位) vs q_noline(无该行) → EXIT=0  PASS 工作树状态 两次一致
q_short(63 位) vs q_noline(无该行) → EXIT=0  PASS 工作树状态 ? 两次一致   ← 连值都是「?」
```

三种全判绿。这不是判据算错，是**判据在信息不足时选择了通过** —— 与 F1 报告 D-5「真空绿」同型。改法是把「两侧都有才比」换成「该字段必须在」：

```python
if va is None or vb is None:      # 新写法：缺即红
    l0_ok = False
elif va != vb:
    ...
```

**变异证明改法承重**：把这段退回旧写法（`if not (va and vb): continue`），只有**负控 Q** 从 PASS 变 FAIL（`== selftest: 16/17 符合预期 ==`）；恢复后 17/17。

> **这里有一个必须先讲的坑：14 组时代这个变异会连带打掉 K/L/M 三条，16 组时代却一条都打不掉。**
>
> K/L/M 三条的构造是手写字符串（`"HEAD=" + H1 + "\nSTATUS_SHA=" + S1[:63]`），**顺手把 `CMD=` 行也漏掉了**。于是 STATUS 判据退化时，CMD 判据仍然红（「执行命令 标记缺失」），`l0_ok` 依旧 False，用例照样 PASS —— **一条判据的红被另一条判据的同类红盖住了**。加进 O/P（CMD 缺失）之后，K/L/M 对 STATUS 判据的辨别力彻底归零，而 selftest 显示 16/16 全绿。
>
> 修法是加**隔离负控 Q**，且用 `l0(H1, S1).replace(f"STATUS_SHA={S1}", f"STATUS_SHA={S1[:63]}")` 构造 —— 先造一份完全合规的日志头，再只改一处。手写字符串就会重犯「顺手漏掉 CMD」的错。
>
> **普适教训（加判据时必须守）：负控必须隔离单一变量。** 一条负控同时破坏 A 和 B，A 判据退化时它仍然会红（B 还在红），这条负控对 A 就失去了辨别力。判据越多，这种「红被红盖住」的失效越容易发生 —— 它比真空绿更隐蔽，因为 selftest 显示全绿。

**负控 O/P 与 CMD 必须在性（评审实测补入）**：`head` / `status_sha` 改成「缺失即红」之后，`cmd` 仍留着旧短路

```python
if before.get("cmd") and after.get("cmd") and before["cmd"] != after["cmd"]:   # ← 旧写法（两处）
```

实测「删掉 `CMD` 行」→ `EXIT=0  PASS 两次一致`。两份日志都没有命令行时，这条判据连「命令是否相同」都没核过，却打印「两次一致」—— 与 `工作树状态 ? 两次一致` 同一形状。修法分两处，**刻意不与 head/status_sha 一刀切同构**：

```python
# ① 日志内自比：before 必须在；after 若写了必须与 before 相同（采集模板只在 before 段写 CMD）
va, vb = before.get("cmd"), after.get("cmd")
if va is None:
    l0_ok = False                      # before 缺 → 残缺
elif vb is not None and va != vb:
    l0_ok = False                      # after 写了但不一致 → 采集脚本自身有问题

# ② 两份日志之间：与 head/status_sha 完全同构，「两侧该字段必须在」
va, vb = ba.get("cmd"), bb.get("cmd")
if va is None or vb is None:
    l0_ok = False
elif va != vb:
    l0_ok = False
```

**为什么不能一刀切**：第一版把 ① 也写成「`va is None or vb is None` 就红」，正控 F 立刻转红（`== selftest: 14/16 ==`）—— 因为采集模板（`l0()` 构造器与 §3.1 的 shell）**只在 before 段写 `CMD=`**，after 段不写。命令是先声明再执行的，after 段重复写没有信息量。而 `head`/`status_sha` 的 after 段**必须写**：「执行过程有没有把树弄脏」只能靠 after 证明（负控 I 的设计）。**三个字段的必须在性本来就不同。**

两个方向的变异各只打掉自己那一条，说明互不掩蔽：

```
[现状]                        == selftest: 17/17 ==   RC=0
[只把 CMD 两处退回旧短路]      FAIL 负控O / 负控P      == selftest: 15/17 ==   RC=1
[只把 STATUS/HEAD 退回旧写法]  FAIL 负控Q              == selftest: 16/17 ==   RC=1
```

跑 selftest 必须 `>log 2>&1; echo RC=$?`，不要接 `| tail` —— 管道会吞掉退出码，红了会被看成绿的（本卡实测踩过：`| tail -25` 拿到的是 `tail` 的 `RC=0`，真实 `RC=1`）。

**`STATUS_LINES` 为什么不判红（正控 N）**：脏文件数变化但 `git status --porcelain` 哈希相同，在理论上可能（同一状态的两种文本表示），判红会让判据对表示形式敏感。所以只在 `detail` 里显示 `脏文件数 2 → 3，哈希一致故不判红`，不改 `ok`。

## 五之二、`Cargo.lock` 脏文件的口径裁决（lead 评论 `c-d0aab4`）

取基线时 `git status --porcelain` 恒有两行，其中 ` M Cargo.lock` 让 L0 的 `STATUS_SHA` 每次都不是「干净树」。
这不是采集噪声，是必须先裁决的口径问题：**这份脏文件是「待提交的改动」还是「本树 HEAD 落后 main」**。两种答案对应完全不同的处置。

### 事实一：差异只有一行，且不在我先前怀疑的位置

```
$ diff -U6 <(git show HEAD:Cargo.lock) Cargo.lock
@@ -837,12 +837,13 @@
 [[package]]
 name = "document-router"
 version = "0.2.0"
 dependencies = [
  "database",
  "domain",
+ "report-engine",
  "serde",
  "serde_json",
  "tool-engine",
  "tool-registry",
 ]
```

`knowledge-contracts` 曾被怀疑多了 `report-engine` —— **那是误判**。它的 `Cargo.toml` 只有 `domain` / `serde` / `serde_json` 三条，lockfile 里记的也是这三条，两边一致。真正差的只有 `document-router` 一行。

### 事实二：来源是一个只改 `Cargo.toml`、没改 lockfile 的提交

`crates/document-router/Cargo.toml` 的 `[dev-dependencies]` 里写着

```toml
# B5 端到端：解析出口 → report-engine 收口层（同层 L2；dev 边，不进发布面）
report-engine = { path = "../report-engine" }
```

`git log -S` 定位到引入它的提交：

```
9acc7a93 feat(b5): 解析出口接上收口层——真实 PDF 通道产物端到端进附录
 crates/document-router/Cargo.toml | 2 ++
 1 file changed, 2 insertions(+)
```

**只动了 `Cargo.toml`，没带 `Cargo.lock`。** 该提交已在 `main` 上（`git merge-base --is-ancestor 9acc7a93 main` → YES），也在 `task/BUG-001-f1796c55`、`task/BUG-002-db134483`、`task/BUG-004-8725e5cd`、`task/DEV-001-dbc02527` 上。

### 事实三：cargo 自己重算出来的就是工作区那一版

三种组合实测：

| 组合 | 命令 | RC | 结果 |
|---|---|---|---|
| 工作区版（含 `report-engine`） | `cargo metadata --offline --locked` | **0** | 通过 |
| HEAD 版 | `cargo metadata --offline --locked` | **101** | `error: cannot update the lock file .../Cargo.lock because --locked was passed to prevent this` |
| HEAD 版 | `cargo metadata --offline`（无 `--locked`） | **0** | 并把 `Cargo.lock` 自动重写成工作区那一版 |

第三行是决定性证据：**cargo 从当前 `Cargo.toml` 重新解析出的锁文件，逐字节等于工作区里那份脏文件**。也就是说 HEAD 提交的 lockfile 相对当前 `Cargo.toml` 已 stale。

### 事实四：这份脏文件就是 main 上已提交的那一份

```
本树工作区 : 9b89bdfaa40adff0fe55f616a0d3796893b4f771a287bf2e4d88bb2499310f72
本树 HEAD  : af6466fc628e78b314aae91f736c43e89443a40b6e875d1048ee57fecf8bfc93
main 已提交: 9b89bdfaa40adff0fe55f616a0d3796893b4f771a287bf2e4d88bb2499310f72
```

`diff Cargo.lock <(git show main:Cargo.lock)` → **零差异**。补齐这一行的提交是 `3a0f0f9c`（`docs(F5): v2 返工`，提交信息第 5 条原文：「BL-02 现场：Cargo.lock 补上 document-router 缺失的 report-engine dev-dep 一行（HEAD 的锁文件带 `--locked` 会 exit 101，实测复现）」）。

而本 worktree 的 HEAD `64057c76` **落后 main 10 个 commit**（`git rev-list --count HEAD..main` → 10，反向 0），`3a0f0f9c` 不在其中（`git merge-base --is-ancestor 3a0f0f9c HEAD` → NO）。

### 结论：这不是本卡要提交的改动，是「本树落后 main」

三个候选口径逐个对照上述事实：

| 口径 | 做法 | 与证据是否一致 | 判定 |
|---|---|---|---|
| **A** | 把工作区版当本卡改动提交 | 该行已在 main 上由 `3a0f0f9c` 提交，再提一次是空改动 | **不可复现为「本卡的改动」** |
| **B** | 用 HEAD 版 + `--locked` | 实测 RC=101 | **直接红，不能用** |
| **C** | 提交版 + `--offline`（不带 `--locked`） | 与 `ci.yml:278` 一致；cargo 自动解析出同一份锁文件 | **采用** |

所以本文取**口径 C**，并在 L0 里把这件事显式化：`STATUS_SHA` 记录的脏状态是**已知且已解释**的（`M Cargo.lock` = 落后 main 的那一行 + `?? docs/.../f6-no-regression-gate/` = 本卡产出），两次基线都在同一脏度上采集，故 L0 判「两次一致」成立。判据本身不做「脏文件白名单」—— 那会让 L0 变成可以被人为放行的东西。

**给门禁执行人的一句提醒**：合并到 main 之后，`M Cargo.lock` 这一行会自然消失（`3a0f0f9c` 已带），`STATUS_SHA` 会变。届时必须**重取一对同状态基线**，不能拿现在这对日志去比 —— 那会因 L0 树状态不同而红，且红得正确。

## 六、与本卡之外的口径边界

- **不比耗时**。a2「关键链路指标不劣化」是 F7 的事（`docs/architecture-3.0/audit-f7/02-metrics-no-degradation.md`），本文只判「两次执行的结构与集合一致」。
- **不判「测试是否足够」**。本文不评价覆盖率，只判「同一批测试两次跑出同一结果」。
- **不修任何红**。F6 是前置校验卡，红是事实，修是 BL-xx 的活。
- **`target/` 状态是基线的一部分**。`cargo test` 依赖已编译产物；两次执行若一次增量一次全量，耗时差会很大（本次两次都是增量，故只差 0.99s）。跨 `target/` 状态的比对必须重取两次同状态基线，不能拿旧日志凑。

## 七、复现命令速查

```bash
cd .agents/worktrees/REQ-2026-002-06-aebaad6e

# 1) 判据自检（17 组变异，17/17）
python3 docs/architecture-3.0/f6-no-regression-gate/verify/f6_baseline_compare.py --selftest

# 2) 已入库证据的复跑（五层全 PASS，RC=0）
python3 docs/architecture-3.0/f6-no-regression-gate/verify/f6_baseline_compare.py \
  docs/architecture-3.0/f6-no-regression-gate/verify/evidence/baseline-runC.txt \
  docs/architecture-3.0/f6-no-regression-gate/verify/evidence/baseline-runD.txt

# 3) 自己重取一对基线（约 75s/次）
/tmp/f6/run_baseline.sh E && /tmp/f6/run_baseline.sh F
python3 docs/architecture-3.0/f6-no-regression-gate/verify/f6_baseline_compare.py /tmp/f6/runE.log /tmp/f6/runF.log

# 4) 门禁用法：不接受无 L0 的基线
python3 .../f6_baseline_compare.py a.log b.log --require-l0

# 5) 证据剥离（原始日志 → 可入库证据），并证明剥离没丢证据
#    输出必须用 .txt：.gitignore:56 是 *.log，用 .log 的证据进不了 git（见 04 §2.5）
python3 .../f6_strip_log.py /tmp/f6/runX.log evidence/baseline-runX.txt --label=X
python3 .../f6_strip_log.py --verify /tmp/f6/runC.log /tmp/f6/runD.log

# 6) 证据真的能被 git 收录（判据全绿发现不了这个洞）
git add -An docs/architecture-3.0/f6-no-regression-gate/ | grep -c 'evidence/baseline-run'   # 期望 3
```

## 八、a1 结论

**成立。** 三次采样（诊断前 C / 诊断前重复 D / 交付前 E）在五层判据上完全一致：同 HEAD `64057c7627b4`、同工作树状态 `eddf9a17a33f`、同命令、同 suite 数 105、同 `714 passed / 1 failed / 2 ignored`、同一条已知红（`native_rust_tool_outside_channel_table_dispatched_directly`）。唯一差异是耗时（-0.44s / -0.99s）与并行调度顺序，两者都被判为非漂移且逐条解释在 §四。

判据自身经 17 组变异（含 3 组「`STATUS_SHA` 残缺」、2 组「`CMD` 缺失」、1 组「隔离单变量」、1 组「`detail` 缺失」）验证有辨别力；真证据在剥离后复跑仍五层全 PASS。
