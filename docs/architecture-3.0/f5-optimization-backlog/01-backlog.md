# F5 优化与改造清单 · 主表

25 条，编号 `BL-01`..`BL-25` 稳定不变。每条六段：问题描述 / 改造动作 / 影响面 / 前置依赖 / 验收判据 / 优先级。
`来源` 写上游稳定标识。行号只在 `02-coverage-map.md` 出现一次作为快照。

优先级沿用 F1 §4.2 与 F4 的原始判定，未重排。

---

## A · 阻断与严重缺陷（F1 D-0..D-4）

### BL-01 生产库被测试/开发流程可写打开

- **问题描述**：`rp-mcp` 启动即以可写方式打开生产 `migrations/platform.db`，库存在即触发 reconcile，把 `tool` 表 `install_state` 改成 `ORPHANED`、`lifecycle` 改成 `DISABLED`。任何一次本地起服务或跑 e2e 测试都会改写生产注册面。实测库指纹 `3dbd60da` → `42266f36`。
- **改造动作**：① `open_main_pool` 改为只读打开（`OpenFlags::SQLITE_OPEN_READ_ONLY`）；② 启动期 reconcile 默认 dry-run，只出差异报告不落库；③ 写动作下沉为显式命令 `rp-tool reconcile --apply`；④ `crates/mcp-server/tests/run_tool_e2e.rs` 的 `RP_DB_PATH` 指向 `temp_dir()` 下的副本，禁止指向仓库内 `migrations/platform.db`。
- **影响面**：`crates/mcp-server`（`bin/rp-mcp.rs`、`dispatch.rs`）、`crates/registry-plane`（`reconcile.rs`）、`crates/tool-registry`（`store.rs`）、`crates/mcp-server/tests/run_tool_e2e.rs`。契约面：`registry-plane` 的 `ReconcileReport` 返回值不变，只新增 `apply` 开关；`tool` 表结构不动。
- **前置依赖**：无。
- **验收判据**：
  1. `python3 docs/architecture-3.0/f5-optimization-backlog/verify/f5_backlog_check.py --probe` → BL-01 为 `PASS`（**代码行**计数：`rp-mcp.rs` 里 `writable_file` 的代码行 = 0、`crates/mcp-server/tests/**/*.rs`（含子目录）里 `migrations/platform.db` 的代码行 = 0，基线 6 行 → 目标 0）。
  2. 负控（判据自身有辨别力）：`... --probe-selftest` → 正控 A（代码清零、仅留解释性注释 → 绿）与负控 B（往 `tests/common/mod.rs` 塞一行 → 红且点名子目录）必须同时通过。
  3. **口径说明：注释不计，但字符串字面量里的 `//` 不是注释**。用 `grep -n 'writable_file'` 判 0 行是错的 —— `grep` 不区分代码与注释，会连 `rp-mcp.rs` 里「只在主库已存在时对账：`Pool::open(writable_file)` 对不存在的路径会建库」这段解释一起要求删掉，等于让判据教下一个人把缺陷加回来。同理 `glob("*.rs")` 只扫顶层会漏 `tests/common/` 这类共享 fixture。块注释同理：`/* … */` 里的关键字不算代码，否则判据会要求把「这里曾用 X，已弃」这类说明删掉；跨行与嵌套块注释都要跟，块注释结束后同一行的真代码仍要判（负控 M）。反过来，`line.split("//")` 一刀切也不行：`let u = "sqlite://./migrations/platform.db";` 会被整行当注释丢掉，判据从此看不见用 URL 形式藏起来的同一条路径（负控 I 专盯这一条）。正确口径是按 Rust 词法走：字面量**之外**的 `//` 才是注释起点，`'a` 生命周期不算字符字面量。不采用「起服务前后比对库 sha256」—— 那会让门禁自己写一次生产库。
- **优先级**：P0
- **来源**：`D-0`

### BL-02 提交的 `Cargo.lock` 与成员 `Cargo.toml` 不一致

- **问题描述**：`crates/document-router/Cargo.toml` 的 dev-dependency `report-engine` 未进提交的 `Cargo.lock`，干净 clone 带 `--locked` 直接 exit 101（`cannot update the lock file ... because --locked was passed`）。而 CI 主测试命令没有 `--locked`，所以 CI 一直是绿的 —— 门禁不覆盖这条。
- **改造动作**：① 重新生成 `Cargo.lock` 并提交（当前工作树里 `M Cargo.lock` 的那一行就是缺失内容，可直接采用）；② `.github/workflows/ci.yml` 主测试步骤加 `--locked`；③ 顺带确认 `cargo build --workspace --locked --offline` 在干净 clone 通过。
- **影响面**：`Cargo.lock`、`.github/workflows/ci.yml`。无代码改动、无契约影响。
- **前置依赖**：无。这是本清单里最便宜的一条，建议第一张卡就开。
- **验收判据**：
  1. `git status --porcelain Cargo.lock` → 空。
  2. `cargo build --workspace --locked --offline` → exit 0。
  3. `grep -n 'cargo test.*--workspace' .github/workflows/ci.yml` 命中的行含 `--locked`。
- **优先级**：P0
- **来源**：`D-1`

### BL-03 native manifest 的 `binary_sha256` 漂移 10 份，且无 repin 工具

- **问题描述**：10 份 native manifest 的 `binary_sha256` 与实际二进制不符 —— 自研 3 份 + 系统工具 7 份（ffmpeg/ffprobe/naabu/dnsx/katana/subfinder/trivy）。`crates/tool-registry/src/validate.rs` 只校验该字段是 64 位小写 hex，不比对实际文件。没有 repin 工具，所以漂移只能靠人肉发现。实测 `DRIFT 10 / OK 18 / NOBIN 1`；把二进制移走反而变绿（`NATIVE_IDENTITY_MISMATCH`），说明判据方向反了。
- **改造动作**：① 新增 `rp-tool pin` 子命令（重算并回写 `binary_sha256`）；② 新增 `scripts/manifest_pin_check.py` 挂进 `verify_gates`：**自研工具**比 sha256，不符即硬失败；**系统工具**比版本号，不符只告警；③ 7 份系统工具改「包名 + 版本 + 路径」软钉，不再钉二进制哈希；④ `rip.wsw.browser` 的本机绝对路径改成相对路径或环境变量。
- **影响面**：`manifests/tools/*.json`（10 份）、`crates/tool-registry`（`bin/rp-tool.rs` 新增子命令、`validate.rs` 校验分层）、`scripts/verify_gates.py`（挂新门禁）。契约面：manifest schema 增加「钉法」字段（`pin_kind: sha256 | version`），向后兼容 —— 缺省按 `sha256` 处理。
- **前置依赖**：无（与 BL-04 共用 `rp-tool` 子命令骨架，可同卡交付）。
- **验收判据**：
  1. `python3 scripts/manifest_pin_check.py` → 末行 `DRIFT 0`（自研 0 漂移、系统工具 0 告警）。
  2. `python3 scripts/verify_gates.py` → 新门禁出现在输出里且 `PASS`。
  3. 负控：手改一份 manifest 的 `binary_sha256` 一位 → 检查器 exit 1。
- **优先级**：P0
- **来源**：`D-2`

### BL-04 manifest ↔ `tool` 表对账断裂

- **问题描述**：manifest 侧 46 个唯一 id（45 份 JSON + 1 份 yaml-only `rip.http.tls_inspect`），`tool` 表 22 行 —— 44 条未登记、20 条孤儿。`reconcile::scan_manifests` 按 `id` 匹配但没有差集判据；`dispatch::manifest_for` 与 `catalog` 都不校验 `lifecycle` / `install_state`，孤儿工具照常被列出并可被调用。另有 `tool.kind` 无 CHECK 约束导致 17 条 `kind=cli` 脏值、`tool_id` 存在中文括号脏值 `rtis_kb（node 桥）`；`registry_entry` 表在 `crates/tool-registry/src/store.rs` 出现 0 次、`migrations/*.sql` 里没有 `INSERT INTO registry_entry`。
- **改造动作**：① 新增 `scripts/registry_reconcile_check.py`：manifest id 集合 vs `tool` 表差集必须为空，挂进 `verify_gates`；② `dispatch::manifest_for` 与 `catalog` 补 `lifecycle` / `install_state` 过滤（`DISABLED` / `ORPHANED` 不出现在可调用面）；③ `tool.kind` 加 CHECK 约束限定到 9 类注册词表（`tool/plugin/skill/workflow/mcp_gateway/connector/parser/model_provider/evaluator`）；④ 清洗 17 条 `kind=cli` 与中文括号 `tool_id`；⑤ `registry_entry` 的写入路径与 `tool` 表的写入路径合并到一处（同 BL-01 的 `--apply` 命令）。
- **影响面**：`crates/registry-plane`（`reconcile.rs`、`model.rs`）、`crates/mcp-server`（`dispatch.rs`、`catalog.rs`）、`crates/tool-registry`（`store.rs`）、`migrations/`（新增一条 CHECK 约束迁移 + 数据清洗）。契约面：`catalog` 的 `TOOL_LIST_COLUMNS` 不变，只改 WHERE；新增 CHECK 约束会让脏数据写入从「静默成功」变「失败」，需要在迁移里先清洗。
- **前置依赖**：BL-01（写路径收敛到 `--apply` 之后才能安全跑对账）。BL-03（`rp-tool` 子命令骨架）。
- **验收判据**：
  1. `python3 scripts/registry_reconcile_check.py` → 未登记 0 / 孤儿 0。
  2. `grep -rn "kind = 'cli'" migrations/ crates/` → 0 命中（脏值已清）。
  3. `python3 scripts/verify_gates.py` → 新门禁 `PASS`。
  4. 负控：插一条不在 manifest 里的 `tool` 行 → 检查器 exit 1。
- **优先级**：P1
- **来源**：`D-3`

### BL-05 `Cargo.toml` workspace `exclude` 用主仓相对路径，工作树内 fmt 假红；`verify_gates` 无 fmt 门禁

- **问题描述**：`Cargo.toml` 的 `exclude = ["crates/retrieval-fusion", ...]` 是相对主仓的路径。在 `.agents/worktrees/` 下的工作树里执行 `cargo fmt --all -- --check` exit 1（`error: current package believes it's in a workspace when it's not`），主仓 exit 0，逐包 `-p` exit 0。`verify_gates.py` 的六道门禁里没有 fmt —— 所以格式问题从来不会被门禁拦住。
- **改造动作**：① `exclude` 改成绝对路径不可行（不可移植），改为把这 4 个 crate 从 workspace 成员里正常声明、或用 `[workspace.metadata]` 标注「独立 crate」而不依赖 `exclude`；② `verify_gates.py` 加第 7 道门禁：逐包 `cargo fmt -p <crate> -- --check`（避开 `--all` 的 workspace 判定），失败即红。
- **影响面**：`Cargo.toml`、`scripts/verify_gates.py`。4 个独立 crate（`retrieval-fusion`/`tool-state-machine`/`report-contract`/`runner-contracts`）的构建方式会变，需确认它们不参与 workspace 依赖解析时仍能单独 `cargo build`。
- **前置依赖**：无。
- **验收判据**：
  1. 在工作树内 `cargo fmt --all -- --check` → exit 0（或该命令不再因 workspace 判定失败）。
  2. `python3 scripts/verify_gates.py` → 输出 7 道门禁，fmt 那道 `PASS`。
  3. 负控：故意把一个文件的缩进改坏 → `verify_gates.py` exit 非 0。
- **优先级**：P1
- **来源**：`D-4`

---

## B · 一致性债与质量水位（F1 D-5..D-8）

### BL-06 `prod_db()` 硬编码生产库绝对路径，缺库静默跳过

- **问题描述**：`crates/registry-plane/tests/audit_query.rs` 的 `prod_db()` 硬编码 `/media/emo/code/pensting/rip-core/migrations/platform.db`，缺库时 `return` 而不 panic —— 四处「跳过：本机没有生产 platform.db」。结果是本机能跑（靠第二个候选路径命中 11 MB 的库）、CI 真空绿。
- **改造动作**：① 去掉硬编码绝对路径；② 缺库时改为 panic 或自建空库 + 明确日志；③ 「跳过」改成 `eprintln!` + 测试名里带 `_skipped` 后缀，让 CI 输出能看出跳过了几条。
- **影响面**：`crates/registry-plane/tests/audit_query.rs` 单文件。无契约影响。
- **前置依赖**：BL-01（生产库不应被测试直接读写；此条是同一问题的测试侧）。
- **验收判据**：
  1. `grep -n 'pensting/rip-core/migrations' crates/registry-plane/tests/audit_query.rs` → 0 行。
  2. `cargo test -p registry-plane --test audit_query` 在无生产库环境下 → 不静默通过（要么建空库跑、要么明确 fail）。
- **优先级**：P2
- **来源**：`D-5`

### BL-07 `sha256_hex` 9 处实现、`try_wait` 轮询 12 处、`is_semver` 两套口径

- **问题描述**：`sha256_hex` 共 9 处，唯一真实现是 `crates/database/src/hash.rs`，6 处委托，但 `crates/registry-plane/src/model.rs` 与 `crates/rtis-kit/src/curation.rs` 各自手写了一遍（后者签名不同：接受 `&Path`）。`try_wait()` 轮询 12 处无共享 helper（分布在 `native_rust.rs` 3、`podman_host.rs` 2、`dispatch.rs` 2、`health.rs` 1、`venv.rs` 1、`heartbeat.rs` 1、`proc.rs` 1、`rtis.rs` 1）。`is_semver` 两套口径：`crates/domain/src/agent.rs` 手写 vs `crates/registry-plane/src/store.rs` 用 `semver::Version::parse`。
- **改造动作**：① `sha256_hex` 全部收敛到 `crates/database/src/hash.rs`，两个手写实现删掉（`curation.rs` 的 `&Path` 版本改名为 `sha256_file_hex` 并委托）；② `try_wait` 轮询抽 `crates/<某共享 crate>/src/proc_wait.rs` 的 helper（带超时 + 取消），12 处改调；③ `is_semver` 统一到 `semver` crate，手写版删掉。
- **影响面**：9 个 crate 的 `use` 面（`registry-plane`/`rtis-kit`/`intel-db`/`knowledge-orchestrator`/`resource-engine`/`wsw-message`/`domain`/`tool-engine`/`wsw-runtime`）。契约面：`sha256_hex` 是内部工具函数，不在 `pub trait` 上（42 个 trait 不动）。
- **前置依赖**：无。可与 BL-08 同卡（都是「收敛重复实现」）。
- **验收判据**：
  1. `grep -rn --include=*.rs 'fn sha256_hex' crates/ | wc -l` → 1。
  2. `grep -rn --include=*.rs 'fn is_semver' crates/ | wc -l` → 0（统一到 semver crate 后无手写）。
  3. `cargo test --workspace --offline` 全绿（行为等价）。
- **优先级**：P2
- **来源**：`D-6`

### BL-08 生产面 `unwrap()/expect(` 237 处、`let _ =` 376 处

- **问题描述**：生产代码里 237 处 `unwrap()/expect(`、376 处 `let _ =`（全仓 497、`.ok();` 46）。最高密度是 `crates/wsw-runtime/src/listener/handler.rs` 的 38 处 mutex `expect` —— 锁中毒即 panic，一个线程 panic 会带走整个 listener。正向事实：`#[allow(dead_code)]` 只有 4 处，`Command::new` 39 / `.spawn()` 15 抽查 3 处均有超时 kill + wait。
- **改造动作**：① clippy 开 `unwrap_used` / `let_underscore_drop`，先 `warn` 一个迭代再 `deny`；② `handler.rs` 的 38 处 mutex `expect` 改 `match` 降级（锁中毒时重建锁或返回错误，不 panic）；③ 其余按 crate 分优先级处理，`wsw-runtime` / `tool-engine` / `mcp-server` 先行。
- **影响面**：全部生产 crate。这是本清单里工作量最大的一条（F1 估 1 天，仅覆盖 clippy 开关 + handler.rs；全量清理需另估）。契约面：`handler.rs` 的错误路径会从 panic 变 `Result`，需检查调用方。
- **前置依赖**：BL-07（先收敛 helper，再改调用点，避免同一处改两遍）。
- **验收判据**：
  1. `cargo clippy --workspace --all-targets --offline -- -D clippy::unwrap_used` → exit 0（阶段二；阶段一只要求 `warn` 且数量不增）。
  2. `grep -c 'expect(' crates/wsw-runtime/src/listener/handler.rs` → 0。
  3. 负控：新加一处 `unwrap()` → clippy 报错。
- **优先级**：P3
- **来源**：`D-7`

### BL-09 F1/F3 验收探针阈值硬编码，且探针自身不在门禁里

- **问题描述**：`docs/architecture-3.0/audit-f1/verify/f1_acceptance_probe.py` 有 6 处硬编码阈值已过期（`len(tomls)==29` 实测 41、manifest 唯一 id `==51` 实测 46、`python_worker==20` 实测 15、`len(claw)==10` 实测 5、`len(unreg)==49` 实测 44；`native_rust==29` 仍准）。`docs/architecture-3.0/audit-f3/verify/f3_acceptance_probe.py` 有 3 处硬编码仓库外软链 `/media/emo/code/pensting/research-platform/...`（与本仓同 inode）。两个探针都不在 `ci.yml` / `verify_gates.py` 里 —— 所以它们红了也没人知道。
- **改造动作**：① 6 处阈值改成实时计算（从实际文件数推导，不写死数字）；② F3 探针的仓库外软链改成本仓内路径或环境变量，缺失时明确 skip 而非假绿；③ 两个探针挂成 `verify_gates` 的第 8 道门禁（与 BL-05 的第 7 道并列）。
- **影响面**：两个探针文件、`scripts/verify_gates.py`、`.github/workflows/ci.yml`。无生产代码改动。
- **前置依赖**：BL-05（共用 `verify_gates` 的门禁编号扩展）。
- **验收判据**：
  1. `grep -nE '== *(29|51|20|10|49)\b' docs/architecture-3.0/audit-f1/verify/f1_acceptance_probe.py` → 0 行。
  2. `grep -n 'research-platform' docs/architecture-3.0/audit-f3/verify/f3_acceptance_probe.py` → 0 行。
  3. `python3 scripts/verify_gates.py` → 两个探针作为门禁出现且 `PASS`。
- **优先级**：P1
- **来源**：`D-8`

---

## C · 复用替换（F2 四项建议替换，与 F4 裁定对齐）

### BL-10 手写 YAML front-matter 解析 → `serde_yaml_ng`

- **问题描述**：`crates/rtis-kit/src/skill.rs` 的 `parse_front_matter` 48 行手写解析，盲区三处：块序列 `tags:\n - a` 整段丢失、块标量 `desc: |` 得到字面 `|`、转义序列原样保留。5 处调用点全在同文件。
- **改造动作**：引入 `serde_yaml_ng = { version = "0.10", default-features = false }`（已实测 `vendor/serde_yaml_ng` 存在，license MIT，G1 通过、G4 增量 0）。**方案 A（推荐）**：先 `serde_yaml_ng` 解析，`Err` 时回退手写解析 —— 行为只增不减，6 条既有测试必须保持绿。方案 B（严格）会让现有依赖盲区行为的调用点报错，不作为首选。
- **影响面**：`crates/rtis-kit`（`skill.rs`、`Cargo.toml`）、根 `Cargo.toml` 的 `[workspace.dependencies]`。契约面：`parse_front_matter(text: &str) -> (Map<String, Value>, String)` 签名不变。
- **前置依赖**：无（vendor 已在，不需联网）。
- **验收判据**：
  1. `cargo test -p rtis-kit` → 6 条 front-matter 测试全绿。
  2. `grep -n 'serde_yaml_ng' crates/rtis-kit/Cargo.toml` → 1 行，且版本只在根 `[workspace.dependencies]` 声明、成员写 `workspace = true`（G8）。
  3. 新增 3 条盲区测试（块序列 / 块标量 / 转义）→ 全部绿（证明盲区已消除）。
  4. `git revert <本卡 commit>` 后 `cargo test -p rtis-kit` 仍绿（G8 可回退）。
- **优先级**：P2
- **来源**：`F2-L2-yaml-frontmatter`、F4 未列入 18 条候选（属既有 vendor 项，F4 §2 不涉及）

### BL-11 两处 DFS → `petgraph`（须 exact 钉，当前未引入）

- **问题描述**：`crates/plugin-runtime/src/deps.rs` 与 `crates/workflow-engine/src/validate.rs` 各有一个手写 `dfs`。可换。但 `crates/workflow-engine/src/collab.rs` 的 `check_dependency_chain` 是 SQL 递归 CTE，**不可换**。硬约束：`crates/workflow-engine/src/validate.rs` 的测试 `cycle_detection_reports_closed_path_with_cycle_word` 要求返回**闭合路径**且含 `cycle` 字样 —— `petgraph::algo::is_cyclic_directed` 只返回 bool，不够。
- **改造动作**：引入 `petgraph = { version = "=0.8.3", default-features = false, features = ["graphmap", "stable_graph"] }`（F4 判依赖，NEW=2 BUMP=2）。用它替换两处 `dfs` 的**遍历骨架**，但保留「构造闭合路径 + 拼 `cycle` 文案」的既有逻辑（用 `petgraph` 的 `Dfs` 迭代器 + 自己记录 parent 链）。`check_dependency_chain` 保留不动。F2 倾向「保留自研」，F4 判「依赖」—— 以 F4 为准，但实施时以「只换骨架、不换语义」为界。
- **影响面**：`crates/plugin-runtime`、`crates/workflow-engine`、根 `Cargo.toml`。契约面：两个 `dfs` 都是私有函数，不进 `pub` 面；`collab.rs` 不动。
- **前置依赖**：无。**当前 `vendor/` 无此 crate**，需增量 vendor（`cargo vendor` 后提交，`--offline` 构建复验）。
- **验收判据**：
  1. `grep -n 'petgraph' Cargo.toml` → 版本为 `=0.8.3`（exact 钉，G2b 要求）。
  2. `grep -rn 'petgraph' crates/*/Cargo.toml` → 只有 `workspace = true`，无独立版本号。
  3. `cargo test -p workflow-engine -p plugin-runtime --offline` 全绿，含 `cycle_detection_reports_closed_path_with_cycle_word`。
  4. `cargo build --workspace --offline` → exit 0（vendor 增量后可离线）。
  5. `cargo deny check licenses advisories` → exit 0。
- **优先级**：P2
- **来源**：`F2-L1-graph-algo`、`F3-DEP-03`、F4 引入形态 03

### BL-12 手写退避 → `backon`（三处语义需自留）

- **问题描述**：`crates/wsw-runtime/src/fuzz/backoff.rs` 209 行，5 条测试锁住行为。`backon` 覆盖不到三个语义：`not_before` 只推后不提前的合并、`remaining()` 同步查询、`wait_ready(cancel)` 的 25ms 切片轮询。F2 倾向「不实施」（净减约 25 行），F4 判「依赖」—— 以 F4 为准，但**只换退避曲线计算**，三处语义自留。
- **改造动作**：引入 `backon = { version = "1.7", default-features = false, features = ["tokio-sleep"] }`（F4：NEW=1 BUMP=0）。把指数增长 + cap 的计算换成 `backon` 的 `ExponentialBuilder`，`BackoffGate` 的公开方法与三处语义保持不变。若实施中发现 `remaining()` 无法与 `backon` 的迭代器对齐，允许只换曲线、保留 `BackoffGate` 全部结构 —— 此时本条的收益仅是「曲线口径统一」，应在 PR 描述里如实写明。
- **影响面**：`crates/wsw-runtime/src/fuzz/backoff.rs`、根 `Cargo.toml`。契约面：`BackoffGate` 是 `pub`，签名不动。
- **前置依赖**：无（`vendor/backon` 需确认；F4 判 NEW=1，增量 vendor）。
- **验收判据**：
  1. `cargo test -p wsw-runtime backoff` → 5 条全绿（`disabled_gate_never_waits` / `exponential_growth_then_cap` / `retry_after_overrides_and_is_capped` / `streak_resets_on_success` / `remaining_only_moves_forward`）。
  2. `grep -n 'backon' crates/wsw-runtime/Cargo.toml` → `workspace = true`。
  3. `cargo deny check licenses advisories` → exit 0。
- **优先级**：P3
- **来源**：`F2-L2-retry-backoff`、`F3-DEP-07`、F4 引入形态 07

### BL-13 错误类型样板 → `thiserror`

- **问题描述**：各 crate 手写 `Display` / `From` / `source` 样板。F2 估净减约 600 行，是四项替换里收益最大的一条。`crates/error-codes` 已有裁决「不改任何既有 crate 的错误类型…收益不成比例」—— 与本条不冲突（那条针对的是**错误码表**，本条针对的是**样板代码**），但说明收益评估做过。
- **改造动作**：引入 `thiserror = { version = "2", default-features = false }`（已实测 `vendor/thiserror` 2.0.21 + `vendor/thiserror-1.0.69` 均在，license `MIT OR Apache-2.0`，G1 通过）。按 `cargo tree` 拓扑序迁移：`domain` / `error-codes` → `database` / `audit-engine` → `tool-registry` / `tool-engine` → 其余。每步 `cargo test -p <crate>` + `python3 scripts/generate_error_catalog.py --check`。
- **影响面**：几乎所有 crate 的 `error.rs`。契约面：错误类型是 `pub`，**必须保持 `Display` 文案逐字不变**（`error-codes` 的目录生成依赖它）。这是本条最大的风险点，迁移时逐条对比文案。
- **前置依赖**：BL-02（`Cargo.lock` 先对齐，否则每步迁移都会带锁文件噪音）。
- **验收判据**：
  1. `python3 scripts/generate_error_catalog.py --check` → exit 0（文案零漂移）。
  2. `cargo test --workspace --offline` 全绿。
  3. `grep -c 'thiserror' crates/*/Cargo.toml` → 已迁移的 crate 各 1 行 `workspace = true`。
  4. `git diff --stat` 净减行数 > 0（F2 估约 600）。
- **优先级**：P2
- **来源**：`F2-L0-error-boilerplate`

---

## D · F2 转 F5 登记的五条风险项

### BL-14 `knowledge-contracts` 8 个 `pub trait` 零 impl

- **问题描述**：`crates/knowledge-contracts` 2361 行、12 个 `pub trait`，其中 8 个零 impl：`Version` / `Ingestion` / `Evaluation` / `Memory` / `Evidence` / `EntityRelation` / `KnowledgeGraph` / `Context`。有生产 impl 的 4 个：`KnowledgeStoreV2`、`IngestionEngineV2`、`Retrieval`、`RetrievalV2`。`KnowledgeStore` 只在测试里有 `InMemoryStore`。
- **改造动作**：不改契约（F3 B2 红线）。本条目只做**登记与决策**：为 8 个 trait 各写一行「保留 / 收缩 / 删除」的决定与理由，进 `docs/architecture-3.0/` 的契约台账。若判「删除」，须先确认无下游 crate 引用（`grep -rn 'impl .* for' crates/`）。
- **影响面**：`crates/knowledge-contracts`（只改注释与台账，不改签名）。
- **前置依赖**：无。
- **验收判据**：
  1. `grep -rn --include=*.rs -E '^\s*pub trait ' crates/ | wc -l` → 42（不变，证明未动契约）。
  2. 8 个 trait 在台账里各有 1 行决定。
- **优先级**：P2
- **来源**：`F2-L1-contracts`（F2 §G1）

### BL-15 `skill` 表在 Rust 侧只有 SELECT，注册动作无代码路径

- **问题描述**：`crates/rtis-kit/src/skill.rs` 249 行只读 125 个 `.md`；`grep "INSERT INTO skill" crates/` 为空。读取与解析是真实现，但没有任何代码把 skill 写进库 —— 意味着 skill 注册目前只能靠外部脚本或人工 SQL。
- **改造动作**：① 先确认这是有意设计（skill 由文件系统为源、库只是缓存）还是缺口；② 若是缺口，把注册路径并入 BL-04 的统一写入口（`rp-tool` 子命令），不新开第二条写路径；③ 若是有意设计，在 `skill.rs` 头注释写明「源为文件系统，库表只读」并进 BL-25 的「不再评估」锚。
- **影响面**：`crates/rtis-kit/src/skill.rs`，可能涉及 `crates/tool-registry`。
- **前置依赖**：BL-04（若走统一写入口）。
- **验收判据**：
  1. 二选一：`grep -rn 'INSERT INTO skill' crates/` 非空（补了写路径）**或** `skill.rs` 头注释含「只读」声明且 BL-25 有对应锚。
- **优先级**：P2
- **来源**：`F2-L2-kind-skill`（F2 §G2）

### BL-16 MCP 网关无注册路径

- **问题描述**：`crates/mcp-server` 5341 行（`rmcp = "=3.10.0"`）是完整 MCP 协议面，但 `grep "McpGateway\|mcp_gateway" crates/mcp-server/src/ crates/tool-registry/src/` 为空 —— 没有代码把「这个 MCP 网关」写进 `registry_entry`。9 类注册词表里有 `mcp_gateway`，但没有生产者。
- **改造动作**：与 BL-15 同一决策模式 —— 要么补注册路径（并入 BL-04 统一写入口），要么在 `mcp-server` 头注释声明「网关自身不注册」并进 BL-25 锚。
- **影响面**：`crates/mcp-server`、`crates/tool-registry`。
- **前置依赖**：BL-04。
- **验收判据**：
  1. 二选一：`grep -rn 'McpGateway\|mcp_gateway' crates/mcp-server/src/ crates/tool-registry/src/` 非空 **或** 有「不注册」声明 + BL-25 锚。
- **优先级**：P2
- **来源**：`F2-L2-kind-mcp-gateway`（F2 §G3）

### BL-17 evaluator 两套形态并存

- **问题描述**：`crates/research-engine/src/capabilities/evaluator.rs` 437 行，不 impl `crates/knowledge-contracts/src/evaluation.rs` 的 `Evaluation` trait。两套形态并存：`EvaluatorInput`/`EvaluatorVerdict`（实现侧）vs trait 的 `score`/`grade`/`evaluate_dimensions`（契约侧）。
- **改造动作**：**不合并**（合并等于改 `Evaluation` trait 或改实现，前者违 B2）。本条目只做适配层：为 `research-engine` 的 evaluator 加一个 `impl Evaluation for EvaluatorAdapter`，内部委托到既有 `EvaluatorVerdict`，让契约侧可被调用，两套形态各自保留。
- **影响面**：`crates/research-engine`（新增适配层），`crates/knowledge-contracts`（不动）。
- **前置依赖**：BL-14（`Evaluation` 是 8 个零 impl trait 之一，先确认它判「保留」）。
- **验收判据**：
  1. `grep -rn 'impl Evaluation for' crates/` → 1 命中（适配层）。
  2. `grep -rn --include=*.rs -E '^\s*pub trait ' crates/ | wc -l` → 42（契约未动）。
  3. `cargo test -p research-engine` 全绿。
- **优先级**：P2
- **来源**：`F2-L2-kind-evaluator`（F2 §G4 风险项）

### BL-18 `02-registry-kinds.md` 文档漂移（parser owner / migrations 头注）

- **问题描述**：两处漂移。① `parser` 的 `owner_crate` 指向编排层，但真端口在 `crates/knowledge-orchestrator/src/parser.rs`；② `migrations/035_registry_entry.sql` 头注写「未入 migrations/」，但它已经在 migrations 里（001–045 编号连续）。
- **改造动作**：改这两处文档文字（`docs/architecture-3.0/f2-reuse-audit/02-registry-kinds.md` 与迁移文件头注）。**这是唯一一条允许改 F2 产物的条目** —— 因为改的是事实性错误，不改结论。F2 原文已写明「改头注是另一张卡的事」，本条就是那张卡。
- **影响面**：一个 md 文件 + 一个 SQL 文件头注。无代码影响。
- **前置依赖**：无。
- **验收判据**：
  1. `grep -n '未入 migrations' migrations/035_registry_entry.sql` → 0 行。
  2. `02-registry-kinds.md` 里 `parser` 行的 `owner_crate` 指向 `knowledge-orchestrator`。
- **优先级**：P3
- **来源**：`F2 §3.2/§3.3 文档漂移`

---

## E · F3 转 F5 的三条风险项

### BL-19 connector 增量拉取与 checkpoint 对象

- **问题描述**：`crates/registry-plane/src/connector/mod.rs` 的 `ConnectorTransport` 头注释原文「F3 只交付『注册面 + 契约』，实际拉取在 F5 的 connector 执行器里」。当前唯一实现是 `NoopTransport`。F3 判「借鉴」Onyx 的三态能力分离（load 全量 / poll 增量 / perm-sync 权限同步各自独立声明）+ checkpoint 对象。
- **改造动作**：① 不改 `ConnectorTransport` 现有签名（F3 明令）；② 在其**之后**追加能力声明（`enum ConnectorCapability { Load, Poll, PermSync }` + 可选 `checkpoint: Option<Checkpoint>`）；③ checkpoint 对象定义（`cursor: String` + `updated_at` + `etag` 之类，具体字段在实施卡里定）；④ 补一个真实实现的骨架（不是 `NoopTransport` 的空实现）。
- **影响面**：`crates/registry-plane/src/connector/mod.rs`（唯一文件）、`schemas/connector-hub/connector-contract-v1.json`（见 BL-21）。契约面：追加不等于修改 —— 但新增 `enum` 是 `pub` 面扩张，需在 PR 描述里显式说明「只增不改」。
- **前置依赖**：BL-21（契约锁文件先定，否则 checkpoint 字段无处安放）。
- **验收判据**：
  1. `git diff` 里 `ConnectorTransport` 的 trait 方法签名 0 变更（`git diff -U0 -- crates/registry-plane/src/connector/mod.rs | grep -E '^[-+].*fn '` 为空）。
  2. `grep -n 'ConnectorCapability\|Checkpoint' crates/registry-plane/src/connector/mod.rs` 非空。
  3. `cargo test -p registry-plane` 全绿（含 `:412` 的既有测试）。
- **优先级**：P1
- **来源**：`F3 §风险项①`（`ConnectorTransport` 头注释）

### BL-20 检索面权限过滤 `IndexFilter`

- **问题描述**：`crates/registry-plane/src/authz.rs` 的 `permission_rank` / `permission_rank_of` / `can_invoke` / `can_invoke_with_rollout` 是 L2 已定契约（B2，不动）。Onyx 的五类过滤（Visibility 恒应用 / Tenant AND / ACL OR-within-AND-with-rest / Narrowing source_type+tags+时间窗 / Knowledge scope）属**检索面**，与 `can_invoke` 是两回事。F3 §5.2 原文「借鉴过滤语义，**新增**一个 `IndexFilter` 结构体在检索面用；`can_invoke` 不动」。
- **改造动作**：在检索面新增 `IndexFilter` 结构体，实现五类过滤语义。`authz.rs` 一行不改。
- **影响面**：检索面 crate（`knowledge-orchestrator` / `retrieval-*`），新增一个模块。契约面：`IndexFilter` 是新 `pub` 类型，需确认不违 G6（第三方类型不进 pub 面 —— 本类型是自研，不违）。
- **前置依赖**：无（与 BL-19 并行）。
- **验收判据**：
  1. `git diff -- crates/registry-plane/src/authz.rs` → 空（`can_invoke` 未动）。
  2. `grep -rn 'IndexFilter' crates/` 非空。
  3. 五类过滤各有至少 1 条测试（Visibility / Tenant / ACL / Narrowing / Scope）。
- **优先级**：P1
- **来源**：`F3 §风险项②`（`07-boundary-rules.md` §5.2）

### BL-21 `connector-contract-v1.json` 的版本号无哈希

- **问题描述**：`schemas/connector-hub/connector-contract-v1.json` 的 `PROTOCOL_VERSION="1"` 是人工版本号，无内容哈希。契约内容改了但版本号没改，下游无法感知。F3 判「借鉴」Dify 的契约锁文件形态（10 个哈希字段）。
- **改造动作**：给契约锁文件加哈希字段（每个 schema 段一个 sha256），并加一条判据：契约文件内容变了但锁文件哈希没更新 → 失败。
- **影响面**：`schemas/connector-hub/`、新增检查脚本、`verify_gates`。
- **前置依赖**：无。
- **验收判据**：
  1. `python3 docs/architecture-3.0/f5-optimization-backlog/verify/f5_backlog_check.py --probe` → `PASS`（重算契约哈希与锁文件比对）。
  2. `grep -c '"[0-9a-f]\\{64\\}"' schemas/connector-hub/connector-contract-v1.lock.json` → ≥ 1（哈希字段存在）。
  3. 负控：改契约文件一个字节、不更新锁文件 → 检查器 exit 1。
- **优先级**：P2
- **来源**：`F3 §风险项③`（`01-matrix.md` 第 16 行）

---

## F · 缺失能力与不再评估锚（F4 五项引入 + F2/F4 拒绝项）

### BL-22 文本分块缺失 → `text-splitter`

- **问题描述**：`grep -rn "fn chunk\|chunk_id" crates/` 只命中 HTTP chunked，没有文本分块能力。这是 F2 五项「缺失」之一，F4 判「依赖」。
- **改造动作**：引入 `text-splitter = { version = "0.33", default-features = false }`（**不启** `tokenizers` / `tiktoken-rs` / `code` / `markdown`，F4 明令）。F4：NEW=9（含 `icu_segmenter` 2.4.0 三件）BUMP=1（`itertools` 0.14→0.15）。回退点：`workers/python/parsing_worker.py` 的 `parse_text_tokens` 保留不删。
- **影响面**：新增分块模块所在 crate（实施卡定）、根 `Cargo.toml`、`vendor/`（9 个新 crate）。契约面：新增 `pub` 面 —— 需确认不新增第二套同类抽象（G7）。
- **前置依赖**：BL-02（锁文件对齐后引入才不产生噪音）。
- **验收判据**：
  1. `grep -n 'text-splitter' Cargo.toml` → 版本 `0.33`，`default-features = false`，无 `tokenizers`/`tiktoken-rs`/`code`/`markdown`。
  2. `cargo build --workspace --offline` → exit 0。
  3. `cargo deny check licenses advisories` → exit 0（G1 含传递闭包）。
  4. `grep -n 'text-splitter' crates/*/Cargo.toml` → `workspace = true`。
- **优先级**：P2
- **来源**：`F2-L1-chunking`、`F3-DEP-01`、F4 引入形态 01

### BL-23 xlsx 读取缺失 → `calamine`（不得写 `xlsx`/`xls` feature）

- **问题描述**：`grep -rn "sheet1.xml\|sharedStrings" crates/` 为空；`crates/document-router/src/channel.rs` 走 soffice 转 PDF，没有直接读 xlsx 的能力。F4 判「依赖」。
- **改造动作**：引入 `calamine = { version = "0.40", default-features = false }`。**硬约束**：不得写 `features = ["xlsx", "xls"]` —— 0.40.0 只有 `chrono`/`dates`/`default`/`picture` 四个 feature，写了直接报 `does not have that feature`。F4：NEW=19 BUMP=0。回退点：`crates/document-router/src/sniff.rs` 保留不删。
- **影响面**：`crates/document-router`、根 `Cargo.toml`、`vendor/`（19 个新 crate）。契约面：`sniff` 的判定逻辑不动，只在其后加分派。
- **前置依赖**：BL-02。
- **验收判据**：
  1. `grep -n 'calamine' Cargo.toml` → 版本 `0.40`，且**不含** `"xlsx"` / `"xls"` 字样。
  2. `cargo build --workspace --offline` → exit 0。
  3. `cargo deny check licenses advisories` → exit 0。
  4. `cargo test -p document-router` 全绿（含 `sniff.rs` 的「真实 xlsx 首条目是 `docProps/app.xml`」反例钉值）。
- **优先级**：P2
- **来源**：`F2-L1-xlsx-read`、`F3-DEP-02`、F4 引入形态 02

### BL-24 跨进程文件锁缺失 → `fs4`

- **问题描述**：`grep -rn "flock\|LOCK_EX\|fs2\|fd_lock" crates/` 只命中进程内锁 `crates/tool-engine/src/adapter/podman_host.rs` 的 `try_locked`，没有跨进程文件锁。F3 原判 `fd-lock` 依赖、F4 改判拒绝（G2 双条不过：发版 643 天前、仓库提交 2025-04-23），同槽位改判 `fs4` 依赖。
- **改造动作**：引入 `fs4 = { version = "1.1", default-features = false, features = ["sync"] }`。F4：NEW=1 BUMP=2（`windows-sys` 0.101.0）。回退点：`crates/tool-engine/src/adapter/podman_host.rs` 的 `try_acquire` 保留不删。
- **影响面**：`crates/tool-engine`、根 `Cargo.toml`、`vendor/`。契约面：`try_acquire(&self, family: &str) -> Option<FamilyGuard>` 签名不动。
- **前置依赖**：BL-02。
- **验收判据**：
  1. `grep -n 'fs4' Cargo.toml` → 版本 `1.1`，`features = ["sync"]`。
  2. `cargo build --workspace --offline` → exit 0。
  3. `cargo deny check licenses advisories` → exit 0。
  4. `cargo test -p tool-engine` 全绿。
- **优先级**：P2
- **来源**：`F2-L2-cross-proc-lock`、`F3-DEP-18`、F4 引入形态 18

### BL-25 不再评估锚（F2 三项不替换 + F4 十条拒绝）

- **问题描述**：F2 明确不替换三项、F4 拒绝十条、F3 延后三条。若不登记，下一轮审计会重新评估一遍，重复消耗。
- **改造动作**：在 `docs/architecture-3.0/` 建一份「不再评估」锚文件，每条写「对象 / 判定 / 一句话理由 / 上游出处」。**不产出改造动作**。
  - F2 不替换：`sqlite-migrate`（换 refinery 断 restore 校验链）、`ooxml-container`（`docx-rs` 因 `zip ^8.6.0` 被 6 条 RUSTSEC 判停批）、`doc-sniff`（反例钉值锁住）。
  - F4 拒绝十条：`sqlite-vec`、`usearch`（G4 需 C++）、`oxigraph`、`fd-lock`（G2 双条不过）、`fs2`、`lol_html`（G1 闭包 MPL-2.0）、`pulldown-cmark`、`scraper`（G1 闭包 MPL-2.0）、`tantivy`、`stix`。
  - F4 延后三条：`fastembed`、`camino`、`comrak`。
- **影响面**：新增一个锚文件。无代码影响。
- **前置依赖**：无。
- **验收判据**：
  1. `python3 docs/architecture-3.0/f5-optimization-backlog/verify/f5_backlog_check.py --probe` → `PASS`（锚文件条目数 = 16，且每条按列序 `对象 | 结论 | 理由 | 上游出处` 的第 3、4 列 strip 后非空）。
  2. `grep -c '^|' docs/architecture-3.0/no-reevaluation-anchors.md` → 16 + 表头与分隔行（即 18）。
  3. 负控：`... --probe-selftest` 必须通过其中三条 —— 负控 E（16 行齐备但两列全空 → 红）、负控 G（只有 15 行 → 红）、负控 H（仅一行缺「上游出处」→ 红）；正控 F（16 行两列填满 → 绿）。
- **优先级**：P3
- **来源**：`F2 §5`、`F4 §1`（拒绝 10 / 延后 3）

---

## 统计

| 优先级 | 条目 |
|---|---|
| P0 | BL-01、BL-02、BL-03 |
| P1 | BL-04、BL-05、BL-09、BL-19、BL-20 |
| P2 | BL-06、BL-07、BL-10、BL-11、BL-13、BL-14、BL-15、BL-16、BL-17、BL-21、BL-22、BL-23、BL-24 |
| P3 | BL-08、BL-12、BL-18、BL-25 |

合计 25 条：P0 3 / P1 5 / P2 13 / P3 4。

**来源覆盖**：F1 九条缺陷（D-0..D-8）→ BL-01..BL-09 一一对应；F2 四项替换 → BL-10..BL-13；F2 五条风险 → BL-14..BL-18；F3 三条风险 → BL-19..BL-21；F4 五项引入 → BL-11/BL-12/BL-22/BL-23/BL-24；F2/F4 拒绝与延后 → BL-25。无孤立条目，无遗漏条目（逐条见 `02-coverage-map.md`）。
