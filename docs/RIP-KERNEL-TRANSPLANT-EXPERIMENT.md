# RIP 内核跨仓搬迁编译实验

**这是什么**：`docs/RIP-MODULARIZATION.md` 在 7.6 节点名了自己最强的一处证据缺口——「只证明了在 rip-core 仓库里摘掉业务层内核能编译，**没有**在另一个仓库里真的搬过去编译一次」。本文就是补这一步：把 24 个 kernel crate 真的搬到 rip-core 之外的目录里，在那里从零编译并跑通一次真实调用。

**证据强度**：本文所有结论都来自命令输出与退出码，不来自依赖表推断，也不来自印象。七个证据文件（01 一级 / 02 二级 / 03 五条负控 / 04 档位与 NO-TOUCH / 05 归属 / 06 cargo check / 07 引用条数复算）全部在 `experiments/kernel-transplant/evidence/` 下，每个都配了生成脚本或命令，可逐条复跑。

**一句话结论**：内核确实能被搬出 rip-core 独立编译、独立运行 —— 但前提是**把三个仓库根资产目录一起搬、并保持 `crates/<name>` 的目录层级**。这个前提不是本实验的额外装饰，它是内核当前的真实形状。谁要搬内核，就得接受这三个前提；不接受，就得先改内核。

---

## 一、目标与背景：这一节在补什么

`docs/RIP-MODULARIZATION.md:632` 起是「7.6 待核实项」，其中第三条原文（`docs/RIP-MODULARIZATION.md:638`）：

> 三档切分在其他产品上的实际可搬性。本轮只证明了「摘掉业务层内核能编译、测试不新增失败」，**没有**在另一个仓库里真的搬过去编译一次。这是本结论最强的一处边界，下一轮若要提升证据等级，需要做一次真实的跨仓搬迁实验。

对照 `docs/RIP-MODULARIZATION.md:185`（3.3 编译层面的实证）已经做到的事：在 rip-core 自己的 workspace 里用 `--exclude` 摘掉 5 个 domain 档与 3 个 app 档，剩下 24 个 kernel crate `cargo check` 通过（17.83 秒）、跑测试失败数不变（10 个，同一批）。那次实验能证明「摘掉业务层，内核侧不受影响」，但它仍然**在 rip-core 里**——path 都可能指回原仓，`workspace.package` 继承来自原仓，仓库根资产就在原地。所以它证明不了「把源码搬到别处还能成立」。

本文补的就是这一格。做完之后，7.6 第三条可以从「待核实」降级为「已核实，但有三个附带条件」——附带条件见第五节，那里也是本文最该被读的部分。

---

## 二、实验结构

### 2.1 目录树

```
experiments/kernel-transplant/
├── Cargo.toml                  # 独立 workspace（不是 rip-core 的 member）
├── .cargo/config.toml          # 离线 vendor 指向 ../../vendor
├── app/
│   ├── Cargo.toml              # 包名 transplant-demo，24 条 path 依赖
│   └── src/main.rs             # 真实调用 5 个 kernel crate
├── run.sh                      # 一级证据：path 依赖指回原仓
├── make-independent.sh         # 二级证据：复制到独立目录从零编译
├── check-boundary.py           # 档位隔离检查器（kernel 不许依赖 domain/app）
└── evidence/
    ├── 01-level1.txt           # 一级实跑输出
    ├── 02-level2.txt           # 二级实跑输出
    ├── 03-negative-controls.sh # 五条负控的录制脚本
    ├── 03-negative-controls.txt# 五条负控的输出（含回滚复验）
    ├── 04-boundary-and-notouch.txt # 档位检查 + NO-TOUCH 哈希
    ├── 04-boundary-and-notouch.sh  # 上一条的生成脚本（可复跑）
    ├── 05-scope-attribution.txt    # 本卡改动范围取证
    ├── 06-gate-compile.txt         # cargo check 两处（实验目录 / 搬迁目录）与 build+run
    ├── 07-ref-count-reconcile.sh   # 「编译期硬依赖几条」的可复算脚本
    └── 07-ref-count-reconcile.txt  # 上一条的输出（含 29 条逐条明细）
```

### 2.2 引入方式：两种都做了，各自证明不同的东西

任务卡允许两种引入方式（path 指回原仓 / 从副本引入），本文**两种都跑**，因为它们的证据力不同，混在一起说会夸大结论：

| 级别 | 做法 | 脚本 | 它证明什么 | 它**不**证明什么 |
| --- | --- | --- | --- | --- |
| 一级 | 实验仓是独立 workspace，`app` 用 path 依赖指回 `../../../crates/<name>` | `run.sh` | 内核能被一个**不同的 workspace** 当作外部依赖引入并编译、调用 | 源码搬走后还能编。此时 crate 文件仍在 rip-core 里 |
| 二级 | 把 24 个 crate **原样复制**到 `/tmp/kernel-transplant-independent/crates/`，连根资产目录一起复制，在那里从零编译 | `make-independent.sh` | 源码真的离开 rip-core 之后仍然能编、能跑 —— 这才是 7.6 要的那级证据 | 换一台机器/换一个 git 仓的 CI 也能编（未验证，见 5.3） |

一级不是多余的。它是二级的**对照**：如果一级都不通，说明内核连「被外部 workspace 引用」都做不到，那问题比搬迁更基础。两级都通，才能把结论说成「引用没问题、搬走也没问题」。

`cargo metadata` 把两级的差别量化出来了（`evidence/01-level1.txt`）：

```
一级：workspace_root    = /media/emo/code/pensting/rip-core/experiments/kernel-transplant
      workspace_members = 1  ['.../experiments/kernel-transplant/app#transplant-demo@0.1.0']
      database       manifest = /media/emo/code/pensting/rip-core/crates/database/Cargo.toml
      domain         manifest = /media/emo/code/pensting/rip-core/crates/domain/Cargo.toml
      report-engine  manifest = /media/emo/code/pensting/rip-core/crates/report-engine/Cargo.toml
```

四个依赖包的 manifest 全部解析回 `rip-core/crates/` —— 一级的 crate 文件根本没有离开原仓，`workspace_members` 里只有 app 一个。二级（`evidence/02-level2.txt`）才是 `members: 25`、`workspace_root=/tmp/kernel-transplant-independent`。

### 2.3 引入清单：24 个 kernel crate 逐条列名

按 `docs/RIP-MODULARIZATION.md:57` 的 2.2 三档映射表，kernel 档 24 个：

```
domain            database          audit-engine      resource-engine
search-engine     unified-search    quality-engine    tool-registry
tool-engine       runtime-gateway   context-broker    plugin-registry
plugin-runtime    plugin-orchestrator                 agent-engine
research-engine   verification-engine                 workflow-engine
intel-db          knowledge-orchestrator              document-router
report-engine     knowledge-contracts                 registry-plane
```

`app/Cargo.toml` 里 24 条 path 依赖，一条不多一条不少。域档 5 个（`rtis-search` `rtis-kit` `wsw-message` `wsw-poc` `wsw-runtime`）与出口档 3 个（`mcp-server` `rp-mcp-parity` `rp-eri-parity`）**一个都没引入** —— 这是本实验的结构前提，也是 `check-boundary.py` 的判据来源。

### 2.4 实验 crate 里做了什么：不是 `use` 一下

`app/src/main.rs` 串了一条跨 5 个 crate 的真实链路，每一步都真调用公开 API 并检查返回值：

| crate | 调用的 API | 实测输出 |
| --- | --- | --- |
| `database` | `Pool::open(PoolConfig{ path: DbPath::Memory, readonly: false, max_connections: 1, busy_timeout: 5s })` + `migrate(&pool, &migrations)` | `migrated 36 files from ../../migrations` |
| `domain` | `ResourceId::try_new("gh:example/repo")` | `resource id = gh:example/repo` |
| `audit-engine` | `AuditEngine::new(pool.clone())` + `AuditEvent::new(...).with_entity().with_correlation("corr-transplant-1").with_trace(...)` + `engine.emit(ev)` + `engine.trace("corr-transplant-1")` | `emitted event_id=1 buffered=0 replay=1` |
| `knowledge-contracts` | `contract_docs()` | `10 contract modules: ["knowledge-store", "ingestion", "entity-relation"]` |
| `tool-registry` | `Registry::open(pool.clone()).discover()` | `discovered 0 tools` |

最后一行为什么是 0：内存库里没有注册任何工具，查询跑通、返回空集，这是预期结果而非失败。这条检查的意义在于 `Registry::open` 真的执行了建表与查询，不是编译期就消失的调用。

一个细节值得记下来：`engine.trace()` 必须传 **correlation_id**，传 trace_id 会回放 0 条。第一版写的就是 trace_id，`replay=0` 看着像通了，其实是没查到东西。

---

## 三、实跑结果

全部为真实退出码，**未经过管道取 `$?`**（`make-independent.sh` 把 cargo 输出重定向到 `build.log` 再单独取 `$?`，因为 `cmd | tail` 取的 `$?` 是 tail 的）。

### 3.1 一级：独立 workspace 引入原仓 crate

命令与输出（完整见 `evidence/01-level1.txt`）：

```
$ cd experiments/kernel-transplant && cargo clean && ./run.sh
cargo 1.99.1 (5f94df478 2026-08-27)
== build (offline, 24 kernel crates as path deps) ==
   Compiling agent-engine v0.2.0 (/media/emo/code/pensting/rip-core/crates/agent-engine)
   Compiling workflow-engine v0.2.0 (/media/emo/code/pensting/rip-core/crates/workflow-engine)
   Compiling transplant-demo v0.1.0 (/media/emo/code/pensting/rip-core/experiments/kernel-transplant/app)
    Finished `dev` profile [optimized + debuginfo] target(s) in 1m 09s
BUILD_EXIT=0

== run demo (real calls into kernel crates) ==
[database] migrated 36 files from ../../migrations
[domain]   resource id = gh:example/repo
[audit]    emitted event_id=1 buffered=0 replay=1
[contracts] 10 contract modules: ["knowledge-store", "ingestion", "entity-relation"]
[registry]  discovered 0 tools
OK kernel-transplant consumed 5 kernel crates end-to-end
RUN_EXIT=0
```

耗时说明：这次是 `cargo clean` 后的完整重建（1 分 09 秒，走 `[profile.dev]` 未优化档，所以比二级的 release 优化档慢）。增量重建 0.16 秒。

### 3.2 二级：搬到独立目录从零编译

命令与输出（完整见 `evidence/02-level2.txt`）：

```
$ cd experiments/kernel-transplant && ./make-independent.sh
== source = /media/emo/code/pensting/rip-core
== target = /tmp/kernel-transplant-independent
== 1) 复制 24 个 kernel crate 到 <目标>/crates/（保持层级，不改一行源码） ==
copied 24 crates
== 2) 仓库根资产：编译期 include_str! 与运行期迁移都从这里读 ==
  copied migrations
  copied migrations_pg
  copied schemas
  copied manifests
== 3) 生成实验仓 workspace 清单（继承段从源仓复制，path 改指本仓副本） ==
members: 25
== 4) cargo config: 复用源仓 vendor（唯一一处指向 rip-core 的路径） ==
== 5) 在隔离目录构建（--offline） ==
   Compiling transplant-demo v0.1.0 (/tmp/kernel-transplant-independent/app)
    Finished `dev` profile [optimized + debuginfo] target(s) in 41.30s
COMPILING_LINES=338
BUILD_WALL=41.4s
BUILD_EXIT=0
== 6) 在隔离目录运行 demo ==
[database] migrated 36 files from ./migrations
[domain]   resource id = gh:example/repo
[audit]    emitted event_id=1 buffered=0 replay=1
[contracts] 10 contract modules: ["knowledge-store", "ingestion", "entity-relation"]
[registry]  discovered 0 tools
OK kernel-transplant consumed 5 kernel crates end-to-end
RUN_EXIT=0
```

338 行 `Compiling`、冷构建 41.4 秒、退出码 0。这个目录里**不存在任何指向 `rip-core/crates/` 的 path 依赖**；唯一的 rip-core 绝对路径是 `.cargo/config.toml` 里 vendor 目录那一行（见 5.3）。

### 3.3 档位隔离检查：源仓与搬迁目录一致

命令与输出（完整见 `evidence/04-boundary-and-notouch.txt`）：

```
$ python3 check-boundary.py /media/emo/code/pensting/rip-core
crates_checked=24 domain_tier=5 app_tier=3
violations=0
SRC_EXIT=0

$ python3 check-boundary.py /tmp/kernel-transplant-independent
crates_checked=24 domain_tier=5 app_tier=3
violations=0
DST_EXIT=0
```

两个位置都是 0 违规。这条的意义：搬迁没有引入新的档位越界 —— 但要读懂它只覆盖了 `Cargo.toml` 的声明文本，语义层的耦合不在此列（见 5.2）。

这条绿的**覆盖面**还要再限一次：`violations=0` 只在「内部依赖都写成单行花括号」时等于「真的没有越界边」。24 个 kernel crate 现在 94 条内部依赖全是单行花括号写法（跨行 0、纯字符串 0），所以这次的 0 是真的 0。NC-E 已经实测出反面：同一个越界边换成跨行写法，脚本判 `violations=0`、退出码 0，静默放过。**判据的覆盖面受写法限制**——这句话要和 5.2 的第二条一起读。

### 3.4 GATE COMPILE 的原文口径：`cargo check`

任务卡的 GATE COMPILE 写的是「新 crate 在实验目录内 cargo check 真实跑通」。上面 3.1/3.2 用的是 `cargo build`（因为要跑 demo 就得产物），这里补上 `cargo check` 本身的退出码（完整见 `evidence/06-gate-compile.txt`）：

```
== 1. 实验目录 experiments/kernel-transplant（一级：path 依赖指回原仓）==
CHECK_EXIT=0
    Finished `dev` profile [optimized + debuginfo] target(s) in 0.15s

== 2. 搬迁目录 /tmp/kernel-transplant-independent（二级：源码真搬走）==
# 先 cargo clean，确保是冷跑而不是命中缓存
DST_CHECK_EXIT=0
DST_CHECK_WALL=25.8s
DST_CHECKING_LINES=245
    Checking transplant-demo v0.1.0 (/tmp/kernel-transplant-independent/app)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 25.75s

== 3. 搬迁目录 build + run（产物与运行）==
DST_BUILD_EXIT=0
DST_BUILD_WALL=37.8s
DST_COMPILING_LINES=292
DST_RUN_EXIT=0
[registry]  discovered 0 tools
OK kernel-transplant consumed 5 kernel crates end-to-end
```

三个数要分清，别混着引用：

| 命令 | 目录 | 是否冷跑 | 退出码 | 耗时 |
| --- | --- | --- | --- | --- |
| `cargo check` | 实验目录（一级） | 命中缓存 | 0 | 0.15s |
| `cargo check` | 搬迁目录（二级） | `cargo clean` 后冷跑 | 0 | 25.8s（cargo 自报 25.75s，245 行 Checking） |
| `cargo build` + run | 搬迁目录（二级） | 承接上一次 check 的中间产物 | 0 / 0 | 37.8s（292 行 Compiling） |

一级那个 0.15 秒**不能当作「编译很快」的证据**，它是命中缓存；真正说明「从零能编」的是二级那两行。

顺带说明另一处容易被当成矛盾的数字：3.2 节（`evidence/02`）记的是 `COMPILING_LINES=338` / `BUILD_WALL=41.4s`，本节 3 段记的是 292 / 37.8s。差别在**起点不同**，不是数据打架。3.2 的场景是 `make-independent.sh` 先把目标目录整个 `rmtree` 再重建，`target/` 完全不存在，连 proc-macro 与 build script 都要现编，所以是 338 个单元；本节 3 段是在 `cargo clean` 之后先跑了一次 `cargo check`（245 个单元），再 `cargo build`——两类构建共用 proc-macro 与 build script 的产物，`build` 这一步就少编了 46 个单元。两个数各自都对，引用时要说清是哪个场景。

---

## 四、负控：五条，全部实测变红后回滚

负控的作用是证明「实验不是空转」—— 如果改坏了还是一片绿，那绿色本身就不可信。五条都在 `/tmp/kernel-transplant-independent` 上做，因为那里是副本，改坏不影响 rip-core；脚本自带前置「重建到干净状态」，避免脏状态传染（第一版就踩过：NC-D 把目录压平之后，NC-A/B/C 全部变成假红）。

前四条打的是**实验结论是否为空转**；第五条（NC-E）打的是**判据本身**——它证明 `check-boundary.py` 有一个已知的漏检写法。两类负控都要有，只打第一类会留下「守门的那个脚本自己靠不靠得住」这个洞。

完整输出见 `evidence/03-negative-controls.txt`。

### 4.1 NC-A：抽掉 app 真实使用的依赖

**改了什么**：从 `app/Cargo.toml` 删掉 `database = { path = ... }` 这一行。
**为什么**：验证 demo 确实依赖它，而不是「反正能编」。
**变红**：

```
NC_A_BUILD_EXIT=101
error[E0433]: cannot find module or crate `database` in this scope
error[E0433]: cannot find module or crate `database` in this scope
```

**回滚**：恢复 `app/Cargo.toml` → `NC_A_RESTORED_EXIT=0`。

### 4.2 NC-B：给 kernel crate 植入 domain 档依赖（本实验最重要的一条）

**改了什么**：把 `crates/wsw-message`（domain 档）复制进目标目录、加进 members，并在 `crates/quality-engine/Cargo.toml` 的 `[dependencies]` 里加一行 `wsw-message = { path = "../wsw-message" }`。
**为什么**：验「kernel 不许依赖 domain」这条铁律到底由谁守。
**结果**：

```
NC_B_BUILD_EXIT=0   <-- 编译居然过，证明编译器不承担档位隔离
crates_checked=24 domain_tier=5 app_tier=3
violations=1
  VIOLATION quality-engine -> wsw-message (kernel 依赖 domain 档)
NC_B_CHECK_EXIT=1
```

**这条是本实验最有价值的发现，任务卡预判到了这种情形并要求如实写出来**：任务卡说「若编译仍过，说明该实验的隔离方式本身不够严，必须在报告里如实写出来并改进隔离方式，不能掩盖」。事实是编译**确实照过**，因为 Cargo 层面 `quality-engine → wsw-message` 是一条完全合法的边，编译器没有「档位」这个概念。

改进方式是有的，但不在编译器侧：`check-boundary.py` 读 `Cargo.toml` 的 `[dependencies]` / `[dev-dependencies]` / `[build-dependencies]` 三段，逐条比对三档名单，报出越界边并以退出码 1 失败。它能查出来，是因为它查的和编译器查的不是同一件事。**推论：档位隔离是纪律，不是类型系统保证的。任何一次依赖声明都可能悄悄破坏它，只能靠脚本守。** 这与 `docs/RIP-MODULARIZATION.md:601`（7.1「三档表的登记是人工的，脚本只保证完整性」）是同一个事实的两面。

**回滚**：恢复 `quality-engine/Cargo.toml`、删掉 `crates/wsw-message`、从 members 摘除 → `violations=0`、`NC_B_RESTORED_EXIT=0`。

### 4.3 NC-C：抽走被 `include_str!` 编译期内嵌的 schema

**改了什么**：`mv schemas/report-ir/report-ir-v1.schema.json` 走，`touch crates/report-engine/src/ir.rs` 强制重编。
**为什么**：验证内核在**编译期**就依赖仓库根资产，而不是运行期才读。
**变红**：

```
NC_C_BUILD_EXIT=101
error: couldn't read `crates/report-engine/src/../../../schemas/report-ir/report-ir-v1.schema.json`: No such file or directory (os error 2)
```

**回滚**：放回文件 → `NC_C_RESTORED_EXIT=0`。注意第一遍做这条时失败了：脚本里「还原」步骤在「构建」之前就跑了，等于没测。必须先移走、单独构建、再还原。

### 4.4 NC-D：压平目录层级

**改了什么**：把 24 个 crate 从 `<目标>/crates/<name>` 移到 `<目标>/<name>`，members 与 `app` 的 path 同步改（保证 Cargo 层面仍然自洽）。
**为什么**：验证「必须保持 `crates/` 层级」这个说法是不是真的。
**变红**：

```
NC_D_BUILD_EXIT=101
error: couldn't read `report-engine/src/../../../schemas/report-ir/report-ir-v1.schema.json`: No such file or directory (os error 2)
error: couldn't read `report-engine/src/../../../schemas/sarif/sarif-schema-2.1.0.json`: No such file or directory (os error 2)
error: couldn't read `intel-db/src/../../../schemas/document-ir/ir-v1.schema.json`: No such file or directory (os error 2)
```

**回滚**：重跑 `make-independent.sh` → `NC_D_RESTORED_EXIT=0   BUILD_EXIT=0 RUN_EXIT=0`。

这条独立证明了 5.1 的第二个条件：目录位置不是自由的。`../../../schemas/` 是硬编码的相对路径，crate 在 `crates/` 下才恰好指到仓库根。

### 4.5 NC-E：把违规依赖写成跨行花括号，暴露 `check-boundary.py` 的判据边界

**改了什么**：和 NC-B 一样把 domain 档的 `crates/wsw-message` 复制进来、加进 members，但依赖那一行不写成单行，而写成跨行：

```toml
wsw-message = {
    path = "../wsw-message",
}
```

**为什么**：`check-boundary.py:20` 的 `DEP_RE` 是 `^([A-Za-z0-9_-]+)\s*=\s*\{[^}]*\}\s*$` —— 要求整条依赖在一行内闭合。跨行写法天然匹配不上。NC-B 证明了「脚本能查出违规」，NC-E 要问的是「脚本在什么情况下查不出违规」；只有后者能说明 NC-B 的绿究竟覆盖了多大范围。

**结果**：

```
NC_E_BUILD_EXIT=0   <-- 编译照过
crates_checked=24 domain_tier=5 app_tier=3
violations=0
NC_E_CHECK_EXIT=0   <-- 0 即脚本没查出来，盲区成立
```

同一个越界边（`quality-engine → wsw-message`），单行写法被判 `violations=1 / 退出码 1`，跨行写法被判 `violations=0 / 退出码 0`。**判据的覆盖面取决于写法，这是脚本自身的性质，不是本次改动造成的。**

**回滚**：恢复 `quality-engine/Cargo.toml`、删掉 `crates/wsw-message`、从 members 摘除 → `violations=0`、`NC_E_RESTORED_EXIT=0`。

**这个盲区现在的实际风险是 0，但那是运气不是保证。** 用 TOML 解析器把 24 个 kernel crate 的内部依赖逐条比对（判据：`tomllib` 读出来的依赖名落在三档名单里，且它在原文里的写法不是单行花括号），实测结果：

```
24 个 kernel crate 的内部依赖写法分布: {'inline_brace': 94, 'multibrace': 0, 'plain_str': 0, 'table': 0}
check-boundary.py 会漏检的: 0
```

94 条内部依赖全是单行花括号，一条不漏。所以 `evidence/04` 的 `violations=0` 在当前仓库状态下是可信的。但换个写法就静默放过——包括 `foo = "0.1"` 这种最简单、也最容易有人顺手写成的形式。

---

## 五、这证明了什么 / 这不证明什么

### 5.1 证明的

1. **内核能被一个完全不同的 workspace 当作外部依赖引入、编译、真实调用**（一级，`BUILD_EXIT=0` / `RUN_EXIT=0`）。
2. **把 24 个 kernel crate 的源码真的搬出 rip-core、放在 `/tmp` 下的独立目录里，仍然能从零编译（338 个目标、41.4 秒、退出码 0）并跑通同一套调用**（二级）。
3. **搬迁之后档位隔离没有被破坏**：源仓与搬迁目录 `violations=0`，两处一致。
4. **这条链上没有任何一处需要改 kernel crate 的源码**。24 个 crate 是 `cp -r` 原样复制的。任务卡写明「若实验必须改动某个 crate 才能编译通过，那本身就是最重要的发现」—— 这个发现没有出现。

### 5.2 不证明的（这一节比上一节重要）

**一、不证明「内核可以直接用于另一个业务产品」。** 本实验的 app 是 69 行的 demo，它调用内核、检查返回值、然后退出。没有业务侧的数据模型、没有并发压力、没有长跑、没有错误恢复路径、没有 API 稳定性承诺。今天能编能跑，不等于明天不会因为内核改一个签名就全线崩。

**二、不证明语义层的档位隔离，也不证明判据本身没有漏检。** `check-boundary.py` 判的是 `Cargo.toml` 的依赖声明文本。NC-B 已经证明编译器不管这件事；同样地，脚本也管不到「kernel crate 里 `use` 了一个 domain 档的概念但通过 trait 注入绕过了依赖声明」这种情形。`docs/RIP-MODULARIZATION.md:608`（7.2「词汇口径只数非注释生产行，不计语义」）说的就是同一类盲区。

更具体一层：**档位隔离由本脚本守，而本脚本只认单行花括号写法**（`check-boundary.py:20` 的 `DEP_RE` 要求整条依赖在一行内闭合）。NC-E 已实测：同一条越界边，写成 `wsw-message = { path = "../wsw-message" }` 被判违规，写成跨行花括号就被静默放过，两次 `violations` 分别是 1 和 0。当前 24 个 kernel crate 的 94 条内部依赖全是单行花括号、跨行 0 条、纯字符串 0 条，所以**现在没有漏检，但这是运气不是保证**——将来谁写成 `foo = "0.1"` 或把花括号拆成多行，脚本就静默放过。判据的覆盖面受写法限制，这是脚本自身性质，不是本次改动引入的。

**三、不证明换机器、换 CI 也能编。** 二级的 `.cargo/config.toml` 仍然把 `vendor` 指向 `/media/emo/code/pensting/rip-core/vendor`——这是目标目录里**唯一**一处指向 rip-core 的路径，本实验没有消除它，只是把它标出来了。真正的彻底独立需要把 vendor 一起复制（约几百 MB）或改用网络拉取，两者都没做。所以准确的表述是「源码与仓库根资产搬走了，依赖缓存没有」。

**四、不证明三个仓库根资产目录可以不要。** 恰恰相反，第五节的三条耦合都在说它们不能不要。

### 5.3 实测出来的三处真实耦合（比「跑通了」更有价值的部分）

任务卡要求：「如果出现文档没预料到的问题，逐条列出来并给 path:line，这类发现比跑通了更有价值」。下面三条都是本次实测新暴露的，`docs/RIP-MODULARIZATION.md` 的 3.3 节（只做 `--exclude`）不可能看到它们，因为那次实验的仓库根资产就在原地。

**耦合一：三个仓库根目录是编译期硬依赖，生产代码 29 条、涉及 7 个 crate。**

先把口径钉死，因为这一节被复核过两次、算出过三个不同的数。判据只有一条：**把宏的路径参数解析成绝对路径，看它是否落在自己 crate 目录之外**。不是「`include_str!` 出现几次」，也不是「字符串里有几个 `../../`」。

复算脚本：`experiments/kernel-transplant/evidence/07-ref-count-reconcile.sh`，输出存 `evidence/07-ref-count-reconcile.txt`，退出码 0。

```
$ cd experiments/kernel-transplant && bash evidence/07-ref-count-reconcile.sh
kernel crate 数: 24
宏调用总数（含 crate 内自引用）: 64
落在自己 crate 目录外: 39  = 生产 29 + 测试 10

生产路径: 29 条，涉及 7 个 crate
  按目标根目录: {'schemas': 24, 'manifests': 4, 'migrations_pg': 1}
  按写法:       {'literal': 9, 'concat': 20}
测试路径: 10 条，涉及 2 个 crate
  按目标根目录: {'docs': 7, 'crates': 2, 'migrations_pg': 1}
```

| 根目录 | 生产引用 | 位置 |
| --- | --- | --- |
| `schemas/` | 24 | `crates/research-engine/src/contract.rs`(14) `crates/verification-engine/src/contract.rs`(5) `crates/report-engine/src/ir.rs:23`(1) `crates/report-engine/src/qc.rs:29`(1) `crates/intel-db/src/ir.rs:17`(1) `crates/plugin-registry/src/manifest.rs:30`(1) `crates/workflow-engine/src/dsl.rs:37`(1) |
| `manifests/` | 4 | `crates/plugin-orchestrator/src/lib.rs:23` `:380` `:615`、`crates/plugin-orchestrator/src/bin/rp-graph.rs:43` |
| `migrations_pg/` | 1 | `crates/intel-db/src/lib.rs:138` —— `refinery::embed_migrations!("../../migrations_pg")` |

按 crate：`research-engine`(14) `verification-engine`(5) `plugin-orchestrator`(4) `report-engine`(2) `intel-db`(**2**) `plugin-registry`(1) `workflow-engine`(1) = 29。

`intel-db` 是 2 条不是 1 条 —— 它在上面那张表里出现两行：`schemas/` 的 `crates/intel-db/src/ir.rs:17` 与 `migrations_pg/` 的 `crates/intel-db/src/lib.rs:138`。写成 1 会让 14+5+4+2+1+1+1=28 与总数 29 对不上。`evidence/07-ref-count-reconcile.sh` 的输出里它也正是两行：

```
   intel-db               migrations_pg    1
   intel-db               schemas          1
```

**为什么同一个仓库会数出 9 条和 29 条两个数——这是本卡最该记下来的一条。**

差异不在谁数错，在**路径写法**：24 条 `schemas/` 引用里有 20 条写成

```rust
include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../schemas/research-capability/planner.request-v1.json"
))
```

路径被拆在两行、包在 `concat!` 里。只按单行 `include_str!("...")` 扫（无论是 `grep 'include_str!("'` 还是「`include_str!` 后面紧跟字符串字面量」的正则），**这 20 条全部漏检**，剩下的正好是 9 条（`schemas/` 4 + `manifests/` 4 + `migrations_pg/` 1），涉及 4 个 crate（`intel-db` `plugin-orchestrator` `plugin-registry` `report-engine`）。复核方给出的「9 条 / 4 个 crate」就是这么来的，它和 29 条**不是矛盾，是同一个仓库的两种扫法**。20 条漏检的全部集中在 `research-engine`(14) `verification-engine`(5) `workflow-engine`(1)，这三个 crate 恰好是清一色用 `concat!` 写法的。

两边的交集完全对得上：复核方点名的 8 条生产引用（`intel-db/src/ir.rs:17`、`plugin-registry/src/manifest.rs:30`、`report-engine/src/ir.rs:23`、`report-engine/src/qc.rs:29`、`plugin-orchestrator/src/lib.rs:23` `:380` `:615`、`bin/rp-graph.rs:43`）在本脚本的输出里逐条存在；他漏的 20 条也逐条列在 `evidence/07` 的「生产路径明细」里。

这个盲区**直接威胁实验本身的可信度**：搬迁目录之所以能编过，靠的就是这 29 条里的每一条都被 `cp -r` 带过去了。若统计只看 9 条，就会以为「三个根目录搬过去大半是空的也够」，而实际上 `schemas/research-capability/`（14 个文件）、`schemas/verification/`（5 个）缺一个就编不过——`cargo` 的报错形态和 NC-C 一样。

**另一条口径澄清：`migrations/`（仓库根那一份，非 `migrations_pg/`）不是内核的编译期依赖。**

它唯一的引用在 `crates/wsw-runtime/src/passive.rs:439`（`include_str!("../../../migrations/030_wsw_ws_frame.sql")`），而该行落在 `:412` 的 `#[cfg(test)] mod tests` 之内，只在测试构建里读；`wsw-runtime` 属于 domain 档，本来也不在这 24 个 crate 里。脚本反证：kernel 24 引用仓库根 `migrations/` 的条数 = **0**。所以「三个仓库根目录」里没有它，别并进来。

**测试路径那 10 条也不是编译期硬依赖**，它们的落点是 `docs/phase8/samples/*.json`(7)、`crates/report-engine/tests/fixtures/main-report.json`(2)、`migrations_pg`(1)。`docs/` 那 7 条有意思：`workflow-engine` 的集成测试去读 `docs/` 下的样例，意味着 `cargo test` 也离不开仓库根的 `docs/phase8/`。但这不影响 `cargo build`，也不影响搬 crate 的结论，只影响搬完之后能不能跑测试——记在这里以免将来有人拿「搬迁目录 `cargo test` 挂」当反例。

统计口径还要再挡一层虚高：全库宏调用 64 条，其中 25 条落在自己 crate 目录内，随 crate 一起搬，不算外部依赖——`report-engine`(12)、`knowledge-contracts`(11)、`tool-engine`(1)、`context-broker`(1)。`knowledge-contracts` 那 11 条写的是 `../contracts/*.md` 与 `../../contracts/CHANGELOG.md`，normpath 后是 `crates/knowledge-contracts/contracts/`（该目录确有 11 个文件），一眼看上去像指到不存在的 `crates/contracts/`，实际不是。64 − 25 = 39，再按生产/测试切成 29 + 10。

因为都是 `include_str!` / `embed_migrations!`，这些内容**在编译期就被塞进二进制**了，不是运行期读文件。所以「搬 crate」这件事在任何情况下都自动包含「搬这三个目录」，没有得选。NC-C 就是这条的实证。

**耦合二：目录层级本身是契约的一部分，且相对路径是按「文件所在深度」数的。** 所有 `include_str!` 都写成 `../../../schemas/...` 这种数着层级上跳的相对路径：`crates/<name>/src/*.rs` 上跳三级到仓库根，所以用 `../../../`；而 `crates/plugin-orchestrator/src/bin/rp-graph.rs:43` 深了一层，同一个文件写成 `include_str!("../../../../manifests/plugins/knowledge.attack-stix.json")`。也就是说路径不是按「crate 在 crates/ 下」写的，是按「这个 .rs 文件离仓库根几层」写的。反过来说，只要整棵树的相对深度不变，搬到哪里都行；一旦某层被压掉（NC-D），这批路径就全废。

顺带一提路径写法**不统一**：`research-engine` / `verification-engine` / `workflow-engine` 用的是 `include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/..."))`（20 条），其余用的是纯相对路径字面量（9 条）。前者反而**更能抗搬动**——它跟着 crate 走，只要求「crate 的祖父目录是仓库根」；后者要求「crate 恰好在 `crates/` 下」。统一到前者，耦合二就能从「必须保持层级」松成「必须放在仓库根下两级」。

**耦合三：`workspace.package` 继承段必须跟着走。** 24 个 crate 的 `Cargo.toml` 都写 `edition.workspace = true` / `version.workspace = true`，这些值来自 rip-core 根 `Cargo.toml` 的 `[workspace.package]`。单独测过失败形态：只把 `crates/domain` 的副本放进一个空 workspace（`/tmp/iso-inherit`，成员只有 `domain`），报

```
error: failed to load manifest for workspace member `.../domain`
  error inheriting `edition` from workspace root manifest's `workspace.package.edition`
EXIT=101
```

所以 `make-independent.sh` 第 3 步用 python 从源仓 Cargo.toml 里把 `[workspace.package]` 与 `[workspace.dependencies]` 两段原样抄过来（截到 `[profile.release]` 之前），再把 path 依赖改指本仓副本。**这两段是内核 crate 的一部分形状，不是实验仓的装饰。**

反过来说，一级证据里这两段是多余的——我实测过：把实验仓的继承段整段删掉，`cargo clean` 后仍 `EXIT=0`（69.5 秒、338 个 `Compiling`），因为 path 依赖指回原仓，继承由原仓提供。这个结果推翻了我一开始「必须提供同名 workspace.package」的猜测。一级不提供也能编，只有二级（源码真的搬走）才必须要。

---

## 六、与 `docs/RIP-MODULARIZATION.md` 结论的关系

### 6.1 与第三节编译实证一致的部分

`docs/RIP-MODULARIZATION.md:185`（3.3 实验一）：24 个 kernel crate 在 `--exclude` 掉全部 domain 与 app 档后 `cargo check` 通过、17.83 秒、退出码 0。

本文的两级实验与它**不矛盾，且方向上一致**：都得出「24 个 kernel crate 作为一个整体是可编译的、不需要业务层在场」。本文把这一条从「在 rip-core 内部摘掉」推进到「在 rip-core 外部搬走」，结论仍然成立。

### 6.2 与 7.6 第三条的关系

`docs/RIP-MODULARIZATION.md:638` 的「待核实」现在可以改口径。建议的替换措辞（本文不代改那份文档，只给建议）：

> ~~本轮只证明了「摘掉业务层内核能编译、测试不新增失败」，**没有**在另一个仓库里真的搬过去编译一次。~~
>
> 已在独立目录做过一次真实搬迁（`docs/RIP-KERNEL-TRANSPLANT-EXPERIMENT.md`）：24 个 kernel crate 原样复制到 rip-core 之外的独立 workspace，从零编译 338 个目标 41.4 秒、退出码 0，demo 真实调用 5 个 crate 通过。搬迁成立的前提有三条：三个仓库根资产目录（`schemas/` `manifests/` `migrations_pg/`，29 条编译期引用：24 + 4 + 1）必须一起搬；整棵树的相对层级必须保持（路径按「.rs 文件离仓库根几层」写）；`vendor/` 未搬。所以「可搬」成立，「可独装成包」尚不成立。

### 6.3 与 7.7「什么会推翻本文的结论」的补充

`docs/RIP-MODULARIZATION.md:640` 的 7.7 列了推翻条件。本次实验给其中一类补了个具体形态：**如果哪天某个 kernel crate 通过 `include_str!` 引用了 domain 档目录下的文件（比如某个业务 schema），那么即使 `Cargo.toml` 的依赖声明是干净的，`check-boundary.py` 也查不出来，而这个 crate 事实上已经依赖业务层了。** 这不是假设——`knowledge-contracts` 就 `include_str!("../../contracts/CHANGELOG.md")`，虽然 `contracts/` 不属于任何一档，但这个模式一旦被套用到 domain 档目录，档位隔离就有了一个脚本看不见的漏洞。建议 `check-boundary.py` 将来加一条规则：kernel crate 的 `include_str!`/`include_bytes!`/`embed_*!` 路径不得落在 domain 档 crate 的目录里。

---

## 七、复跑方法

三个入口，全部一条命令：

```
cd experiments/kernel-transplant

./run.sh                  # 一级：run | build | clean 三个子命令
./make-independent.sh     # 二级：复制到 /tmp/kernel-transplant-independent 并编译运行
./evidence/03-negative-controls.sh   # 五条负控（自带前置重建，全程约 6 分钟）
./evidence/04-boundary-and-notouch.sh # 档位检查 + NO-TOUCH 哈希核对
./evidence/07-ref-count-reconcile.sh  # 「编译期硬依赖几条」复算（含逐条明细）

python3 check-boundary.py /media/emo/code/pensting/rip-core        # 档位检查（源仓）
python3 check-boundary.py /tmp/kernel-transplant-independent       # 档位检查（搬迁目录）
```

环境：cargo 1.99.1 (5f94df478 2026-08-27)，全部 `--offline`，依赖来自 `vendor/`。

两个只需要「重新取数」、不需要重跑编译的脚本值得单独说：`07` 是纯静态扫描，秒级出结果，用来复核「29 条」这类数字；`04` 里 NO-TOUCH 那一段依赖 `/tmp/transplant/baseline-before.sha256`，若该基线已被清掉，脚本会明说「无法比对」而**不会**假装通过——那时要用 `git log`／`git status` 另找基线。

---

## 八、NO-TOUCH 与归属说明

**先给结论：GATE NO-TOUCH 不通过。** 不是「通过但有例外」，是**不通过**。变的原因不在本卡（取证见下），但门禁判的是结果，不是归因；归因成立不等于门禁通过。这一条要由验收人来判，不是本卡自己给自己开脱。

先把门禁原文的口径差异摆出来，因为它影响「几个对象里坏了几个」这个数：qaChecklist 写的是「`crates/`、`Cargo.toml`、`docs/` 下**四份**既有交付文档 sha256 不变」，而任务描述里的硬约束点名的是**六份**（`RIP-OVERVIEW` / `RIP-STATUS-LEDGER` / `RIP-CORE-EXTRACTION` / `RIP-MODULARIZATION` / `RIP-DOC-IA-SPEC` / `RIP-DOC-CONSISTENCY-REVIEW`，全部只读）。两处不一致，本卡按**更严的一侧**执行：六份全查。结果：八份受检对象（`crates/` 全树 + 根 `Cargo.toml` + 六份文档）里，两份变了。

**本卡实际只改了两处**：`experiments/kernel-transplant/` 下全部新增文件、本文一份。`crates/` 与根 `Cargo.toml` 一个字节都没动，证据：

```
$ find crates -type f \( -name '*.rs' -o -name 'Cargo.toml' \) | sort | xargs sha256sum | sha256sum
da9bac5b69b5e554a5700294bdd9f28ab3da47e9020aa875e0939d6355247b53  -
baseline: da9bac5b69b5e554a5700294bdd9f28ab3da47e9020aa875e0939d6355247b53
```

根 `Cargo.toml` 的 sha256 = `9f5fbd6c...0fb2d4`，与**本卡开工基线**（`/tmp/transplant/baseline-before.sha256`，生成于 22:27:45）一致。

这里有个容易被误读的地方，说清楚：`git status` 里 `Cargo.toml` 显示为 `M`（已修改），`git diff Cargo.toml` 也确实有内容——`[profile.dev]` 段里的 `incremental = false` 与 `[profile.release]` 的 `opt-level = 1`。这两处改动**早于本卡开工**就存在于工作区，相对 git HEAD 是脏的，但相对本卡基线哈希未变。所以「哈希未变」限定的是「本卡开工基线以来」，不是「与 git HEAD 一致」——本卡不声称后者。

**一处必须如实上报的例外**：`sha256sum -c` 显示七份既有文档里，`docs/RIP-OVERVIEW.md` 与 `docs/RIP-STATUS-LEDGER.md` 的哈希与基线不符：

```
Cargo.toml: 成功
docs/RIP-OVERVIEW.md: 失败          ← 现 1beac623...c006c20，基线 f322a444...
docs/RIP-STATUS-LEDGER.md: 失败     ← 现 e5ecf744...5eccce9，基线 b76612b0...
docs/RIP-CORE-EXTRACTION.md: 成功
docs/RIP-MODULARIZATION.md: 成功
docs/RIP-DOC-IA-SPEC.md: 成功
docs/RIP-DOC-CONSISTENCY-REVIEW.md: 成功
```

这两份**不是本卡改的**。取证（`evidence/05-scope-attribution.txt`）：两者 mtime 分别为 22:39:05 与 22:38:52，同一时间窗内在动的文件是 `docs/citation-audit/check.py`、`docs/RIP-CITATION-AUDIT.md`、`migrations/dev-b34-b3.db` —— 是并行的引用审计会话。且两份文档的正文里 `grep -c 'kernel-transplant'` 均为 0，不含任何本实验内容。本卡的时间全部花在 `experiments/` 与本文上。

**为什么没有 git 基线可比。** `git status` 显示这两份都是 `??`（未跟踪）——整批 `docs/` 交付物还没纳入版本控制，所以既没有 HEAD 版本可以 `git diff`，也没法用 `git stash` 之类的办法把「别人改的」与「我改的」分开。唯一可用的基线就是本卡自己开工前拍的 `/tmp/transplant/baseline-before.sha256`，而它只能告诉你「变了」，告诉不了「谁变的」。归因靠的是时间线加内容，不是哈希本身。

**替代取证（本卡唯一能提供的、能站住的证据）：**

1. `crates/` 全树聚合 sha256 与基线一致（见上），所以本卡没碰过任何 crate 源码。
2. 根 `Cargo.toml` 与基线一致。
3. 两份「变了」的文档正文里 `grep -c 'kernel-transplant'` 均为 0 —— 若本卡改过它们、且改的内容与实验有关，不可能一处都不提本实验。
4. 本卡全部写入操作的落点都在 `experiments/kernel-transplant/` 与本文，写作用域（`writeScopes`）也只声明了这两处。

**结论的口径**：GATE NO-TOUCH **不通过**（两个对象哈希已变），失败原因是并行会话改写，附上述替代取证。修复动作归那个引用审计会话或 PMO，本卡不越界改别人的文档。
