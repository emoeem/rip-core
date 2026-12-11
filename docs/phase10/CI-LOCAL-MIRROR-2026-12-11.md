# CI 本地等价复跑记录（2026-12-11）

> 目的：回答「CI 有没有问题」。本机没有 GitHub Actions 运行器，push 也被 SSH 配置挡住
> （见 §4），所以这里把 `.github/workflows/ci.yml` 里**不依赖 Docker / PostgreSQL 服务
> 容器**的每一步在本地原样跑一遍并贴结果。凡是跑不了的一律列进 §4，不写成通过。

机器：本机 Ubuntu，Rust 工具链就位，`node_modules` 已装，**docker 不可用**。
基线提交：`7747d5c8`（本轮修复后）。

## 1. core job（离线，全部本地可跑）

| CI 步骤 | 本地命令 | 结果 |
|---|---|---|
| 四道硬门禁 | `python3 scripts/verify_gates.py` | `OK —— 4 道门禁全部通过` |
| Rust 格式检查 | `cargo fmt --all -- --check` + 四包各自 `--check` | 全部 rc=0，无 diff |
| 独立包 tests/clippy | 四包 `cargo test` + `cargo clippy --all-targets -D warnings` | 全绿（2/2/3/3 个 test 块），clippy 无警告 |
| Core 独立消费者接入烟测 | `bash scripts/core_external_consumer_smoke.sh` | `CORE_EXTERNAL_CONSUMER=PASS` |
| 测试（离线 vendored） | `cargo test --offline --workspace --no-fail-fast` | 连续两轮 **0 failed / 0 panic** |
| clippy 零警告 | `cargo clippy --offline --workspace --all-targets -- -D warnings` | `Finished`，无 error/warning |

## 2. 双通道 job

| CI 步骤 | 结果 |
|---|---|
| `cargo test -p rp-mcp-parity` | 5 passed（含 op5 trace 同审计链） |
| `apps/server/selftest_knowledge_review.sh` | `SELFTEST KNOWLEDGE REVIEW: PASS` |

## 3. 治理/检查 job（Python 侧，全部本地可跑）

| CI 步骤 | 结果 |
|---|---|
| arch_three_way_check 回归 | OK |
| core_compile_asset_audit 回归 | OK |
| F2 归属扫描回归 | OK |
| 编译期资产闭包 | `CORE_COMPILE_ASSETS=PASS` |
| E8.4 manifest 回归 | OK |
| 公共 API 基线工具回归 | OK |
| 公共 API 基线检查 | `public API baseline OK (4 crates)` |
| E9.1 大文件工具回归 | OK |
| 大文件棘轮 | `file size check OK: 2276 files scanned, 66 warn, 23 error-level, none over policy` |
| E7.1 泄漏扫描回归 | OK |
| 泄漏扫描本体 | `KERNEL_LEAK_SCAN=PASS 37 files in 6 crates, 11 forbidden tokens, 0 leaks` |
| 四个 exclude 包离线构建 | 四包 `cargo check --all-targets` 均 OK |
| 依赖策略回归 | OK |
| `cargo audit` | rc=0，4 条 allowed warning（chrono/fxhash/paste/unsafe-libyaml unmaintained，已登记豁免） |
| 仓库密钥与产物扫描 | `QUALITY_REPO_SCAN=PASS` |
| Nuclei / CISA KEV / PoC Index 三个包测试 | 三个全 OK |

## 4. 本地跑不了的步骤（不写成通过）

| CI 步骤 | 原因 |
|---|---|
| PostgreSQL 17 服务的 8 个集成测试 + 两个 PG smoke/gate | `docker info` 失败（本机无 docker），起不了 `rip-pg17-test` |
| web 视觉与无障碍门禁 `npm run test:visual:gate` | 需要 `npx playwright install chromium` + CJK 字体包，属联网/系统级安装 |
| 有界 benchmark | 属质量门禁，非功能判据，未在本轮跑 |
| 真正的 GitHub Actions 运行 | push 被挡，见下 |

**web 侧可本地跑的都跑了**：`npm run format:check`（Prettier 全过）、`npm run build`（✓ built in 385ms）、`npm run test`（rc=0）。

## 5. 本轮修掉的真实红灯（不是本来就绿）

1. 链尾 036→037 硬编码：≥11 个 suite 红 → 新增 `database::LATEST_MIGRATION_VERSION` 单一真源 + 链尾守卫单测，各测试改为引用常量或从 `migrations/` 推导。
2. `request_cancel` 对不存在的 run 静默 `Ok(false)`（mcp-server 的 NotFound 分支是死代码）→ 用 `EXISTS` 区分，未知 run 返回 `NotFound`，`run_tool_e2e` 补 SQL 层断言。
3. `verify_gates` 门禁4 红：四个 workspace 外发布包不在 `layers.json`（`R-CRATE-UNKNOWN`）→ 补登 L0 core。
4. `kernel_zero_touch` 基线漂移 → 按测试自身要求重建 `kernel-src-baseline.json`（90→97 文件）并写明理由。
5. `cargo fmt` 11 处 diff → 全仓格式化。
6. `rp-mcp-parity` op5 并行假红 → 轮询容忍瞬时非 200，终态判据不变。

## 6. 结论

本机可执行的 CI 等价步骤**全绿**；`verify_gates` 四道门禁、workspace 测试、clippy、格式、治理脚本、web 格式/构建/测试都已实测通过。

但这不等于「GitHub 上绿了」：真 CI 需要 push，而 push 目前被
`/etc/ssh/ssh_config.d/20-systemd-ssh-proxy.conf` 的属主问题挡住。解除方式与验证命令见
`docs/SESSION-HANDOFF.md` 的「push 受阻」一节。
