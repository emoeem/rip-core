# F5 门禁影响与新增探针

回答验收条件 a2：**每条验收判据可被现有或新增探针验证，写清用哪条命令 / 哪条判据验。**

---

## 一、现有门禁盘点

`scripts/verify_gates.py` 的 `--gate` 参数 `choices=[1,2,3,4,5,6]`，默认跑 1-4+6，5 需显式指定。

| 门禁 | 脚本 | 判定内容 | 退出码语义 |
|---|---|---|---|
| 1 | `scripts/arch_dep_check.py` | 架构依赖方向（crate 间边方向） | 0 通过 |
| 2 | `scripts/naming_check.py` | 命名规范 | 0 通过 |
| 3 | `scripts/generate_error_catalog.py --check` | 错误目录与代码一致 | 0 通过 |
| 4 | 构建 | `cargo build` 通过 | 0 通过 |
| 5 | （需显式） | — | — |
| 6 | 测试 | `cargo test` 通过 | 0 通过 |

**结论**：六道门禁全部面向「能不能编 / 边方向 / 命名 / 测试绿」。没有任何一道门禁校验
配置一致性、元数据对账、二进制身份、探针自身有效性。这是 F1 §3.2 判「8/9 零门禁覆盖」的机制原因。

---

## 二、25 条判据的门禁归属

`现有` = 用现有门禁或现有探针即可验；`新增` = 需交付新探针；`人工` = 只能人工核对（本清单尽量不用）。

| 条目 | 判据载体 | 归属 | 说明 |
|---|---|---|---|
| BL-01 | `f5_backlog_check.py --probe` | **新增** | 代码行静态计数（`//` 之后不计）：`rp-mcp.rs` 的 `writable_file` + `crates/mcp-server/tests/**/*.rs` 的生产库路径引用。基线 9 个文本行 = 6 代码行 + 3 注释行 → 目标代码行 0。现有门禁无法表达 |
| BL-02 | `cargo build --workspace --locked --offline` + `git status --porcelain Cargo.lock` | 现有 | 纯命令，无需新探针 |
| BL-03 | `scripts/manifest_pin_check.py` | **新增** | 二进制身份比对，现有门禁无此项 |
| BL-04 | `scripts/registry_reconcile_check.py` | **新增** | 差集判据，现有门禁无此项 |
| BL-05 | `cargo fmt -p <crate> -- --check` + `verify_gates` 第 7 道 | 现有 + **新增门禁位** | fmt 本身是现成命令，缺的是门禁挂载位 |
| BL-06 | `grep` + `cargo test -p registry-plane --test audit_query` | 现有 | 纯命令 |
| BL-07 | `grep -c 'fn sha256_hex'` + `cargo test --workspace` | 现有 | 纯命令 |
| BL-08 | `cargo clippy -- -D clippy::unwrap_used` | 现有 | clippy 是现成工具 |
| BL-09 | `f1_acceptance_probe.py` / `f3_acceptance_probe.py` 挂门禁 | 现有探针 + **新增门禁位** | 探针已在，缺的是挂载 |
| BL-10 | `cargo test -p rtis-kit` | 现有 | 6 条既有测试 + 3 条新盲区测试 |
| BL-11 | `cargo test -p workflow-engine -p plugin-runtime` + `cargo deny check` | 现有 | 现成命令 |
| BL-12 | `cargo test -p wsw-runtime backoff` | 现有 | 5 条既有测试 |
| BL-13 | `generate_error_catalog.py --check` | 现有（门禁 3） | 已在门禁里 |
| BL-14 | `grep -rn -E '^\s*pub trait ' crates/ \| wc -l` → 42 | 现有 | 纯命令 |
| BL-15 | `grep -rn 'INSERT INTO skill' crates/` | 现有 | 纯命令（二选一判据） |
| BL-16 | `grep -rn 'McpGateway\|mcp_gateway' crates/` | 现有 | 纯命令（二选一判据） |
| BL-17 | `grep -rn 'impl Evaluation for' crates/` | 现有 | 纯命令 |
| BL-18 | `grep -n '未入 migrations' migrations/035_registry_entry.sql` | 现有 | 纯命令 |
| BL-19 | `git diff -U0 -- connector/mod.rs \| grep -E '^[-+].*fn '` | 现有 | 纯命令（签名零变更） |
| BL-20 | `git diff -- crates/registry-plane/src/authz.rs` → 空 | 现有 | 纯命令 |
| BL-21 | 契约锁哈希检查 | **新增** | 已实现在 `f5_backlog_check.py --probe` 的 `probe_bl21()`；现红（锁文件尚不存在） |
| BL-22 | `grep` + `cargo build --offline` + `cargo deny check` | 现有 | 现成命令 |
| BL-23 | `grep` + `cargo build --offline` + `cargo test -p document-router` | 现有 | 现成命令 |
| BL-24 | `grep` + `cargo build --offline` + `cargo test -p tool-engine` | 现有 | 现成命令 |
| BL-25 | 锚文件条目数 = 16 + 两列非空 | **新增** | 已实现在 `f5_backlog_check.py --probe` 的 `probe_bl25()`；现红（锚文件尚不存在） |

**统计**：现有可验 18 条（72%，含 BL-13 的「现有（门禁 3）」）、需新增探针 5 条（BL-01/03/04/21/25，20%）、需新增门禁挂载位 2 条（BL-05/09，8%）、纯人工 0 条。18+5+2=25。

**归属列取值口径（机器判据 a2 的实际语义）**：归一化（剥 markdown 强调与反引号、去括注、去空白）后必须**精确等于**下列四值之一：`现有` / `新增` / `现有+新增门禁位` / `现有探针+新增门禁位`。写成「现有但完全不可验」这类自由文本会被判红 —— 判据判的是归属取值本身，不是它读起来像不像「现有」。

---

## 三、需要新增的三件东西

### 3.1 `scripts/manifest_pin_check.py`（BL-03）

**做什么**：扫描 `manifests/tools/*.json`，按 `pin_kind` 分层校验。

```
自研工具（pin_kind=sha256，缺省）：重算二进制 sha256 与 manifest 比对，不符 → 硬失败
系统工具（pin_kind=version）：比包名 + 版本 + 路径，不符 → 告警（不失败）
无二进制（NOBIN）：跳过，计数
```

**为什么不能复用现有**：`crates/tool-registry/src/validate.rs` 只校验 `binary_sha256` 是 64 位小写 hex，
不比对实际文件。这是「格式对但内容错」的典型 —— 正是 D-2 的成因。

**输出**：末行 `DRIFT <n> / OK <n> / NOBIN <n>`，退出码 0（全绿）/ 1（自研漂移）。

### 3.2 `scripts/registry_reconcile_check.py`（BL-04）

**做什么**：取 manifest id 集合（`manifests/tools/*.json` 的 `id` 字段 + yaml-only 项）与 `tool` 表 id 集合，双向差集必须为空。

```
未登记 = manifest ids - tool ids   → 必须 0
孤儿   = tool ids - manifest ids   → 必须 0
```

**为什么不能复用现有**：`crates/registry-plane/src/reconcile.rs` 的 `scan_manifests` 只做「按 id 匹配」，
不产出差集判据；差集只在运行时报告里出现，不进 CI。

**输出**：`UNREGISTERED <n> / ORPHAN <n>`，退出码 0 / 1。

### 3.3 `verify/f5_backlog_check.py`（本卡交付，判 BL-01/21/25）

**做什么**：三条运行时判据，`--probe` 一次全跑（`--item BL-NN` 只做单条登记完整性，不跑运行时探针）。

- `BL-01`：生产库写路径清零。判据口径是**代码行**：`crates/mcp-server/src/bin/rp-mcp.rs` 里 `writable_file` 的代码行 = 0，`crates/mcp-server/tests/**/*.rs`（`rglob`，含 `common/` 等子目录）里 `migrations/platform.db` 的代码行 = 0。**这条判据在 BL-01 未实施前必然红**（基线实测残留 6 个代码行：`rp-mcp.rs:67`、`run_tool_e2e.rs:88/416/418`、`subtask_dispatch.rs:150/152`）—— 这是它存在的意义（现红）。两处口径都改过：① 只算代码行，`//` 之后的注释不计（旧的逐行 `in` 判断会把 3 处解释性注释也算成残留，实施者必须删掉「为什么不用 `writable_file`」的说明才可能转绿，判据在教人制造它要防的缺陷）；② 用 `rglob` 而非 `glob("*.rs")`（旧的只扫顶层，往 `tests/common/mod.rs` 塞一行不报）。不用「起服务前后比对库 sha256」：那会让门禁自己写生产库。
- `BL-21`：契约锁哈希。重算 `schemas/connector-hub/connector-contract-v1.json` 的哈希与锁文件比对。
- `BL-25`：锚文件条目数 = 16，且每条按列序 `对象 | 结论 | 理由 | 上游出处` 的第 3、4 列 strip 后非空。**两列非空这句以前是空头承诺** —— 旧实现只判 `len(rows) == 16`，16 行齐备但两列全空与两列填满对判据完全一样（负控 E 实测：旧实现 PASS，新实现 FAIL 并点名全部 16 条）。

**负控**：两套，分别覆盖登记侧与运行时侧。

- `--selftest` 跑四条故意写坏的输入（登记侧），必须全红。第 4 条专盯归属判据的辨别力：把某条归属改成「现有但完全不可验」，宽松子串判据会放行、精确白名单必须红（评审变异 M1 抓到的真实假绿）。
- `--probe-selftest` 跑运行时判据的 **8 条负控 + 5 条正控**（临时目录树构造，不留产物）：正控 A（BL-01 代码清零、仅留解释性注释 → 必须绿）、负控 B（`tests/common/mod.rs` 塞残留 → 红且点名子目录）、负控 C（顶层塞残留 → 红）、正控 D（行内注释提到路径 → 绿）、负控 E（BL-25 两列全空 → 红）、正控 F（两列填满 → 绿）、负控 G（15 行 → 红）、负控 H（仅一行缺一列 → 红）、负控 I（`sqlite://./migrations/platform.db` 写在字符串字面量里 → 红）、正控 J（生命周期 `'a` 不误吞后续注释 → 绿）、正控 K（单行 `/* … */` 块注释里的路径 → 绿）、正控 L（跨行且嵌套的块注释里的路径 → 绿）、负控 M（块注释之后的同行真代码 → 红）。**正控是必需的**：只验「能红」的负控无法区分「判据太严以致实施完仍红」与「判据正确」，BL-01 旧实现正是前者。**负控 I 与正控 K/L/M 同样必需**：它们钉住注释识别的两个方向 —— 切多了（字面量里的 `//` 当注释）漏判，切少了（块注释里的关键字算代码）假红。只钉一个方向，另一个方向就会以镜像形态复发。

---

### 3.4 `verify/f5_qa_probe.py`（评审侧交付，非作者独立复验）

作者检查器与被判物出自同一人之手，它绿只证明清单符合作者自己的读法。本探针按三条验收条件的原句重新解析同一批 Markdown，**不 import 作者检查器、不复用任何代码**：23 条判据（a1×8 / a2×5 / a3×10），外加 4 条变异负控。两边同时绿才算过。

- `python3 docs/architecture-3.0/f5-optimization-backlog/verify/f5_qa_probe.py` → `23/23 passed`
- `python3 docs/architecture-3.0/f5-optimization-backlog/verify/f5_qa_probe.py --selftest` → `4/4 passed`

**归属判据两边一致**：归一化（剥强调与反引号、去括注、去空白）后精确等于四个合法值之一。变异「现有但完全不可验」在两个探针上都变红（作者 `--all` 23/24、本探针 22/23）。


## 四、门禁挂载位扩展

`verify_gates.py` 当前 `choices=[1,2,3,4,5,6]`。本清单要求扩到 8：

| 门禁 | 内容 | 来自 |
|---|---|---|
| 7 | 逐包 `cargo fmt -p <crate> -- --check` | BL-05 |
| 8 | `f1_acceptance_probe.py` + `f3_acceptance_probe.py` | BL-09 |

`manifest_pin_check.py` 与 `registry_reconcile_check.py` 建议各占一道（9、10），或并入门禁 4 的「构建前检查」段。
具体编号在实施卡里定 —— 本清单只要求「有挂载位」，不预设编号，避免与并行改动冲突。

---

## 五、判据红绿现状（本卡实测）

在写本清单的工作树（HEAD `574d024a`）上实测：

| 命令 | 现状 | 含义 |
|---|---|---|
| `cargo build --workspace --locked --offline` | **红**（`M Cargo.lock` 未提交） | BL-02 现红 |
| `python3 scripts/manifest_pin_check.py` | 脚本不存在 | BL-03 待建 |
| `python3 scripts/registry_reconcile_check.py` | 脚本不存在 | BL-04 待建 |
| 工作树内 `cargo fmt --all -- --check` | **红**（workspace 判定失败） | BL-05 现红 |
| `grep -rn -E '^\s*pub trait ' crates/ \| wc -l` | 42 | B2 边界守点，当前绿 |
| `grep -rn 'reqwest' crates/*/Cargo.toml` | 3 行全为注释 | B3 边界守点，当前绿 |
| `python3 scripts/verify_gates.py` | 6 道，无 fmt、无探针 | BL-05/BL-09 待扩 |

**红不是缺陷，是清单存在的证明**。凡标「现红」的条目，实施后该命令转绿即为验收通过。

---

## 六、与 F1 §3.2 的对照

F1 判「9 条缺陷 8 条零门禁覆盖（89%）」。本清单在门禁侧的动作：

| F1 缺陷 | 门禁侧处置 |
|---|---|
| D-0 | `f5_backlog_check.py --probe`（`writable_file` + tests 生产库引用的**代码行**，6→0；注释不计） |
| D-1 | CI 加 `--locked`（门禁 4 前置） |
| D-2 | `manifest_pin_check.py`（新门禁） |
| D-3 | `registry_reconcile_check.py`（新门禁） |
| D-4 | 门禁 7（逐包 fmt） |
| D-5 | `audit_query` 测试自身不再静默跳过（测试侧） |
| D-6 | `grep` 计数判据（可进门禁 2 命名类的「唯一实现」检查） |
| D-7 | clippy 开关（门禁 4 扩展） |
| D-8 | 门禁 8（两探针挂载 + 阈值实时化） |

**9 条缺陷全部有门禁侧处置**（F1 时是 1/9，实施后为 9/9）。
