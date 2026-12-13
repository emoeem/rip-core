# F2 · 「建议替换」四项的替换范围（a3）

a3 原话：*"对建议替换的项，给出替换范围（crate + file + 行）与对已定契约的影响"*。

本卡判 `建议替换` 的共 4 项。下表是总览，§1–§4 逐项展开。

| # | 能力项 | 现在 | 候选 | 新增依赖 | 触及文件 | 需保持绿的测试 | 契约影响 |
|---|---|---|---|---|---|---|---|
| 2.1 | YAML front-matter | `rtis-kit/src/skill.rs:15` 手写 48 行 | `serde_yaml_ng`（**已在同 crate**） | **0**（`Cargo.toml:18` 已有） | 1 | 6 条 | 无 |
| 2.2 | 图算法 | 2 处手写 DFS + 1 处 SQL CTE | `petgraph` | **1**（vendor 需增） | 2 | 13 条 | 无（内部函数） |
| 2.3 | 重试退避 | `wsw-runtime/src/fuzz/backoff.rs` 209 行 | `backon` | **1**（vendor 需增） | 1 | 5 条 | 无（`BackoffGate` 是 pub struct，需保签名） |
| 2.4 | 错误类型样板 | 66 个文件 / 147 处手写 impl | `thiserror`（**已在 vendor**） | **0**（传递依赖提升为直接） | 66 | 全仓 error 相关 | 无（`Display` 文案逐字保留） |

**依赖净增：2 个 crate（`petgraph` / `backon`）。** 另 2 项零新增。

---

## 1. `serde_yaml_ng` 替换手写 front-matter（F2-L2-yaml-frontmatter）

### 1.1 现状

`crates/rtis-kit/src/skill.rs:15-63`（48 行）：

```rust
pub fn parse_front_matter(text: &str) -> (Map<String, Value>, String) {
    let mut meta = Map::new();
    let mut body = text.to_string();
    if text.starts_with("---") {
        let lines: Vec<&str> = text.split('\n').collect();
        let mut end = None;
        for (i, line) in lines.iter().enumerate().skip(1) {
            if line.trim() == "---" { end = Some(i); break; }
        }
        if let Some(end) = end {
            for line in &lines[1..end] {
                let first = line.chars().next();
                if matches!(first, Some(' ') | Some('\t') | None) || !line.contains(':') {
                    continue;
                }
                let (k, v) = line.split_once(':').unwrap_or((line, ""));
                // ... 剥成对引号
            }
        }
    }
}
```

### 1.2 为什么是「重复实现」而不是「必要自研」

**同一个 crate 已经依赖 `serde_yaml_ng`**：

```
$ grep -n "serde_yaml" crates/rtis-kit/Cargo.toml
18:serde_yaml_ng = { workspace = true }
$ grep -rn "serde_yaml_ng::" --include=*.rs crates/rtis-kit/src/
crates/rtis-kit/src/task.rs:294:        .and_then(|t| serde_yaml_ng::from_str::<Value>(&t).ok())
crates/rtis-kit/src/task.rs:1900:            if let Ok(Value::Object(m)) = serde_yaml_ng::from_str::<Value>(&rest[..end]) {
```

`task.rs` 两处已经在用它解析 YAML。所以这不是「引入新依赖」，而是「同 crate 内两种解析路径并存」。

### 1.3 手写解析器的实际盲区（可验证）

| 输入形态 | 手写实现的结果 | 正确结果 |
|---|---|---|
| `description: "SSRF 探测: 内网"` | `split_once(':')` → 值 = `"SSRF 探测: 内网"`（剥引号后 `SSRF 探测: 内网`）——**恰好正确**，因为值里没有换行 | 同 |
| `description: SSRF: 内网探测`（无引号） | 值 = `SSRF: 内网探测`——**恰好正确** | YAML 规范里这**是语法错误**（未转义的 `:` 后跟空格），但本仓口径容忍 |
| `tags:\n  - a\n  - b`（块序列） | 整段被跳过（缩进行），`tags` 键丢失 | `["a","b"]` |
| `desc: \|` + 多行块标量 | `desc` 值 = `\|`，后续行被跳过 | 多行字符串 |
| `key: "含 \\" 转义"` | 剥首尾引号，`\\"` 原样留下 | 正确反转义 |
| `enabled: "False"` | 值 = `False`（字符串），`enabled_of()` 里 `.to_lowercase() == "false"` 判假 | 同（语义在 `enabled_of` 不在解析器） |

**结论**：手写实现对**当前 125 个 skill 文件的实际形态**（单行 `key: value`，无块结构）是够用的。它的风险是**未来加字段时静默丢键**，不是现在就算错。

### 1.4 替换范围

| 项 | 值 |
|---|---|
| 改动文件 | `crates/rtis-kit/src/skill.rs`（仅 `parse_front_matter` 函数体，`:15-63`） |
| 新增依赖 | **0**（`serde_yaml_ng` 已在 `crates/rtis-kit/Cargo.toml:18`，`Cargo.lock` 有 `0.10.0`，`vendor/serde_yaml_ng/` 已在） |
| 函数签名 | **不变**：`pub fn parse_front_matter(text: &str) -> (Map<String, Value>, String)` |
| 调用点 | 5 处，全部在 `skill.rs` 内（`:98`、`:177`、`:203`、`:213`、`:222`、`:230`），无需改 |
| 必须保持绿的测试 | 6 条（`grep -c "#\[test\]" crates/rtis-kit/src/skill.rs` = 6）：`parses_front_matter_and_body` / `skips_indented_and_colonless_lines` / `no_front_matter_keeps_whole_text` / `unterminated_front_matter_is_kept_as_body` / `enabled_defaults_true_and_false_is_honored` + 1 |

### 1.5 风险（必须写进实施卡）

**`skips_indented_and_colonless_lines` 这条测试会被打破**。它的断言是：

```rust
let text = "---\nname: x\n  nested: y\nnovalue\nrole: recon\n---\nbody";
let (meta, body) = parse_front_matter(text);
assert_eq!(meta.len(), 2);
assert!(!meta.contains_key("nested"));
```

`novalue`（无冒号的行）在 YAML 里是**语法错误**，`serde_yaml_ng::from_str` 会整体返回 `Err`。手写实现的做法是「跳过坏行继续解析好行」，即**容错**。

两种处理：

- **A（保守）**：先 `serde_yaml_ng::from_str`，`Err` 时回退到现有手写实现。测试全绿，且块结构支持生效。代价是两套解析器继续并存（只是顺序换了）。
- **B（彻底）**：改成严格解析，`Err` 时返回空 meta + 原文本作为 body。需要**改这条测试的输入**（把 `novalue` 去掉），并接受「一个坏 skill 文件从『部分可用』变成『整体不可用』」。

**本卡建议 A**，理由是：`skill.rs:1-4` 头注写明「只读：目录不存在时返回空列表，**不报错**」——容错是这个模块的既定口径。选 B 会改变对外行为。A 的收益是块序列/块标量/转义自动正确，且**不删任何测试**。

---

## 2. `petgraph` 替换手写 DFS（F2-L1-graph-algo）

### 2.1 现状：三处，但只有两处可换

| # | 位置 | 算法 | 数据结构 | 可换？ |
|---|---|---|---|---|
| 1 | `crates/plugin-runtime/src/deps.rs:347 fn dfs`（`:343` 调用） | 找环路径 | `BTreeMap<String, Vec<String>>`（从 `manifest_json` 的 `dependencies` + `capabilities[].requires` 现搭） | **可** |
| 2 | `crates/workflow-engine/src/validate.rs:279 fn dfs`（`:314` 调用） | 三色标记找环 | `BTreeMap<&str, Vec<&str>>` + 局部 `enum Color { White, Gray, Black }` | **可** |
| 3 | `crates/workflow-engine/src/collab.rs:394 check_dependency_chain` | 递归 CTE 深度帽判环 | SQL：`WITH RECURSIVE chain(claim_id, dep, depth)`，`WHERE chain.depth < 64`，`max_depth >= 64` → `CycleDetected` | **不可**（在 DB 内执行，不读进内存） |

第 3 处**不在替换范围**：它是 SQL 递归 CTE，把图拉进内存再用 `petgraph` 判环会改变语义（`task_claim` 表可能很大，且并发写入下内存快照与 DB 不一致）。本卡明确排除。

### 2.2 替换范围

| 项 | 值 |
|---|---|
| 改动文件 | `crates/plugin-runtime/src/deps.rs`（`fn dfs` + 调用点，约 `:340-380`）；`crates/workflow-engine/src/validate.rs`（`fn dfs` + `enum Color` + 调用点，约 `:270-330`） |
| 新增依赖 | `petgraph`（`Cargo.lock` 无、`vendor/` 无 → **需 vendor 增量**） |
| 候选 API | `petgraph::algo::is_cyclic_directed` / `petgraph::algo::toposort`（返回 `Err(Cycle)`）/ `petgraph::visit::Dfs` |
| 必须保持绿的测试 | `deps.rs` 2 条（`requires_entry_format_documented`、`self_dependency_is_cycle`）；`validate.rs` 11 条（含 `cycle_detection_reports_closed_path_with_cycle_word:427`、`self_loop_is_reported_as_cycle:459`） |

### 2.3 关键约束：环路径要**具体**，不能只判「有环」

`validate.rs:427` 的测试名是 `cycle_detection_reports_closed_path_with_cycle_word`——它断言返回的是**闭合路径**且含 `cycle` 字样。`is_cyclic_directed` 只回 `bool`，不够；必须用 `toposort` 的 `Err(Cycle(node))` 再自己回溯，或直接用 `petgraph::algo::tarjan_scc` 找强连通分量。

**这意味着替换不是「一行换一行」**：现有 `dfs` 里累积 `path` 的逻辑（`&mut path`）得用 petgraph 的 `Dfs` 事件回调重写。工作量估计 60–100 行改动 + 2 处测试适配。

### 2.4 诚实评估：这一项的收益可能为负

| 维度 | 手写 | petgraph |
|---|---|---|
| 代码量 | `deps.rs` dfs ~35 行 + `validate.rs` dfs ~45 行 | 重写后估计相近（要接 `Dfs` 事件 + 重建 path） |
| 正确性风险 | 已由 13 条测试锁定 | 引入新依赖 + 重写 = 新风险 |
| 依赖成本 | 0 | vendor 增量（`petgraph` + 其 `fixedbitset`/`indexmap` 传递依赖） |
| 语义贴合 | 完全贴合（要环路径就给环路径） | 要额外代码把 `toposort`/`tarjan_scc` 的输出转成「闭合路径」 |

**本卡把这一项标 `建议替换`，但结论是「交 F4 打分，倾向保留」。** 理由：三处实现里一处不可换（SQL CTE），另两处的算法细节（环路径、深度帽）与 petgraph 的输出形态不直接对应。真正的收益是「统一图算法入口」，而这个收益可以通过**只写一份自研 `find_cycle` 工具函数**（放 `crates/domain` 或新 `crates/graph-util`）拿到，不必引外部依赖。

如果 F4 判「引 petgraph」，则 §2.2 的范围成立；如果 F4 判「不引」，替代方案是**把 `validate.rs` 的 dfs 抽成公共函数供 `deps.rs` 复用**，消除重复但零新增依赖。两条路都能解决「三处各自实现」的问题。

### 2.5 与 F3 裁决的差异（保留分歧，交 F4）

F3（`REQ-2026-002-03`，worktree `.agents/worktrees/REQ-2026-002-03-3ee1eaf6`）在 `docs/architecture-3.0/f3-benchmark/06-ecosystem-candidates.md` 对 `petgraph` 判「**依赖**」：

> `| F3-DEP-03 | petgraph | 0.8.3 | MIT OR Apache-2.0 | 2025-09-30 | 680,857,497 | **依赖** | 图算法（拓扑序/环检测），替换 crates/workflow-engine/src/collab.rs:393-417 的递归 CTE + 深度帽 64 |`

本卡**不同意这条落点**，实测依据：

```bash
$ sed -n '394p' crates/workflow-engine/src/collab.rs
    fn check_dependency_chain(c: &rusqlite::Connection, dep: &str) -> Result<(), CollabError> {
```

该函数收 `&rusqlite::Connection`，函数体是一条 `WITH RECURSIVE chain(claim_id, dep, depth) AS (... WHERE chain.depth < 64) SELECT COALESCE(MAX(depth), 0) FROM chain`，判据 `if max_depth >= 64 { Err(CollabError::CycleDetected(...)) }`。**全程没有 Rust 侧图结构**：节点与边只存在于 SQLite 的 `task_claim` 表里，判环发生在 DB 执行器内。`petgraph` 要在内存图结构上跑，替换它意味着先把整张 `task_claim` 拉进内存重建图——那是架构改动（并且引入并发写入下内存快照与 DB 不一致的新问题），不是「换个库」。

**分歧结论**：`petgraph` 的可换范围就是本卡 §2.1 表里的第 1、2 处（`deps.rs:347`、`validate.rs:279`），第 3 处（`collab.rs:394`）不可换。F3 把不可换的那一处当成替换目标，据此判「依赖」，技术前提不成立。至于第 1、2 处该不该换，本卡维持「倾向保留 / 抽公共自研函数」，理由见 §2.4；F4 若判引 `petgraph`，本卡接受，但范围仍是两处。

---

## 3. `backon` 替换 `BackoffGate`（F2-L2-retry-backoff）

### 3.1 现状：209 行，5 条测试

`crates/wsw-runtime/src/fuzz/backoff.rs`：

```
:26  pub struct BackoffGate
:39    pub fn new(base_delay_ms: u64, max_delay_ms: u64) -> Self
:49    pub fn is_disabled(&self) -> bool
:54    pub fn delay_for(&self, streak: u32, retry_after: Option<Duration>) -> Duration
:74    pub fn on_limited(&self, retry_after: Option<Duration>) -> Duration
:97    pub fn streak(&self) -> u32
:102   pub fn on_success(&self)
:107   pub fn remaining(&self) -> Duration
:122   pub async fn wait_ready(&self, cancel: &tokio::sync::watch::Receiver<bool>) -> bool
```

核心是 `delay_for`（`:54-71`），四个语义：

1. `max_delay_ms == 0` → 关闭态，立即返回 `Duration::ZERO`；
2. `retry_after` 有值 → 听靶机的，但 `d.min(cap)`（防荒谬值拖死 job）；
3. 无 `retry_after` → `base * 2^(streak-1)`，`shift = streak.saturating_sub(1).min(16)` 封顶防溢出；
4. `on_limited` 的 `not_before` 合并语义：「只推后不提前」（`Some(existing) if existing > candidate => existing`）。

### 3.2 替换范围

| 项 | 值 |
|---|---|
| 改动文件 | `crates/wsw-runtime/src/fuzz/backoff.rs`（整文件重写，209 行 → 估计 120 行） |
| 新增依赖 | `backon`（`Cargo.lock` 无、`vendor/` 无 → **需 vendor 增量**） |
| 必须保持绿的测试 | 5 条：`disabled_gate_never_waits:142` / `exponential_growth_then_cap:150` / `retry_after_overrides_and_is_capped:162` / `streak_resets_on_success:177` / `remaining_only_moves_forward:200` |

### 3.3 关键约束：语义 4 是 `backon` 覆盖不到的

`backon` 提供 `ExponentialBuilder`（指数 + cap + jitter）和 `Retryable`，但：

- **「只推后不提前」的合并**：`backon` 的 builder 是无状态的策略对象，没有「当前 `not_before` 时间戳」这个概念。这一条必须自己维护 `Mutex<Option<Instant>>`。
- **`remaining()` 查询**：`backon` 没有「现在还要等多久」的同步查询接口。
- **`wait_ready(cancel)`**：`backon` 的 `sleep` 不支持 `tokio::sync::watch` 取消。现有实现是 25ms 切片轮询（`:110` 注释「与暂停循环同粒度——取消响应延迟可预期」）。

**因此替换后的形态是**：`delay_for` 的纯计算部分交给 `backon::ExponentialBuilder`，`not_before` 状态机 + `remaining()` + `wait_ready()` 保留自研。这样净减的代码量约 20–30 行（`delay_for` 的 18 行 match），换来的是一份 vendor 增量。

### 3.4 诚实评估：收益最小的一项

净减 20–30 行 vs 新增 1 个 vendor 依赖 + 3 个必须保留的自研接口。**本卡标 `建议替换` 是因为 `delay_for` 确实是通用退避算法（重复造轮子成立），但倾向「F4 打分后大概率不实施」。**

如果 F4 判不实施，可做的零成本改进：把 `delay_for` 的 `shift` 封顶注释从「防溢出」补成「16 意味着 streak ≥ 17 时延迟恒等于 base × 65536，配合 `max_delay_ms` 实际上永远被 cap 截断」——即说明这个封顶在当前配置下是**不可达的防御**，避免后人误以为需要调它。

### 3.5 与 F3 裁决的差异（保留分歧，交 F4）

F3 在 `06-ecosystem-candidates.md` 对 `backon` 判「**依赖**」：

> `| F3-DEP-07 | backon | 1.7.0 | Apache-2.0 | 2026-12-02 | 137,129,123 | **依赖** | 通用退避，替换 crates/wsw-runtime/src/fuzz/backoff.rs:150 的 fuzz 专用实现 |`

本卡对「通用退避该用成熟库」这一**方向**没有异议（§3.3 已承认 `delay_for` 是重复造轮子），但 F3 给出的落点实测失准：

```bash
$ wc -l crates/wsw-runtime/src/fuzz/backoff.rs
209 crates/wsw-runtime/src/fuzz/backoff.rs
$ grep -n "mod tests" crates/wsw-runtime/src/fuzz/backoff.rs
138:mod tests {
$ sed -n '150p' crates/wsw-runtime/src/fuzz/backoff.rs
        assert_eq!(g.delay_for(4, None), Duration::from_millis(500));
```

`:150` 落在 `mod tests` 内的 `exponential_growth_then_cap` 测试体里，是**测试断言**不是实现。真正实现在 `:54 delay_for`、`:75 on_limited`、`:107 remaining`、`:122 wait_ready`。

**分歧结论**：方向一致（都认为 `delay_for` 可换），但 F3 的「替换 backoff.rs:150」若照字面执行会改到测试。实际可换范围只有 `delay_for` 的纯计算部分（约 18 行 match），`not_before` 合并 / `remaining()` / `wait_ready(cancel)` 三个接口 `backon` 不提供，必须自研保留（§3.3）。本卡维持「倾向不实施」：净减 20–30 行换一份 vendor 增量，且 4 条单测正在锁这些行为，替换的性价比不成立。F4 若判引 `backon`，范围以此为准。

---

## 4. `thiserror` 替换手写 impl（F2-L0-error-boilerplate）

### 4.1 现状：66 个文件，147 处手写 impl

```
$ grep -rn "impl std::fmt::Display for\|impl fmt::Display for" --include=*.rs crates/ | grep -v /tests/ | wc -l
109
$ grep -rn "impl std::error::Error for\|impl error::Error for" --include=*.rs crates/ | grep -v /tests/ | wc -l
38
$ grep -rln "impl std::fmt::Display for\|impl fmt::Display for" --include=*.rs crates/ | grep -v /tests/ | wc -l
66
$ grep -rn "thiserror" Cargo.toml crates/*/Cargo.toml
（空——workspace 内零直接声明）
```

典型形态（`crates/search-engine/src/error.rs:19-27`）：

```rust
impl fmt::Display for SearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SearchError::Db(e) => write!(f, "search-engine db error: {e}"),
            SearchError::InvalidQuery(reason) => write!(f, "invalid search query: {reason}"),
            SearchError::IndexNotReady(reason) => write!(f, "search index not ready: {reason}"),
        }
    }
}
impl std::error::Error for SearchError {}
```

### 4.2 依赖成本：**0**

`thiserror` 已在 `Cargo.lock` 且已在 `vendor/`：

```
$ grep -n -A2 'name = "thiserror"' Cargo.lock
3906:name = "thiserror"      version = "1.0.69"
3915:name = "thiserror"      version = "2.0.21"
$ ls -d vendor/thiserror*
vendor/thiserror  vendor/thiserror-1.0.69  vendor/thiserror-impl  vendor/thiserror-impl-1.0.69
$ grep -m1 "^version" vendor/thiserror/Cargo.toml
version = "2.0.21"
```

由 `vendor/async-openai/Cargo.toml:445`、`vendor/chromiumoxide/Cargo.toml:177`、`vendor/asn1-rs/Cargo.toml:185` 传递引入。**提升为直接依赖 = 零 vendor 增量、零联网**，只需在 `Cargo.toml` 加一行 `thiserror = "2"`（vendor 有 2.0.21）。

### 4.3 替换范围

| 项 | 值 |
|---|---|
| 改动文件 | 66 个（`grep -rln` 结果），每个文件的 `enum XxxError` 定义 + 删除 `impl Display` + 删除 `impl Error` |
| 新增依赖 | **0**（传递 → 直接） |
| 形态 | `#[derive(Debug, thiserror::Error)]` + 每个变体 `#[error("...")]` |
| `Display` 文案 | **逐字保留**。上例 → `#[error("search-engine db error: {0}")] Db(#[from] DbError)` 等 |
| 必须保持绿的测试 | 全仓 error 相关测试；特别注意 `crates/error-codes/src/lib.rs` 的 `scripts/generate_error_catalog.py --check`——它从**源码里的 `pub enum *Error`** 抽码表，derive 后枚举形状不变，但 `#[error]` 属性会进入 AST，脚本需确认能跳过属性 |

### 4.4 必须登记的既有裁决冲突

`crates/error-codes/src/lib.rs:5-7` 有一段既有裁决原文：

> 本 crate 提供三样东西，**不改任何既有 crate 的错误类型**（那些改动面太大且要一个个改 `thiserror` 的 Display，收益不成比例）

**这不构成禁止**，但必须分清两件事：

| | 那条裁决反对的事 | 本项要做的事 |
|---|---|---|
| 目的 | 为了**统一错误码**而改所有错误类型 | 为了**消除样板**而改所有错误类型 |
| 改什么 | 改 `Display` 文案使其带码 | **不动** `Display` 文案，只换生成方式 |
| 是否改 `pub trait` | — | **不改**（`Display`/`Error` 是 std trait，签名固定） |

也就是说：本项与那条裁决**不冲突**，但那条裁决的存在证明「改 66 个错误类型」这件事被评估过、且被判「收益不成比例」。

**因此本项必须过 F4 打分，且打分的核心问题是**：147 处手写 impl → 66 个文件加 derive，净减多少行？粗算：每个 `Display` impl 平均 8 行（match + 3-5 个分支），109 个 = ~870 行；加 38 个 `impl Error {}` = 38 行。合计约 900 行删除，66 个文件加 `#[error]` 属性约 300 行。**净减约 600 行**。这是四项里**收益最大**的一项。

### 4.5 迁移顺序建议（如果 F4 通过）

按依赖方向从底向上，避免一次改 66 个文件导致大面积编译失败：

1. `crates/domain`、`crates/error-codes`（无上游依赖）
2. `crates/database`、`crates/audit-engine`
3. `crates/tool-registry`、`crates/tool-engine`
4. 其余按 `cargo tree` 拓扑序

每步跑 `cargo test -p <crate>` + `python3 scripts/generate_error_catalog.py --check`。

---

## 5. 四项之外：本卡明确**不**建议替换的三项

写在这里防止 F4 误扩范围：

| 能力项 | 为什么看起来像重复造轮子 | 为什么不换 |
|---|---|---|
| `F2-L0-sqlite-migrate`（`crates/database/src/migrate.rs`） | refinery 是成熟迁移库，PG 侧已在用 | `backup.rs:56` 与 `admin_cli.rs:126` 按 `PRAGMA user_version` 对账；换 refinery 会引入它自己的 history 表，restore 校验链断掉 |
| `F2-L3-ooxml-container`（`crates/report-engine/src/ooxml.rs`） | 手写 ZIP 字节 | `docx-rs 0.4.22` 因 `zip ^8.6.0` 被 6 条 RUSTSEC 判停批（`Cargo.toml:126-135` 原文）；stored（无压缩）零 flate2 依赖 |
| `F2-L1-doc-sniff`（`crates/document-router/src/sniff.rs`） | `infer` 是成熟类型嗅探库 | `sniff.rs:27-28` 的反例钉值——真实 xlsx 首条目是 `docProps/app.xml`，只看首条目会误判；测试 `:333-334` 锁这条 |

## 6. 汇总：给 F4 的输入

| 项 | 净减行数（估） | 依赖成本 | 风险 | 建议 |
|---|---|---|---|---|
| 2.4 `thiserror` | **~600** | 0 | 66 文件改动，`--check` 脚本需验证 | **优先打分** |
| 2.1 `serde_yaml_ng` | ~30（48 → ~18） | 0 | 打破 1 条测试（建议走「先 yaml 后回退」方案 A） | 次优先 |
| 2.2 `petgraph` | ~0（要重写环路径） | vendor 增 | 13 条测试需适配；一处不可换（SQL CTE） | 倾向保留，或改「抽公共自研函数」 |
| 2.3 `backon` | ~25 | vendor 增 | 3 个接口必须自研保留 | 倾向不实施 |
