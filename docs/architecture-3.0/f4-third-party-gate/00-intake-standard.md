# F4 · 第三方引入判定标准（可逐条打分）

- 卡片：REQ-2026-002-04 / p4 · F4 第三方引入判定标准
- 基准日：**2026-12-13**（所有「近 6 个月」按此日回推 → 线为 **2026-06-13**）
- 上游：F3 `06-ecosystem-candidates.md`（18 条 F3-DEP-01..18）+ `07-boundary-rules.md`（五值词表、三条硬边界）
- 本文件是**判据书**；逐条裁定见 `01-candidate-verdicts.md`，原始取证见 `02-evidence-log.md`，机器检查见 `verify/f4_intake_check.py`

---

## 0. 一句话

**八道硬门，一票否决；四条排序分，只用来给同槽位候选排先后。**
门只回答「能不能引」，排序分只回答「两个都能引时引哪个」。

判定顺序固定：**先判能不能（G1→G8），最后才判要不要**（G7 的需求驱动项）。有能力但无需求 = `拒绝(不适用)`，不是「待研究」。

---

## 1. 词表（封闭，禁第六值）

| 值 | 含义 | 后续动作 |
|---|---|---|
| `依赖` | 允许进 `Cargo.toml` | 按 G7/G8 形态引入，走独立可 revert 批次 |
| `依赖(升级)` | 已在用，允许版本跃迁 | 同上 + 全量回归 |
| `延后` | 现在不引，条件成熟再评 | 必须写「触发条件」，不得写「待研究」 |
| `拒绝` | 明确不引 | 必须写「卡在哪一门」+ 该门实测证据 |
| `拒绝(不适用)` | 能力方向对但本仓无需求 | 同上，卡在 G7 需求驱动项 |

**禁止出现**：`待研究` / `TBD` / `TODO` / `视情况` / `后续评估` / `暂定` / `待定` / `待确认`。出现即判文档不合规（`f4_intake_check.py` C10 拦）。

---

## 2. 八道硬门

每门只有三个取值：`通过` / `不通过` / `不适用`。**没有部分通过**。

### G1 许可证（含传递闭包）

| 项 | 内容 |
|---|---|
| 通过判据 | ① 候选自身 `versions[0].license` 的 SPDX 表达式**能被 `deny.toml` 的 `allow` 集合满足**；② **传递闭包**里每一个 crate 同样满足；③ `cargo deny check licenses` 退出码 **0** |
| 不通过判据 | 任一 crate 的许可证不在 allow 集合，或只能靠 `confidence-threshold` 猜出；或 cargo-deny 退出码非 0 |
| 实测方法 | 在 scratch 工程里 `cp <repo>/deny.toml` + `cp <repo>/Cargo.lock`（保持既有解析），只加该候选，跑 `cargo-deny check licenses` |
| 白名单（机器可验，**以 `deny.toml` 实装为准**） | `MIT`、`MIT-0`、`Apache-2.0`、`Unicode-3.0`、`Zlib`、`ISC`、`BSD-2-Clause`、`BSD-3-Clause`、`CDLA-Permissive-2.0`、`Unicode-DFS-2016` —— 共 **10** 项 |
| 组合表达式 | `A OR B` 只要有一个子项在 allow 集合即通过（cargo-deny 行为）；`A AND B` 必须全部满足 |

> **与 F3 的口径差异（必须知道）**：F3 `06` 声明白名单只有 `Apache-2.0 / MIT / BSD-2-Clause / BSD-3-Clause` 四项，但仓库 `deny.toml` 实装 10 项（`ISC`、`BSD-3-Clause`、`CDLA-Permissive-2.0`、`Unicode-DFS-2016`、`Zlib`、`MIT-0`、`Unicode-3.0` 都在里面，且带 WSW-0 / PHASE-6A 补录注释与 `docs/rip3/wsw/04-ADR.md §四.3` 出处）。**F4 以实装为准**——判据必须能被机器复现，不能只信文档里的一句话。这条差异直接推翻了 F3 对 `scraper` 的拒因（见 `01` 的 F3-DEP-15 行）。

### G2 维护活跃度（**拆两条，不是一条**）

F3 只写了「最近一次发布 ≤ 6 个月」。这条会把**发版节奏慢但仓库活跃**的成熟库误杀（petgraph 实测：发版 439 天前，仓库 29 天前还在提交）。拆成两条后语义才准：

| 子门 | 通过判据 | 实测方法 |
|---|---|---|
| **G2a 发版活跃度** | `versions[0].created_at` ≥ **2026-06-13** | `GET https://crates.io/api/v1/crates/<c>` → `versions[0].created_at` |
| **G2b 仓库提交活跃度** | 默认分支最新提交 ≥ **2026-06-13** | `GET https://github.com/<owner>/<repo>/commits/<branch>.atom` → 首个 `<updated>` |

**G2 通过条件 = G2a **或** G2b**（任一满足）。

- `G2a 通过` → 正常引入。
- `仅 G2b 通过`（发版停滞、仓库活跃）→ **允许引入，但必须**：① `Cargo.toml` 用 **exact 钉**（`=x.y.z`，先例：本仓 `comrak = { version = "=1.1.0" }`）；② 在 G8 回退方案里写明「上游发版慢，缺陷需 fork/patch」的路径。
- `两条都不通过` → **G2 不通过**，一票否决。

> 为什么不能只看一条：只看 G2a 会误杀 petgraph（`0.8.3` 发版 2025-09-30 = 439 天前，但 `master` 提交 `2026-11-14T22:37:41Z`）；只看 G2b 会放过「仓库还活着但长期不发版、等于没有可用修复」的库。两条一起看，再按上表分流，才既不误杀也不放水。

### G3 能力重复

| 项 | 内容 |
|---|---|
| 通过判据 | ① 该能力在本仓**没有**已投产实现；**或** ② 有实现但明确是「替换自研」且 G7 的替换条件全部满足 |
| 不通过判据 | 已有 `pub` 入口 + 测试的同等能力，且无替换收益；或引入后同一能力存在**两套生命周期**（两套索引/两套存储/两套解析器） |
| 实测方法 | `grep -rn '<能力关键词>' --include=*.rs crates/` + 对照 F3 `01-matrix.md` 与 `docs/architecture-3.0/10-reuse-candidate-matrix.md`；命中即给出被重复实现的 `file:line` |

### G4 构建成本

| 项 | 内容 |
|---|---|
| 通过判据 | ① 闭包内**无 C/C++ 依赖**（无 `cc` / `cmake` / `pkg-config` / `bindgen` / `libz-sys` / `openssl-sys` / `cxx`），或虽有但**vendored 可离线编译**；② 闭包内最高 `rust_version` ≤ workspace `rust-version = "1.99"`；③ 增量 `cargo vendor` 后干净环境 `--offline` 构建通过 |
| 不通过判据 | 需要系统级 C/C++ 工具链且无法 vendored；MSRV 高于 1.99；增量 vendor 破坏既有 `--offline` 构建 |
| 实测方法 | `.cargo/config.toml` 已把 `crates-io` 换成 `directory = "vendor"`（`vendor/` 511 个目录、已入 git）→ 任何新 crate **必须 vendor 才能构建**。增量算法：拷 workspace `Cargo.lock` 到 scratch 工程、只加候选、`cargo metadata` 成功后 diff lock，`NEW` = 需 vendor 的新 crate，`BUMP` = 既有 crate 被改版本 |

### G5 红线

| 项 | 内容 |
|---|---|
| 通过判据 | 闭包内 `reqwest` 行数 = 0（workspace 基线本就是 1 行，来自 `chromiumoxide` 硬传递，不得因候选增加到 2 行） |
| 不通过判据 | 闭包引入 `reqwest`；或触碰 `crates/wsw-message/Cargo.toml:15` 红线 6 / `crates/wsw-runtime/Cargo.toml:116` 双检词形 |
| 实测方法 | `grep -c '^name = "reqwest"' <scratch>/Cargo.lock` |

### G6 契约兼容（L1/L2 已定接口）

| 项 | 内容 |
|---|---|
| 通过判据 | ① `crates/` 下 **42 个 `pub trait`** 的签名一律不动（F3 硬边界 B2）；② 第三方类型**不得出现在任何 `pub` API 签名上**（含 `pub fn` 参数/返回、`pub struct` 字段、`pub enum` variant 负载） |
| 不通过判据 | 需要改已定 trait 签名才能用；或把 `petgraph::Graph` / `calamine::Range` / `fs4::FileExt` 这类类型泄进 `pub` 面 |
| 实测方法 | `grep -rh '^pub trait ' --include=*.rs crates/ \| wc -l` = 42；引入 PR 上对 `pub` 面做 `grep -rn '<候选crate>::' --include=*.rs crates/` 应为 0（内部私有模块除外） |

> 为什么这条是硬门而不是建议：一旦第三方类型进 `pub` 面，G8 的「可回退」就不成立了——回退等于破坏性 API 变更。

### G7 替换自研 vs 新增能力（**区分处理**）

三种形态，各自附加条件：

| 形态 | 附加条件（全满足才算通过） |
|---|---|
| **替换自研** | ① 写出被替换实现的 `file:line`；② 行为等价性验收：原有测试全绿 + 新增「对位测试」证明新旧输出等价（不是「看起来一样」）；③ 有并存期（`cfg` 或 feature flag），不一次性删除旧实现 |
| **新增能力** | ① 有需求驱动（具体卡号 / 风险条目 / 下游依赖），不得凭空引入；② 不新增第二套同类抽象（同类 = 同一能力维度的第二个库） |
| **升级** | ① `default-features = false` 并按需最小 feature 集；② 全量回归（`cargo test --workspace`）+ 受影响的 golden/fixture 复验；③ 版本钉法与既有先例一致（exact 钉或 `workspace.dependencies` 单点） |

不通过判据：替换自研但无对位测试；新增能力但说不出谁需要它；升级但打开默认 feature（如 `comrak` 默认会拉 `cli` / `syntect-onig` / `bon`）。

### G8 可回退性

| 项 | 内容 |
|---|---|
| 通过判据 | ① 版本**只在 `[workspace.dependencies]` 单点声明**，成员 crate 一律 `workspace = true`，禁止成员里散写版本；② 引入是**一个可 `git revert` 的 commit**（`Cargo.toml` + `vendor/` 增量 + 调用点同 commit）；③ 文档写出**移除步骤**：删哪一行、`cargo vendor` 如何反向、调用点回退到哪个 `file:line`；④ 第三方类型不进出 `pub` 面（与 G6 同源） |
| 不通过判据 | 版本散写在多个成员 crate；vendor 增量与调用点分属不同 commit；写不出移除步骤；`pub` 面被污染 |
| 实测方法 | 引入 PR 上 `grep -n '<crate> = ' crates/*/Cargo.toml` 应为 0（只允许 `workspace = true`） |

---

## 3. 排序分（仅用于同槽位二选一，不参与准入）

两个候选都过八门、且争同一个能力槽位时（例：文件锁槽位的 `fd-lock` vs `fs4`），按下列 100 分排先后：

| 维度 | 权重 | 打分依据 |
|---|---:|---|
| 维护活跃度 | 30 | G2a 通过 = 20 分；G2b 距基准日 ≤ 90 天 = +10，≤ 180 天 = +5 |
| 生态采用 | 25 | `crate.downloads` 取对数分档（≥1e8 = 25、≥1e7 = 20、≥1e6 = 15、≥1e5 = 10、其余 5） |
| 依赖面增量 | 25 | `NEW`=0 或 1 → 25；2–5 → 20；6–15 → 12；16–30 → 6；>30 → 0 |
| MSRV 余量 | 20 | 1.99 − 候选 `rust_version`：≥0.20 → 20；≥0.10 → 15；≥0.05 → 10；其余 5；无声明按 10 |

**排序分不得推翻硬门结论**：分数再高，任一门不通过就是 `拒绝`。

---

## 4. 判定流程（照抄执行）

```
候选（来自 F3 06 候选表）
  │
  ├─ G1 许可证闭包（cargo-deny 真跑）──── 不通过 → 拒绝，拒因写 G1 + 具体 crate@ver
  ├─ G2 活跃度（G2a OR G2b）──────────── 不通过 → 拒绝，拒因写 G2 + 两个日期
  ├─ G3 能力重复 ─────────────────────── 不通过 → 拒绝，拒因写 G3 + 被重复实现 file:line
  ├─ G4 构建成本（vendor 增量 + MSRV）── 不通过 → 拒绝，拒因写 G4 + 具体原因
  ├─ G5 红线（reqwest）───────────────── 不通过 → 拒绝，拒因写 G5
  ├─ G6 契约兼容（42 trait / pub 面）─── 不通过 → 拒绝，拒因写 G6
  │
  └─ 八门全过
      ├─ G7 需求驱动成立？── 否 → 拒绝(不适用)
      └─ 是 → G8 回退方案可写？── 否 → 拒绝，拒因写 G8
              └─ 是 → 依赖 / 依赖(升级)
```

`延后` 只能出现在一种情况：**八门无硬失败，但需求驱动（G7②）现在不成立、且预计会出现**。必须写「触发条件」——写不出触发条件就不是延后，是 `拒绝(不适用)`。

---

## 5. 与 F3 的接口（F4 只做复核，不改 F3 的边界）

| F3 硬边界 | F4 如何处理 |
|---|---|
| B1 不整体接入四项目 | F4 不评整项目，只评 crate |
| B2 不改 42 个 `pub trait` | 落成 **G6 硬门**（从「边界声明」升级为「可机器验的判据」） |
| B3 不引 `reqwest` | 落成 **G5 硬门** |

F4 **有权推翻 F3 的单条裁决**（F3 自己写明「交 F4 复核后引入」），但**无权改 F3 的三条硬边界与五值词表**。推翻必须在 `01` 里给出实测证据，并在 `02` 里留原始命令输出。

---

## 6. 本卡的自我约束

- 只新增 `docs/architecture-3.0/f4-third-party-gate/` 下的文档与一个只读检查器。
- 不改 `crates/` 任何代码、不改 `Cargo.toml`、不改 `deny.toml`、不动 `vendor/`。
- 不新增/修改 L1/L2 已定契约（B2）。
- 候选集**锁定 F3 的 18 条**，不扩不缩；不做泛化生态调研。
- 传递依赖闭包**已算**（因为 G1 必须靠闭包才能判，这是本卡与 F3 最实质的差别），但**不 vendor、不落盘**——闭包结论进 `02`，vendor 动作留给研发开工包。
