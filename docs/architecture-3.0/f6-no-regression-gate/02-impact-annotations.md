# 02 · 依赖变更与接口变更建议的影响标注（a2）

> 契约版本：1.0.0 · 验收条件 a2「报告中所有涉及依赖变更、接口变更的建议均带「对 F7 门禁 / 35 判据的影响」标注」
> 实测 HEAD `64057c76` · 被测清单：`docs/architecture-3.0/f5-optimization-backlog/01-backlog.md` 的 BL-01..BL-25

## 一、a2 的判据口径

a2 要求的是**标注齐全且可核**，不是「写一句『影响不大』」。本文的判据：

1. **覆盖完整**：25 条 BL 里凡涉及依赖变更（`Cargo.toml` / `vendor/`）或接口变更（`pub` 签名、schema、迁移、DB 表）的，**每一条**都有一行标注。无遗漏、无合并。
2. **两个面都答**：每条必须同时写「对 F7 门禁的影响」与「对 35 判据的影响」。只写一个面算缺项。
3. **影响可核**：写出的判据名必须是 `f3_acceptance_probe.py` 里真实存在的 check 名（35 条全名单见 §五），写出的门禁号必须是 `verify_gates.py` 里真实存在的门禁（1/2/3/4/5/6）。编造的判据名视为未标注。
4. **不改上游**：本文只标注，不改 F5 清单、不改 F7 文档、不改任何探针。标注与实际冲突时以实测为准并在本文记录。

## 二、先钉三个事实（不钉住，后面全是空话）

### 事实 1：`a3.kernel-zero-diff` 的判据范围只有 7 个 `crates/*/src`

```python
# docs/architecture-3.0/audit-f3/verify/f3_acceptance_probe.py:274-296
kernel_src = [
    "crates/agent-engine/src", "crates/tool-engine/src", "crates/tool-registry/src",
    "crates/mcp-server/src", "crates/document-router/src", "crates/intel-db/src",
    "crates/research-engine/src",
]
committed = git("diff", "--stat", f"{base}..HEAD", "--", *kernel_src)
working   = git("status", "--porcelain", "--", *kernel_src)
dirty = (committed.stdout or "").strip() + (working.stdout or "").strip()
check("a3.kernel-zero-diff", not dirty, ...)
```

实测确认这 7 个目录都存在。**注意 `crates/registry-plane/src` 不在名单里** —— 所以 BL-04 里改 `registry-plane/src/reconcile.rs` 的那部分不踩这条判据，但 BL-04 里改 `crates/mcp-server/src/dispatch.rs` 与 `crates/tool-registry/src/store.rs` 的部分会踩。**「一条 BL 踩不踩」必须按文件拆，不能按条目一刀切。**

### 事实 2：`base` 是 `main`，不是 `HEAD~1`

`a3.kernel-zero-diff` 比的是 `main..HEAD` **加上工作区未提交改动**。含义：

- 只要一个改动最终会进 main，在合入 main **之前**它都会让这条判据红。
- 这条判据的红在**合入 main 那一刻自然消失**（`main..HEAD` 变成空 diff）。
- 所以「BL-xx 会打红 kernel-zero-diff」是**实施期真、合入后假**。标注必须写清这个时态，否则会被读成「永久冲突」。

### 事实 3：`verify_gates.py` 现在只有 6 个门禁号，且 5 号默认不跑

```python
# scripts/verify_gates.py:238
ap.add_argument("--gate", type=int, choices=[1, 2, 3, 4, 5, 6], ...)
# :251
gates = {1: gate_contracts, 2: gate_dep_direction, 3: gate_independent_build,
         4: gate_naming, 6: gate_error_catalog, 5: gate_doc_ia}
# :260-263
if args.gate: selected = [args.gate]
else:         selected = [1, 2, 3, 4, 6] + ([5] if args.with_ia else [])
```

实测 `python3 scripts/verify_gates.py` → `verify_gates: OK —— 5 道门禁全部通过`（跑的是 1/2/3/4/6）。**门禁号与门禁函数名的对应关系是反的**（4=naming、6=error_catalog），引用门禁必须写「号 + 名」，只写号会错。

## 三、25 条逐条标注（a2 主表）

**读法**：`依赖变更` 列写是否动 `Cargo.toml`/`vendor/`；`接口变更` 列写是否动 `pub` 签名 / schema / 迁移 / DB 表；`F7 门禁影响` 写 F7 的四条验收（a1 回归 / a2 指标 / a3 数据 / a4 兼容）哪条受影响；`35 判据影响` 写具体 check 名。

### A 组 · 阻断与严重缺陷（BL-01..BL-05）

| BL | 依赖变更 | 接口变更 | F7 门禁影响 | 35 判据影响 |
|---|---|---|---|---|
| **BL-01** 生产库可写打开 | 无 | **有**：`rp-tool reconcile --apply` 新增子命令（CLI 面）；`ReconcileReport` 返回值不变、`tool` 表结构不动 | **a3 数据不丢失**：本条正是「测试改写生产库」的根因，改完 a3 才真正成立。**a1 回归**：`run_tool_e2e` 的 `RP_DB_PATH` 改临时副本，回归必须重跑 | **`a3.kernel-zero-diff` 红（实施期）**：改 `crates/mcp-server/src/bin/rp-mcp.rs`、`crates/mcp-server/src/dispatch.rs`、`crates/tool-registry/src/store.rs` —— 三个都在 7 个 kernel src 内。**`a4.reconcile-runs` 红风险**：`reconcile` 子命令加 `--apply` 后，探针 `:454` 的 `[RP_TOOL, "reconcile", "--db", ...]` 仍须 rc==0 → **默认必须保持 dry-run 且退出码 0**，否则打红 |
| **BL-02** Cargo.lock 不一致 | **有**：只改 `Cargo.lock`（重生成）+ CI 加 `--locked` | 无 | **a1 回归**：干净 clone 带 `--locked` 才不 exit 101；改完 a1 才成立 | **无直接影响**。间接：`cargo test --offline --workspace` 的可用性前提 |
| **BL-03** manifest 钉值漂移 10 份 | 无（改 `manifests/*.json` 数据 + `rp-tool` 子命令） | **有**：manifest schema 增 `pin_kind: sha256 \| version`（缺省 `sha256`，向后兼容）；`rp-tool pin` 新子命令 | **a1 回归**：本条是唯一那条红的根因（`NATIVE_IDENTITY_MISMATCH`），修完 a1 的 714/1 变 715/0。**a4 兼容**：系统工具 7 份从哈希钉改版本钉是**放宽**，需在 a4 里说明 | **无 35 判据命中**。`a2.nine-kinds-expressible` 读 `schemas/registry-entry/v1.json`，manifest schema 不在其列 |
| **BL-04** manifest ↔ tool 表对账断裂 | 无 | **有**：`tool.kind` 加 CHECK 约束（迁移）；`catalog` 的 WHERE 变更（`TOOL_LIST_COLUMNS` 不变）；`dispatch::manifest_for` 补过滤 | **a3 数据不丢失**：新增 CHECK 约束前必须清洗 17 条 `kind=cli` 与中文括号 `tool_id`，否则迁移失败或脏数据写入从静默成功变失败 —— **这是 a3 最直接的风险点**。**a4 兼容**：`DISABLED`/`ORPHANED` 工具从可调用面消失是**行为变更** | **`a3.kernel-zero-diff` 红（实施期）**：改 `crates/mcp-server/src/dispatch.rs`、`crates/mcp-server/src/catalog.rs`、`crates/tool-registry/src/store.rs`。**`a4.reconcile-runs` 红风险**：改 `registry-plane/src/reconcile.rs` 语义会动探针 `:454` 的 rc |
| **BL-05** workspace exclude 致 fmt 假红 | 无（改 `Cargo.toml` 的 `exclude`/`members`） | **有**：4 个 crate（`retrieval-fusion`/`tool-state-machine`/`report-contract`/`runner-contracts`）的 workspace 成员资格变更 | **a1 回归**：4 个 crate 从 exclude 变成员后参与 workspace 构建，`cargo test --offline --workspace` 的 suite 数会**变**（本次 105 → 预期增）→ **a1 基线必须重取，不能拿本文的 105 当基准** | **无 35 判据命中**（判据不读 workspace 成员表）。但**门禁号变更**：新增第 7 道，`verify_gates.py:238` 的 `choices` 与 `:251` 的 `gates` 字典必须同步 |

### B 组 · 一致性债与质量水位（BL-06..BL-09）

| BL | 依赖变更 | 接口变更 | F7 门禁影响 | 35 判据影响 |
|---|---|---|---|---|
| **BL-06** `prod_db()` 硬编码路径 | 无 | 无（只改测试文件 `crates/registry-plane/tests/audit_query.rs`） | **a1 回归**：4 条 `audit_query` 用例从「CI 真空绿」变真跑，**a1 的 714 passed 会变**（可能增也可能红）→ 基线重取 | **无**。测试文件不在 7 个 kernel src 内（判据只扫 `src`，不扫 `tests`） |
| **BL-07** `sha256_hex` 9 处 / `try_wait` 12 处 / `is_semver` 两套 | 无（可能新增一个共享 crate，则**有**） | **有**：`curation.rs` 的 `sha256_hex(&Path)` 改名 `sha256_file_hex`（**pub 面改名 = 破坏性**）；`try_wait` helper 是新 pub API；手写 `is_semver` 删除 | **a1 回归**：行为等价要求 `cargo test --workspace` 全绿。**a4 兼容**：`sha256_file_hex` 改名是 pub 面破坏性变更，必须在 a4 里列为**不兼容项**并给迁移说明 | **`a3.kernel-zero-diff` 红（实施期）**：改 `crates/tool-engine/src`（`try_wait` 调用点）、`crates/intel-db/src`、`crates/registry-plane/src`（不在 7 内）、`crates/wsw-*`（不在 7 内）。**`a3.content-hash-recomputable` 红风险**：若把 `sha256_hex` 收敛时改了哈希实现（如大小写/编码），`entry["content_hash"]` 会不匹配 → 探针 `:266` 直接红 |
| **BL-08** 生产面 unwrap 237 / let_ 376 | 无（clippy 开关属 CI 配置） | **有**：`handler.rs` 38 处 mutex `expect` 改 `match` 降级 → 错误路径从 panic 变 `Result`，**调用方签名可能变** | **a4 兼容**：错误路径从 panic 变 `Result` 是行为变更（对调用方是改善，但仍是变更），需在 a4 逐条说明。**a1 回归**：`-D clippy::unwrap_used` 会打红一批既有代码 → 阶段一只能 `warn` | **`a3.kernel-zero-diff` 红（实施期）**：改 `crates/wsw-runtime`（不在 7 内）、`crates/tool-engine/src`、`crates/mcp-server/src`（在 7 内） |
| **BL-09** 探针阈值硬编码 + 未入门禁 | 无 | 无（只改两个探针 + `verify_gates.py` + CI） | **a1 回归**：探针挂进门禁后，F1/F3 探针的红会拦住准出 —— 而 F1 探针**当前 4 条红**（见 §四），所以挂载前必须先修阈值，否则门禁恒红 | **直接命中 35 判据的载体本身**：`f3_acceptance_probe.py` 的 3 处仓库外软链改本仓内路径。**改完 35 判据的取值可能变** —— 探针改动必须先跑一遍 `all` 确认 35/35，再挂门禁。**门禁号变更**：新增第 8 道 |

### C 组 · 复用替换（BL-10..BL-13）

| BL | 依赖变更 | 接口变更 | F7 门禁影响 | 35 判据影响 |
|---|---|---|---|---|
| **BL-10** YAML front-matter → `serde_yaml_ng` | **有**：新增 `serde_yaml_ng = { version = "0.10", default-features = false }`（vendor 已有） | **无**：`parse_front_matter(text: &str) -> (Map<String, Value>, String)` 签名不变 | **a2 指标**：新增依赖会改编译时间与二进制体积，需在 F7 a2 里说明「非运行时链路，无耗时影响」。**a1 回归**：6 条既有测试必须保持绿（方案 A 回退策略） | **无**。`crates/rtis-kit` 不在 7 个 kernel src 内 |
| **BL-11** 两处 DFS → `petgraph` | **有**：新增 `petgraph`（**须 exact 钉版本**，当前 `vendor/` 无，需增量 vendor） | 无（两个 `dfs` 都是私有函数，不进 pub 面） | **a2 指标**：新依赖 + vendor 增量。**a1 回归**：`plugin-runtime` / `workflow-engine` 的测试必须绿 | **无**（两个 crate 都不在 7 内） |
| **BL-12** 手写退避 → `backon` | **有**：新增 `backon`（需确认 vendor） | **无**：`BackoffGate` 是 pub 但签名不动 | **a2 指标**：新依赖。**a1 回归**：`cargo test -p wsw-runtime backoff` 5 条必须绿 | **无**（`wsw-runtime` 不在 7 内） |
| **BL-13** 错误类型样板 → `thiserror` | **有**：新增 `thiserror` | **有**：几乎所有 crate 的 `error.rs` 的**错误类型是 pub**，**`Display` 文案必须逐字不变**（`error-codes` 的目录生成依赖它） | **a1 回归 + a4 兼容双重**：文案变则 `generate_error_catalog.py --check`（门禁 6）红，且 `error-codes` crate 的目录与代码不一致 → **这是本清单里最危险的一条** | **`a3.kernel-zero-diff` 红（实施期）**：改 `crates/agent-engine/src`、`crates/tool-engine/src`、`crates/tool-registry/src`、`crates/mcp-server/src`、`crates/document-router/src`、`crates/intel-db/src`、`crates/research-engine/src` —— 7 个目录全部含 `error.rs`，逐条迁移即逐条打红。**`a2.comparison-table` 无影响**（读 proposal md）。**门禁 6（error_catalog）直接受威胁** |

### D 组 · 形态与文档（BL-14..BL-18）

| BL | 依赖变更 | 接口变更 | F7 门禁影响 | 35 判据影响 |
|---|---|---|---|---|
| **BL-14** `knowledge-contracts` 8 个 trait 零 impl | 无 | 无（**只改注释与台账，不改签名** —— 清单原文如此） | **无**。台账是文档级 | **无**。但注意：`crates/knowledge-contracts` 出现在 F1 探针的 12 个「漏掉的 crate」里（见 §四），与 BL-09 相关 |
| **BL-15** `skill` 表只有 SELECT | 无 | **有**：新增注册代码路径（写入 `skill` 表） | **a3 数据不丢失**：新增写入路径必须走 BL-04 的统一写入口，否则又多一条写面 | **`a3.kernel-zero-diff` 红（实施期）**：改 `crates/rtis-kit/src`（不在 7 内）+ 可能 `crates/tool-registry/src`（**在 7 内**） |
| **BL-16** MCP 网关无注册路径 | 无 | **有**：新增注册路径 | **a3 数据不丢失**：同 BL-15 | **`a3.kernel-zero-diff` 红（实施期）**：改 `crates/mcp-server/src`（**在 7 内**）+ `crates/tool-registry/src`（**在 7 内**） |
| **BL-17** evaluator 两套形态 | 无 | **有**：新增适配层 | **a4 兼容**：两套形态并存 → 统一是行为变更 | **`a3.kernel-zero-diff` 红（实施期）**：改 `crates/research-engine/src`（**在 7 内**） |
| **BL-18** `02-registry-kinds.md` 文档漂移 | 无 | 无（一个 md + 一个 SQL 头注） | **无代码影响** | **`a2.comparison-table` 红风险**：该判据读 `proposal-A-registry-plane.md` 的段落标记；若同步改该文档的段落标题会打红。**只改 `02-registry-kinds.md` 与 SQL 头注则无影响** |

### E 组 · 边界与契约（BL-19..BL-21）

| BL | 依赖变更 | 接口变更 | F7 门禁影响 | 35 判据影响 |
|---|---|---|---|---|
| **BL-19** connector 增量拉取与 checkpoint | 无 | **有**：`schemas/connector-hub/connector-contract-v1.json` 新增 `enum`（pub 面扩张，只增不改）；`crates/registry-plane/src/connector/mod.rs` | **a4 兼容**：新增 enum 是「只增不改」，但**必须证明不改既有字段语义**。**a3 数据**：checkpoint 对象是新存储，需说明不覆盖既有数据 | **`a5.connector-contract-exists` / `a5.connector-serializable` / `a5.connector-impl-agnostic` 直接命中**（探针读该 json 做 round-trip + 实现耦合词扫描）。**`a5.connector-ops` / `a5.connector-neg-control` 直接命中**（`:45` 起构造 4 个样例 + 1 个负控，新增 enum 后样例必须仍合法）。**风险**：新增必填字段会打红 `a5.connector-ops` |
| **BL-20** 检索面权限过滤 `IndexFilter` | 无 | **有**：新增 `IndexFilter`（自研 pub 类型，不违 G6） | **a4 兼容**：新增 pub 类型是纯增量 | **无 35 判据命中**（判据不读检索面） |
| **BL-21** connector 契约版本号无哈希 | 无 | **有**：`schemas/connector-hub/` 新增锁文件 | **a4 兼容**：契约锁本身不改契约 | **`a5.connector-serializable` 直接命中**：探针做 `json.loads(json.dumps(s))` round-trip；**若把哈希写进契约文件本身**，round-trip 仍通过但 `a5.connector-impl-agnostic` 会扫到新字段。**正解**：哈希写**独立锁文件**，不动契约。**`a3.content-hash-recomputable` 参照面**：该判据是 `entry["content_hash"]` 重算，与契约锁是同一类做法，可复用其实现思路 |

### F 组 · 引入与锚（BL-22..BL-25）

| BL | 依赖变更 | 接口变更 | F7 门禁影响 | 35 判据影响 |
|---|---|---|---|---|
| **BL-22** 文本分块 → `text-splitter` | **有**：新增 `text-splitter`（vendor 9 个新 crate） | **有**：新增 pub 面（需确认不违 G7「不新增第二套同类抽象」） | **a2 指标**：vendor 增量 + 编译时间。**a1 回归**：新模块需带测试 | **`a3.kernel-zero-diff` 红（实施期）**：落点二选一 —— 落 `crates/document-router/src` 或 `crates/research-engine/src` 都在 7 个 kernel src 内；落 `crates/knowledge-orchestrator/src` 则不在。实施卡必须先在 PR 里写明落点，否则本行标注失效 |
| **BL-23** xlsx 读取 → `calamine` | **有**：新增 `calamine`（vendor 19 个新 crate） | 无（`sniff` 判定逻辑不动，只在其后加分派） | **a2 指标**：vendor 19 个 crate 是**本清单最大依赖增量**，编译时间影响需实测。**a1 回归**：`cargo test -p document-router` | **`a3.kernel-zero-diff` 红（实施期）**：改 `crates/document-router/src`（**在 7 内**） |
| **BL-24** 跨进程文件锁 → `fs4` | **有**：新增 `fs4` | 无：`try_acquire(&self, family: &str) -> Option<FamilyGuard>` 签名不动 | **a2 指标**：新依赖。**a1 回归**：`cargo test -p tool-engine` | **`a3.kernel-zero-diff` 红（实施期）**：改 `crates/tool-engine/src`（**在 7 内**） |
| **BL-25** 不再评估锚（13 条） | 无 | 无（新增一个锚文件） | **无代码影响** | **无**。锚文件是纯文档。**注意**：F5 的 `f5_backlog_check.py --probe` 的 `probe_bl25()` 判「锚文件条目数 = 16 且第 3/4 列非空」，锚文件不存在时该探针**现红**（F5 文档 §3.3 明写）—— 与本条无关但同源 |

## 四、汇总：哪些判据真的会被打红

### 4.1 35 判据命中统计

| 判据 | 被哪些 BL 命中 | 命中方式 |
|---|---|---|
| **`a3.kernel-zero-diff`** | BL-01, BL-04, BL-07, BL-08, BL-13, BL-15, BL-16, BL-17, BL-22, BL-23, BL-24（**11 条**） | 改 7 个 `crates/*/src` 之一。**实施期红，合入 main 后自然消失** |
| `a4.reconcile-runs` | BL-01, BL-04 | 改 `reconcile` 子命令行为/退出码。**必须保持 rc==0** |
| `a5.connector-contract-exists` / `a5.connector-serializable` / `a5.connector-impl-agnostic` / `a5.connector-ops` / `a5.connector-neg-control`（5 条） | BL-19, BL-21 | 改 `schemas/connector-hub/connector-contract-v1.json` |
| `a5.gateway-contract-exists` / `a5.gateway-serializable` / `a5.gateway-impl-agnostic` / `a5.gateway-faces` / `a5.gateway-neg-control`（5 条） | BL-21（若同时动 gateway 契约） | 改 `schemas/mcp-gateway/gateway-contract-v1.json` |
| `a3.content-hash-recomputable` | BL-07（哈希实现收敛）, BL-21（同类做法参照） | 哈希值变化即红 |
| `a2.comparison-table` | BL-18（仅当改 `proposal-A-registry-plane.md` 段落标题） | 段落标记缺失即红 |
| `a3.sample-validates` | 无直接命中 | 读 `schemas/registry-entry/v1.json` + `manifests/model-providers/openai.compatible.json`，本清单不改 |
| 其余 20 条 | 无 | — |

**「11 条踩 kernel-zero-diff」不是设计缺陷，是判据本意**：F3 的 a3 要求「新增注册项不需要改内核业务实现」。BL-01..BL-25 里有 11 条**就是要改内核业务实现**（缺陷修复、依赖替换），它们与 a3 的冲突是**真实的架构张力**，必须让产品/架构看见并逐条决定「这条改不改」，而不是靠判据放水掩盖。

### 4.2 F7 四条验收命中统计

| F7 验收 | 被哪些 BL 影响 | 影响性质 |
|---|---|---|
| **a1 主干全量回归** | 几乎所有（BL-02/03/05/06/07/08/09/10/11/12/13/22/23/24 明确列） | suite 数与 passed 数会变 → **基线必须重取**，不能拿本文的 105/714 当基准 |
| **a2 指标不劣化** | BL-10, BL-11, BL-12, BL-13, BL-22, BL-23, BL-24（**7 条依赖变更**） | 编译时间与 vendor 体积会变。F7 现有结论「改造面零改动数据通路 → 天然无劣化」对**运行时**成立，对**构建期**不成立 |
| **a3 数据不丢失** | BL-01（根因）, BL-04（CHECK 约束前须清洗）, BL-15, BL-16, BL-19 | 写面收敛 + 迁移前清洗是 a3 的实质风险 |
| **a4 三侧兼容** | BL-01, BL-03, BL-04, BL-07, BL-08, BL-13, BL-17, BL-19, BL-20, BL-21 | BL-07 的 `sha256_file_hex` 改名、BL-08 的错误路径 panic→Result、BL-13 的 Display 文案、BL-04 的 DISABLED 工具消失，**四条是破坏性或不兼容变更** |

### 4.3 与 F7 现有文档的口径差异（必须显式声明）

F7 的 `01-regression-results.md` 记的是 **2026-12-04 主仓 `2ab9003c`** 的实测：Rust `102 passed / 1 failed`、Python `Ran 256 tests, OK (skipped=30)`、Web `typecheck 通过 · Test Files 24 passed · Tests 162 passed`。

本卡在 `64057c76` 实测：`cargo test --offline --workspace` → **105 suite / 714 passed / 1 failed / 2 ignored**；加 `--no-fail-fast` → **295 suite / 2091 passed / 1 failed / 12 ignored**。

**差异来源有三，全部与代码无关**：

1. **命令不同**：`--no-fail-fast` 与否 → 105 vs 295 suite。这是 L0 的 CMD 维存在的理由（见 `01-baseline.md` §二）。
2. **时间不同**：`2ab9003c`（12-04）到 `64057c76`（12-13）之间有 F3/F4/F5 合入，新增了 `knowledge-contracts`/`registry-plane` 等 crate 与测试。
3. **工作树状态不同**：F7 是在主仓测的，本卡在 worktree 测的（`a3.kernel-zero-diff` 对树状态敏感）。

**结论**：F7 的 102/1 与本文的 714/1 **不可直接相减**。要对比必须先统一命令与树状态。本文不修改 F7 文档，只在此声明口径。

## 五、35 判据全名单（引用时必须逐字用这些名字）

```
a1.meta-fields                     a1.naming-version-rules
a1.discovery-lifecycle             a1.rollout
a1.authz                           a1.nine-branches
a2.nine-kinds-expressible          a2.ext-isolation
a2.comparison-table                a3.sample-manifest-exists
a3.sample-validates                a3.content-hash-recomputable
a3.kernel-zero-diff                a3.contract-test-exists
a4.proposal-035-exists             a4.proposal-036-exists
a4.baseline-gap-quantified         a4.baseline-no-audit-cmd
a4.proposal-path-lands             a4.audit-row-shape
a4.three-actions-distinguishable   a4.orderable-by-time
a4.reconcile-runs                  a5.gateway-contract-exists
a5.gateway-serializable            a5.gateway-impl-agnostic
a5.connector-contract-exists       a5.connector-serializable
a5.connector-impl-agnostic         a5.gateway-faces
a5.gateway-neg-control             a5.connector-ops
a5.connector-neg-control           c-history.f1-source
c-history.cites-upstream
```

合计 35 条（a1×6 + a2×3 + a3×5 + a4×9 + a5×10 + c-history×2）。实测 `f3_acceptance_probe.py all` → `35 passed, 0 failed`。

## 六、判据自身可核（本文的 4 条负控）

本文的标注不是自由文本，可以机器核。核法：

```bash
# 1) 覆盖完整性：25 条 BL 是否都有标注行
grep -cE '^\| \*\*BL-[0-9]{2}\*\*' docs/architecture-3.0/f6-no-regression-gate/02-impact-annotations.md
# 期望 25

# 2) 判据名合法：文中出现的 aX.xxx 是否都在 35 条全名单里
python3 - <<'EOF'
import re, pathlib
names = set("""a1.meta-fields a1.naming-version-rules ...""".split())  # 见 §五
text = pathlib.Path('docs/architecture-3.0/f6-no-regression-gate/02-impact-annotations.md').read_text()
# 注意：这里必须写 a\d+ 而不是 a[1-5]。写成 a[1-5] 时，编造的 a9.x 根本不进 cited 集合，
# `bad = cited - names` 恒空 —— 判据「写了域外编号」这个最典型的编造形态时恒绿。实测踩过。
cited = set(re.findall(r'\b(?:a\d+\.[a-z-]+|c-history\.[a-z-]+)\b', text))
bad = cited - names
print("非法判据名:", bad or "无")
EOF

# 3) 门禁号合法：正文（负控段之前）出现的「门禁 N」是否在 1..6 内
#    负控段故意写「门禁 9」作为反例，必须先切掉再核，否则反例本身会被判非法
sed -n '/^## 六、判据自身可核/q;p' docs/architecture-3.0/f6-no-regression-gate/02-impact-annotations.md \
  | grep -oE '门禁 ?[0-9]+' | sort -u
# 期望：只有 1..6（实测本文件正文只出现「门禁 6」）

# 4) kernel-zero-diff 的 11 条命中是否可验：对每个声称改 kernel src 的 BL，检查其影响面里是否真点名了 7 个目录之一
```

**负控（证明上面的核法会红）**：

- 把某条的判据名改成 `a9.nonexistent` → 核法 2 必须报「非法判据名」。
- 把某条的「门禁 6」改成「门禁 9」→ 核法 3 必须暴露 9（超出 `verify_gates.py:238` 的 `choices=[1,2,3,4,5,6]`）。**本文正文里除这条反例说明外不得出现 7/8/9** —— 7 与 8 是 `03-gate-mounting.md` 提议的**待建**门禁号，当前 `verify_gates.py` 不认。
- 删掉一条 BL 的标注行 → 核法 1 得 24，必须判缺项。
- 把 `a3.kernel-zero-diff` 的命中列表里去掉 BL-13（而它确实改 7 个 `error.rs`）→ 人工复核必须能发现：BL-13 的「接口变更」列写着「几乎所有 crate 的 error.rs」。

### 6.1 机器化后的判据与它的自证

上面的核法已固化成 `verify/f6_impact_check.py`（六条判据 C1–C6 + 六组变异自检）：

```bash
python3 docs/architecture-3.0/f6-no-regression-gate/verify/f6_impact_check.py
# PASS C1_coverage 25/25 条
# PASS C2_both_faces 25 行均给出 F7 面与 35 判据面
# PASS C3_criterion_names 引用 34 个判据名，全部合法（名单 37 条）
# PASS C4_gate_numbers 引用门禁号 [6]，合法域 [1, 2, 3, 4, 5, 6]
# PASS C5_dep_concrete 声称依赖变更的条目均点名具体依赖
# PASS C6_kernel_locatable 踩 kernel-zero-diff 的条目均点名具体目录
# == 6/6 判据通过 ==   RC=0

python3 docs/architecture-3.0/f6-no-regression-gate/verify/f6_impact_check.py --selftest
# PASS 负控A 删一条 BL 标注行     期望红 实得红 红项=['C1_coverage']
# PASS 负控B 判据名写成 a9.x     期望红 实得红 红项=['C3_criterion_names']
# PASS 负控C 门禁号写成 99       期望红 实得红 红项=['C4_gate_numbers']
# PASS 负控D F7 面清空           期望红 实得红 红项=['C2_both_faces']
# PASS 负控E 依赖变更不点名       期望红 实得红 红项=['C5_dep_concrete']
# PASS 正控F 原文未改             期望绿 实得绿 红项=无
# == selftest: 6/6 符合预期 ==   RC=0
```

**跑 selftest 不要接管道。** `python3 ... --selftest | tail -25` 拿到的 `$?` 是 `tail` 的退出码，红会被看成绿。必须 `>log 2>&1; echo RC=$?`。

### 6.2 两条修过的判据，各附变异证明

第一版这两条都**看起来绿、其实不承重**，各自修一处后才有辨别力：

**C3 判据名域外编号**。原正则 `\b(a[1-5]\.[a-z][a-z0-9-]*|...)` 只收 a1–a5，负控 B 把 `a3.kernel-zero-diff` 改成 `a9.nonexistent-criterion` 时该串**进不了** `cited`，`bad = cited - valid` 恒空 → C3 恒绿。放宽成 `a\d+` 后能抽出 `a9.x`。变异证明（把正则退回 `a[1-5]`）：

```
FAIL  负控B 判据名写成 a9.x  期望红 实得绿  (C3 必须红（非法判据名）)  红项=无
== selftest: 5/6 符合预期 ==   RC=1
```

**负控 E 的变异自己失效**。`hollow_dep()` 原正则 `(\|\s*\*\*BL-10\*\*\s*\|\s*)...` 要求 `**BL-10**` 紧跟竖线，而真实行是 `| **BL-10** YAML front-matter → ... |` —— `**BL-10**` 后面还有标题文字，所以**匹配 0 次，变异从未发生**，C5 当然绿。改成直接从 `新增 \`serde_yaml_ng[^|]*` 起匹配后变异生效。变异证明（把正则退回锚定竖线）：

```
FAIL  负控E 依赖变更不点名  期望红 实得绿  (C5 必须红（依赖不具体）)  红项=无
== selftest: 5/6 符合预期 ==   RC=1
```

两处修完 → `6/6` 且 `RC=0`；两处各自退回 → 都是 `5/6` 且 `RC=1`。**每条负控都被证明「撤掉修复就会红」**，而不是「写了条负控就算数」。

**这两条与 §3.3 那个坑同型**：判据在「输入不匹配」时选择了通过（正则不命中 → 集合为空 → 空集不违反任何断言）。三次都指向同一件事：**空集必须当成可疑，不能当成合规。**

## 七、本文不改什么

- 不改 F5 清单任何一行（BL 编号、优先级、来源均原样）。
- 不改 F7 四份文档任何一行（口径差异只在 §4.3 声明）。
- 不改任何探针（35 判据、F1 探针、`verify_gates.py`）。
- 不裁定「哪条该做、哪条不该做」—— 那是产品与架构在 BL 实施卡上的决定。本文只把冲突摆到台面上。
