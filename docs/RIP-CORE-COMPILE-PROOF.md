# RIP 核心能力「直接可复用」的编译级复核

> 这份文档补一条自陈缺口：`docs/RIP-CORE-EXTRACTION.md:598` 写的「本文未做编译验证：所有『删掉这块就能编译』的结论来自依赖关系与调用点阅读，未实际删后跑 cargo build」。
> 做法是把第十四节判为「直接可复用」的五个 crate 真搬进隔离目录，跑离线编译，取退出码。
> 结论全部对应到本仓的真实命令与文件，可用第七节逐条复算。

| 项 | 值 |
| --- | --- |
| 状态 | 历史隔离编译实验已完成；外部消费者实测见补充证明 |
| 日期 | 2026-12-09（历史实验） |
| 复核对象 | `docs/RIP-CORE-EXTRACTION.md` 第十四节「三分结论表」的「直接可复用」五行（`:572`–`:576`） |
| 仓库 | `/media/emo/code/pensting/rip-core`，HEAD `46d81c33` |
| 实验目录 | `experiments/core-reuse-compile/` |
| 只读基线 | `docs/RIP-CORE-EXTRACTION.md` 全程未改，sha256 前 8 位 `3600e609` 改前改后一致 |

## 一、结论先行

**CORE 第十四节的五个「直接可复用」判定：实测成立（5/5 编译通过，`--all-targets` 亦通过）。**

| # | 判定 | 实测 |
| --- | --- | --- |
| 1 | 五 crate 能在只改依赖坐标的情况下独立编译 | **成立**。5/5 `cargo check --offline` 退出码 0；加 `--all-targets`（连 `tests/`）仍是 5/5 退出码 0，warnings 0 |
| 2 | 复制过程中没有改动业务代码 | **成立**。17 个被复制 crate 目录对源仓聚合 sha256 全部 SAME |
| 3 | 「生产代码 0 命中 RIP 专有词汇」 | **字面成立，但判据有盲区**。CORE 1.2 的正则不含项目自身名 `rip`；加上 `\brip\b` 后实测 5 处真实代码命中。详见第五节 |
| 4 | 「改依赖坐标即可」 | **字面成立**。改坐标就能编过。但若目标项目要换掉存储 crate 的名字，代价是实测的 8 文件 32 行（外加被改名 crate 自身 5 文件 14 行）。详见第六节 |

上面第 3、4 两条是**表述层面**的修正，不动结论。第 1、2 两条是实测新增的证据。

## 二、实验前提与环境

| 项 | 值 | 取法 |
| --- | --- | --- |
| compiler | `rustc 1.99.1 (58cf8f9c3 2026-10-13)` | `rustc --version` |
| cargo | `cargo 1.99.1 (5f94df478 2026-08-27)` | `cargo --version` |
| 编译命令 | `cargo check --offline`（全程统一，五个 crate 同一条命令） | 见第七节 |
| `--offline` 的依赖来源 | 源仓 `vendor/` 目录，510 个包 463M | `ls vendor \| wc -l`、`du -sh vendor` |
| 依赖源接线 | 每个 workspace 的 `.cargo/config.toml` 写 `[source.crates-io] replace-with = "vendored-sources"`，`[source.vendored-sources] directory = "<源仓>/vendor"` | 照 `experiments/kernel-transplant/.cargo/config.toml` |
| target 缓存 | **冷编**。每个 workspace 编译前先 `cargo clean`，从零编 | `COLD=1 ./run-all.sh` |
| 环境变量 | `RUSTC_WRAPPER` / `CARGO_TARGET_DIR` / `SCCACHE` 全 unset，`which sccache` 无输出 | 排除外部缓存与包装器干扰 |
| 是否共享源仓 target | 否。源仓 `target/` 27G，但其 `.cargo/config.toml` 未设 `target-dir`，各 workspace 用自有 `target/` | 排除「其实蹭了别人的编译产物」 |

隔离方式（照 `experiments/kernel-transplant/` 的结构，不重造）：

1. 每个被复核 crate 一个 workspace：`experiments/core-reuse-compile/<crate>/`。
2. 把该 crate **及其直接依赖闭包**从源仓 `crates/` 整份复制，保持 `crates/<name>/` 同名层级。
3. 根 `Cargo.toml` 的 `[workspace.package]` 与 `[workspace.dependencies]` 从源仓根逐字抄下来，**只删掉闭包外的 path 依赖行**。
4. `plugin-registry` 额外把仓库根 `schemas/` 复制进 workspace —— 因为 `crates/plugin-registry/src/manifest.rs:30` 用 `include_str!("../../../schemas/plugin-manifest/v1.json")` 在编译期读它。
5. 每个 workspace 留一份 `COPY-MANIFEST.txt`，写明复制了哪些 crate、删掉了哪些依赖行。

闭包映射（`make-workspaces.sh` 内）：

| 被复核 crate | 复制进来的依赖闭包 |
| --- | --- |
| tool-registry | domain, database, tool-registry |
| audit-engine | domain, database, audit-engine |
| runtime-gateway | domain, database, tool-registry, tool-engine, runtime-gateway |
| knowledge-contracts | domain, knowledge-contracts |
| plugin-registry | domain, database, tool-registry, plugin-registry |

## 三、五个 crate 的逐项结果

| crate | 闭包 members | 复制文件数 | 复制行数 | 目标 src .rs | 目标 src 行数 | 冷编耗时 | 退出码 | `--all-targets` 退出码 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `tool-registry` | 4 | 50 | 17221 | 10 | 3548 | 9.0s | **0** | **0** |
| `audit-engine` | 4 | 37 | 12713 | 1 | 348 | 8.1s | **0** | **0** |
| `runtime-gateway` | 6 | 101 | 46099 | 3 | 789 | 11.1s | **0** | **0** |
| `knowledge-contracts` | 3 | 46 | 8954 | 14 | 792 | 3.2s | **0** | **0** |
| `plugin-registry` | 5 | 76 (+`schemas/` 46) | 23008 (+10704) | 13 | 4471 | 22.1s | **0** | **0** |

- 「复制文件数 / 行数」是**整个闭包**口径（`workspace/crates/*/` 下全部文件，排除 `target/` 与 `Cargo.lock`），不是只数目标 crate 自己那个目录。两个口径的差见 `evidence/13-copy-size.txt`。
- warnings 数：五个 workspace 全部 **0**。
- 冷编日志里 `Compiling` / `Checking` 的行数分别是 32/63（tool-registry）、32/59（audit-engine）、32/65（runtime-gateway）、9/4（knowledge-contracts）、32/64（plugin-registry），说明确实从 vendor 重新编了依赖树，不是命中现成产物。
- 原始退出码逐条记在 `evidence/01-five-crates.txt`，`FIVE_CRATES=all-pass`。

逐字节证明（`evidence/03-byte-identity.txt`）：17 个被复制 crate 目录对源仓同目录的聚合 sha256 全部 **SAME**。方法是对目录内 `find . -type f | LC_ALL=C sort | xargs sha256sum | sha256sum` 取前 16 位。

| 目录 | 聚合 sha256（前 16） |
| --- | --- |
| `crates/database` | `6ee89770a76f0b9d` |
| `crates/domain` | `8d5492f23be54bd0` |
| `crates/tool-registry` | `b6a32dc444a6295a` |
| `crates/audit-engine` | `aaadfb164447b804` |
| `crates/runtime-gateway` | `e9653c91e3c886e1` |
| `crates/tool-engine` | `7f728ab0dbb4b395` |
| `crates/knowledge-contracts` | `0b4fadb81efb41f2` |
| `crates/plugin-registry` | `c70a7c2affe20157` |

这条的证据意义：五个 workspace 能编过，不是因为偷偷改了业务代码，而是原样搬运 + 只改坐标。

## 四、五条负控

每条都是真改文件、真跑 `cargo check`、取退出码，跑完还原。脚本 `run-negative.sh`，全量记录 `evidence/02-negative.txt`，末行 `NEGATIVE_PASS=5 NEGATIVE_FAIL=0`。

题面要求的三条（GATE NEGATIVE 点名的三项）：

| 负控 | 做了什么 | 期望 | 实际 | 判定 |
| --- | --- | --- | --- | --- |
| NC-A 依赖坐标破坏 | 把 tool-registry 的 domain 依赖 path 改成 `crates/domain-NOT-THERE` | 非 0 | **101** | PASS |
| NC-E 加回 RIP 专有词汇引用 | 在 `tool-registry/src/lib.rs` 末尾追加 `pub fn nc_rip_vocab_probe() -> rtis_core::Engine` | 非 0 | **101** | PASS |
| NC-C 原仓库同命令 | 源仓根 `cargo check -p tool-registry --offline` | 0 | **0** | PASS |

本卡自加的两条（排除另外两种「假通过」）：

| 负控 | 做了什么 | 期望 | 实际 | 判定 |
| --- | --- | --- | --- | --- |
| NC-B 闭包外符号 | 在 `tool-registry/src/lib.rs` 末尾追加一个返回 `tool_engine::ToolEngine` 的函数（tool-engine 不在其闭包内） | 非 0 | **101** | PASS |
| NC-D 抽掉编译期资产 | 把 plugin-registry workspace 的 `schemas/` 移走 | 非 0 | **101** | PASS |

首行错误原文：

```
NC-A  error: failed to load manifest for workspace member `.../core-reuse-compile/tool-registry/crates/tool-registry`
NC-E  error[E0433]: cannot find module or crate `rtis_core` in this scope
NC-B  error[E0433]: cannot find module or crate `tool_engine` in this scope
NC-D  error: couldn't read `crates/plugin-registry/src/../../../schemas/plugin-manifest/v1.json`: No such file or directory (os error 2)
```

`NEGATIVE_PASS=5 NEGATIVE_FAIL=0`。还原后复检 `tool-registry` 与 `plugin-registry` 均 exit 0，负控没留伤口。

五条各自排除一种「假通过」：NC-A 证明失败确实来自依赖坐标（不是别的随机原因）；NC-E 证明「生产代码 0 命中 RIP 词汇」不是靠闭包里偷偷带着 rtis 符号凑出来的——真加一处 `rtis_core::` 引用立刻编不过；NC-B 证明闭包是闭合的（不能偷偷引用外部 crate）；NC-C 证明失败来自搬运动作而非环境；NC-D 证明编译期资产也是可搬运性的一部分（`include_str!` 不会自动跟随 crate 目录）。

## 五、与 CORE 第十四节的逐行对照

### 5.1 五行判定逐条对照

| CORE 行 | CORE 判定 | CORE 给的理由 | 本卡实测 | 差异 |
| --- | --- | --- | --- | --- |
| `:572` | 工具清单注册与校验 → 直接可复用 | 生产代码 0 命中，改依赖坐标即可 | `tool-registry` 冷编 exit 0，`--all-targets` exit 0，17 目录逐字节 SAME | 判定成立；理由需加限定（见 5.2） |
| `:573` | 审计事件流与补偿缓冲 → 直接可复用 | 生产代码 0 命中，仅换动作词表 | `audit-engine` exit 0 / all-targets 0 | 判定成立，无差异 |
| `:574` | 运行节点派发与健康探测 → 直接可复用 | 生产代码 0 命中，反向依赖仅 3 | `runtime-gateway` exit 0 / all-targets 0 | 判定成立，无差异 |
| `:575` | 知识层 trait 契约 → 直接可复用 | 生产代码 0 命中，零反向依赖 | `knowledge-contracts` exit 0 / all-targets 0 | 判定成立，无差异 |
| `:576` | 插件注册 → 直接可复用 | 生产代码 0 命中，仅测试数据含词汇 | `plugin-registry` exit 0 / all-targets 0（需连带 `schemas/`） | 判定成立；漏了一条搬运前提（见 5.3） |

**没有一条「文档说直接可复用、实测编不过」。** 第十四节方向是对的。

### 5.2 修正一：CORE 1.2 的机器口径正则覆盖不到项目自身名（判据设计缺陷）

CORE `:34` 的机器口径是：

```
正则 rtis|red.?team|红队|pentest|vuln|wsw 在 src/ 下非注释生产代码行的命中数
```

这个正则**不含 `rip` 本身**。对一份名叫 RIP 的项目来说，「生产代码 0 命中」是在证明 rip 没写 rtis，不是证明代码里没有 RIP 印记。实测（`evidence/07-vocab-two-regexes.txt`）：

两组数都在**生产代码口径**下取（截到每个文件第一个 `#[cfg(test)]`，跳过以 `//`、`/*`、`*` 开头的行）：

| 口径 | tool-registry | audit-engine | runtime-gateway | knowledge-contracts | plugin-registry | 合计 |
| --- | --- | --- | --- | --- | --- | --- |
| CORE 原口径 `rtis\|red.?team\|红队\|pentest\|vuln\|wsw` | 0 | 0 | 0 | 0 | 0 | **0** |
| 加上 `\brip\b` | 4 | 0 | 0 | 0 | 1 | **5** |

（同一组正则换成**含注释**的全行 `grep` 口径，第一组是 1/0/0/1/3，第二组是 41/1/1/2/5 —— 差额全是注释里的提及。CORE 第十六节列的 1/0/0/1/3 就是这个含注释口径，两者不矛盾。）

五处真实代码命中（`evidence/05-vocab-classified.txt`）：

| 文件:行 | 原文 |
| --- | --- |
| `crates/tool-registry/src/bin/rp-tool.rs:349` | `"run" => "rip.run_tool",` |
| `crates/tool-registry/src/bin/rp-tool.rs:350` | `"status" => "rip.get_run_status",` |
| `crates/tool-registry/src/bin/rp-tool.rs:351` | `_ => "rip.cancel_run",` |
| `crates/tool-registry/src/validate.rs:579` | `if !matches!(origin, "rip-native" \| "opensource" \| "internal-kit") {` |
| `crates/plugin-registry/src/source/mcp_server.rs:80` | `"clientInfo": {"name": "rip-plugin-registry", "version": "0.2.0"}` |

**判定：这 5 处不影响「直接可复用」的结论**（编译通过、只改字面量、不动依赖方向），但 CORE 的「0 命中」表述需要加限定。

可直接抄进 CORE 修订的措辞：

> 生产代码 0 命中 CORE 1.2 口径正则；另有 5 处 `rip` 字面量（`crates/tool-registry/src/bin/rp-tool.rs:349`–`351` 三个 MCP 通道名、`crates/tool-registry/src/validate.rs:579` 的 `provenance.origin` 词表、`crates/plugin-registry/src/source/mcp_server.rs:80` 的 MCP clientInfo 名），不影响可编译性与依赖方向，改名字面量即可。

CORE 第十六节「数据采集口径」建议补一行：

> 词汇命中行数 | `grep -rniE "rtis|red.?team|红队|pentest|vuln|wsw" crates/<c>/src | wc -l`
> **已知盲区**：该正则不含项目自身名 `rip`，故「0 命中」不等于「无 RIP 印记」。复算 RIP 自身印记需另跑 `grep -rnE "\brip\b" crates/<c>/src`（本仓实测五个直接可复用 crate 共 5 处生产代码命中，见 `docs/RIP-CORE-COMPILE-PROOF.md` 第五节）。

这一条是**判据设计的缺陷**，不是被测 crate 的缺陷。CORE 未改，建议写在这里。

### 5.3 修正二：plugin-registry 的可搬运前提漏写了 `schemas/`

CORE `:576` 的理由是「生产代码 0 命中，仅测试数据含词汇」，读起来是不需要任何额外动作。实测：把 `crates/plugin-registry` 单独搬走后编不过——

```
error: couldn't read `crates/plugin-registry/src/../../../schemas/plugin-manifest/v1.json`: No such file or directory (os error 2)
```

原因是 `crates/plugin-registry/src/manifest.rs:30` 用 `include_str!("../../../schemas/plugin-manifest/v1.json")` 在编译期把仓库根 `schemas/` 下的文件编进二进制。这份资产不在 crate 目录里，复制 crate 时不会跟着走。

建议在 `:576` 的理由后加一句：「搬走时须同时复制仓库根 `schemas/`（46 个文件 10704 行）；`crates/plugin-registry/src/manifest.rs:30` 的 `include_str!` 是编译期硬依赖。」

### 5.4 「改依赖坐标即可」的真实含义

CORE `:28` 的三分判据把「直接可复用」定义为「生产代码里没有 RIP 专有词汇，改依赖坐标即可编译」。实测这句话在**字面上成立**：五个 workspace 只改 path 坐标（从源仓 `crates/` 指向副本目录），0 字节业务代码改动，全部编过。

但「改依赖坐标」有两种强度，第六节把两者量开了：

| 强度 | 含义 | 实测代价 |
| --- | --- | --- |
| 弱：换 path | 目标项目也有同名的 `domain` / `database` / `tool-registry` crate，只需把依赖指向自己的副本 | **0 行业务代码**（本卡五个 crate 全部属于这一档） |
| 强：换名字 | 目标项目没有同名 crate，要把 `database` 换成自己的存储 crate | `tool-registry` 8 文件 32 行 + 被改名 crate 自身 5 文件 14 行（第六节） |

建议 CORE 在 1.2 的「直接可复用」判据里点明是哪一档：「改依赖坐标（path 指向目标项目副本）即可编译；若目标项目无同名基础 crate，另计改代码成本，见 `docs/RIP-CORE-COMPILE-PROOF.md` 第六节。」

## 六、换名成本探针（NC-R）

这是本卡的补充实验，CORE 没有对应条目。目的：把「改依赖坐标即可」这句话里的隐藏成本量出来。

做法（`experiments/core-reuse-compile/run-rename-probe.sh`，三段，每段真跑取退出码）：

| 步骤 | 改了什么 | 退出码 | 结论 |
| --- | --- | --- | --- |
| E1 | 只改 `Cargo.toml`：把 `database` 这个 crate 的 package 名与依赖 key 都改成 `datastore`，一行 `.rs` 都不动 | **101** | 光改坐标不够。代码里对 crate 名的硬引用会全断 |
| E2 | 再把 `tool-registry/src/**/*.rs` 与 `database/src/**/*.rs` 里的 `database::` / `use database` 一并替换 | **0** | 改到代码才编过 |
| E3 | 还原后复检 | **0** | 探针无残留 |

E1 的失败明细：29 处 `E0433`/`E0432`（`cannot find module or crate 'database'` / `unresolved import 'database'`）。

E2 的实际改动量（`sed` 口径，只要是 `database` 这个词就替换，含注释与测试行）：

| 被改文件集合 | 文件数 | 行数 |
| --- | --- | --- |
| `tool-registry/src/` | 8 | 32 |
| `database/src/`（被改名 crate 的 self-reference） | 5 | 14 |

同口径的静态复算（`evidence/09-swap-cost.txt`，用 `\b(database|domain)::` + `use database|domain` 且排除注释与测试）：`tool-registry` 是 8 文件 28 行，比上面的 32 行少 4 —— 差额是纯注释里提到 `database` 的行，`sed` 替换会连带改掉它们，实际手改时可以不动。两个数分别是「机械替换的下界」与「机械替换的实际动作量」，都在 8 文件量级。

连跑三次，三段退出码与上述计数**完全一致**（101 / 0 / 0，29 处，8 文件 32 行，5 文件 14 行），探针确定性可复现。

另有一条与它互证的静态统计（`evidence/09-swap-cost.txt`）：把 `database` / `domain` 全部换成目标项目自有 crate 时，五个直接可复用 crate 的**全量**改动面是 12 文件 44 行——

| crate | 文件数 | 行数 | 涉及文件 |
| --- | --- | --- | --- |
| `tool-registry` | 8 | 28 | `src/store.rs`(14), `src/bin/rp-tool.rs`(5), `src/catalog.rs`(2), `src/error.rs`(2), `src/hash.rs`(1), `src/jsonschema_lite.rs`(1), `src/lib.rs`(1), `src/validate.rs`(2) |
| `audit-engine` | 1 | 2 | `src/lib.rs`(2) |
| `runtime-gateway` | 3 | 14 | `src/health_store.rs`(9), `src/lib.rs`(4), `src/heartbeat.rs`(1) |
| `knowledge-contracts` | 0 | 0 | — |
| `plugin-registry` | 0 | 0 | — |
| **合计** | **12** | **44** | |

注意 `plugin-registry` 对 `database`/`domain` 的耦合面是 **0**（它的 `[dependencies]` 只写 serde/serde_json/serde_yaml_ng + tool-registry），`knowledge-contracts` 只依赖 `domain` 且耦合符号仅 `domain::error`。

结论要分两句说，不要混：

1. **能编过**：CORE 说的「改依赖坐标即可」在字面上成立，五个 crate 都只换 path 就编过。
2. **改名有成本**：若目标项目要换掉存储 crate 的名字，`tool-registry` 要改 8 文件 32 行，被改名的 `database` 自身还要改 5 文件 14 行；五个 crate 全量换 `database`+`domain` 是 12 文件 44 行。

## 七、可复算命令

按本节逐条重跑，应得到第三节与第四节的退出码。

### 7.1 重建五个 workspace

```bash
cd /media/emo/code/pensting/rip-core/experiments/core-reuse-compile
./make-workspaces.sh                 # 五个全建
./make-workspaces.sh tool-registry   # 只建一个
```

预期：每个 workspace 生成 `Cargo.toml`（members 数见第三节）、`.cargo/config.toml`、`COPY-MANIFEST.txt`，以及复制进来的 `crates/` 树。

### 7.2 五个 crate 冷编

```bash
cd /media/emo/code/pensting/rip-core/experiments/core-reuse-compile
COLD=1 ./run-all.sh; echo "FIVE_CRATES_EXIT=$?"
```

预期：`FIVE_CRATES=all-pass`，`FIVE_CRATES_EXIT=0`，五个 crate 各自 `-> exit 0`。
不写 `COLD=1` 则复用各自 `target/`，退出码相同但耗时更短。

单独复算某一个：

```bash
cd /media/emo/code/pensting/rip-core/experiments/core-reuse-compile/tool-registry
cargo check --offline; echo "exit=$?"
cargo check --offline --all-targets; echo "exit=$?"
```

### 7.3 五条负控

```bash
cd /media/emo/code/pensting/rip-core/experiments/core-reuse-compile
./run-negative.sh; echo "NEGATIVE_EXIT=$?"
```

预期：`NEGATIVE_PASS=5 NEGATIVE_FAIL=0`，`NEGATIVE_EXIT=0`，五条判定全 PASS（NC-A 101 / NC-B 101 / NC-C 0 / NC-D 101 / NC-E 101）。

### 7.4 逐字节复核

```bash
cd /media/emo/code/pensting/rip-core/experiments/core-reuse-compile
for ws in tool-registry audit-engine runtime-gateway knowledge-contracts plugin-registry; do
  for d in "$ws"/crates/*/; do n=$(basename "$d")
    a=$(cd "$d" && find . -type f | LC_ALL=C sort | xargs -r sha256sum | sha256sum | cut -c1-16)
    b=$(cd "../../crates/$n" && find . -type f | LC_ALL=C sort | xargs -r sha256sum | sha256sum | cut -c1-16)
    [ "$a" = "$b" ] && echo "SAME $n" || echo "DIFF $n"
  done
done | sort | uniq -c
```

预期：8 行 `SAME`，逐项累加 17 项（database 4、domain 5、tool-registry 3、tool-engine 1、audit-engine 1、runtime-gateway 1、knowledge-contracts 1、plugin-registry 1），`DIFF` 0 项。与 `evidence/12-final-state.txt` 一致。

### 7.5 词汇双正则复算

生产代码口径（与 5.2 同口径，用本卡自带的扫描器）：

```bash
cd /media/emo/code/pensting/rip-core/experiments/core-reuse-compile
python3 tools/vocab_scan.py        # 生产/测试分离的逐条命中
python3 - <<'PY'
import pathlib, re
REPO = pathlib.Path("/media/emo/code/pensting/rip-core")
CR = ["tool-registry","audit-engine","runtime-gateway","knowledge-contracts","plugin-registry"]
CFG = re.compile(r"^\s*#\[cfg\(test\)\]")
def comment(s):
    s = s.strip(); return s.startswith(("//","/*","*"))
for label, rx in (("CORE 原口径", re.compile(r"rtis|red.?team|红队|pentest|vuln|wsw", re.I)),
                  ("加 \\brip\\b",  re.compile(r"\brip\b|rtis|red.?team|红队|pentest|vuln|wsw", re.I))):
    print(f"== {label}")
    tot = 0
    for c in CR:
        n = 0
        for f in sorted((REPO/"crates"/c/"src").rglob("*.rs")):
            lines = f.read_text(errors="replace").splitlines()
            cut = next((i for i,l in enumerate(lines) if CFG.match(l)), len(lines))
            n += sum(1 for l in lines[:cut] if not comment(l) and rx.search(l))
        print(f"  {c:22s} {n}"); tot += n
    print(f"  TOTAL={tot}")
PY
```

预期：第一组五个全 0，`TOTAL=0`；第二组 `tool-registry` 4、`plugin-registry` 1、其余 0，`TOTAL=5`。

含注释的全行 `grep` 口径（CORE 第十六节那一列）：

```bash
cd /media/emo/code/pensting/rip-core
for c in tool-registry audit-engine runtime-gateway knowledge-contracts plugin-registry; do
  printf '%-22s %s\n' "$c" "$(grep -rniE 'rtis|red.?team|红队|pentest|vuln|wsw' crates/$c/src | wc -l)"
done
```

预期：1 / 0 / 0 / 1 / 3（与 CORE 第十六节表一致）。

### 7.6 换名成本探针（NC-R）

```bash
cd /media/emo/code/pensting/rip-core/experiments/core-reuse-compile
./run-rename-probe.sh; echo "PROBE_EXIT=$?"
```

预期：`PROBE_E1_EXIT=101`、`PROBE_E2_EXIT=0`、`PROBE_E3_EXIT=0`、`PROBE_E1_E0433=29`、`PROBE_E2_FILES=8 PROBE_E2_LINES=32`、`PROBE_E2_SELF_FILES=5 PROBE_E2_SELF_LINES=14`，`PROBE_EXIT=0`。
探针会先重建 workspace，所以可以任意次重跑，结果一致。

### 7.7 数据采集口径（本卡新增项）

| 数字 | 采集命令 |
| --- | --- |
| 复制量（闭包口径） | `find <ws>/crates -type f -not -path '*/target/*' -not -name 'Cargo.lock' \| wc -l`，行数把 `wc -l` 换成 `xargs -0 cat \| wc -l` |
| 编译退出码 | `( cd <ws> && cargo check --offline ) > log 2>&1; echo $?`（不经管道，避免取到 tee 的退出码） |
| 编译单元数 | `grep -cE '^\s+(Compiling\|Checking)' log` |
| 目录聚合指纹 | `cd <dir> && find . -type f \| LC_ALL=C sort \| xargs sha256sum \| sha256sum` |
| 生产代码命中（排除注释与测试模块） | 逐行判定：截到每个文件第一个 `#[cfg(test)]`，跳过以 `//`、`/*`、`*` 开头的行 |
| 换名成本 | 三段探针，见 7.6 |

## 八、已知局限

1. **只验「能编译」，未验「能跑测试」**。`--all-targets` 通过表示 `tests/` 也能编，但不代表测试断言能通过——`crates/tool-engine/tests/` 有 10680 行、`crates/runtime-gateway/tests/` 有 1338 行，其中不少需要 RIP 的数据库夹具与导出文件（CORE 15.1 第 3、4 条已提）。要验到「搬走后测试全绿」是另一张卡的量级。
2. **只验「离线 `cargo check`」，未验「联网 `cargo build` 出二进制」**。`--offline` + `vendor/` 排除了网络变量，也意味着没有验证 vendor 之外的 registry 依赖解析。若目标项目不 vendor，首次拉取依赖的坑本卡没覆盖。
3. **只验五个「直接可复用」crate，未验「抽 trait 后可复用」的七项与「不建议复用」三项**。后两类按定义要改代码或重写，编译验证的前提不成立。
4. **换名探针只在一个 crate 上做**（`tool-registry`，因为它是五个里改动面最大的）。其余四个的同口径成本见 `evidence/09-swap-cost.txt` 的静态统计，未逐 crate 做三段探针实跑。
5. **`plugin-registry` 的 `schemas/` 依赖是本卡实证发现的**，不排除其它 crate 也有未登记的编译期资产依赖；本卡只对五个 workspace 的失败面做了覆盖（NC-D），没有全仓普查 `include_str!` / `include_bytes!`。
6. **产物 1.2G 编译缓存留在 `experiments/core-reuse-compile/*/target/`**，已在 `experiments/core-reuse-compile/.gitignore` 里忽略（`*/target/`、`*/Cargo.lock`），不进交付清单。删掉不影响可复算性（重新跑 7.2 即可）。

## 九、证据清单

全部在 `experiments/core-reuse-compile/evidence/`：

| 文件 | 内容 |
| --- | --- |
| `00-baseline-notouch.txt` | 开工时的九份只读文档 sha256 基线 |
| `01-five-crates.txt` | 五个 crate 冷编逐项结果 + 原始退出码（含后补的口径说明） |
| `02-negative.txt` | 五条负控的命令、期望/实际退出码、首行错误、还原复检 |
| `03-byte-identity.txt` | 17 个被复制目录对源仓的聚合 sha256 |
| `04-vocab-scan.txt` | 生产代码与测试代码的词汇扫描（宽口径，含 `rip`） |
| `05-vocab-classified.txt` | 26 条命中拆成代码 5 条 + 注释 21 条 |
| `06-all-targets.txt` | 五个 crate 的 `--all-targets` 结果 |
| `07-vocab-two-regexes.txt` | CORE 原口径 vs 加 `\brip\b` 的两组计数 |
| `08-coupling-surface.txt` | 五个 crate 对 `database`/`domain` 的符号耦合面 |
| `09-swap-cost.txt` | 换存储 crate 的静态改动量（12 文件 44 行） |
| `10-scope.txt` | GATE SCOPE 取证（九份只读文档指纹、crates/ 未触碰、`target/` 已忽略、增量归属表） |
| `11-rename-probe.txt` | NC-R 三段换名探针（101 / 0 / 0，29 处、8 文件 32 行、5 文件 14 行） |
| `12-final-state.txt` | 交付前最后一轮复检（5×`--all-targets` 0 + 17 目录 SAME） |
| `13-copy-size.txt` | 闭包口径的复制量 |

脚本：`make-workspaces.sh`、`run-all.sh`、`run-negative.sh`、`run-rename-probe.sh`、`tools/vocab_scan.py`。
