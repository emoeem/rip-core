# F5 覆盖映射 · 上游结论 → 清单条目

两向映射：先按上游逐条给落点（证「无遗漏」），再按清单条目回指上游（证「无孤立」）。
行号是上游原文的快照，仅供定位；清单正文用符号名引用，因为行号会漂移。

---

## 一、F1 九条缺陷 → 清单

| 上游 | 级别 | 缺陷摘要 | 清单条目 | 落点判据 |
|---|---|---|---|---|
| D-0 | 阻断 | 生产库被可写打开并 reconcile 改写 | BL-01 | 一一对应 |
| D-1 | 阻断 | 提交的 `Cargo.lock` 与成员 `Cargo.toml` 不一致，CI 无 `--locked` | BL-02 | 一一对应 |
| D-2 | 严重 | 10 份 native manifest `binary_sha256` 漂移，无 repin 工具 | BL-03 | 一一对应 |
| D-3 | 严重 | manifest ↔ `tool` 表对账断裂（44 未登记 / 20 孤儿） | BL-04 | 一一对应 |
| D-4 | 严重 | `exclude` 主仓相对路径致工作树 fmt 假红，`verify_gates` 无 fmt | BL-05 | 一一对应 |
| D-5 | 一般 | `prod_db()` 硬编码绝对路径，缺库静默跳过 | BL-06 | 一一对应 |
| D-6 | 一般 | `sha256_hex` 9 处 / `try_wait` 12 处 / `is_semver` 两套 | BL-07 | 一一对应 |
| D-7 | 一般 | 生产面 `unwrap/expect` 237 处、`let _ =` 376 处 | BL-08 | 一一对应 |
| D-8 | 一般 | F1/F3 探针阈值硬编码、探针不在门禁 | BL-09 | 一一对应 |

**结论**：9 条缺陷 → 9 条清单条目，编号顺序一致（D-0..D-8 ↔ BL-01..BL-09）。无合并、无拆分。

### F1 §4.2 九条下一步动作 → 清单（交叉核对）

F1 §4.2 给出的修复动作与本清单的「改造动作」逐条比对，无遗漏：

| F1 §4.2 动作 | 清单条目 | 本清单增补 |
|---|---|---|
| `open_main_pool` 改只读 + reconcile 默认 dry-run + 写动作下沉 + 测试指 `temp_dir()` | BL-01 | 增加「启动一次服务后库 sha256 不变」的可执行判据 |
| 生成正确锁文件并提交 + CI 加 `--locked` | BL-02 | 增加「`git status --porcelain Cargo.lock` 为空」前置判据 |
| `rp-tool pin` + `scripts/manifest_pin_check.py` 挂 `verify_gates` | BL-03 | 明确「自研比 sha256 硬失败 / 系统工具比版本只告警」的分层，并加负控 |
| `scripts/registry_reconcile_check.py` + `dispatch`/`catalog` 补过滤 | BL-04 | 增补 `tool.kind` CHECK 约束与 17 条脏值清洗（F1 原文只提对账，未提约束） |
| `exclude` 修正 + `verify_gates` 加逐包 fmt | BL-05 | 明确「逐包 `-p` 而非 `--all`」的原因（避开 workspace 判定） |
| F1/F3 探针挂门禁 + 阈值实时计算 | BL-09 | 与 BL-05 共用门禁编号扩展（第 7、第 8 道） |
| `prod_db()` 去硬编码 + 缺库 panic 或建空库 | BL-06 | 增加「跳过要能在 CI 输出里看见」 |
| `sha256_hex` 收敛 + `try_wait` 抽 helper + `is_semver` 统一 | BL-07 | 增补 `curation.rs` 的 `&Path` 版本改名方案 |
| clippy 开 `unwrap_used`/`let_underscore_drop` + `handler.rs` mutex 改 match | BL-08 | 明确「先 warn 一个迭代再 deny」的两阶段 |

**F1 §4.2 的成本估算沿用**：BL-01 3h、BL-02 30min、BL-03 3h、BL-04 3h、BL-05 1h、BL-09 2h、BL-06 1h、BL-07 半天、BL-08 1 天。

---

## 二、F2 四项建议替换 → 清单

| 上游 | 目标符号 | 候选库 | 清单条目 | 与 F4 的关系 |
|---|---|---|---|---|
| `F2-L2-yaml-frontmatter` | `crates/rtis-kit/src/skill.rs:15 parse_front_matter`（48 行，原 `:15-63`） | `serde_yaml_ng` | BL-10 | 不在 F4 的 18 条候选里（vendor 已存在，属既有依赖面） |
| `F2-L1-graph-algo` | `crates/plugin-runtime/src/deps.rs:347 dfs`、`crates/workflow-engine/src/validate.rs:279 dfs` | `petgraph` | BL-11 | F4 判「依赖」（`F3-DEP-03`），须 exact 钉 `=0.8.3` |
| `F2-L2-retry-backoff` | `crates/wsw-runtime/src/fuzz/backoff.rs`（209 行，5 条测试） | `backon` | BL-12 | F4 判「依赖」（`F3-DEP-07`） |
| `F2-L0-error-boilerplate` | 各 crate `error.rs` | `thiserror` | BL-13 | 不在 F4 候选里（vendor 已存在） |

### 替换项的约束落地情况

| 约束（上游原文） | 本清单如何守住 |
|---|---|
| `parse_front_matter` 签名不变、6 条测试保持绿 | BL-10 验收判据 1 直接跑 `cargo test -p rtis-kit`；方案 A（先 yaml 后回退手写）保证行为只增不减 |
| 方案 A 优于方案 B（盲区回退 vs 严格报错） | BL-10 改造动作明写「方案 A 推荐、方案 B 不作为首选」 |
| `cycle_detection_reports_closed_path_with_cycle_word` 要求闭合路径 + 含 `cycle` | BL-11 改造动作明写「只换遍历骨架、保留闭合路径与文案」，判据 3 点名该测试 |
| `collab.rs:395 check_dependency_chain` 的 SQL 递归 CTE 不可换 | BL-11 改造动作明写「保留不动」 |
| `backon` 覆盖不到 `not_before` / `remaining()` / `wait_ready(cancel)` | BL-12 改造动作明写「三处语义自留」，并给出「只换曲线」的降级方案与 PR 如实说明要求 |
| `thiserror` 迁移须保 `Display` 文案逐字不变 | BL-13 改造动作标为「最大风险点」，判据 1 用 `generate_error_catalog.py --check` 卡文案漂移 |

### F2 五项「缺失」→ 清单

| 上游 | 缺失内容 | 清单条目 | 说明 |
|---|---|---|---|
| `F2-L1-chunking` | 文本分块 | BL-22 | F4 判 `text-splitter` 依赖 |
| `F2-L1-xlsx-read` | xlsx 直读 | BL-23 | F4 判 `calamine` 依赖 |
| `F2-L2-kind-connector` | connector 真实拉取 | BL-19 | 与 F3 风险项① 合并 |
| `F2-L2-cross-proc-lock` | 跨进程文件锁 | BL-24 | F4 判 `fs4` 依赖 |
| `F2-L2-html-rewrite` | HTML 重写 | BL-25 | F4 拒绝 `lol_html`（G1 闭包 MPL-2.0）→ 进「不再评估」锚 |

### F2 三项「建议参考设计」→ 清单

| 上游 | 可抄的形态 | 落点 |
|---|---|---|
| `F2-L1-hybrid-fusion` | 「召回通道成为可注册项」 | 不单列条目。属设计形态，无代码动作；若未来做，归入 BL-20 的检索面改造 |
| `F2-L2-kind-parser` | 「按扩展名分派 + 扩展名清单即节点清单」 | BL-18（文档漂移纠正，`owner_crate` 指向解析层） |
| `F2-L2-capability-catalog` | capability 叶子模块划分 | 不单列条目。`StaticCatalogProvider` 是当前唯一实现，形态借鉴无紧迫性；登记在 BL-25 锚的「观察项」 |

**说明**：三项「建议参考设计」上游原文均写明「这是本卡建议，不是既有结论」「不引一行代码」。因此不产出改造动作，只保留锚，避免制造无法验收的条目。

### F2 五条风险项 → 清单

| 上游 | 风险 | 清单条目 |
|---|---|---|
| §G1 `F2-L1-contracts` | 8 个 trait 零 impl | BL-14 |
| §G2 `F2-L2-kind-skill` | skill 表只有 SELECT | BL-15 |
| §G3 `F2-L2-kind-mcp-gateway` | MCP 网关无注册路径 | BL-16 |
| §G4 `F2-L2-kind-evaluator` | evaluator 两套形态并存 | BL-17 |
| §3.2/§3.3 文档漂移 | parser owner / migrations 头注 | BL-18 |

### F2 三项「明确不替换」→ 清单

`F2-L0-sqlite-migrate`、`F2-L3-ooxml-container`、`F2-L1-doc-sniff` → **BL-25 锚**（不产出改造动作）。

---

## 三、F3 三条风险项 → 清单

| 上游 | 风险 | 清单条目 |
|---|---|---|
| §风险项① | connector 增量拉取（`ConnectorTransport` 头注释「实际拉取在 F5」） | BL-19 |
| §风险项② | 检索面权限过滤 `IndexFilter`（`can_invoke` 不动） | BL-20 |
| §风险项③ | `connector-contract-v1.json` 版本号无哈希 | BL-21 |

**F3 的三条硬边界在清单里的守点**：
- B1 不整体接入四项目 → 清单无任何「引入 onyx/dify/ragflow/cognee 代码」条目。
- B2 不改 42 个 `pub trait` → BL-14 判据 1、BL-17 判据 2 都用 `grep -rn --include=*.rs -E '^\s*pub trait ' crates/ | wc -l` → 42 卡住。
- B3 不引 `reqwest` → BL-10 的 G5 红线复核用固定口径（`crates/*/Cargo.toml` 0 条声明、`Cargo.lock` 1 条）。

**F3 §0 判据缺陷（白名单只写 4 项 vs deny.toml 实装 10 项）**：F4 已在 G1 纠正为「以 deny.toml 实装 10 项为准」。本清单不重开，BL-25 锚里记一句「F3 §0 白名单表述已被 F4 G1 取代」。

---

## 四、F4 十八项裁定 → 清单

### 依赖 5 项

| 编号 | crate | 版本串 | 清单条目 |
|---|---|---|---|
| `F3-DEP-01` | text-splitter | `0.33`，`default-features=false`，不启 tokenizers/tiktoken-rs/code/markdown | BL-22 |
| `F3-DEP-02` | calamine | `0.40`，`default-features=false`，**不得写 xlsx/xls** | BL-23 |
| `F3-DEP-03` | petgraph | `=0.8.3`，`default-features=false`，`features=["graphmap","stable_graph"]` | BL-11 |
| `F3-DEP-07` | backon | `1.7`，`default-features=false`，`features=["tokio-sleep"]` | BL-12 |
| `F3-DEP-18` | fs4 | `1.1`，`default-features=false`，`features=["sync"]` | BL-24 |

### 延后 3 项 + 拒绝 10 项

| 编号 | crate | 裁定 | 清单落点 |
|---|---|---|---|
| `F3-DEP-04` | fastembed | 延后 | BL-25 锚 |
| `F3-DEP-05` | sqlite-vec | 拒绝 | BL-25 锚 |
| `F3-DEP-06` | usearch | 拒绝（G4 需 C++） | BL-25 锚 |
| `F3-DEP-08` | oxigraph | 拒绝 | BL-25 锚 |
| `F3-DEP-09` | fd-lock | 拒绝（G2 双条不过） | BL-25 锚 |
| `F3-DEP-10` | fs2 | 拒绝 | BL-25 锚 |
| `F3-DEP-11` | lol_html | 拒绝（G1 闭包 MPL-2.0） | BL-25 锚 |
| `F3-DEP-12` | camino | 延后 | BL-25 锚 |
| `F3-DEP-13` | pulldown-cmark | 拒绝 | BL-25 锚 |
| `F3-DEP-14` | comrak | 延后 | BL-25 锚 |
| `F3-DEP-15` | scraper | 拒绝（G1 闭包 MPL-2.0） | BL-25 锚 |
| `F3-DEP-16` | tantivy | 拒绝 | BL-25 锚 |
| `F3-DEP-17` | stix | 拒绝 | BL-25 锚 |

**结论**：13 条（延后 3 + 拒绝 10）全部进 BL-25 锚，不产出改造动作。

### F4 与 F3 的 4 条翻转 + 1 条口径纠正

| 编号 | F3 判 | F4 判 | 翻转理由 | 清单落点 |
|---|---|---|---|---|
| `09` fd-lock | 依赖 | 拒绝 | G2 双条不过（发版 643 天前、仓库提交 2025-04-23） | BL-25 锚；槽位由 `18` fs4 接 |
| `18` fs4 | 拒绝 | 依赖 | 09 被拒后文件锁槽位只剩 18 | BL-24 |
| `11` lol_html | 依赖 | 拒绝 | G1 闭包 MPL-2.0（`selectors 0.37`/`cssparser 0.36`/`cssparser-macros 0.6.1`/`dtoa-short 0.3.5`），cargo deny 退出码 4 | BL-25 锚 |
| `06` usearch | 拒绝 | 拒绝（改因） | 从 G1 改判 G4：`cxx`/`cxx-build`/`link-cplusplus` 需 C++ 工具链 | BL-25 锚（理由按 G4 记） |
| `15` scraper | 拒绝 | 拒绝（改因） | 拒因从「ISC 不在白名单」纠正为 G1 闭包 MPL-2.0（`cssparser 0.38`/`selectors 0.41`/`cssparser-macros 0.7.1`/`dtoa-short 0.3.5`） | BL-25 锚（理由按 G1 记） |

**结论**：F4 的 18 条裁定 100% 有落点 —— 5 条依赖进 BL-11/12/22/23/24，13 条（延后 3 + 拒绝 10）进 BL-25。

---

## 五、清单条目 → 上游（证无孤立）

| 清单 | 上游来源 | 类型 |
|---|---|---|
| BL-01 | D-0 | 缺陷 |
| BL-02 | D-1 | 缺陷 |
| BL-03 | D-2 | 缺陷 |
| BL-04 | D-3 | 缺陷 |
| BL-05 | D-4 | 缺陷 |
| BL-06 | D-5 | 缺陷 |
| BL-07 | D-6 | 缺陷 |
| BL-08 | D-7 | 缺陷 |
| BL-09 | D-8 | 缺陷 |
| BL-10 | `F2-L2-yaml-frontmatter` | 替换 |
| BL-11 | `F2-L1-graph-algo` + `F3-DEP-03` + F4 形态 03 | 替换 + 引入 |
| BL-12 | `F2-L2-retry-backoff` + `F3-DEP-07` + F4 形态 07 | 替换 + 引入 |
| BL-13 | `F2-L0-error-boilerplate` | 替换 |
| BL-14 | `F2-L1-contracts`（§G1） | 风险 |
| BL-15 | `F2-L2-kind-skill`（§G2） | 风险 |
| BL-16 | `F2-L2-kind-mcp-gateway`（§G3） | 风险 |
| BL-17 | `F2-L2-kind-evaluator`（§G4） | 风险 |
| BL-18 | F2 §3.2/§3.3 文档漂移 | 风险 |
| BL-19 | F3 风险项① | 风险 |
| BL-20 | F3 风险项② | 风险 |
| BL-21 | F3 风险项③ | 风险 |
| BL-22 | `F2-L1-chunking` + `F3-DEP-01` + F4 形态 01 | 缺失 + 引入 |
| BL-23 | `F2-L1-xlsx-read` + `F3-DEP-02` + F4 形态 02 | 缺失 + 引入 |
| BL-24 | `F2-L2-cross-proc-lock` + `F3-DEP-18` + F4 形态 18 | 缺失 + 引入 |
| BL-25 | F2 §5（3 项不替换）+ F4 §1（拒绝 10 + 延后 3） | 锚 |

**结论**：25 条全部有上游出处，无孤立条目。

---

## 六、门禁覆盖对照（现状）

现有六道门禁（`scripts/verify_gates.py --gate 1..6`，默认跑 1-4+6）：

| 门禁 | 内容 | 覆盖本清单哪些条目 |
|---|---|---|
| 1 | 架构依赖方向（`arch_dep_check.py`） | 无 |
| 2 | 命名（`naming_check.py`） | 无 |
| 3 | 错误目录（`generate_error_catalog.py`） | BL-13（部分：文案漂移） |
| 4 | 构建 | BL-11/12/22/23/24（间接：编译过） |
| 5 | 需显式指定 | 无 |
| 6 | 测试 | 间接覆盖全部（行为等价靠测试绿） |

**25 条里只有 1 条（BL-13）被现有门禁实质覆盖，覆盖率 1/25 = 4%。**
这与 F1 §3.2「9 条缺陷 8 条零门禁覆盖（89%）」同源：现有门禁面向「能不能编、边方向、命名」，不面向配置/元数据/一致性。
新增门禁的需求见 `03-gate-impact.md`。

---

## 七、与「已撤回结论」的隔离

撤回提交 `bc1664cb` 的「F3-DEP 伪编号」不得捡回。本清单所有 `F3-DEP-NN` 引用均来自
`docs/architecture-3.0/f3-benchmark/06-ecosystem-candidates.md` 的现行 18 条，且与 F4 `01-candidate-verdicts.md`
的编号集合经 `scripts/f3_f4_closure_check.py` 校验一致（5 条判据全绿：两版各 18 行 / 编号集合相等 /
crate 名与版本 0 漂移 / 实际差异 ⊆ 声明差异 / 声明差异表自身不说谎）。

BL-18 是唯一允许改 F2 产物的条目（改事实性错误，不改结论）。F2 原文「改头注是另一张卡的事」即指此。
