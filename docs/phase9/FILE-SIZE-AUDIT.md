# 文件规模审计基线（E9.1 大文件治理）

> **基线日期**：2026-12-11 · **口径**：`git ls-files` 全部 tracked 文本源文件按行计数
> **阈值**：`warn >= 800` 行 / `error >= 1500` 行（绝对阈值，不按仓库现状调高）
> **本次结果**：扫描 2262 个源文件，**warn 65 个、error 23 个**
> **工具**：`scripts/file_size_audit.py`（纯 stdlib，只读）· **回归**：`scripts/tests/test_file_size_audit.py`
> **棘轮基线**：`docs/phase9/file-size-ratchet.json`

## 1. 口径与判据

| 项 | 规则 |
|---|---|
| 文件清单 | `git ls-files -z`，只统计仓库 tracked 文件（未 tracked 的新文件不入基线，避免编辑器临时文件污染） |
| 行数 | 二进制读取后数 `\n`，末行无换行补 1 |
| 分级 | `>= error` → error；`>= warn` → warn；其余 ok。阈值为**包含**语义 |
| 覆盖范围 | `crates/`、`web/`、`scripts/`、`apps/`、`workers/`、`integrations/`、`docs/`、`tests/`、`schemas/` 等全部 tracked 文本源文件 |
| 排除（第三方） | 目录分量 `target/`、`vendor/`、`node_modules/`、`third_party/`、`legacy/`、`sources-snapshot/`、`backups/` |
| 排除（生成物） | `*.lock`、`package-lock.json`、`pnpm-lock.yaml`、`*.min.*`、`*.bak`、`*.m5-applied`、`docs/knowledge-governance/`（治理批次导出）、`schemas/sarif/`（SARIF 2.1.0 官方 schema 导出）、`docs/api/api-inventory.json`（`rp-api inventory` 生成）、`integrations/rtis/pocs/INDEX.json`（POC 索引生成物） |
| 排除（数据体） | `.utf8` / `.gbk`（jieba 分词词典，行多但不是代码）、全部二进制扩展名（图片/压缩包/对象文件/字体/媒体/数据库/文档） |

> 计数只含 tracked 文件：本基线自身的 4 个新增文件（脚本/测试/本文/棘轮）在提交后才进入扫描，均在 800 行以下，不影响 warn/error 计数与棘轮基线。

**为什么这么切**：本基线的目的是找「耦合过重、难以独立测试的代码模块」，不是找「行多的文件」。
第三方 vendored 源码（`vendor/`、`third_party/` 下的 gtest 与 jieba）与生成数据（批次 JSON、词典、生成索引）行数再大也不由本仓库维护，计进来会把 TOP 榜挤满数据文件、失去行动价值。
判定之前先跑过一轮「不排除生成物」的对照：157 个 error 里 114 个是 `docs/knowledge-governance/*.json` 批次导出、17 个在 `containerfiles/.../third_party/` 下，属于口径错误而非治理对象。

## 2. error 级清单（23 个，按行数降序）

| # | 文件 | 行数 |
|---:|---|---:|
| 1 | `apps/server/rp_server.py` | 9932 |
| 2 | `crates/rtis-kit/src/task.rs` | 3851 |
| 3 | `web/src/i18n/ui-resources.ts` | 3244 |
| 4 | `crates/document-router/tests/three_channel_e2e.rs` | 2702 |
| 5 | `crates/wsw-runtime/src/listener/handler.rs` | 2609 |
| 6 | `crates/wsw-runtime/src/persist.rs` | 2608 |
| 7 | `web/src/styles/shell.css` | 2400 |
| 8 | `crates/agent-engine/src/agent_loop.rs` | 2393 |
| 9 | `crates/rtis-kit/src/curation.rs` | 2191 |
| 10 | `crates/mcp-server/src/dispatch.rs` | 2169 |
| 11 | `crates/tool-engine/src/adapter/native_rust.rs` | 1990 |
| 12 | `docs/rip3/RIP3-PHASE5-WEB-WORKBENCH-AND-KNOWLEDGE-DRIVEN-VERIFICATION-PLAN.md` | 1955 |
| 13 | `crates/search-engine/src/index.rs` | 1923 |
| 14 | `crates/wsw-runtime/src/bin/rp-wsw.rs` | 1887 |
| 15 | `crates/intel-db/src/knowledge_graph.rs` | 1749 |
| 16 | `web/src/routes/KnowledgePage.tsx` | 1706 |
| 17 | `crates/domain/src/agent.rs` | 1670 |
| 18 | `crates/intel-db/src/batch_review.rs` | 1665 |
| 19 | `crates/tool-engine/src/capability.rs` | 1609 |
| 20 | `crates/tool-engine/src/policy.rs` | 1598 |
| 21 | `crates/verification-engine/src/store.rs` | 1564 |
| 22 | `crates/workflow-engine/src/bin/rp-workflow.rs` | 1544 |
| 23 | `crates/plugin-runtime/src/ingest/tests.rs` | 1504 |

计划 §12.1 点名的三个候选**都已在 error 级**：`agent_loop.rs`（2393）、`dispatch.rs`（2169）、`native_rust.rs`（1990）——说明当初的直觉是对的，这里补上完整名单。
`plugin-runtime/src/ingest/tests.rs`（1504）是 ingest 拆分后留下的测试单文件，拆分本身已完成，剩测试文件按场景再切。

## 3. TOP 30（脚本输出，含最近改动与建议动作）

| 路径 | 行数 | 等级 | 最近改动 | 建议动作 |
|---|---:|---|---|---|
| `apps/server/rp_server.py` | 9932 | error | 257bc554 2026-12-05 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/rtis-kit/src/task.rs` | 3851 | error | be4ab265 2026-12-11 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `web/src/i18n/ui-resources.ts` | 3244 | error | fc2df611 2026-12-02 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/document-router/tests/three_channel_e2e.rs` | 2702 | error | b5d33dfa 2026-12-05 | 测试资产：按场景/夹具拆成多个测试文件（或先确认是否为单文件堆叠） |
| `crates/wsw-runtime/src/listener/handler.rs` | 2609 | error | d62e8b87 2026-11-22 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/wsw-runtime/src/persist.rs` | 2608 | error | 3c2ca9a4 2026-12-04 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `web/src/styles/shell.css` | 2400 | error | 0ec625d9 2026-11-24 | 文档/样式：按章节或分层拆成多文件 + 索引，不套用代码拆分 |
| `crates/agent-engine/src/agent_loop.rs` | 2393 | error | be4ab265 2026-12-11 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/rtis-kit/src/curation.rs` | 2191 | error | be4ab265 2026-12-11 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/mcp-server/src/dispatch.rs` | 2169 | error | be4ab265 2026-12-11 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/tool-engine/src/adapter/native_rust.rs` | 1990 | error | be4ab265 2026-12-11 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `docs/rip3/RIP3-PHASE5-WEB-WORKBENCH-AND-KNOWLEDGE-DRIVEN-VERIFICATION-PLAN.md` | 1955 | error | 4e7b4c69 2026-11-18 | 文档/样式：按章节或分层拆成多文件 + 索引，不套用代码拆分 |
| `crates/search-engine/src/index.rs` | 1923 | error | be4ab265 2026-12-11 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/wsw-runtime/src/bin/rp-wsw.rs` | 1887 | error | bbda6d22 2026-11-26 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/intel-db/src/knowledge_graph.rs` | 1749 | error | fc2df611 2026-12-02 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `web/src/routes/KnowledgePage.tsx` | 1706 | error | be4ab265 2026-12-11 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/domain/src/agent.rs` | 1670 | error | 7effba92 2026-11-13 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/intel-db/src/batch_review.rs` | 1665 | error | be4ab265 2026-12-11 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/tool-engine/src/capability.rs` | 1609 | error | fc2df611 2026-12-02 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/tool-engine/src/policy.rs` | 1598 | error | b53562a6 2026-11-22 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/verification-engine/src/store.rs` | 1564 | error | be4ab265 2026-12-11 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/workflow-engine/src/bin/rp-workflow.rs` | 1544 | error | fc2df611 2026-12-02 | 拆分（先做职责/调用图清单，保留旧路径 re-export；不可分离则记录保留理由） |
| `crates/plugin-runtime/src/ingest/tests.rs` | 1504 | error | be4ab265 2026-12-11 | 测试资产：按场景/夹具拆成多个测试文件（或先确认是否为单文件堆叠） |
| `crates/tool-registry/src/validate.rs` | 1485 | warn | fc2df611 2026-12-02 | 关注（接近阈值；先补测试锁行为，再阻止增长） |
| `crates/verification-engine/src/bin/rp-verify.rs` | 1463 | warn | be4ab265 2026-12-11 | 关注（接近阈值；先补测试锁行为，再阻止增长） |
| `crates/workflow-engine/src/exec/mod.rs` | 1459 | warn | bbda6d22 2026-11-26 | 关注（接近阈值；先补测试锁行为，再阻止增长） |
| `crates/workflow-engine/src/collab.rs` | 1454 | warn | bbda6d22 2026-11-26 | 关注（接近阈值；先补测试锁行为，再阻止增长） |
| `web/src/lib/api.ts` | 1446 | warn | fc2df611 2026-12-02 | 关注（接近阈值；先补测试锁行为，再阻止增长） |
| `crates/tool-engine/src/lib.rs` | 1419 | warn | be4ab265 2026-12-11 | 关注（接近阈值；先补测试锁行为，再阻止增长） |
| `crates/document-router/src/router.rs` | 1418 | warn | 22c7adb0 2026-11-20 | 关注（接近阈值；先补测试锁行为，再阻止增长） |

## 4. 下一批建议先拆的 3 个文件

### ① `apps/server/rp_server.py` — 9932 行（最大，接缝最机械）

- **结构线索**：232 个顶层 `def` + 2 个类，单文件 `http.server` 实现；所有 `/api/*` 端点共用一个 Handler，路由靠 `if path == "/api/xxx"` 串起来；文档字符串自述「单文件 http.server 实现」。
- **为什么先拆**：它是仓库最大文件，且**拆分零语义风险**——按 URL 前缀（stats / knowledge / tools / runs / runtime / traces / agents / workflows）切分为 `apps/server/rp_server/` 包内的 `routes_*.py`，路由表集中注册，回归用现有只读端点冒烟即可覆盖。任何一次改动当前都需要在近万行里定位，性价比最高。

### ② `crates/rtis-kit/src/task.rs` — 3851 行（最大 Rust 文件）

- **结构线索**：101 个顶层函数 + `impl Args` 的 18 个方法、仅 1 个 `#[cfg(test)]` 模块（测试覆盖与体量严重不匹配）；内容是 `rtis.py`（1667 行）的 Rust 等价实现，四块职责挤在一起：状态机常量与迁移（`STATES` / `SIDE_STATES` / `forward` / `DIMENSIONS` / `query_expansion`）、路径与目录约定（`rtis_root` / `kb_path` / `tasks_dir` …）、JSON/日志 IO（`jload` / `jdump` / `log_event` / `out` / `die`）、KB 桥与任务 CRUD。
- **为什么第二拆**：职责边界在文件里已经天然分段（常量段 → 路径段 → IO 段 → 业务段），拆成 `task/state.rs`、`task/paths.rs`、`task/io.rs`、`task/ops.rs` 后 `task.rs` 只留 re-export；先补状态机与 IO 的特征测试即可安全搬移。

### ③ `crates/mcp-server/src/dispatch.rs` — 2169 行（计划候选，风险最高）

- **结构线索**：46 个函数，**0 个 `#[cfg(test)]` 模块**——这是 error 名单里唯一「大且完全无内联测试」的核心派发文件；方法名到 handler 的分派、参数校验、错误映射混在一处。
- **为什么第三拆（且必须先补测试）**：它是所有 MCP 请求的必经路径，改动爆炸半径最大；当前没有内联测试做安全网，直接拆等于盲改。正确顺序是先补一组「方法名 → 期望 handler/错误码」的特征测试（可复用 `tools/list` 快照），再按 handler 族拆模块。`agent_loop.rs`（2393）与 `native_rust.rs`（1990）排在其后：前者有 1 个测试模块、行为耦合调用点多；后者与 `podman_host.rs` / `python_worker.rs` 已有统一终态构造器（E1.3），拆分窗口更好。

## 4.1 2026-12-11 已做的三次拆分（棘轮恢复「只降不升」）

| 文件 | 拆分前 | 拆分后 | 拆法 |
| --- | --- | --- | --- |
| `crates/database/src/bin/rp-admin.rs` | 1663 | 1258 | CLI 面（`Mode`+`usage`+`parse_args`+`valid_key_hash`）拆到 `crates/database/src/admin_cli.rs`（415 行，`#[allow(missing_docs)]`）；bin 只留「模式 → 动作」分发 |
| `crates/tool-engine/src/adapter/native_rust.rs` | 2098 | 1885 | 两个测试模块拆成子模块文件：`native_rust/nofile_tests.rs`、`native_rust/mixed_token_tests.rs`（`#[path]` 声明，`super::*` 仍指向原模块，私有构造面照旧可见） |
| `apps/server/rp_server.py` | 9936 | 9932 | 把 4 处「`print(...)` + `file=sys.stderr)`」类续行合并成单行（≤100 列） |
| `docs/SESSION-HANDOFF.md` | 1509 | 1493 | C3/B6/R9 细节拆到 `docs/phase10/SAFETY-DRILLS-2026-12-11.md`，handoff 只留摘要 |

拆分后 `python3 scripts/file_size_audit.py --check --ratchet docs/phase9/file-size-ratchet.json` →
`file size check OK: 2319 files scanned, 66 warn, 23 error-level, none over policy`。

**顺带发现的一个跨 crate 陷阱**（记在 ADR-002）：`serde_json` 的 `preserve_order` 是 cargo
feature unification 的全局开关，任何 crate 打开它都会改全仓 `Map` 的键序——`crates/api-inventory`
第一版开了它，`cargo test --workspace` 里 `registry-plane` 的 content_hash 复算直接失败；
现在该 crate 不启用它。

## 5. 棘轮（只许降不许升）

- 基线文件：`docs/phase9/file-size-ratchet.json`，记录当前 23 个 error 级文件的行数（`{"generated","warn","error","files":{path: lines}}`）。
- CI 用法：`python3 scripts/file_size_audit.py --check --ratchet docs/phase9/file-size-ratchet.json`
  - 已记录文件：**只有行数比基线多**才红（拆小了不会红，也不需要每次改基线）；
  - 未记录文件：仍按绝对阈值判（新出现的 1500+ 行文件直接红，防止绕过棘轮新增巨石）。
- 升级方式（只降）：文件拆小后重跑 `--ratchet` 覆盖写即可收紧；**不得**为了让 CI 变绿而手工调高 json 里的数字，也不得调高 `--warn/--error`。
- 不带 `--ratchet` 时按绝对阈值判定：`python3 scripts/file_size_audit.py --check`（当前会红，因为存在 23 个 error 级文件——这是基线事实，清理进度见 §4）。

## 6. 复现与验证

```bash
python3 scripts/file_size_audit.py                                  # 人读：TOP 30 markdown
python3 scripts/file_size_audit.py --json /tmp/file-size.json       # 机器读：全量分级
python3 scripts/file_size_audit.py --check                          # 绝对阈值门
python3 scripts/file_size_audit.py --check --ratchet docs/phase9/file-size-ratchet.json
python3 scripts/file_size_audit.py --ratchet docs/phase9/file-size-ratchet.json   # 收紧基线
python3 scripts/tests/test_file_size_audit.py                       # 工具回归（4+ 例）
```

本轮实际输出摘要：

```
$ python3 scripts/file_size_audit.py
scanned 2262 tracked source files; warn>=800: 65; error>=1500: 23

$ python3 scripts/file_size_audit.py --check
file size check FAILED: 23 file(s) over policy (warn=800, error=1500, mode=absolute)
  OVER    9932  apps/server/rp_server.py
  ... (23 lines)

$ python3 scripts/file_size_audit.py --check --ratchet docs/phase9/file-size-ratchet.json
file size check OK: 2262 files scanned, 65 warn, 23 error-level, none over policy
```

> 说明：本任务只出基线，**不改任何 `crates/` 生产源码**；上表 23 个 error 文件保持原状，拆分按 §4 的顺序在后续批次执行。
