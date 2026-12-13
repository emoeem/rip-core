# 04 · F6 方案定稿（不倒退前置校验与交付）

> 契约版本：1.0.0 · 卡 `t-aebaad6e` / `REQ-2026-002-06` / 需求功能点 `p6`
> 实测 HEAD `64057c7627b4584a0d604e7a5bc50038506a816f` · 实测于 2026-12-13
> 本文是 01/02/03 的**收口件**：把三份分册的结论串成一份能对着签的方案，并裁定前几轮遗留的四个未决。

## 零、一句话

F6 不是「让仓库变绿」，是**给出一个可复跑、可被别人推翻的不倒退判据，并证明它自己有辨别力**。所以本卡的交付物是三个判据载体（`f6_baseline_compare.py` / `f6_impact_check.py` / `f6_strip_log.py`）+ 四份文档 + 三份入库证据，**零行业务代码**。

## 一、现状与改动边界

### 1.1 已经做完的（01/02/03 各自成立）

| 分册 | 覆盖验收条件 | 判据载体 | 实测状态 |
|---|---|---|---|
| `01-baseline.md` | **a1** 前后两次执行一致 | `verify/f6_baseline_compare.py`（L0+三层+失败面）<br>`verify/f6_strip_log.py`（证据剥离可复跑） | `--selftest` **17/17 RC=0**；入库证据 C vs E **五层全 PASS RC=0** |
| `02-impact-annotations.md` | **a2** 依赖/接口变更均带影响标注 | `verify/f6_impact_check.py`（C1–C6） | 主判据 **6/6 RC=0**；`--selftest` **6/6 RC=0** |
| `03-gate-mounting.md` | BL-05/09/25 的挂载位可行性裁决 | 文档内 G1–G5 五条可核判据 | 五条全部与仓库事实吻合（见 §3.3） |

### 1.2 本卡改什么（白名单，逐条可 diff）

```
docs/architecture-3.0/f6-no-regression-gate/
├── 01-baseline.md                       # a1 分册（已有，本卡定稿前只改过期数字）
├── 02-impact-annotations.md             # a2 分册（已有，含 §6.1/§6.2 机器化自证）
├── 03-gate-mounting.md                  # BL-05/09/25 裁决分册（已有）
├── 04-plan.md                           # ← 本文
└── verify/
    ├── f6_baseline_compare.py           # L0 工作树前提 + L1/L2/L3 + 失败面
    ├── f6_impact_check.py               # C1–C6 标注判据
    ├── f6_strip_log.py                  # 原始日志 → 可入库证据（--verify 证明不丢证据）
    └── evidence/
        ├── baseline-runC.txt            # 诊断前（a1 的「前」）
        ├── baseline-runD.txt            # 诊断前重复采样（稳定性控制）
        └── baseline-runE.txt            # 交付前（a1 的「后」）
```

**扩展名必须 `.txt`，不能 `.log`**：`.gitignore:56` 是 `*.log`，`git add -An` 实测不收录 `.log` 证据 —— 01 §3.2 会声称「证据文件已入库」，而在干净 clone 上那三个文件**根本不存在**，a1 的正式证据当场作废。兄弟分册 `audit-f3/verify/f3-verify-result.txt` 用的就是 `.txt`，同款规避。这是定稿时实测发现并修掉的真缺陷（见 §2.5）。

### 1.3 本卡**不改**什么（同样是硬边界）

- **不改 `crates/**` 任何一行**。F6 是前置校验卡，不是修复卡。11 条 BL 会踩 `a3.kernel-zero-diff` 是**真实的架构张力**，必须由各自的改造卡承担，不能靠 F6 顺手改掉。
- **不改 `Cargo.lock`**。它是「本树落后 main 10 个 commit」的产物，不是本卡改动（01 §5.2 有四个事实支撑）。
- **不改 `scripts/verify_gates.py`**。门禁 7/8 的挂载位是**设计**，实施在 BL-05/BL-09 的卡上。本文只给骨架（03 §3.5 / §4.5）。
- **不改 F1/F3/F5 探针**。阈值实时化、skip 通道、仓库外路径收敛都属于 BL-09 实施范围。
- **不改 F5 清单原文**。BL-05 的 `cargo fmt -p` 方案在 03 §三被实测推翻，但改清单是产品的决定；F6 只提供裁决依据。
- **不裁定「探针故障要不要拦准出」**。`GateResult.ok` 只有两态，这属于产品决策（03 §4.5 末尾）。

## 二、四个遗留未决的裁定

### 2.1 `Cargo.lock` 口径 → **取口径 C**

| 口径 | 做法 | 实测 | 判定 |
|---|---|---|---|
| A | 把工作区版当本卡改动提交 | 该行已在 main 由 `3a0f0f9c` 提交，再提一次是空改动 | 不可复现为「本卡的改动」 |
| B | HEAD 版 + `--locked` | `cargo metadata --offline --locked` → **RC=101** | 直接红，不能用 |
| **C** | **提交版 + `--offline`（不带 `--locked`）** | 与 `ci.yml:278` 的 `cargo test --offline --workspace` 一致；cargo 自动解析出的锁文件逐字节等于工作区那份 | **采用** |

**附一句必须随基线一起出现的话**：`cargo test --offline --workspace` 的基线数字**不构成「锁文件正确」的证明**（F1 报告 D-1 已写）。F6 不能把它变成反证。

**合并后动作**：F5 分支合入 main 后 ` M Cargo.lock` 会自然消失、`STATUS_SHA` 会变。届时**必须重取一对同状态基线**，不能拿现在这对日志去比 —— 那会因 L0 树状态不同而红，且**红得正确**。

### 2.2 a1 正式证据的命令口径 → **`--offline --workspace`，不带 `--no-fail-fast`**

理由三条：

1. **与 CI 同口径**：`.github/workflows/ci.yml:278` 就是 `cargo test --offline --workspace`（`:8` 注释说明 P10-3/P10-4 门随该命令生效）。本地基线若用别的命令，与 CI 结果不可比。
2. **两个口径的差异是「命令不同」而非「代码漂移」**：`--offline --workspace` → 105 suite / 714 passed / 1 failed / 2 ignored；加 `--no-fail-fast` → 295 suite / 2091 passed / 1 failed / 12 ignored。首个失败即停是 cargo 默认行为。
3. **`--no-fail-fast` 作为补充证据**：它证明「失败面之外无差异」。写进 01 §3.2 的附表，不进 L1 结构层的正式比对（否则 L0 的命令一致性判据会正确判红）。

**由此钉住**：`01-baseline.md` §3.2 的 `105 / 714 / 1 / 2` 是 a1 的正式数字；`295 / 2091 / 1 / 12` 只作补充。评审若问「为什么不是全量 295」，答案就是本节三条。

### 2.3 已知环境红清单 → **单列，不进 a2 的风险面**

| # | 现象 | 根因 | 归属 | F6 的处置 |
|---|---|---|---|---|
| E-1 | `native_rust_dispatch::native_rust_tool_outside_channel_table_dispatched_directly` 实测 `code=NATIVE_IDENTITY_MISMATCH`（断言接受 `NATIVE_BINARY_MISSING \| NATIVE_IDENTITY_UNPINNED`） | 本机 `target/release/rp-knowledge-fetch` 的 sha256 `cc4ff84c…` 与 manifest pin `2729a81d…` 不符。`target/` 不入库 → **干净 clone 上不存在此红**（会走 `NATIVE_BINARY_MISSING`） | BL-03（F5 归到 REQ-NEW-A） | 记为**已知红**，两次基线里它**一致存在**（`failed_surface` 两层都点名它），故 a1 成立；**不计入 a2** |
| E-2 | manifest 钉值漂移 | 按 `runtime.type == native_rust` 遍历 29 份 manifest 复算：**DRIFT 10 / OK 18 / NOBIN 1**，与 F5 `01-backlog.md` BL-03 逐数吻合 | BL-03 | 同上。F6 不修，只在 02 里标注「修完 a1 的 714/1 会变 715/0」 |
| E-3 | 主仓 `main` 工作区有 43 个未提交改动（1054+/286-，mtime 12-13 11:05–13:23），导致 `f3_acceptance_probe.py all` 在主仓 **34/35**、在本 worktree **35/35** | `a3.kernel-zero-diff` 判的就是 `git status --porcelain` 在这 7 个 `crates/*/src` 上是否为空。这批改动**不在任何分支上**（逐分支 `git grep` + `git log --all -S` 均为空） | 不属于任何卡，是某个会话遗留 | **这正是 L0 存在的理由**：两次基线必须在同一 worktree、同一 `git status` 状态下取 |

**这三条共同说明一件事**：`cargo test` 的 exit 101 直接当基线，等于把「本机 target/ 漂移」固化成 F6 的验收门槛 —— 谁 clone 到别的机器都会得到不同结果。a1 的原话（「同一 worktree、同一状态下前后两次一致」）才是正确口径。

### 2.4 F5 三条（BL-05 / BL-09 / BL-25）并入判据 → **并入「裁决」，不并入「实施」**

| BL | 03 的裁决 | 并入 F6 判据的方式 |
|---|---|---|
| **BL-05** | F5 提议的 `cargo fmt -p <crate> -- --check` **跑不起来**：`package report-contract is not a member of the workspace`（RC=1）。根因是 `Cargo.toml` 的 `exclude` 用主仓相对路径，工作树里 workspace 判定失效 | 03 §3.5 给 `gate_fmt(cwd, env)` 骨架（**rustfmt 直调**，三条约束：`--edition` 必须显式给、文件列表用 `rglob("*.rs")`、负控 fixture 必须入库）。F6 只交付骨架与 G2/G3 两条可核判据 |
| **BL-09** | F5 提议「直接挂 F1 七条 + F3 all」会让门禁**恒红**：F1 探针把库路径钉死在 `REPO`，worktree 没有库 → 4 条红、其中 2 条是 Traceback | 03 §4.4 列「必须先做的两件事」（skip 通道 + 6 处阈值实时化）与 §4.5 的 `gate_probes` 骨架（退出码 0/1/2 三态：通过 / 判据不通过 / 探针故障）。F6 交付骨架，实施在 BL-09 |
| **BL-25** | 不需要新门禁号，是「被门禁调用」；`f5_backlog_check.py --probe` 加进 `gate_probes` 的 `probes` 列表即可 | 03 §五。前置依赖：F5 合入 main（本树 `64057c76` 无该文件） |

**为什么不并进实施**：三条都会改 `verify_gates.py`，而 `choices` 是单点 —— 两个并行卡同时改必冲突（F5 §四原文「避免与并行改动冲突」）。F6 只给「挂载位设计 + 可核判据」，实施留给各自的卡。

### 2.5 证据文件扩展名 → **`.txt`**（定稿时实测发现并修掉的真缺陷）

**缺陷**：三份入库证据原名 `baseline-runC.log` / `D.log` / `E.log`。`git add -An docs/architecture-3.0/f6-no-regression-gate/` 的输出里**没有它们**：

```
add 'docs/architecture-3.0/f6-no-regression-gate/01-baseline.md'
add '.../02-impact-annotations.md'
add '.../03-gate-mounting.md'
add '.../04-plan.md'
add '.../verify/f6_baseline_compare.py'
add '.../verify/f6_impact_check.py'
add '.../verify/f6_strip_log.py'
        ← 三份 evidence 全部缺席
```

**根因**：`.gitignore:56` = `*.log`（原意是「Socket/PID/日志运行时文件不入库」），全仓无 `!` 例外规则，`git ls-files '*.log'` 为空 —— 即**全仓至今零个 `.log` 被跟踪**。所以这不是偶发，是这条规则的必然结果。

**为什么这很严重**：`01-baseline.md` §3.2 写的是「**证据文件**：`verify/evidence/baseline-runC.txt`…」，而 `04-plan.md` 的 a1 正式证据、门禁用法 `--require-l0`、§七复现命令速查**全部指向这三份文件**。若按 `.log` 提交：本机能跑（文件在工作区），**任何人 clone 后 §5.2 第 2 条命令直接 `FileNotFoundError`**，a1 从「可复跑的证据」退化成「作者本机的一张照片」—— 正是 01 §3.3 要防的那个病，只是这次防在了自己身上。

**处置**：`git mv` 成 `.txt`（三个文件内容逐字节不变，`wc -l` 均 123 行、10929 / 10929 / 10979 字节），同步改 01 §3.2/§七 与 04 §5.2 的路径。**判据本身零改动**（`f6_baseline_compare.py` 只读内容，不看扩展名）。

**修完复验**（两条都 RC=0）：

```
git add -An docs/architecture-3.0/f6-no-regression-gate/ | grep evidence
  add '.../verify/evidence/baseline-runC.txt'
  add '.../verify/evidence/baseline-runD.txt'
  add '.../verify/evidence/baseline-runE.txt'

python3 $V/f6_baseline_compare.py $V/evidence/baseline-runC.txt $V/evidence/baseline-runE.txt  → RC=0，5 PASS
```

**顺带记一句判据口径**：这次是「**入库性**」而不是「判定正确性」出的洞 —— 五层判据在改名前全绿，`--selftest` 17/17 也全绿，**没有任何一条判据会发现「文件进不了 git」**。所以 §八 加了 H7 一条：`git add -An` 必须能看见三份证据。**判据只保证「文件内容对」，不保证「文件会被交付」** —— 这两件事必须各有一条命令。

## 三、验收条件 → 测试线映射

a1/a2/a3 三条验收条件的验证方式（判据一句话：**每条验收条件都要有一条能复跑的命令**）。

### 3.1 a1「前后两次执行结果一致，或差异有逐条解释」

| 测试线 | 是否适用 | 具体做法与断言 | 为什么不能用别的线 |
|---|---|---|---|
| **unit** | ✅ **主判据** | `f6_baseline_compare.py --selftest` → **17/17 RC=0**。17 组变异输入：2 正控（仅耗时/仅顺序不同 → 必须绿）+ 15 负控（suite 数 / passed 数 / 失败面 / HEAD 不同 / 树状态不同 / 单份日志内树被改动 / 命令不同 / STATUS_SHA 位数不足 / 无 STATUS_SHA 行 / 两份都缺 STATUS_SHA / 交付前缺 CMD / 两份都缺 CMD / 正控 N 标记完整 / 负控 O/P 与 Q 的隔离） | 这是纯函数级判据（两份文本进、五层结论出），不需要起服务 |
| **integration** | ✅ **正式证据** | `f6_baseline_compare.py evidence/baseline-runC.txt evidence/baseline-runE.txt` → **五层全 PASS RC=0**（L0 `HEAD 64057c7627b4 / 树状态 eddf9a17a33f / 命令一致`；L1 `105 vs 105 / 714 vs 714 / 1 vs 1 / 2 vs 2`；L2 归一化多重集一致；L3 归因为耗时/调度顺序；失败面同一条红 ×2） | 需要**真实 `cargo test` 输出**作为输入，桩数据证明不了「真实日志上不误红」 |
| **e2e** | ❌ **不适用** | — | 没有用户入口。判据的输入是日志文件，不是 HTTP/UI 请求。**理由**：F6 是静态前置校验，不存在运行时行为面 |

**证据剥离的可复跑**（防「证据是照片不是证据」）：

```
f6_strip_log.py --verify /tmp/f6/runC.log /tmp/f6/runD.log
→ RC=0  == 剥离前后五层判定与证据逐层相同 ==
```

这条比「文件存在」强：它证明**剥离动作本身没有改变判定**，且 `--verify` 比的是 `detail` 而非布尔（01 §3.3 记了「只比布尔会漏掉」的洞）。

### 3.2 a2「所有涉及依赖/接口变更的建议均带「对 F7 门禁 / 35 判据的影响」标注」

| 测试线 | 是否适用 | 具体做法与断言 | 为什么不能用别的线 |
|---|---|---|---|
| **unit** | ✅ **主判据** | `f6_impact_check.py` → **6/6 RC=0**：<br>C1 覆盖 25/25 条 · C2 两面齐全 25 行 · C3 引用 34 个判据名全部合法（名单 37 条）· C4 门禁号 `[6]` 落在 `[1,2,3,4,5,6]` · C5 声称依赖变更的条目均点名具体依赖 · C6 踩 kernel-zero-diff 的条目均点名具体目录 | 纯文本判据 |
| **unit（自证）** | ✅ **必须有** | `f6_impact_check.py --selftest` → **6/6 RC=0**：负控 A 删标注行→C1 红 · B 判据名写 `a9.x`→C3 红 · C 门禁号写 99→C4 红 · D F7 面清空→C2 红 · E 依赖变更不点名→C5 红 · 正控 F 原文未改→全绿 | **没有 selftest 的判据不算判据**：主判据 6/6 只证明「当前文档合规」，selftest 才证明「不合规时它会红」 |
| **integration / e2e** | ❌ **不适用** | — | 判据读的是 Markdown 表格与两个源码文件（`f3_acceptance_probe.py` 抽判据名、`verify_gates.py` 抽门禁号），无服务、无入口 |

**两个修过的判据各附变异证明**（02 §6.2 原文）：

- **C3**：正则原写 `a[1-5]`，`a9.x` 进不了 `cited` 集合 → `bad = cited - valid` 恒空 → 恒绿。改 `a\d+` 后能抽出 `a9.x` → 正确判红。**变异证明**：退回 `a[1-5]` → `selftest 5/6 RC=1`。
- **负控 E**：`hollow_dep` 原正则要求 `**BL-10**` 紧跟竖线，真实行是 `| **BL-10** YAML front-matter → ... |` → **匹配 0 次、变异从未发生**。改从 `新增 \`serde_yaml_ng` 起匹配后生效。**变异证明**：退回锚定竖线 → `selftest 5/6 RC=1`。

这两条与 `01-baseline.md` §3.3 的 `--verify` 只比布尔是**同一个病**：**判据在「输入不匹配 / 信息不足」时选择了通过**。02 §6.2 末尾已写成一句话：**空集必须当成可疑，不能当成合规**。

### 3.3 a3「两份交付物已登记到卡并归档到需求云盘文件夹」

| 测试线 | 是否适用 | 具体做法与断言 | 为什么不能用别的线 |
|---|---|---|---|
| **integration（平台 API）** | ✅ | `studio_task_artifact` 登记两条（`kind=report` + `kind=doc`），`content` 带正文；回读 `studio_task_get.artifacts` 断言两条都在且 `content` 非空 | 交付物的真源是 Studio artifact（`src/host/doc-sink.js` 注释原文：「真源永远是 Studio 里的 artifact；飞书与 WeKnora 都只是投影」） |
| **integration（云盘）** | ⚠️ **条件性** | `studio_requirement_folder` + `sync=true` → 断言需求文件夹下出现对应 `.md`。**前置**：`lark-cli` 需完成用户授权（见 §6 风险 R-3） | 云盘是投影，授权未落地时**只留 `artifact.doc.error` 一句错误，不影响 artifact 本身可读** |
| **unit / e2e** | ❌ **不适用** | — | 没有可断言的纯函数，也没有用户操作路径 |

### 3.4 BL-05/09/25 裁决的可核（03 §七，五条全部实测吻合）

```
G1 门禁号真实域      choices=[1,2,3,4,5,6]（从源码读，不写死）→ 与「7/8 待建」一致
G2 BL-05 提议跑不起来 cargo fmt -p report-contract -- --check → RC=1，首行
                     `package \`report-contract\` is not a member of the workspace`
                     （坑：接 `| head` 会让 `$?` 变 141）
G3 rustfmt 直调可行   rustfmt --check --edition 2021 $(find crates/report-contract/src -name '*.rs') → RC=0
G4 F1 探针崩溃是「故障」而非「不通过」 f1_acceptance_probe.py a4 → RC=1 且日志有 Traceback
G5 F1 探针无 skip 通道 grep -cE 'skip|SKIP' → 0
```

**这五条是「本文说的事可被推翻」的钉子**：G2 哪天变绿说明 cargo 修了 workspace 判定（BL-05 可回到 `-p`）；G3 变红说明 rustfmt 直调方案失效（门禁 7 要重设计）；G4/G5 变化说明 F1 探针已加 skip 通道（门禁 8 的阻塞解除）。

## 四、备选方案与取舍

| 方案 | 做法 | 改动面 | 为什么不选 |
|---|---|---|---|
| **A（未选）** 逐行 diff 两次 `cargo test` 原始输出 | 把 1373 行输出直接 `diff` | 一个脚本 | **恒红**：并行调度顺序与耗时每次都变。恒红的判据等于没有判据，最后所有人学会跳过它 |
| **B（未选）** 只比 `passed` 总数 | 抽一行 `test result:` 比总数 | 最小 | **恒绿**：`--no-fail-fast` 与否、跑没跑全 workspace 都看不出来。这是 F1 报告 D-5「真空绿」的同型错误 |
| **C（未选，但最贴需求原文）** 在文档里人工声明「两次一致」 | 人读日志写结论 | 零代码 | 看起来最符合「报告」二字，但**不可复跑、不可被推翻**。评审只能信、不能验。本卡的价值恰在「能被别人用一条命令推翻」 |
| **D（采用）** L0 前提 + L1/L2/L3 内容 + 失败面，判据自带 selftest | 三个脚本 + 四份文档 | 见 §1.2 | 五层各管一件事；顺序与耗时被判为「非漂移」而非「差异」；selftest 17 组证明有辨别力 |
| **E（未选）** 把 F6 做成 CI 里的一条 job | 直接挂 `.github/workflows` | 改 CI | 会与 F5 的 `verify_gates.py` 扩展撞车（`choices` 单点）。且本卡未裁定「探针故障是否拦准出」，挂上去就是替产品做决定 |
| **F（未选）** 顺手修掉 11 条踩 `a3.kernel-zero-diff` 的 BL | 让判据全绿 | 巨大 | F6 是前置校验卡不是修复卡；那 11 条与 a3 的冲突是**真实的架构张力**，必须逐条由改造卡决定「这条改不改」，不能靠判据放水掩盖 |

## 五、给研发的开工包

### 5.1 实现顺序（本卡的「实现」= 文档定稿 + 判据微调 + 登记，不是写业务代码）

| 步 | 动作 | 自验命令 | 预期 |
|---|---|---|---|
| 1 | 核对 `01-baseline.md` 的变异组数已全部是实测值（§五 标题「17 组」、`:184` `# == selftest: 17/17 ==`、§七「17 组，17/17」、§八「17 组变异（含 3 组 `STATUS_SHA` 残缺、2 组 `CMD` 缺失、1 组隔离单变量、1 组 `detail` 缺失）」） | `grep -n '14/14\|10/10\|11/14\|16/16' docs/architecture-3.0/f6-no-regression-gate/*.md` | **实测两处命中，均为合法**：`01-baseline.md:238` 是 K/L/M 负控「当时显示 16/16 全绿」的**历史叙述**（正是那条教训本身，不能改）；`04-plan.md:167` 是本行自己的 grep 模式文本。其余零命中 → 无过期计数 |
| 2 | 三个判据脚本跑一遍全绿 | 见 §5.2 | 五条命令全部 RC=0 |
| 3 | 清 `verify/__pycache__/`（`import` 会重新生成，提交前必须确认） | `git status --porcelain` | 只有 ` M Cargo.lock` + `?? docs/.../f6-no-regression-gate/`，`__pycache__` 不在其中（加 `.gitignore` 或提交前 `git clean`） |
| 4 | 登记两份交付物（`kind=report` 诊断报告、`kind=doc` 改造清单），`content` 写正文 | `studio_task_get.artifacts` 回读 | 两条都在且 `content` 非空 |
| 5 | 勾清单 a1/a2/a3 并附证据 | `studio_task_get.checklist` | 三条 `done=true` 且 `note` 有命令与输出 |
| 6 | 推卡到下一列 + handoff 五段 | — | — |

### 5.2 五条自验命令（不接管道，直取退出码）

```bash
cd .agents/worktrees/REQ-2026-002-06-aebaad6e
V=docs/architecture-3.0/f6-no-regression-gate/verify

# 1) a1 判据自检
python3 $V/f6_baseline_compare.py --selftest > /tmp/f6/final/a.log 2>&1; echo RC=$?
#   预期 RC=0  == selftest: 17/17 符合预期 ==

# 2) a1 正式证据（入库日志）
python3 $V/f6_baseline_compare.py $V/evidence/baseline-runC.txt $V/evidence/baseline-runE.txt > /tmp/f6/final/b.log 2>&1; echo RC=$?
#   预期 RC=0  5 PASS（L0/L1/L2/L3/failed_surface）

# 3) a2 主判据
python3 $V/f6_impact_check.py > /tmp/f6/final/c.log 2>&1; echo RC=$?
#   预期 RC=0  == 6/6 判据通过 ==

# 4) a2 判据自证
python3 $V/f6_impact_check.py --selftest > /tmp/f6/final/d.log 2>&1; echo RC=$?
#   预期 RC=0  == selftest: 6/6 符合预期 ==

# 5) 证据剥离不丢证据
python3 $V/f6_strip_log.py --verify /tmp/f6/runC.log /tmp/f6/runD.log > /tmp/f6/final/e.log 2>&1; echo RC=$?
#   预期 RC=0  == 剥离前后五层判定与证据逐层相同 ==
```

**必须 `>log 2>&1; echo RC=$?`，不能接管道**：`python3 x.py | tail -25` 拿到的 `RC` 是 `tail` 的退出码，判据红了会被看成绿的（实测踩过）。

### 5.3 项目检查命令

```bash
bash scripts/quality_gate.sh   # 预期 RC=0 / QUALITY_OK
```

`scripts/quality_gate.sh` 的语义是「已存在的检查器必须真跑且必须绿，不存在就 SKIP（不假红）」，所以别的卡的工作树里缺 F6 文档不会让它红。本树实测：`QUALITY_OK`，其中 `negctl_c6.sh` 两组变异均 `NEGCTRL_DISCRIMINATES` 后复原 `1/1 passed rc=0`。

## 六、失败与回滚

| 风险 | 触发条件 | 影响 | 处置 |
|---|---|---|---|
| **R-1** 合并后基线失效 | F5 合入 main → ` M Cargo.lock` 消失 → `STATUS_SHA` 变 | 现有一对日志 L0 判红 | **不是故障，是判据正确工作**。重取一对同状态基线（`/tmp/f6/run_baseline.sh E/F`，约 75s/次） |
| **R-2** `target/` 状态变化 | 一次增量一次全量 | 耗时差很大，L1 不受影响但 L3 归因要写清 | 01 §六已声明「`target/` 状态是基线的一部分」；跨状态必须重取，不能拿旧日志凑 |
| **R-3** 云盘归档不可用 | `lark-cli` 未授权（`config show` → `not_configured`） | `artifact.doc.error` 留一句错误 | **artifact 正文是真源**，登记照做、不反复重试同步。授权落地后再 `studio_requirement_folder` 补归档 |
| **R-4** 判据被改成恒绿 | 后续维护者把「缺失即红」改回「有值才比」 | 判据失去辨别力且 selftest 可能仍全绿 | 17 组 selftest + 三处代码注释（写明「为什么不能这么写」）。**负控必须隔离单一变量**：一条负控同时破坏 A 和 B 时，A 判据退化仍会因 B 而红，这条负控对 A 就失效了 —— 比「真空绿」更隐蔽，因为 selftest 显示全绿（01 §五 记了这条教训） |
| **R-5** `__pycache__` 进提交 | `import` 生成 `.pyc` | diff 噪声 | 提交前 `git status --porcelain` 确认 |

**回滚**：本卡零行业务代码，回滚 = `git revert` 那一个 docs 提交，或直接丢弃 `docs/architecture-3.0/f6-no-regression-gate/` 目录。**不影响任何运行时行为、不影响任何门禁**（本卡没有改 `verify_gates.py`）。

## 七、风险与需要谁确认

| # | 事项 | 需要谁 |
|---|---|---|
| Q-1 | **探针故障（exit 2）是否拦准出** —— `GateResult.ok` 只有 True/False 两态，若要「故障不拦」需把 `ok = verdict == 0` 改成 `ok = verdict in (0, 2)` 并单独打 WARN | **产品**（03 §4.5 明写「这是产品决策，不是实施细节」） |
| Q-2 | **BL-05 的 `-p` 方案被实测推翻**，F5 `04-card-plan.md` §三的「优先并入」建议需不需要改写 | **产品**（F6 只提供裁决依据，不改清单原文） |
| Q-3 | **11 条 BL 踩 `a3.kernel-zero-diff`** 是真实的架构张力，每条要不要改由各自的改造卡决定 | **产品 + 架构**（F6 不裁定） |
| Q-4 | 合并顺序：**F5 分支先合 main，F6 再 rebase**（BL-05/09/25 的文件必须在树上，研发才能落地） | **架构/ops**（推卡到「待开发」前处理） |
| Q-5 | 云盘归档需 `lark-cli` 用户授权 | **人**（浏览器点确认） |

## 八、本文的判据（可核）

本文的每条主张都能被一条命令推翻：

```bash
cd .agents/worktrees/REQ-2026-002-06-aebaad6e

# H1 §2.1 口径 C 成立：提交版 lockfile 过不了 --locked，去掉 --locked 能过
git show HEAD:Cargo.lock > /tmp/lk/Cargo.lock && cp /tmp/lk/Cargo.lock Cargo.lock
cargo metadata --offline --locked --format-version 1 >/dev/null 2>&1; echo "期望 101，实测 RC=$?"
#   复原：git checkout -- Cargo.lock 或 cp 回工作区那份

# H2 §2.2 CI 同口径（不带 --locked、不带 --no-fail-fast）
sed -n '278p' .github/workflows/ci.yml   # 期望 run: cargo test --offline --workspace

# H3 §2.3 E-1 是环境红：manifest pin 与实际二进制 sha 不符
python3 - <<'EOF'
import hashlib, json, pathlib
m = json.loads(pathlib.Path("manifests/tools/rip.knowledge.document.fetch.json").read_text())
b = pathlib.Path(m["runtime"]["binary"])
print("pin   =", m["runtime"]["binary_sha256"][:16])
print("actual=", hashlib.sha256(b.read_bytes()).hexdigest()[:16] if b.exists() else "MISSING")
EOF
#   期望：两个哈希不同（本机 target/ 漂移）；干净 clone 上 b.exists() 为 False

# H4 §3.4 G2 成立：BL-05 提议的挂法跑不起来
cargo fmt -p report-contract -- --check > /tmp/g2.log 2>&1; echo "期望 RC=1，实测 RC=$?"; head -1 /tmp/g2.log

# H5 §5.2 五条自验命令全绿（见 §5.2 原文）

# H7 §2.5 三份证据真的能被 git 收录（判据全绿也发现不了这个洞）
git add -An docs/architecture-3.0/f6-no-regression-gate/ | grep -c 'evidence/baseline-run'
#   期望 3；若为 0 说明扩展名又踩了 .gitignore:56 的 `*.log`

# H6 §1.3 本卡没改业务代码
git status --porcelain   # 期望只有 ` M Cargo.lock`（落后 main 的产物）+ `?? docs/.../f6-no-regression-gate/`
```

## 九、交付清单（a3 的两份交付物）

| # | 交付物 | kind | 内容 | 状态 |
|---|---|---|---|---|
| 1 | **F6 诊断报告** | `report` | 01（a1 四层判据与三次采样）+ 02（25 条 BL 逐条影响标注）+ 03（BL-05/09/25 挂载位裁决）三册合一的结论部分 | 待登记 |
| 2 | **F6 改造清单** | `doc` | 02 §三 的 25 条逐条标注表（依赖变更 / 接口变更 / F7 门禁影响 / 35 判据影响四列）+ 02 §四 的两张汇总表 + §2.3 的三条已知环境红 | 待登记 |

**登记口径**：`content` 写正文（不是链接）；`sync` 按设置默认开，同步失败只留 `artifact.doc.error`，不重试。

## 十、结论

- **a1 成立**：三次采样（C 诊断前 / D 诊断前重复 / E 交付前）在五层判据上完全一致，唯一差异（耗时 -0.44s / -0.99s、并行调度顺序）被 L3 判为非漂移并逐条解释。
- **a2 成立**：25 条 BL 逐条给出 F7 面与 35 判据面，机器判据 6/6 + selftest 6/6 双绿，两条修过的判据各附变异证明。
- **a3 待落地**：两份交付物登记 + 云盘归档（后者受 `lark-cli` 授权阻塞，不阻塞 a3 的「登记」部分）。
- **BL-05/09/25 的裁决成立**：五条可核判据全部与仓库事实吻合；三条都只交付「挂载位设计 + 骨架」，实施留给各自的卡。
- **本卡零行业务代码**：`git status` 只有「本树落后 main 的 `Cargo.lock`」与本卡的 docs 目录。
