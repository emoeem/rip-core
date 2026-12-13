# F1 现状基线与缺陷排查报告

- 卡片：`t-f60a3643` / `REQ-2026-002-01`（需求 `req-dbebd3` 功能点 p1）
- 工作树：`.agents/worktrees/REQ-2026-002-01-f60a3643`，分支 `task/REQ-2026-002-01-f60a3643`
- 基线提交：`2518b001 docs: B5 下一步与状态同步——解析出口端到端已补，并记录 CI 9e13cb3b 全绿`
- 工具链：`rust-toolchain.toml` 钉 `1.99.1`，实测 `rustc 1.99.1 (58cf8f9c3 2026-10-13)`
- 取证时间：2026-12-13 15:00–15:21 CST
- **取证纪律**：全部数字只在**本卡工作树内**测量。主仓 `/media/emo/code/pensting/rip-core` 有 10+ 处在途未提交改动（`agent_loop.rs`、`hash.rs`、`checksums.rs`、`egress_proxy.rs`、3 份 manifest 等），那里的数字会被污染，不作为基线。主仓只用于三处对照取证（D-1 锁文件、D-2 钉值、D-5 生产库 fallback），并已明确标注。

---

## 一、基线快照（验收条件 a1）

### 1.1 全量回归

| 项 | 命令 | 结果 | 耗时 |
|---|---|---|---|
| 全 workspace 测试 | `cargo test --offline --workspace --no-fail-fast` | **exit=101**，295 个 suite，**2091 passed / 1 failed / 12 ignored** | 137s |
| clippy（CI 同参） | `cargo clippy --offline --workspace --all-targets -- -D warnings` | **exit=0**，零警告 | 冷 45.6s / 温 1s |
| Python 单测（全量） | `cd workers/python && python3 -m unittest discover -s tests` | **OK**，256 tests，skipped=30 | 12.8s |
| Python 锁完整性 | `cd workers/python && python3 -m unittest tests.test_lock_integrity` | **OK**，5 tests | 61ms |

**唯一失败用例**（必须记录，不是噪声）：

```
crates/mcp-server/tests/native_rust_dispatch.rs:566
fn native_rust_tool_outside_channel_table_dispatched_directly
panic: 应进入 native 派发链并在 PREPARING 因宿主缺件终止，实际 code=NATIVE_IDENTITY_MISMATCH
```

该失败**不是偶发、不是环境敏感**，根因是缺陷 **D-2（manifest 二进制钉值漂移）**，因果关系已在 2.2 节用决定实验钉死。

### 1.2 35 判据探针与 F1 修订探针

| 探针 | 命令 | 结果 |
|---|---|---|
| 35 判据（F3） | `python3 docs/architecture-3.0/audit-f3/verify/f3_acceptance_probe.py all` | **exit=0，35 passed / 0 failed**，330ms–1s |
| F1 修订探针（D-9 索引一致性） | `python3 docs/architecture-3.0/audit-f1/verify/f1_revision_probe.py` | **exit=0，39 passed / 0 failed** |
| F1 验收探针逐条 | `python3 docs/architecture-3.0/audit-f1/verify/f1_acceptance_probe.py {a1\|a2\|a3\|a4\|a5\|a6\|c-history}` | **a1/a2/a4 exit=1 红；a3/a6/c-history exit=0 绿** |

F1 验收探针的三条红是**探针自身阈值写死旧值**，不是产品缺陷（详见 D-8）：

- `a1`：`cargo package 期望 29，实测 41 / 清单漏了 12 个 crate`
- `a2`：`manifest 唯一 id 期望 51，实测 46 / python_worker 期望 20，实测 15 / rip-cli-worker 承载期望 10，实测 5`
- `a4`：`未注册期望 49，实测 44`

### 1.3 统一门禁与静态检查

| 门禁 | 命令 | 结果 | 耗时 |
|---|---|---|---|
| 统一门禁编排 | `python3 scripts/verify_gates.py` | **exit=0**，5 道全 PASS | 4s |
| 依赖方向 | `python3 scripts/arch_dep_check.py` | **exit=0**，`rule-violations=0 carried=0 new=0 stale-baseline=0 stale-contract=0`；`packages=37 crate-edges=124 py-edges=11 judged=126 same-layer=26 contract=29` | — |
| 命名规范 | `python3 scripts/naming_check.py` | `OK —— crate/bin/manifest 命名全部符合 ADR-001` | — |

五道门禁明细：门禁1 接口契约测试 / 门禁2 依赖方向静态检查 / 门禁3 单模块独立构建与测试 / 门禁4 命名规范 / 门禁6 错误码表一致性。（门禁⑤ 文档 IA 十四条需显式 `--gate 5`，默认不跑。）

### 1.4 未跑通 / 无法按原样跑通的项及原因

| 项 | 状态 | 原因 |
|---|---|---|
| `cargo fmt --all -- --check`（工作树内） | **红，exit=1** | 嵌套 workspace 结构导致 `cargo metadata` 直接失败，见 **D-4**。这是缺陷，不是"跳过" |
| `cargo metadata --offline --locked`（带依赖） | **exit=101** | 锁文件与清单不一致，见 **D-1** |
| `crates/registry-plane` 的 4 条 audit_query 用例 | **本机真跑**（借主仓库生产库副本）；**CI 真空绿** | `prod_db()` 先找 worktree 内 `migrations/platform.db`（不存在），再 fallback 到硬编码主仓绝对路径 `/media/emo/code/pensting/rip-core/migrations/platform.db`（存在，11 MB）→ 本机 4 条用例有真实断言；CI 上主仓路径也不存在 → `return` → 名义 pass 零断言。见 **D-5** |
| **12 ignored**（cargo 汇总口径） | 未执行（设计如此） | 拆开是 **10 条 `#[ignore]` 属性 / 6 个文件** + **2 条 ```ignore``` 围栏 doctest**。属性侧：`crates/context-broker/tests/assemble_bench.rs` 1（`bench_assemble_latency`）、`crates/context-broker/tests/plugin_source_bench.rs` 1（`bench_candidates_on_real_library`）、`crates/plugin-runtime/src/ingest/tests.rs` 3、`crates/runtime-gateway/tests/multi_runner_failover.rs` 2（`bench_dispatch_latency`、`soak_dispatch_latency`）、`crates/search-engine/tests/load_latency.rs` 2、`crates/wsw-runtime/tests/browser_adapter.rs` 1。doctest 侧：`crates/error-codes/src/lib.rs:21`、`crates/knowledge-contracts/src/store_conformance.rs:7`。核对命令：`cargo test --offline --workspace -- --list --ignored \| grep ': test$'` → 12 行 |

---

## 二、缺陷清单（验收条件 a2）

严重级定义：**阻断** = 交付链/可复现性断掉，任何人克隆即撞；**严重** = 门禁失效或数据/身份面错误且无覆盖；**一般** = 质量债，可控但会累积。

### 2.1 汇总表

| # | 缺陷 | 严重级 | 定位 | 现有门禁是否覆盖 |
|---|---|---|---|---|
| D-0 | **测试/开发流程会让 `rp-mcp` 可写打开生产 `migrations/platform.db` 并执行 `UPDATE tool`**，启动一次即改写 `install_state`/`updated_at`，库指纹随之变化 | **阻断** | `crates/mcp-server/src/bin/rp-mcp.rs:66-68`（`open_main_pool` 用 `writable_file`）、`:271-273`（库存在即 reconcile）、`crates/tool-registry/src/store.rs:262-286`（`UPDATE tool SET install_state='ORPHANED', lifecycle='DISABLED'`）、`crates/mcp-server/tests/run_tool_e2e.rs:82-94`（`RP_DB_PATH` 直指生产库） | 否 |
| D-1 | 提交进 git 的 `Cargo.lock` 与各 `Cargo.toml` 不一致，任何干净 clone 带 `--locked` 即红 | **阻断** | `crates/document-router/Cargo.toml:28-29` vs `Cargo.lock` 的 `document-router` 依赖表 | 否（CI 主测试不带 `--locked`） |
| D-2 | **10 份** native manifest 的 `binary_sha256` 钉值与磁盘不符（自研 3 + 系统工具 7），且无重钉/校验工具，直接打红 workspace 测试 | **严重** | `manifests/tools/rip.knowledge.document.fetch.json`、`rip.media.frames.json`、`rip.recon.katana.json` 等 10 份；`crates/tool-registry/src/bin/rp-tool.rs:47-62`；`crates/tool-registry/src/validate.rs:890-926` | 否 |
| D-3 | manifest ↔ `tool` 表对账断裂：44 条 manifest 未登记、20 条孤儿行；派发不校验 `ORPHANED/DISABLED`，目录读面默认泄漏孤儿 | **严重** | `crates/mcp-server/src/dispatch.rs:92,186`；`crates/mcp-server/src/catalog.rs:374,404,428`；`crates/registry-plane/src/model.rs:74-84` | 否 |
| D-4 | 工作树内 `cargo fmt --all` 必然失败（`Cargo.toml:42` 的 `exclude` 是主仓相对路径） | **严重** | `Cargo.toml:42` | 否（`verify_gates` 无 fmt 门禁） |
| D-5 | `prod_db()` 硬编码主仓绝对路径 + 缺库静默 `return`，4 条 `audit_query` 用例本机真跑、**CI 真空绿** | **一般** | `crates/registry-plane/tests/audit_query.rs:20-26,29-37,60,181,257,345` | 名义覆盖、实质空转 |
| D-6 | 通用函数重复实现：`sha256_hex` 9 处（2 处各写各的）、`try_wait` 轮询 12 处、`is_semver` 两套口径 | **一般** | 见 2.8 | 否（依赖检查只查 crate 边） |
| D-7 | 生产面 `unwrap/expect` 237 处、`let _ =` 376 处，锁中毒即 panic | **一般** | 见 2.9 | 否（clippy 未开 `unwrap_used`） |
| D-8 | F1/F3 探针阈值写死旧值、依赖仓库外软链、且**两个探针都没进任何门禁** | **一般** | `docs/architecture-3.0/audit-f1/verify/f1_acceptance_probe.py:50,86,91,92,100,157`；`audit-f3/verify/f3_acceptance_probe.py:35,40,43` | 否 |

**正向结论（一并记录，避免只报坏消息）**：依赖方向 0 违规且同层边全部签约；命名 100% 符合 ADR-001；死代码面极小（`#[allow(dead_code)]` 仅 4 处）；进程资源释放面抽查未见泄漏（`dispatch.rs:1451,1932`、`native_rust.rs:1076` 三处均有 `try_wait` 轮询 + 超时 `kill` + `wait`）。

---

### 2.2 D-0（阻断）测试与开发流程会改写生产 `platform.db`

这是本卡最高优先级的缺陷：它不破坏代码，而是**让「基线」这个概念本身失效** —— 任何人跑一次测试或起一次 `rp-mcp`，生产库就被改写，下一次量的数字就与上一次不可比。

**四段证据链（每段都可单独复验）**

1. **可写打开**：`crates/mcp-server/src/bin/rp-mcp.rs:66-68`

   ```rust
   fn open_main_pool(path: &Path) -> Result<database::Pool, String> {
       database::Pool::open(database::PoolConfig::writable_file(path)).map_err(|e| format!("{e}"))
   }
   ```

   同文件 `:64` 的注释自己写着「查询路径只读打开，零 SQL 写」，但紧邻的 `open_main_pool` 是**可写**的，注释与实现不符。

2. **库存在即触发**：`crates/mcp-server/src/bin/rp-mcp.rs:271-273`

   ```rust
   if let Some(chan) = run_channel.as_ref().filter(|_| main_db.exists()) {
       match open_main_pool(&main_db) {
           Ok(pool) => match tool_registry::store::reconcile_manifests(&pool, &chan.manifest_dirs) {
   ```

   `rp-mcp` 每次启动、只要 `RP_DB_PATH`（默认 `migrations/platform.db`）存在，就无条件跑对账。

3. **对账真写库**：`crates/tool-registry/src/store.rs:262-286` 两条 `UPDATE tool`：
   - 孤儿（DB 有、磁盘无）→ `SET install_state='ORPHANED', lifecycle='DISABLED'`
   - manifest 回来了 → `SET install_state=NULL`（**清孤儿标记**）

4. **测试直指生产库**：`crates/mcp-server/tests/run_tool_e2e.rs:82-94` 的 `McpProc::spawn_in` 把 `RP_DB_PATH` 设成 `repo_root().join("migrations/platform.db")`；`crates/mcp-server/tests/subtask_dispatch.rs:147-152`、`run_tool_e2e.rs:414-419` 更把这个库的**存在与否**当成 SKIP 开关。

**决定实验（本次实测，非推测）**

```bash
# 1) 把主仓生产库复制进 worktree（worktree add 不带 gitignore 的运行时数据）
cp /media/emo/code/pensting/rip-core/migrations/platform.db migrations/platform.db
md5sum migrations/platform.db      # 3dbd60da…（复制后先人为把一行改成 ORPHANED + updated_at=2000-01-01）

# 2) 直接起一次 rp-mcp，什么都不调，只让它启动
env RP_MCP_TOKEN=probe-token RP_DB_PATH="$PWD/migrations/platform.db" \
    RP_MIGRATIONS_DIR="$PWD/migrations" RP_MANIFEST_DIRS="$PWD/manifests/tools" \
    RP_ARTIFACTS_DIR=/tmp/probe-artifacts ./target/debug/rp-mcp

# 3) 观察该行被改写
#    实验前: ('rip.knowledge.stix.decode', 'ORPHANED', 'DISABLED', '2000-01-01T00:00:00Z')
#    实验后: ('rip.knowledge.stix.decode', None,      'DISABLED', '2026-12-13T07:27:21Z')
md5sum migrations/platform.db      # 3dbd60da… → 42266f36…（指纹已变）
```

**主仓生产库当前实际痕迹（只读核对，证明这不是理论风险）**

`tool` 表 22 行，`updated_at` 分布显示**两个批次**：

| 批次 | 行数 | 形态 | 含义 |
|---|---|---|---|
| `2026-12-09T04:42:45Z` | 20 | `ORPHANED` + `DISABLED` | 旧命名遗留被对账判孤儿（`nmap` 等） |
| `2026-12-13T05:54:29Z` | 2 | `install_state=NULL` + `DISABLED` | **今天**被对账「清孤儿标记」写入的 `rip.knowledge.stix.decode` / `.interop` |

即：生产库已经被这条启动路径改写过至少两次，且第二次发生在今天。`2026-12-13T05:54:29Z` 正是「manifest 回来了 → 清孤儿标记」那一支的效果。

**为什么这不是「已修复」而是当前缺陷**

lead 早前核到 `registry_entry=0` / `integrity_check=ok` / `audit_event=1`，指的是 `registry_entry` 表被清干净了。但**本缺陷不在 `registry_entry`，在 `tool` 表**：`tool` 表仍带着 20 条 `ORPHANED` 与 2 条今天被刷新的行。清掉 `registry_entry` 的残留行并不改变「跑测试会写生产库」这个机制。

**影响面**

1. **基线不可比**：F1/F6 要求「前后两次执行结果一致」，但执行本身会改写被测数据，第二次量的数字与第一次不同源。
2. **测试污染生产**：CI 上 `platform.db` 不存在所以 SKIP；本地开发者有库就写。于是「本地绿、CI 绿、但本地库被改脏」三者同时成立，谁也发现不了。
3. **对账语义被掩盖**：`ORPHANED` 是真实状态还是测试副作用产物，事后无法区分 —— 因为两者用同一张表、同一组字段、无来源标记。
4. **测试开关与数据耦合**：`subtask_dispatch.rs` 用「库存在」当 SKIP 门，一旦 rp-mcp 把空库建出来（`writable_file` 对不存在的路径会建库），SKIP 门失效。

**建议修法（三层，缺一层都堵不住）**

| 层 | 改法 | 文件 |
|---|---|---|
| L1 只读化 | `open_main_pool` 改用 `PoolConfig::readonly_file`；对账需要的写连接单独开、且只在显式 `RP_ALLOW_MAIN_DB_WRITE=1` 时开 | `crates/mcp-server/src/bin/rp-mcp.rs:66-68` |
| L2 默认不写 | 启动期对账默认 **dry-run**（只打 stderr 报告，不 UPDATE）；写动作下沉到 `rp-tool reconcile` 显式命令 | `crates/mcp-server/src/bin/rp-mcp.rs:271-300`、`crates/tool-registry/src/store.rs:211` |
| L3 测试隔离 | 测试把 `RP_DB_PATH` 指向 `temp_dir()` 副本（`audit_query.rs` 的 `fresh_db` 已是正确范式）；`subtask_dispatch` 的 SKIP 门改为读显式环境变量而非「库存在」 | `crates/mcp-server/tests/run_tool_e2e.rs:82-94`、`subtask_dispatch.rs:147-152` |

**顺带修正原 D-5 的表述**：本卡早前把「生产库缺失时静默跳过」列为 D-5。实测发现 **worktree 里 `migrations/platform.db` 根本不存在**（gitignore 运行时数据，`git worktree add` 不复制），所以那 4 条 `audit_query` 用例在本 worktree 里从来就是走 `return` 分支。D-5 仍然成立（真空绿），但它是 D-0 的**症状之一**而非独立根因：库不存在 → 跳过；库存在 → 被 rp-mcp 改写。两条合起来才是完整图景。

---

### 2.3 D-1（阻断）锁文件与清单不一致，干净 clone 带 `--locked` 必红

**现象与定位**

`HEAD` 的 `crates/document-router/Cargo.toml:28-29` 已声明：

```toml
[dev-dependencies]
report-engine = { path = "../report-engine" }
```

但 `HEAD` 的 `Cargo.lock` 中 `name = "document-router"` 的依赖列表**没有** `report-engine`（`git show HEAD:Cargo.lock` 可验，`grep -c report-engine` = 0）。`plugin-registry` 同型：清单依赖 `database`，锁文件缺该条。

**复现（工作树内，干净状态）**

```bash
git show HEAD:Cargo.lock > Cargo.lock        # 回到提交版锁文件
cargo metadata --offline --locked --format-version 1   # exit=101
# error: cannot update the lock file .../Cargo.lock because --locked was passed to prevent this
cargo build --offline --locked -p domain               # exit=101，同错
```

主仓同命令 `exit=0` —— 因为主仓工作区的 `Cargo.lock` 已被 cargo 自动改写（`git status` 显示 ` M Cargo.lock`，diff 正好是 `+ "report-engine"` 与 `+ "database"` 两条）。**即：主仓的"绿"是未提交改动撑起来的，提交进 git 的锁文件本身是坏的。**

**影响面**

任何新 clone、任何 `git worktree add` 出来的干净树，只要流程带 `--locked`（离线可复现构建的标准做法）就立刻红。这不是"某台机器的问题"，是**仓库可复现性缺陷**。

**为什么现在没被发现**

`.github/workflows/ci.yml:278` 主测试命令是 `cargo test --offline --workspace`，**不带 `--locked`** → CI 会自动改写锁文件后继续跑，既不打红也不暴露漂移。只有两个 exclude 包带 `--locked`（`:269,271,272`，`report-contract` / `runner-contracts` 各有自己的 `Cargo.lock`，实测 `exit=0`）。

**建议修法**：`cargo update -p document-router --offline`（或直接 `cargo build --offline -p document-router`）生成正确锁文件后提交；同时把 CI 主测试改成 `cargo test --offline --workspace --locked`，让漂移在 CI 就打红。

---

### 2.4 D-2（严重）manifest 钉值漂移 + 零门禁（本次唯一红用例的根因）

**实测（工作树，全量扫 29 份 `runtime.type==native_rust` manifest：pin vs 磁盘 sha256）**

**结论：DRIFT 10 / OK 18 / 无二进制 1（`rip.wsw.browser`，指向 `/home/emo/rt3-target/release/rp-wsw-browser`，该路径不存在）。**

| manifest | 钉值 | 实测 | 二进制 | 类别 |
|---|---|---|---|---|
| `rip.knowledge.document.fetch` | `2729a81db0f7a08b…` | `cc4ff84c05f97ec8…` | `target/release/rp-knowledge-fetch` | 自研 |
| `rip.knowledge.source.sync` | `a19f194fa4f0adc7…` | `19868ae8b40ffff1…` | `target/release/rp-plugin` | 自研 |
| `rip.security.semgrep.python` | `93472db4f2bd0d30…` | `8e279a913f049e7c…` | `target/debug/rp-semgrep-guard` | 自研 |
| **`rip.media.frames`** | `d3acddf4…` | `e04d363f…` | **`/usr/bin/ffmpeg`** | 系统工具 |
| **`rip.media.probe`** | `f4e2aff7…` | `a42514b6…` | **`/usr/bin/ffprobe`** | 系统工具 |
| **`rip.net.naabu`** | `75d05438…` | `9469f4ab…` | **`/usr/bin/naabu`** | 系统工具 |
| **`rip.recon.dnsx`** | `0506ec0c…` | `a7291b3c…` | **`/usr/bin/dnsx`** | 系统工具 |
| **`rip.recon.katana`** | `e3d6642c…` | `cf96f165…` | **`/usr/bin/katana`** | 系统工具 |
| **`rip.recon.subfinder`** | `31cda39a…` | `4943aec8…` | **`/usr/bin/subfinder`** | 系统工具 |
| **`rip.security.trivy.config`** | `4f285f99…` | `cc3bafd0…` | **`/usr/bin/trivy`** | 系统工具 |

`rip.web.dirsearch` / `nikto` / `sqlmap` / `zap` 实测 OK。

**7 份系统工具漂移比自研那 3 份更严重**：它们的 binary 是 `/usr/bin/*` 系统包，`apt upgrade` 一次就漂，**且漂了没有任何信号** —— 这正是「无 pin 工具、`validate` 只校验 hex」的直接后果。硬钉 sha256 在系统包升级面前必然反复失效。

**钉值最后写入时间印证了这一点**（`git log -1 -- manifests/tools/<id>.json`）：

| manifest | 钉值最后提交 | 距今 |
|---|---|---|
| `rip.media.frames` | `aafb87e9` 2026-11-22「ffprobe 三处一体重钉」 | 21 天 |
| `rip.security.trivy.config` | `fc2df611` 2026-12-02 | 11 天 |
| `rip.knowledge.document.fetch` | `b9af8eab` 2026-12-05「仓库更名」 | 8 天 |
| `rip.recon.katana` | `b5d33dfa` 2026-12-05「接入 15 个宿主原生工具」 | 8 天 |

注意 `rip.media.frames` 那次提交的标题就叫「ffprobe 三处一体重钉」—— **上一次是人工发现漂移后手工重钉的**，21 天后又漂了。这证明「人工重钉」这条路不可持续：没有门禁时，钉值只是在两次人工巡检之间随机失效。系统工具必须换成版本软钉。

**复验命令**（lead 独立复算与本表逐行一致）：

```bash
python3 - <<'PY'
import json,hashlib,pathlib
for p in sorted(pathlib.Path('manifests/tools').glob('*.json')):
    m=json.loads(p.read_text()); rt=m.get('runtime') or {}
    if rt.get('type')!='native_rust': continue
    pin,b=rt.get('binary_sha256'),rt.get('binary')
    bp=pathlib.Path(b) if b else None
    if not pin or bp is None or not bp.exists():
        print('NOBIN', m.get('id'), b); continue
    h=hashlib.sha256(bp.read_bytes()).hexdigest()
    print('DRIFT' if h!=pin else 'OK   ', m.get('id'), pin[:8], h[:8], b)
PY
# → DRIFT 10 / OK 18 / NOBIN 1
```


全部 10 份的 `runtime.type` 均为 `native_rust`。自研三份的二进制指向 `target/{release,debug}/rp-*`（`rp-knowledge-fetch` 的 bin 定义在 `crates/tool-engine/Cargo.toml:33-34`）；系统工具七份指向 `/usr/bin/*`。

**因果链（决定实验，不是推测）**

```bash
# 1) 二进制存在 + 钉值过期 → 用例红
cargo test -p mcp-server --test native_rust_dispatch \
  native_rust_tool_outside_channel_table_dispatched_directly
# → FAILED，code=NATIVE_IDENTITY_MISMATCH

# 2) 把二进制移走（= CI 情形：CI 从不 cargo build --release）→ 用例绿
mv target/release/rp-knowledge-fetch{,.hidden}
cargo test -p mcp-server --test native_rust_dispatch \
  native_rust_tool_outside_channel_table_dispatched_directly
# → 1 passed
mv target/release/rp-knowledge-fetch{.hidden,}   # 复原
```

即：**该用例只在"宿主没有这个二进制"时绿**。本机因为 `cargo build --release` 过、二进制存在、而钉值停留在旧版本，所以在 `PREPARING` 阶段以 `NATIVE_IDENTITY_MISMATCH` 终止。CI 绿是因为 CI 根本不构建 release（`.github/workflows/ci.yml` 内 `--release` 零命中）——**绿得偶然，红得真实**。

**漂移从哪来**：钉值最后提交于 `b9af8eab 2026-12-05 chore(paths): 仓库更名 research-platform → rip-core`；此后 `crates/tool-engine/` 有 8 个提交（含 `be4ab265 2026-12-11 feat(core): E1 runner 收口 + E7 契约 v2 + E8 公共 API 清单与兼容基线`）→ 源码改了，钉值没重钉。

**为什么没有任何东西拦住它**

- **没有重钉工具**：`crates/tool-registry/src/bin/rp-tool.rs:47-62` 的 `usage_text()` 列出的子命令只有 `validate / register / health / reconcile / list / get / run / status / cancel`，没有 repin/pin。
- **校验只看格式**：`crates/tool-registry/src/validate.rs:890-926` 只断言 `binary_sha256` 是 64 位小写 hex，**不比对磁盘**。
- **脚本面无覆盖**：`scripts/*.py` 无任何"manifest 钉值 vs 磁盘"校验。
- **主仓在途改动放宽了断言，但没解决根因**：主仓未提交的 `crates/mcp-server/tests/native_rust_dispatch.rs`（+23/-6）把断言改成"transcript 含 `PREPARING` 且 `category=EXECUTION` 或 `code=NATIVE_BINARY_MISSING`"，而 `NATIVE_IDENTITY_MISMATCH` **仍不在接受集合内** → 该改动不修红，只是换了失败信息。**修法应该是重钉钉值（或显式删掉本机二进制后重跑），不是放宽断言。**

**建议修法（必须分两类，否则系统工具会反复失效）**

| 类别 | 范围 | 钉法 | 重钉时机 |
|---|---|---|---|
| **自研二进制** | `target/{release,debug}/rp-*` 三份 | 继续硬钉 sha256（它由本仓源码决定，可复现） | 源码变更后跑 `rp-tool pin` 重钉，并纳入提交 |
| **系统工具** | `/usr/bin/{ffmpeg,ffprobe,naabu,dnsx,katana,subfinder,trivy}` 七份 | **改软钉**：钉「包名 + 版本 + 路径」（如 `apt: ffmpeg=7:6.1.1-1`），不钉 sha256 | 纳入「宿主能力探测」（Host Capability Discovery），启动期比对版本而非哈希 |

具体落点：

- 新增 `rp-tool pin --manifest <path> [--binary <path>]` 子命令（读磁盘算 sha256 写回 manifest，仅用于自研二进制）。
- 新增 `scripts/manifest_pin_check.py`：遍历 `manifests/tools/*.json`，按 `binary` 前缀分两支 ——
  - `target/` 开头 → 比对 sha256，不一致即非零退出；
  - `/usr/bin/` 等系统路径 → 只比对 `--version` 输出与 manifest 里记录的版本字段，不一致时输出**警告 + 重钉提示**，不作为硬失败（避免宿主机包管理更新把 CI 打红）。
- 两支都挂进 `verify_gates.py`。
- `rip.wsw.browser` 的 `binary` 指向 `/home/emo/rt3-target/release/rp-wsw-browser`（不存在）属**第三类问题：manifest 里写死了开发者本机绝对路径**，应改为相对 `target/` 或由 `RP_WSW_BROWSER_BIN` 环境变量注入。

---

### 2.5 D-3（严重）manifest ↔ `tool` 表对账断裂

**实测**

```bash
# manifest 侧：manifests/tools/*.json 45 份（id 唯一）+ 1 份 yaml-only（rip.http.tls_inspect）= 46 唯一 id
# tool 表侧：22 行
manifest-only = 44      # manifest 有、表里没有
tool-only     = 20      # 表里有、manifest 没有（孤儿）
both          = 2       # rip.knowledge.stix.decode / rip.knowledge.stix.interop
```

**20 条孤儿行**（`install_state=ORPHANED`、`lifecycle=DISABLED`、`updated_at=2026-12-09T04:42:45Z`）：
`chisel ffuf frida frpc fscan gogo hashcat jadx knowledge.db nmap node nuclei pd-httpx python3 rtis.py rtis_kb（node 桥） rtis_mcp.mjs sqlmap subfinder suo5`

> 注意 `rtis_kb（node 桥）` 这一行：`tool_id` 里带**中文括号后缀**，本身就是脏数据。它说明 `tool` 表对 `tool_id` 的形态没有任何约束，任何字符串都能落库。

**三个独立问题叠在一起**

1. **命名错位，不是"manifest 被删"**：`manifests/tools/rip.net.nmap.json` 的 `id=rip.net.nmap`、`name="Nmap Port Scanner (host)"`；而表里那行是 `tool_id=nmap, name=nmap, kind=cli`。`crates/registry-plane/src/reconcile.rs:301 fn scan_manifests(root: &Path)` 按 `id` 匹配 → `rip.net.nmap` 与 `nmap` 对不上，被判孤儿。`git log --diff-filter=D -- 'manifests/**/nmap*'` 为空可佐证"旧命名遗留"。生成机制：`crates/mcp-server/src/bin/rp-mcp.rs:259,269,286` 启动时"DB 有行、磁盘无 manifest → ORPHANED + DISABLED"。

2. **脏 `kind` 能落库**：20 条孤儿里 `kind=cli` 有 17 条，而 `cli` **不在** 9 类注册词表（`crates/registry-plane/src/model.rs:74-84`：`tool/plugin/skill/workflow/mcp_gateway/connector/parser/model_provider/evaluator`）。`tool` 表 `kind` 列**没有 CHECK 约束**（只有 `lifecycle`/`governance`/`permission_level` 有），所以脏值写进去不会被拦。

3. **派发面不校验状态，读面默认泄漏**：
   - `crates/mcp-server/src/dispatch.rs:92 pub manifest_dirs: Vec<PathBuf>`、`:186 fn manifest_for(&self, tool_id: &str)` 直接扫 manifest 目录 → **44 条未登记工具照样可派发**；
   - 同文件 grep `lifecycle|install_state` **零命中** → 派发不拦 `ORPHANED/DISABLED`；
   - `crates/mcp-server/src/catalog.rs:428` `SELECT {TOOL_LIST_COLUMNS}, input_schema FROM tool {where_sql}`，`:374/:404` 只有调用方显式传 `filters.lifecycle` 才追加 `lifecycle = ?` → **20 条 ORPHANED 行默认出现在 `tools/list`**。

4. **双注册面并存**：`crates/tool-registry/src/store.rs` 里 `registry_entry` 出现 **0 次**（只写 `tool` 表）；`registry_entry` 由 `migrations/035_registry_entry.sql` + `036_registry_audit_hooks.sql` 建，但 `grep 'INSERT INTO registry_entry' migrations/*.sql` 零命中 → 两面各写各的，谁也不是权威。

**影响面**：`tools/list` 里 20 条僵尸工具会被调用方当真；44 条未登记工具绕过注册面直接派发（注册面的 `lifecycle`/`governance` 约束对它们完全无效）。这是**权限/治理面漏洞**，不只是数据不整洁。

**建议修法**：(a) 一次性 `rp-tool reconcile` 收敛孤儿并迁移旧 id（`nmap` → `rip.net.nmap`）；(b) `tool.kind` 加 CHECK 约束或落库前按 9 类词表校验；(c) `dispatch::manifest_for` 前置 `lifecycle IN ('VALIDATED','ENABLED') AND install_state != 'ORPHANED'` 校验；(d) `catalog` 的 `where_sql` 默认追加 `governance='ACTIVE' AND lifecycle != 'DISABLED'`；(e) 加门禁：manifest 唯一 id 集合与 `tool` 表 id 集合的差集必须为空（或全部落在显式白名单里）。

---

### 2.6 D-4（严重）工作树内 `cargo fmt --all` 必然失败

**复现**

```bash
cargo fmt --all -- --check      # exit=1
```

首行原文：

```
`cargo metadata` exited with an error: error: current package believes it's in a workspace when it's not:
current:   .../REQ-2026-002-01-f60a3643/crates/retrieval-fusion/Cargo.toml
workspace: /media/emo/code/pensting/rip-core/Cargo.toml
```

**根因**：`Cargo.toml:42` `exclude = ["crates/retrieval-fusion", "crates/tool-state-machine", "crates/report-contract", "crates/runner-contracts"]` 是**主仓相对路径**。工作树里这 4 个包向上找不到 `[workspace]` 表，于是 `cargo metadata` 拒绝工作。

**影响半径（已量清）**

| 场景 | 结果 |
|---|---|
| 主仓 `cargo fmt --all -- --check` | exit=0 |
| 工作树 `cargo fmt --all -- --check` | **exit=1** |
| 工作树 `cargo fmt --manifest-path Cargo.toml --all -- --check` | **exit=1** |
| 工作树逐包 `cargo fmt -p domain -- --check` | exit=0（只有"全 workspace 扫描"这条路径炸） |
| 工作树内 4 个 exclude 包逐包 fmt | 全 exit=1 |

**影响面**：CI 不在工作树里跑，所以**CI 不受影响**；但**每一个并行开发者的本地 fmt 门禁都是死的**，而 `verify_gates.py` 五道门禁里根本没有 fmt —— 也就是说格式一致性在本地和 CI 两侧都没有真实约束。

**建议修法**：把 `exclude` 改成与 `members` 一致的 glob 无关写法（或给 4 个包各加空 `[workspace]` 表，AGENTS.md 里 `cargo metadata` 的报错提示已给出这条路径）；并在 `verify_gates.py` 增加 fmt 门禁（工作树内用逐包 `-p` 形式，避开全扫描）。

---

### 2.7 D-5（一般）静默跳过 + 硬编码绝对路径，让 4 条用例在 CI 上永久真空绿

**定位**：`crates/registry-plane/tests/audit_query.rs:20-26 fn prod_db()`

```rust
fn prod_db() -> Option<PathBuf> {
    let candidates = [
        repo_root().join("migrations/platform.db"),
        PathBuf::from("/media/emo/code/pensting/rip-core/migrations/platform.db"),
    ];
    candidates.into_iter().find(|p| p.exists())
}
```

`:29-37 fn fresh_db(tag)` 把生产库复制到 `temp_dir()/rp-a4-<pid>-<tag>` 再 migrate。4 条用例在库缺失时执行 `eprintln!("跳过：本机没有生产 platform.db"); return;`（`:60,181,257,345`）。

**本机 vs CI 的真实差异（这是本条的关键，不能笼统写「零断言」）**

| 环境 | 第一候选（worktree 内） | 第二候选（硬编码主仓） | 结果 |
|---|---|---|---|
| **本机** | 不存在（`*.db` 被 gitignore，`git worktree add` 不复制） | **存在，11 MB** | `find` 命中第二候选 → **4 条用例真跑、有真实断言**（只 `fs::copy` 读源库，不污染） |
| **CI** | 不存在 | 不存在 | `prod_db()` 返回 `None` → `fresh_db()` 返回 `None` → `return` → **名义 pass、零断言** |

所以：D-5 在**本机不成立**，在 **CI 上成立**。它是「真空绿」而非「假绿」—— 因为 CI 上确实什么都没验。

**硬编码绝对路径本身是第二个缺陷**：`/media/emo/code/pensting/rip-core/migrations/platform.db` 是开发者本机路径，写进测试意味着**换一台机器、换一个 checkout 目录，这条 fallback 就失效**，而失效方式是静默降级为「跳过」。把它和静默 return 合并成一条：「`prod_db()` 依赖硬编码绝对路径 + 缺库静默 return，两者叠加让 CI 真空绿」。

**决定实验（模拟 CI）**

```bash
# 只把 worktree 内那个（本就不存在的）路径保持不存在，再把主仓路径临时移开
mv /media/emo/code/pensting/rip-core/migrations/platform.db{,.hid}
cargo test --offline -p registry-plane --test audit_query -- --nocapture
# → 4 passed；--nocapture 可见 4 行「跳过：本机没有生产 platform.db」
mv /media/emo/code/pensting/rip-core/migrations/platform.db{.hid,}
```

**影响面**：CI 上这 4 条永久绿，`audit_query` 这个 suite 对审计表结构的真实保护是 0。名义上「被 cargo test 覆盖」，实质未覆盖。

**建议修法**：两件事一起做 ——
1. **删掉硬编码绝对路径**，候选只留 `repo_root().join("migrations/platform.db")` 或由 `RP_PROD_DB` 环境变量注入；
2. 缺库时改成 `panic!`/`assert!`（让环境缺失显式红），或在测试内用 `fresh_db` 的迁移路径**自建空库**（不依赖生产库），把「生产库副本」降级为可选分支。

---

### 2.8 D-6（一般）通用函数重复实现

| 函数 | 处数 | 明细 |
|---|---|---|
| `sha256_hex` | **9** | 唯一真实现 `crates/database/src/hash.rs:14`（`data_encoding::HEXLOWER.encode(&Sha256::digest(data))`）；委托它的 6 处：`crates/tool-registry/src/hash.rs:15`、`crates/intel-db/src/object_store.rs:34`、`crates/knowledge-orchestrator/src/run_manifest.rs:774`、`crates/resource-engine/src/sqlite.rs:376`、`crates/wsw-message/src/cas.rs:95`；**各写各的 2 处**：`crates/registry-plane/src/model.rs:604`（`h.finalize().iter().map(\|b\| format!("{b:02x}")).collect()`，且该 crate 的 `Cargo.toml:11` 已依赖 `database`）、`crates/rtis-kit/src/curation.rs:922 fn sha256_hex(path: &Path)`（读文件版，同样自 impl） |
| `try_wait()` 轮询 | **12** | `tool-engine/src/adapter/native_rust.rs` 3、`adapter/podman_host.rs` 2、`mcp-server/src/dispatch.rs` 2、`tool-registry/src/health.rs` 1、`tool-engine/src/venv.rs` 1、`runtime-gateway/src/heartbeat.rs` 1、`rtis-kit/src/proc.rs` 1、`context-broker/src/sources/rtis.rs` 1 —— 无共享 helper |
| `is_semver` | **2 套口径** | `crates/domain/src/agent.rs:150 fn is_semver(v: &str)` 纯 std 手写（`segs.len()==3 && all ascii_digit`）与 `crates/registry-plane/src/store.rs:530 semver::Version::parse` 并存 |

**影响面**：`sha256_hex` 两套实现意味着"同一个哈希"有两份正确性来源，改一处另一处静默不一致；`is_semver` 两套口径会在版本校验边界上给出不同结论（手写版不认 prerelease/build 元数据）。`arch_dep_check.py` 只查 crate 级依赖边，**不查函数级重复**。

---

### 2.9 D-7（一般）错误处理与资源面

| 指标 | 实测 | 说明 |
|---|---|---|
| 生产面 `unwrap()/expect(` | **237** | 已排除 `#[cfg(test)]` 之后统计 |
| `let _ = ` | **376** | 全仓 497，`.ok();` 46 |
| 最高密度文件 | `crates/wsw-runtime/src/listener/handler.rs` **38 处** | 多为 `.expect("counters mutex")` / `.expect("listener state mutex")` → **锁中毒即 panic，监听器整条链路挂掉** |
| `#[allow(dead_code)]` | 4 | 死代码面极小（正向） |
| `Command::new` / `.spawn()` | 39 / 15 | 抽查 3 处均有超时 `kill` + `wait`（正向） |

**影响面**：`let _ =` 376 处意味着错误被静默丢弃；`handler.rs` 的 mutex `expect` 是明确的可用性风险（一次锁中毒 = 该监听器永久 panic）。

---

### 2.10 D-8（一般）F1/F3 探针自身硬编码，且都没进任何门禁

**阈值写死旧值**（`docs/architecture-3.0/audit-f1/verify/f1_acceptance_probe.py`）：

| 行 | 断言 | 期望 | 实测 |
|---|---|---|---|
| `:50` | `len(tomls) == 29` | 29 | 41（40 个 `crates/*/Cargo.toml` + `tests/Cargo.toml`） |
| `:86` | manifest 唯一 id `== 51` | 51 | 46 |
| `:91` | `native_rust == 29` | 29 | 29（仍准） |
| `:92` | `python_worker == 20` | 20 | 15 |
| `:100` | `len(claw) == 10` | 10 | 5 |
| `:157` | `len(unreg) == 49` | 49 | 44 |

**仓库外软链依赖**（`docs/architecture-3.0/audit-f3/verify/f3_acceptance_probe.py:35,40,43`）：硬编码 `/media/emo/code/pensting/research-platform/...`。该路径**是符号链接** → `/media/emo/code/pensting/rip-core`（`stat` 同 inode `62:109491`），今天可用；但依赖一个非仓库路径的软链是隐性雷，软链一断 `:311-312` 直接 `check("a4.rp-tool", False, …)` 判红。

**两个探针都没进任何门禁**：

```bash
grep -rn 'f1_acceptance_probe\|f1_revision_probe\|f3_acceptance_probe\|f2_inventory_check' \
  .github/workflows/ci.yml scripts/verify_gates.py     # → 0 命中
grep -rn 'acceptance_probe' package.json Makefile      # → 0 命中
```

**影响面**：探针红绿对合并**零约束力**。这正是为什么 D-1/D-2/D-3 能长期存在 —— 判据存在，但没人执行。

---

## 三、门禁覆盖对照（验收条件 a3）

### 3.1 现有门禁清单与真实覆盖范围

| 门禁 | 载体 | 实际检查什么 | 检查不到什么 |
|---|---|---|---|
| 门禁1 接口契约测试 | `verify_gates.py` | 契约 schema 一致性 | 运行时行为、钉值、注册面 |
| 门禁2 依赖方向 | `scripts/arch_dep_check.py` | crate 级依赖边方向 + 同层签约（37 包 / 124 边） | 函数级重复、锁文件与清单一致性 |
| 门禁3 单模块独立构建与测试 | `verify_gates.py` | 逐包 `cargo build/test` | 全 workspace 一致性、exclude 包 fmt |
| 门禁4 命名规范 | `scripts/naming_check.py` | crate/bin/manifest 命名 | manifest 内容正确性 |
| 门禁6 错误码表一致性 | `verify_gates.py` | 错误码表 | 错误处理是否吞掉 |
| CI 全量测试 | `.github/workflows/ci.yml:278` | `cargo test --offline --workspace`（**无 `--locked`**） | 锁文件漂移、真空绿用例、`#[ignore]` |
| CI clippy | `:281` | `-D warnings`（默认 lint 集） | `unwrap_used`/`expect_used`/`let_underscore` |
| F1/F3 探针 | 手动执行 | 35 判据 + 39 修订判据 | **未入门禁，红绿无约束力** |

### 3.2 逐条覆盖判定

| # | 缺陷 | 是否被现有门禁覆盖 | 判定依据 |
|---|---|---|---|
| D-0 | 测试/启动改写生产库 | **否** | 无任何门禁检查 `migrations/platform.db` 的指纹是否被测试改动；`verify_gates` 五道门禁都不碰这个库 |
| D-1 | 锁文件不一致 | **否** | CI 主测试无 `--locked`；`verify_gates` 无锁文件校验 |
| D-2 | manifest 钉值漂移 | **否** | `validate.rs:890-926` 只校验 hex 格式；无 repin 工具；无比对脚本 |
| D-3 | manifest↔tool 对账 | **否** | 无任何门禁比对两侧 id 集合；`reconcile` 需人工触发 |
| D-4 | 工作树 fmt | **否** | `verify_gates` 五道门禁无 fmt |
| D-5 | 硬编码路径 + 真空绿 | **名义覆盖、实质未覆盖** | 本机借硬编码主仓 fallback 真跑；CI 上两候选都不存在 → `return` → 零断言 |
| D-6 | 函数级重复 | **否** | `arch_dep_check` 只到 crate 边 |
| D-7 | 错误处理面 | **否** | clippy 默认集不含 `unwrap_used`/`let_underscore_drop` |
| D-8 | 探针未入门禁 | **否** | grep 0 命中 |

### 3.3 未被任何门禁覆盖的缺陷（单列组）

**D-0、D-1、D-2、D-3、D-4、D-6、D-7、D-8 —— 8 条，占 9 条的 89%。** 唯一"沾到"门禁的 D-5 也是空转。

这一组的共同特征：**都是"配置/元数据/一致性"类问题，而现有门禁全部面向"代码能不能编、边方向对不对、名字合不合规"**。代码面（clippy 零警告、依赖 0 违规、命名 100%）是干净的；坏的全在代码之外的那一层。

---

## 四、结论与下一步建议

### 4.1 结论

1. **代码面健康**：clippy 零警告、依赖方向 0 违规、命名 100% 合规、死代码极少、进程资源释放无泄漏。2091 条测试通过。
2. **唯一的红不是产品 bug，是元数据腐化**：`cargo test` 那 1 条失败由 D-2（钉值漂移）直接导致，已用「移走二进制即绿」的决定实验钉死因果。修法是重钉，不是放宽断言。**D-2 的规模是 10 份而非 3 份** —— 其中 7 份钉的是 `/usr/bin/*` 系统包（ffmpeg / ffprobe / naabu / dnsx / katana / subfinder / trivy），`apt upgrade` 一次就漂且无任何信号。所以修法必须分两支：自研二进制继续硬钉 sha256 并纳入提交，系统工具改「包名+版本+路径」软钉并纳入宿主能力探测。
3. **最严重的问题不是代码，是"跑一次就改一次被测数据"**：D-0 已实测确认 —— 起一次 `rp-mcp` 就把生产 `platform.db` 的 `install_state` 从 `ORPHANED` 改成 `NULL`、`updated_at` 刷新，库指纹 `3dbd60da` → `42266f36`。主仓 `tool` 表里 `2026-12-13T05:54:29Z` 那两行就是这条路径今天留下的痕迹。**基线不可比、对账语义被污染、测试开关与数据耦合**三者都源于此。
4. **门禁体系有结构性盲区**：9 条缺陷里 8 条零门禁覆盖，且全部落在"配置/元数据/一致性"层。CI 绿不代表可复现 —— D-1 证明提交进 git 的锁文件是坏的，CI 靠自动改写掩盖了它。
5. **两个判据探针（35 条 + 39 条）存在但没人执行**，所以它们的红绿对合并零约束力。这是"有判据无门禁"的典型。

### 4.2 建议的下一步（按投入产出排序）

| 优先级 | 动作 | 解决 | 预计成本 |
|---|---|---|---|
| **P0** | `open_main_pool` 改只读；启动期对账默认 dry-run，写动作下沉到 `rp-tool reconcile` 显式命令；测试 `RP_DB_PATH` 指向 `temp_dir()` 副本 | **D-0** | 3 小时 |
| P0 | `cargo build --offline -p document-router` 生成正确锁文件并提交；CI 主测试加 `--locked` | D-1 | 30 分钟 |
| P0 | 新增 `rp-tool pin` 子命令（只重钉自研二进制）+ `scripts/manifest_pin_check.py`（自研比 sha256 硬失败、`/usr/bin/*` 比版本只告警），挂进 `verify_gates`；7 份系统工具 manifest 改「包名+版本+路径」软钉；`rip.wsw.browser` 的本机绝对路径改相对/环境变量 | D-2 | 3 小时 |
| P1 | 新增 `scripts/registry_reconcile_check.py`（manifest id 集合 vs `tool` 表差集必须为空）；`dispatch::manifest_for` 与 `catalog` 补 `lifecycle`/`install_state` 过滤 | D-3 | 3 小时 |
| P1 | `Cargo.toml:42` exclude 路径修正；`verify_gates` 加逐包 fmt 门禁 | D-4 | 1 小时 |
| P1 | 把 F1/F3 探针挂进 `verify_gates`（作为门禁 7），并把阈值改成从磁盘实时计算而非写死 | D-8 | 2 小时 |
| P2 | `audit_query` 的 `prod_db()` 删掉硬编码绝对路径、缺库时改 panic 或自建空库（D-0 修完此项自然解决一半） | D-5 | 1 小时 |
| P2 | `sha256_hex` 收敛到 `crates/database/src/hash.rs`；`try_wait` 轮询抽公共 helper；`is_semver` 统一到 `semver` crate | D-6 | 半天 |
| P3 | clippy 增开 `unwrap_used`/`let_underscore_drop`（先 warn 后 deny）；`handler.rs` 的 mutex `expect` 改 `match` + 降级 | D-7 | 1 天 |

### 4.3 复现命令速查

```bash
cd .agents/worktrees/REQ-2026-002-01-f60a3643

# 基线
cargo test --offline --workspace --no-fail-fast            # 2091 passed / 1 failed
cargo clippy --offline --workspace --all-targets -- -D warnings   # exit 0
python3 docs/architecture-3.0/audit-f3/verify/f3_acceptance_probe.py all   # 35/35
python3 docs/architecture-3.0/audit-f1/verify/f1_revision_probe.py        # 39/39
python3 scripts/verify_gates.py                            # 5/5 PASS

# D-1
git show HEAD:Cargo.lock > Cargo.lock && cargo metadata --offline --locked   # exit 101

# D-2
mv target/release/rp-knowledge-fetch{,.hidden}
cargo test -p mcp-server --test native_rust_dispatch native_rust_tool_outside_channel_table_dispatched_directly
mv target/release/rp-knowledge-fetch{.hidden,}

# D-3
python3 - <<'PY'
import glob,json,re
ids=set()
for f in glob.glob('manifests/tools/*.json'): ids.add(json.load(open(f))['id'])
for f in glob.glob('manifests/tools/*.yaml'):
    m=re.search(r'^id:\s*"?([\w.\-]+)"?\s*$',open(f).read(),re.M)
    if m: ids.add(m.group(1))
print(len(ids))   # 46
PY

# D-4
cargo fmt --all -- --check          # exit 1（工作树内）

# D-5
mv migrations/platform.db{,.hid} && cargo test -p registry-plane --test audit_query -- --nocapture
mv migrations/platform.db{.hid,}
```

---

**取证边界声明**：本报告全部结论均可在上述命令下重放。未使用主仓的任何数字作为基线；主仓仅在 D-1（锁文件对照）与 D-2（钉值对照）两处作为**对照物**出现，并已明确标注。生产库 `migrations/platform.db` 仅在 D-5 实验中临时改名，已复原（`registry_entry=0`、`integrity_check=ok`）。
