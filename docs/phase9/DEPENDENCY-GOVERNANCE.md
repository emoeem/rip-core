# E9.2 依赖治理基线

日期：2026-12-11　范围：Rust workspace（32 crate）+ `web/`（pnpm）+ `workers/python/`
执行口径：全部命令在本机离线跑，数字取自命令输出；未联网刷新 advisory DB，未安装任何新工具，未改动任何 crate 版本。

关联：`docs/RIP-CORE-REMAINING-TASKS-EXECUTION-PLAN.md` §12.2（依赖治理）、§15.3（质量门）。

---

## 1. 现状表

| 面 | 工具（实测版本） | 配置 | 能否离线跑 | 结论 |
| --- | --- | --- | --- | --- |
| Rust 公告 | cargo-audit 0.23.0 / cargo 1.99.1 | 无独立配置（读 `~/.cargo/advisory-db`，1630 条） | 能（`--no-fetch`） | exit 0，0 vulnerability，4 条 unmaintained warning |
| Rust 策略 | cargo-deny 0.20.2 | `deny.toml`（本次修订：新增 `[bans]`，advisories 补 1 条裁决）；`.cargo/config.toml` 指向 `vendor/` | 能，但 advisory DB 缓存目录必须可写（见 §3.2 的绕过方式） | exit 0：advisories / bans / licenses 全 ok |
| Rust 依赖树 | cargo tree 1.99.1 | 无 | 能（`--offline`） | exit 0；37 个 crate 存在多版本（host target） |
| Web | pnpm（`/usr/bin/pnpm`） | `web/package.json`（15 deps + 17 devDeps，全 exact pin）、`web/pnpm-lock.yaml`（80,312 B，2026-11-27）；同目录另有 `package-lock.json` | **不能**：`pnpm audit --offline` → `ERR_PNPM_AUDIT_ENDPOINT_NOT_EXISTS`（registry 指向 npmmirror，无 `/-/npm/v1/security/advisories/bulk`） | 未执行（环境性） |
| Python | pip-audit | `workers/python/requirements.in`（4 条钉定）+ `requirements.lock.txt`（uv 生成、逐包 sha256 hash） | **不能**：`python3 -m pip_audit` → `No module named pip_audit` | 未执行（缺工具，按约束不安装） |

配置缺失清单（本次补齐后仍缺的）：

- 缺 `pnpm-workspace.yaml`（单包工程，可不建）。
- 缺 `web/` 侧的审计基线配置（无 `.npmrc` 的 registry/audit 设定、无 SCA 工具配置）。
- 缺 Python 侧 `pip-audit` / `uv pip audit` 的任何 CI 接线（本机也没有该工具）。
- `web/` 同时存在 `pnpm-lock.yaml` 与 `package-lock.json` 两份锁文件（§5 P1-3）。

---

## 2. RustSec 公告逐条评估

`cargo audit --no-fetch`：**0 vulnerability / 4 warning（全为 unmaintained）**。
`cargo deny check advisories`：同一批 4 条在 deny 0.20 下默认判 **error**（unmaintained 级别默认 deny），另有 4 条 yanked warning。

| 公告 | crate / 版本 | 级别 | 引入路径（cargo tree -i） | 判定 | 处置 |
| --- | --- | --- | --- | --- | --- |
| RUSTSEC-2026-0543 | chrono 0.4.45 | unmaintained（INFO，无修复版本） | 纯传递：rmcp 3.10.0 → chrono；workspace 零直用 | **已评估 / 不受影响** | 已 ignore（SEC-0 裁决），复查 2027-05-20 |
| RUSTSEC-2024-0436 | paste 1.0.15 | unmaintained | 纯传递：tokenizers 0.21.4 → paste（proc-macro） | **已评估 / 不受影响**（无运行时暴露） | 已 ignore，复查 2027-05-20 |
| RUSTSEC-2024-0449 | unsafe-libyaml 0.2.11 | unmaintained | serde_yaml_ng 0.10.0（直接依赖）→ unsafe-libyaml | **已评估 / 不受影响**（bump 无效，无修复线） | 已 ignore；serde-saphyr 替换属独立批次，复查 2027-05-20 |
| RUSTSEC-2025-0057 | fxhash 0.2.1 | unmaintained | 纯传递：jieba-rs 0.7.4 → rtis-search → rtis-kit | **已评估 / 不受影响**（只做分词哈希，无 unsafe 暴露面；无修复版本） | **本次新增 ignore**，复查 2027-06-11；替代=换分词后端（独立批次） |

yanked（非 RustSec 公告，`cargo deny` 的 yanked lint，4 条）：

| crate | 锁文件版本 | 判定 | 处置 |
| --- | --- | --- | --- |
| pin-project-lite | 0.2.17 | 已评估 / 不受影响（yank 原因不在本地可核实范围，无 CVE） | 下一批 `cargo update -p` 时顺带升到未 yank 版本 |
| serde | 1.0.229 | 同上 | 同上（serde 家族需同一批次一起动，避免半升级） |
| serde_core | 1.0.229 | 同上 | 同上 |
| serde_derive | 1.0.229 | 同上 | 同上 |

结论分布：**已评估 8 条（4 unmaintained + 4 yanked）｜不受影响 8 条｜需升级 0 条（vulnerability 级为 0）**。
本批**未改动任何 crate 版本**；`cargo audit` 的 `RUSTSEC-2026-0459`（libsqlite3-sys）已由既有 rusqlite 0.41.1 线消除，实测不再出现。

---

## 3. 命令与退出码（真实输出摘要）

### 3.1 `cargo audit --no-fetch` → exit 0

```
Loaded 1630 security advisories (from /home/emo/.cargo/advisory-db)
warning: couldn't open crates.io index: ... failed to obtain lock file '/home/emo/.cargo/.package-cache'
Scanning Cargo.lock for vulnerabilities (510 crate dependencies)
Crate: chrono 0.4.45   Warning: unmaintained   RUSTSEC-2026-0543
Crate: fxhash 0.2.1    Warning: unmaintained   RUSTSEC-2025-0057
Crate: paste 1.0.15    Warning: unmaintained   RUSTSEC-2024-0436
Crate: unsafe-libyaml 0.2.11  Warning: unmaintained  RUSTSEC-2024-0449
warning: 4 allowed warnings found
```

`crates.io index` 那条 warning 是离线环境拿不到索引锁，不影响扫描结果（扫描用的是本地 advisory-db + Cargo.lock）。

### 3.2 `cargo deny --offline check bans licenses advisories` → exit 0（需一次环境绕过）

直接跑（仓库根，`deny.toml` 原样）：

```
[ERROR] failed to acquire advisory database lock: failed to obtain lock file
'/home/emo/.cargo/advisory-dbs/db.lock': attempted to take an exclusive lock on a read-only path
EXIT=1
```

原因：`~/.cargo/advisory-dbs` 在本次沙箱里只读，cargo-deny 起手要拿排他锁（**不是**要联网）。
绕过方式（不改仓库文件）：把 advisory DB 缓存复制进 workspace，用一份临时 config 覆盖 `db-path`，其余策略键原样继承 `deny.toml`：

```bash
cp -r ~/.cargo/advisory-dbs .tmp-advisory-dbs
python3 - <<'EOF'
s=open('deny.toml').read().replace('[advisories]\nversion = 2','[advisories]\nversion = 2\ndb-path = ".tmp-advisory-dbs"',1)
open('.tmp-deny-full.toml','w').write(s)
EOF
cargo deny --offline --config .tmp-deny-full.toml check bans licenses advisories
```

结果：

```
advisories ok, bans ok, licenses ok          EXIT=0
warning[duplicate] × 41
warning[yanked]    × 4
error              × 0
```

（`deny.toml` 本身**不**写 `db-path`：那是本机路径，写进仓库会让 CI 与其它开发机失效。）

首次跑（修订前）是 `EXIT=5`，三类红：

1. `error[unlicensed]: rtis-kit = 0.2.0 / rtis-search = 0.2.0` —— 这两个 crate 漏了 `publish = false`，`[licenses].private.ignore` 对它们不生效；
2. `error[unmaintained]: fxhash`（RUSTSEC-2025-0057）—— `cargo audit` 只当 warning，deny 默认 deny；
3. `advisories FAILED, bans ok, licenses FAILED`。

修订：`crates/rtis-kit/Cargo.toml`、`crates/rtis-search/Cargo.toml` 补 `publish = false`（与其余 30 个 crate 同款，纯元数据，不影响编译）；`deny.toml` 增 `[bans] multiple-versions = "warn"` 与 fxhash 一条带理由/复查日期的 ignore。

### 3.3 `cargo tree --workspace --duplicates --offline` → exit 0

- 顶层块计数：**37 个 crate 存在多版本，共 84 个版本条目**（即净多 47 个版本）。
- 与 `cargo deny` 的 41 条 duplicate warning 差 4：`cargo tree` 默认只展开 host target，`windows-*` 系列在 Linux 上不出现，deny 按全 target 统计。
- 生成的 `Cargo.lock` 从未被改动（本批零版本变更）。

### 3.4 `pnpm audit --offline` → exit 1（未执行）

```
Error: ERR_PNPM_AUDIT_ENDPOINT_NOT_EXISTS
  × The audit endpoint (at https://registry.npmmirror.com/-/npm/v1/security/advisories/bulk)
    doesn't exist.
```

镜像源没有 bulk advisory 端点，`--offline` 也无法本地判定。记为「需联网/需换源，未执行」。

### 3.5 `python3 -m pip_audit` → 未安装（未执行）

```
/usr/bin/python3: No module named pip_audit
```

按任务约束不安装。`workers/python/requirements.lock.txt` 是 `uv pip compile --generate-hashes` 产物，具备可复现安装面，但**不等于**已做过公告扫描。

---

## 4. 许可证分布（第三方 474 包，0 包缺 license 字段）

数据源：`cargo metadata --offline` 的 `license` 字段逐包统计（不是估算）。

| 许可表达式 | 包数 |
| --- | --- |
| MIT OR Apache-2.0 | 246 |
| MIT | 94 |
| Apache-2.0 OR MIT | 28 |
| MIT/Apache-2.0（旧式写法） | 21 |
| Unicode-3.0 | 18 |
| Apache-2.0 | 9 |
| Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 6 |
| Zlib OR Apache-2.0 OR MIT | 5 |
| Unlicense OR MIT | 4 |
| Apache-2.0/MIT | 3 |
| BSD-2-Clause | 3 |
| Apache-2.0 OR ISC OR MIT | 3 |
| BSD-3-Clause | 3 |
| (MIT OR Apache-2.0) AND Unicode-3.0 | 3 |
| CDLA-Permissive-2.0 | 3 |
| 其余（Zlib、ISC、MIT-0、CC0-1.0 组合、Unicode-DFS-2016 等） | 各 1–2 |

拆分到单个 SPDX id 的出现次数（同一包的多选表达式会重复计）：MIT 402、Apache-2.0 326、Unicode-3.0 21、ISC 12、Zlib 10、BSD-2-Clause 6、BSD-3-Clause 5、Unlicense 4、MIT-0 3、BSL-1.0 3、CDLA-Permissive-2.0 3、LGPL-2.1-or-later 2（均以 `MIT OR Apache-2.0 OR LGPL-2.1-or-later` 形式出现，可取宽松分支）、CC0-1.0 1、Unicode-DFS-2016 1。

`deny.toml` 的 allowlist（10 项）与实际上出现的 id **一一对应，无冗余项**：
`MIT`(402)、`Apache-2.0`(326)、`Unicode-3.0`(21)、`ISC`(12)、`Zlib`(10)、`BSD-2-Clause`(6)、`BSD-3-Clause`(5)、`MIT-0`(3)、`CDLA-Permissive-2.0`(3)、`Unicode-DFS-2016`(1)。
强著作权（GPL/AGPL）为零；LGPL 仅作为 OR 分支存在，不构成传染。

---

## 5. 重复依赖 Top 清单（cargo tree，host target）

| crate | 版本数 | 版本 |
| --- | --- | --- |
| phf_shared | 3 | 0.11.3 / 0.13.1 / 0.14.0 |
| phf | 3 | 0.11.3 / 0.13.1 / 0.14.0 |
| getrandom | 3 | 0.2.17 / 0.3.4 / 0.4.3 |
| base64 | 3 | 0.13.1（tokenizers 线）/ 0.22.1（workspace 钉定）/ 0.23.1 |
| rand | 3 | 0.8.8 / 0.9.5 / 0.10.4 |
| rand_core | 3 | 0.6.4 / 0.9.5 / 0.10.1 |
| rand_chacha | 2 | — |
| toml / toml_datetime / serde_spanned | 2 | 0.8/1.x 与 0.6/1.x 两代 |
| syn / synstructure / thiserror / thiserror-impl | 2 | 1.x 与 2.x |
| sha1 / sha2 / digest / crypto-common / block-buffer / cpufeatures | 2 | 密码学家族两代 |
| tungstenite / webpki-roots | 2 | 0.28/0.30、0.26/1.0 |
| parking_lot / parking_lot_core / lock_api | 2 | 0.11/0.12 代 |
| hashbrown / fallible-iterator / fancy-regex / winnow / memchr / log / crc32fast / dary_heap / refinery-core / time | 2 | 其余 |

判定：**全部是 semver 分叉，无安全含义**。典型来源——`rand 0.8`（旧 tokenizers 链）与 `rand 0.9/0.10`（rmcp/http 链）并存；`base64 0.13.1` 只能由 tokenizers 0.21.4 带来（workspace 已把直接依赖钉在 `=0.22.1`）。因此 `[bans]` 取 `multiple-versions = "warn"`：deny 会让任何一次上游 minor 分叉变成红门，噪声远大于收益。

---

## 6. 下一批动作（优先级）

| 优先级 | 动作 | 依据 | 验收 |
| --- | --- | --- | --- |
| P0 | CI 接入 `python3 scripts/tests/test_dependency_policy.py`（本次已加，security job） | 策略文件坏了会静默 | CI 绿；本地 7 例全过 |
| P1-1 | `web/` 审计接线：换有 audit 端点的 registry 或用 `osv-scanner`/`npm audit --registry=https://registry.npmjs.org`（需联网窗口） | §3.4 端点缺失 | 能输出 0 或列出真实公告 |
| P1-2 | 清理 `web/package-lock.json`（与 `pnpm-lock.yaml` 并存，双锁会漂移） | §1 缺失清单 | 只留 pnpm 一份锁 |
| P1-3 | serde 家族 1.0.229（已 yank）整族一起升到未 yank 版本，同批复跑全量测试与 vendor 复验 | §2 yanked 表 | `cargo deny` yanked 归零 |
| P1-4 | Python 侧装 `pip-audit`（或 `uv pip audit`）并对 `requirements.lock.txt` 出扫描结论 | §3.5 | 报告含 CVE 列表或 0 条 |
| P2-1 | `rand`/`getrandom`/`phf`/`toml` 四个多代家族做一次收敛评估（升下游而非降上游） | §5 | 重复条目下降且测试全绿 |
| P2-2 | fxhash 替代面：jieba-rs 换 `jieba-rs` 新版或换分词后端，消掉最后一条 unmaintained ignore | §2 | `[advisories].ignore` 减一条 |
| P2-3 | 把 `cargo deny check` 接进 CI（需先解决 advisory DB 的联网刷新/缓存策略） | 本批只做基线，未接 | security job 出现 deny 步骤 |

---

## 7. 本批改动清单

| 文件 | 改动 |
| --- | --- |
| `deny.toml` | 新增 `[bans] multiple-versions = "warn"`；advisories 增 `RUSTSEC-2025-0057`（fxhash）带理由与复查日期；注释「三条」改「四条」 |
| `crates/rtis-kit/Cargo.toml` | 补 `publish = false`（原本缺失，导致 unlicensed 红门） |
| `crates/rtis-search/Cargo.toml` | 同上 |
| `scripts/tests/test_dependency_policy.py` | 新增，7 个用例（策略段/SPDX allowlist/重复依赖 warn/公告编号/空 license/私有 crate/真实 cargo tree 解析） |
| `.github/workflows/ci.yml` | security job 增一步 `Dependency policy regression` |
| `docs/phase9/DEPENDENCY-GOVERNANCE.md` | 本文 |

未做：任何 crate 版本变更、vendor 变更、联网刷新 advisory DB、安装 pip-audit、`cargo deny` 进 CI。
