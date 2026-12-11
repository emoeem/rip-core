# E10 生产就绪矩阵（Production Readiness Matrix）

- 审计对象：`/media/emo/code/pensting/rip-core`，HEAD `619949d0fd1777a48dfefdd681a67f11ed7eefae`，工作树 7 项未提交（见 §0）。
- 依据：`docs/RIP-CORE-REMAINING-TASKS-EXECUTION-PLAN.md` §13「E10 生产就绪矩阵」（第 396–413 行，12 个领域）+ §16「最终验收清单」（第 497–530 行，5 组 21 条）。
- 性质：**只读审计**。未修改 `crates/`、`web/`、`workers/` 下任何源码，未做任何 git 写操作。
- 时间：2026-12-11（Asia/Shanghai）。
- 证据口径：每条只写**本次实跑**的命令与关键输出行，或代码/文档的 `文件:行`；沿用历史报告时明确标「文档记录、本次未复跑」。
- **增量声明（E2）**：§1–§7 是审计当日（HEAD `619949d0`）的快照，**不随后续提交变动**；
  之后的新事实一律进 §8（P11 增量，当前基线 `c8b10b23`）。两类内容不混算，也不互相覆盖。
- 平台与「不支持」口径见 `docs/phase10/SUPPORT-AND-UNSUPPORTED.md`（D4/R12/A3）。

## 0. 审计时的工作树状态（影响所有「通过」判定的前提）

```
$ git status --short
 M .github/workflows/ci.yml
 M crates/rtis-kit/Cargo.toml
 M crates/rtis-search/Cargo.toml
 M deny.toml
 M docs/SESSION-HANDOFF.md
?? docs/phase9/DEPENDENCY-GOVERNANCE.md
?? scripts/tests/test_dependency_policy.py
```

环境能力边界（决定了后面「未在本机复现」的清单）：

| 能力 | 实测 | 影响 |
| --- | --- | --- |
| Podman | `podman --version` → `Failed to obtain podman configuration: set sticky bit on: chmod /run/user/1000/libpod: read-only file system` | 全部容器/执行隔离用例无法跑 |
| PostgreSQL | `pg_isready` → `/run/postgresql:5432 - 没有响应`；`RP_TEST_PG_DSN` 未设置 | 全部 PG 侧用例无法跑（本机仅有 psql 18.7 客户端） |
| 网络 | 离线审计 | 远程 Git consumer、CVE 库刷新无法验证 |

---

## 1. §16 最终验收清单（21 条）

| 编号 | 验收项 | 状态 | 证据 | 缺口 | 下一动作 |
| --- | --- | --- | --- | --- | --- |
| A1 | Kernel/Domain/App 边界与依赖方向成立（无循环、无下穿、领域无核心外泄） | 通过 | `python3 scripts/arch_three_way_check.py` → `RESULT: PASS, violations=0`（exit 0）；`arch_dep_check.py` → `packages=32 crate-edges=122 rule-violations=0 carried=0 new=0 stale-baseline=0`；`arch_domain_coupling_check.py` → `violations=0` | 三个检查器的基线是「当前快照」，无外部独立复核 | 把这三个脚本从 python-workers job 的「自测」提升为实跑（见 C4） |
| A2 | Runner / Context / Plugin Ingestion / Retrieval / Report / Media 各有稳定 contract 与可替换 Adapter | 部分 | **做了的**：`crates/runner-contracts`、`context-contracts`、`knowledge-contracts`、`report-contract`、`retrieval-fusion`、`tool-state-machine` 均为独立包；`impl RunnerV2` 在 `crates/tool-engine/src/runner.rs:463`（PythonWorkerAdapter）、`:549`（PythonWorkerRunner）；检索两 Adapter 由 `retrieval-fusion` 统一；`context-broker` 有 `assemble_contract` 12 用例（实跑 pass）。**没做的**：`RunnerOrchestrator` 仍被 `adapter/native_rust.rs:1679`、`adapter/podman_host.rs:888` 直接调用，native/podman **未实现 RunnerV2 trait** → 未做到「Port 唯一」；Media/Document 通道属 E6 未实现 | ①RunnerV2 只覆盖 1/3 Adapter；②Media 通道缺位；③typed v2 request schema 未完成（`docs/RIP-CORE-IMPLEMENTATION-STATUS.md` §三） | 后续批次 E5 收尾：native/podman 走 RunnerV2，Media 通道随 E6 |
| A3 | 公开 contract 有版本、错误语义、MSRV、feature 矩阵、平台矩阵与兼容策略 | 部分（错误码统一已收口；稳定性分级与平台矩阵仍缺） | 本轮补齐三块：①**许可证从「读不到」变成「可核对」**——根 `[workspace.package]` 加 `license = "UNLICENSED"`（内部专有，非开源声明）+ `LICENSE` 正文，`rp-api inventory` 支持字段缺省继承（34 个 crate 谁都没写 `.workspace = true`，之前 license 列全 `-`），新增 `--require-license` **门禁**（缺一个就 exit 1，已进 CI）；②`docs/api/API-INVENTORY.md` + `api-inventory.json` 入库（41 crate × 版本/MSRV/许可/publish/stability/依赖数/pub 条目/features）；③新增 `docs/api/CONTRACT-MATRIX.md` 把版本/MSRV/许可/稳定性/签名基线/feature/平台/错误语义/兼容策略九个维度各自指到唯一权威来源。`rp-api snapshot --check` → `public API baseline OK (4 crates)`，`inventory --require-license` → `license 声明齐备（41 个 crate）` ④**跨 crate 统一错误码（本轮收口）**：新 crate `error-codes` 提供码空间 `rip.<域>.<枚举>.<变体>`（248 条，覆盖 21 域 / 37 个 `pub enum *Error`）+ 8 类处理语义（`Class::http_status` / `retryable` 单点定义）+ `rp-error-codes {list,show,stats,markdown}` 查询器；真源是源码、码表是生成物，`scripts/generate_error_catalog.py --check` 作为**门禁⑥**进 `verify_gates.py` 默认集与 CI；`scripts/tests/test_error_catalog.py` 7 例（含「篡改类别即红/删条即红/未登记域即红」三条负控）实测通过；文档 `docs/api/ERROR-CODES.md`。 | `stability` 全仓 `experimental`（4 个承诺包也未 stable，缺语义级破坏检测）；平台只有 Linux x86_64；各 crate 的 `thiserror` 枚举未改成走统一类型（需逐 crate 接 `From`，按需推进） | 稳定性分级需先有语义级破坏检测机制；平台矩阵需真机 macOS/Windows/aarch64 记录 |
| A4 | DB / Domain / Kernel 无不合理类型泄漏，每张写入表 owner 唯一 | 通过 | `python3 scripts/kernel_type_leak_scan.py --check` → `KERNEL_LEAK_SCAN=PASS 37 files in 6 crates, 11 forbidden tokens, 0 leaks`；`python3 scripts/f2_contract_check.py ownership` → `26 张有写入方知识表全部声明归属，9 处已登记违规未扩散，覆盖 26/26` | 泄漏扫描的词表与文件集是自定范围（37 文件 / 6 crate），未覆盖全仓 | 扩词表并纳入 CI 实跑 |
| B1 | Runner crash / timeout / cancel / race / replay / artifact 全套 conformance | 通过 | `cargo test --offline -p tool-engine --test security_matrix --test runner_conformance --test trace_correlation_p7_5` → exit 0；`runner_conformance` **13 passed**，`security_matrix` 7 passed，`trace_correlation` 3 passed（合计 23） | 仅 Python 侧 Runner 覆盖；native/podman 无同类 conformance（与 A2 同因） | 随 RunnerV2 收敛补齐 |
| B2 | Context budget / 权限 / 缓存失效 / **跨 workspace** conformance | 已做 | **做了的**：`cargo test --offline -p context-broker --test assemble_contract --test cache_invalidation --test policy_estimate` → exit 0，12 + 10 + 13 = **35 passed**（预算截断、缓存失效、策略估算都真跑绿）。**2026-12-11 补（跨 workspace 已收口）**：`grep -rn workspace_id crates/context-broker/src` **65 处命中**（`workspace.rs` / `manifest.rs` / `assemble.rs` / `fold.rs` / `bin/rp-context-econ.rs`）；`cargo test --offline -p context-broker --test workspace_isolation` → **5 passed / 0 failed**：`same_workspace_round_trip_still_works`、`cross_workspace_manifest_read_is_rejected`、`cross_workspace_expand_is_rejected`、`workspaces_do_not_see_each_other_in_store_layer`、`legacy_entrypoint_lands_in_default_and_is_not_readable_elsewhere`。跨 workspace 读 fail-closed（`not found`，不泄漏存在性）；`038_context_workspace_scope.sql` 给三表补列并回填历史行。 | 无（装配面隔离、预算、失效三类证据齐）；边界见 ADR-004：目录类表（search_index_doc 等）按设计不隔离，隔离落在执行与结果回填 | 无（若未来支持租户自建工具/插件，需新 ADR 并给目录表加列重建索引——见 ADR-004 §1） |
| B3 | Plugin parser / source / license / provenance / dry-run / 批次原子性 conformance | 部分 | **做了的**：`cargo test --offline -p plugin-runtime` 中 `deps_cycle_and_missing` 8 passed、`knowledge_ingest_provenance` 6 passed（含 `ingest_pipeline_provenance_and_idempotence`，断言 "all rows carry provenance"）、`knowledge_source_store_port` 4 passed、`layout_relocatable` 5 passed、`sk1/sk2/sk3` 各有 4/4/6 例；`trust_gate_and_window` 5 例。**没做的**：parser registry / Collector 中性化、Store conformance suite 未完成（状态文档 §三）；`plugin-runtime` 的 `lifecycle_full_path` 当前 **1 failed**（`migration_009_idempotent_on_file_copy`，见 R2） | 入主库链路有证据；「可替换 parser」这一层还是单一实现 | 后续批次 E3：parser registry |
| B4 | Retrieval SQLite/PG 权限与分页 parity、固定语料质量门 | 未做（依赖 E4） | 计划 §13 把 PG parity 归 E4。**2026-12-11 复测**：本机装好 postgresql 18.7 后，`initdb` 独立集群（端口 55432，`-A trust`，数据目录在仓库内 `.pgdata/`、已 gitignore）可起可连；但 `cargo test -p intel-db --test phase7_maintenance` 在 `run_migrations` 处失败——`migrations_pg/V0001__extensions.sql` 要 `CREATE EXTENSION vector / pg_search / pg_jieba`，系统包只有 `pgvector`（且本机 `sudo` 不可用：`/etc/sudo.conf` 属主 65534 + `no_new_privs`），`pg_search`/`pg_jieba` 在 Arch 仓库无包；CI 用的是自建 `rip-pg17` 镜像（`containerfiles/rip-pg17` 自带两扩展），本机 docker/podman 守护进程不可用 | PG parity 与固定语料质量门仍不存在；本地 PG 集成必须靠容器或自编扩展，本机不具备 | 有 docker 的机器上直接照 CI 的 `containerfiles/rip-pg17` 起容器复跑（命令见 `.github/workflows/ci.yml` PG job） |
| B5 | Report Renderer 与 Document/Media 输入安全、端到端 | 部分 | **做了的**：`cargo test --offline -p report-engine` → **48 passed** exit 0（`html_escape` 5、`pdf_render` 4、`docx_render` 5、`qc_gates` 6、`qc_negative` 5、`sarif_structure` 5、`negative` 9、`consistency` 7、lib 2）——渲染与转义、QC 门、负向输入都有真跑证据。**没做的**：Document/Media 输入通道（E6）未实现，无端到端 | 渲染器自身绿，但「输入安全」的另一半（不可信文档/媒体）没有入口 | 后续批次 E6 |
| B6 | 数据迁移、并发、幂等、审计、备份恢复有实测证据 | 部分 | **做了的**：备份恢复 `crates/database/tests/backup_restore.rs` 5 个 `#[test]`（013/033 迁移回滚、受控损坏恢复、篡改成员拒绝）；**并发与幂等现在是实测过的**：`scripts/tests/test_idempotency_and_concurrency.sh` → PASS，①归档/恢复幂等：同一归档两次恢复的目标库 sha256 逐字节一致、覆盖式恢复幂等、backup 期间源库零写入；②并发写：8 个 `rp-workflow run` 并发打同一库 → 8/8 `succeeded`、40 节点行、24 `tool_run`、台账 24 条 end、零 `database is locked`。该演练同时抓出并修掉一个真缺陷：`Pool::with_tx` 用 DEFERRED 事务导致锁升级绕过 busy_timeout（8 并发 4 个随机失败），改 `BEGIN IMMEDIATE` 后负控转绿（`2517bae9`）。**没做的**：PG 侧并发与迁移仍只能在 CI 的 postgres job 验（本机无 PG 服务，见 B4 行）；迁移幂等的历史红灯（037 计数断言）已在前批修掉，但 PG 迁移重放无本机证据 | 并发写路径有 IMMEDIATE+WAL 兜底；PG 侧仍空 | 后续在 PG job 里补 8 并发同款演练 |
| C1 | 全新 CARGO_HOME + 固定远程 Git revision 的消费者验证 | 已做 | `scripts/core_remote_git_consumer_smoke.sh [REV] [REMOTE_URL]`：消费者用 `git = "https://github.com/emoeem/rip-core", rev = <SHA>` 钉定 `runner-contracts` / `tool-state-machine` / `retrieval-fusion`，全新空 CARGO_HOME 解析，断言 `Cargo.lock` 恰好 3 处 `git+<REMOTE>`、含 `rev=<SHA>`、无 `path = "` 源，再 `cargo test --offline --locked` 重放。实测（rev=`e8d576a5`）：`Locking 14 packages` → `OK: 3 个 git 源，无 path 源` → `1 passed` → `PASS`。证据记在 `docs/RIP-CORE-EXTERNAL-CONSUMER-PROOF.md` §3.2 / §4.2；CI 挂成 `remote-consumer` job（`${GITHUB_SHA}` + `${GITHUB_REPOSITORY}`），验的是「本提交在 GitHub 上可被 git 依赖拉取并离线重放」 | 仍不覆盖：crates.io 发布、分支/tag 浮动钉定（不推荐）、其余候选模块的外部集成 | 无 |
| C2 | 每个独立包资源完整、解包后可独立构建 | 已做（4 个独立包 + workspace 全 41 个 crate 的依赖闭包，两套判据都有负控） | **做了的**：`retrieval-fusion`/`tool-state-machine`/`report-contract`/`runner-contracts` 四个 `cargo build --offline --manifest-path` → 4/4 `Finished`；`scripts/core_compile_asset_audit.py` → `CORE_COMPILE_ASSETS=PASS`（39 条生产 include 引用）。`scripts/check_crate_standalone.sh` 把 4 个包各拷出仓库（删 target/、带 `Cargo.lock`、软链 `vendor/`、写 `.cargo/config.toml`）再 `cargo build --offline` → **4/4 PASS**；负控：挪走 `crates/report-contract/schemas/report-ir/report-ir-v1.schema.json` → exit 101（PASS=3 FAIL=1）。**2026-12-11 第二阶段（workspace 内 36 个 crate）**：新增 `scripts/check_workspace_crates_standalone.sh` + `scripts/lib_collect_external_resources.py`——按 path 依赖闭包整组解包、合成只含闭包的 workspace 根清单（抄 `[workspace.package]` 与闭包内 `[workspace.dependencies]`，含 4 个 `exclude` 包）、带锁+vendor，`cargo build --offline --workspace`。实测：默认样本组 12 crate **PASS=1 FAIL=0**；`--all` 全 **41** crate 闭包 **PASS=1 FAIL=0**；负控 `--no-external`（不补包外资源）→ report-engine exit 101。**顺带量出 30 个「包外真源」**：`schemas/`（sarif / document-ir / plugin-manifest / research-capability×14 / verification×5 / workflow）、`manifests/`（2 个 tool + 1 个 plugin）、`migrations/030_wsw_ws_frame.sql`、`migrations_pg/`（refinery `embed_migrations!` 整目录）。已接进 CI 的 Rust job；判据/清单/负控见 [`C2-PACKAGING-SELF-CONTAINED.md`](C2-PACKAGING-SELF-CONTAINED.md)。 | 「包外真源 30 个」是既有设计（编译期内嵌保证离线可构建），本次只是**把它量出来并显式补齐**，不是新缺口；要真正消除得把资源挪进各自包内或改 `cargo package` 分发，属发布形态决策。 | 若要覆盖 `--all` 全量，改为 nightly 跑（约 10+ 分钟）；PR 里保持默认样本组。 |
| C3 | 公共 API 稳定性（基线/inventory/对外承诺） | 已做 | 工具 `crates/api-inventory`（bin `rp-api`：`inventory` / `snapshot --write|--check`，CI 每次 PR 跑 `--check`）；基线 `docs/api/public-api-baseline.txt` 覆盖 4 个对外 crate（report-contract / retrieval-fusion / runner-contracts / tool-state-machine，见 `## ` 段）；**对外承诺**落 `docs/api/API-COMPATIBILITY-POLICY.md`：承诺范围（4 个契约级 crate，其余是内部实现）、`0.y.z` 语义、漂移三步处理（改基线+CHANGELOG+消费者冒烟）、明确不承诺项（行为细节/内部 crate/预发布）；消费者形态由 `scripts/core_remote_git_consumer_smoke.sh` 冒烟（3 处 git 源、无 path 源） | 签名基线看不到行为级破坏（`--check` 只能抓声明面）；`--write` 是基线唯一写入口，手改会被覆盖 | 方法级行为契约留待各 crate 集成测试（R12/G 系列） |
| C4 | CI 全部门禁通过，SKIP 有理由与替代验证 | 部分 | **本地全绿（2026-12-11 最新一轮）**：`cargo test --offline --workspace` 零失败（含新增 `api-inventory`）；`cargo clippy --workspace --all-targets -- -D warnings` 干净；`cargo fmt --all -- --check` 干净；`verify_gates.py` → **4/4 PASS**（api-inventory 已补登 `layers.json` L0，R-CRATE-UNKNOWN 已消）；`arch_three_way` / `arch_dep_check` / `arch_domain_coupling` / `f2_contract_check` / `core_compile_asset_audit` / `kernel_type_leak_scan`（37 文件 0 泄漏）/ `file_size_audit --check --ratchet`（2319 files, 66 warn, 23 error-level, none over policy——E9.1 三次拆分后棘轮回绿：rp-admin 1663→1258、native_rust 2098→1885、rp_server 9936→9932、handoff 1509→1493）；7 个 python 门禁测试脚本 OK。**没做的**：①真 CI 未跑——本地 26+ 提交无法 push（见下），CI 绿只有历史提交的证据；②`cargo fmt --check` 与 workspace test 现已本地可复现通过，但「CI 与本机等价」仍需真跑一次；③Playwright 视觉门禁与 PG 服务类 job 在本机不可复现（无浏览器/无 PG 服务） | 本地门禁全绿且可复现；缺的只剩「真 CI 跑一遍」 | 人工解除 push 阻塞：`sudo chown root:root /etc/ssh/ssh_config.d/*.conf` 或用有效 GitHub token 后 `git push origin main` |
| D1 | 部署升级与回滚 | 部分（机制已演练，真机未验） | 新增 `rp-admin migrate --db PATH [--dir DIR] [--check]`（走既有 `database::migrate::migrate`，`--check` 只报待执行）+ `scripts/upgrade_rollback_drill.sh`：**真迁移文件造 v41 旧库 → 备份 → 升到 v42 → 断言 `api_key.expires_at`/`ix_api_key_expires` 在场 + 真起 `rp_server` 200 → 从归档回滚 → 签名逐字节回到 v41 + 列消失 → 服务仍 200**，11/11 PASS；`cargo test -p database --lib` 30 passed（含 migrate 解析 3 条，其中一条守「默认必须是 apply 不是 check」）；`docs/operations/UPGRADE-ROLLBACK-DRILL.md` | **离线升级口径**（在线升级/双写未做）；**迁移不可逆**——回滚完全依赖升级前那次备份；真机 `systemctl stop` 的优雅退出窗口未验 | 部署窗口内做一次真机升级（含 `TimeoutStopSec` 实测）；若未来有破坏性迁移，需补 down 脚本或明确「只前进不后退」 |
| D2 | 监控/日志/trace/告警/容量/压力测试 | 部分（尾部与 soak 载具已就位） | **容量结论已出**：新增 `docs/phase10/CAPACITY-MODEL.md`，用两个数据点（20k：2.54s/14.1MiB；100k：13.18s/71.0MiB）判线性——吞吐 7 874→7 588 dispatch/s（5 倍工作量掉 3.6%，无累积退化），内存 (71.0−14.1)/(100k−20k)=0.711 MiB/1k 次，20k 预测 14.2 对照实测 14.1（差 0.7%）→ 按**行数**线性、不是泄漏；折算 0.73 KiB/次；给单进程安全水位 ≈2 200 dispatch/s（30% 水位、3 倍余量）、1M 次 ≈730 MiB、撞 `MemoryMax=2G` ≈2.7M 次；soak 载具已进 CI（20k 一档，断言 SOAK 行存在 + 零失败，防 `#[ignore]` 长期腐坏）；**7.6k/s 是 debug + 内存 SQLite + 假 Runner，不得当 SLA**；不含真实跨进程 Runner、不含读路径（与写路径争 `max_connections=4`）；0.73 KiB/次是当前 schema 的写入放大，schema 变更后须重跑两个点再外推 | 要对外报 QPS 必须先跑 release + 真 Runner；要扩写面按 workspace 分库/分进程，不是调大 MemoryMax | 后续批次 E9（需监控栈与长稳压测窗口） |
| D3 | 故障恢复/备份恢复/RPO/RTO/灾备演练 | 部分（本地链路已实跑） | **RPO/RTO 有数字了**：新增 `docs/operations/RPO-RTO.md`，3.75MB 库 5 次样本——`backup` 中位 85ms（23ms/MB）、`verify-archive` 12ms、`restore` 14ms（4ms/MB），恢复全程含校验≈100ms；RPO 由备份**频率**决定而非恢复速度，而仓库里还没有 timer，所以当前 RPO=「距上次手工备份」不可承诺；RTO 分解为「发现+决策+取件+100ms」，前三段是人的时间（压 RTO 的杠杆在 runbook 不在恢复命令）；**RPO 有了制品**：`containerfiles/systemd/rp-backup.service` + `.timer`（每 15 分钟 `:00/:15/:30/:45`，`Persistent=yes` 停机补跑，`backup → verify-archive → latest.tar 软链 → reten-archive` 串在一条 ExecStart 里），`scripts/check_systemd_unit.sh` 扩到 **40 PASS** 断言节拍可解析/指向正确/含自校验与保留策略/不以 root 带 capability；**timer 只是制品，没装到任何机器**（要 root）——装上之前 RPO 仍等于「距上次手工备份」；1GB 级线性未验；异地取件未验 | 部署窗口 `systemctl enable --now rp-backup.timer` 后再复核 RPO 口径；异地一份另立卡 | 需一台可 ssh 的远端主机（E9/D3） |
| D4 | 所有生产矩阵有证据；未验证能力标注「不支持」 | 已做 | 本文件给出 33 行矩阵（A/C/D/E 全域），每行四列固定：状态 / 已有的证据（含 `cargo test` 用例名与 `file:line`）/ 缺口 / 后续批次；「未验证能力 = 明确标注不支持」落在 `docs/phase10/SUPPORT-AND-UNSUPPORTED.md`：§1 只声明一个已验证平台（CachyOS / x86_64 / Rust 1.99.1 / Python 3.14.10 / 内嵌 SQLite，另一行写 CI 的 8 个 ubuntu-latest job），§2 是 8 条「明确不做，不是没做完」的不支持声明（含 1 条「未支持（暂缓）」并写明暂缓理由）（每条带理由，例如「恢复期的在线写入」指向 `docs/phase10/BACKUP-DRILL-EVIDENCE.md` §4），§4 写维护规则（新增不支持必须写设计或环境事实，不能写「时间不够」） | 矩阵中 D1/D2/D3/R10 等行仍是「部分」，因为这些行缺的是**外部环境**（PG 服务、异地备份主机、告警栈），不是缺证据形式——这类缺口已在「缺口」列点名具体命令与所需参数 | 无 |
| E1 | 所有 P1 阶段完成并有证据 | 未做 | `docs/RIP-CORE-IMPLEMENTATION-STATUS.md` §三 明确列出未完成项：七模块独立消费者验证（部分）、DB/领域解耦（未完成）、Core 稳定 API 与兼容策略（未完成）、Git 依赖/发布供应链（部分）、生产就绪审计（未完成）；本次实测 `cargo test --workspace` 有多 suite 失败（§3） | P1 没完成，且当前工作树带红 | 按 §3 清单逐条修 |
| E2 | 最终报告已更新到当前 revision | 已做（报告已落到 HEAD `8d4b8919`） | 新增 `docs/phase10/PRODUCTION-READINESS-REPORT-2026-12-11.md`：①矩阵 33 项按状态计数（通过 4 / 已做 6 / 部分 20 / 未做 3），对比审计基线 `619949d0` 的 4/23/6；②「12-01 之后真正变了的十件事」逐条给可重跑命令；③23 个未结项按**卡在哪**分类——环境不可得（B4/D3/R10/R7/R1 剩余/D1 剩余）、未做的设计决策（R2 down 脚本与在线迁移、A3 统一错误码、R3 隔离授权模型、R11 canary 与单库冲突）、复合项（E1/E2/B6）；④复现脚本块；⑤与矩阵/`SESSION-HANDOFF` 的边界，并写明「一项转已做要同时改矩阵该行与报告 §1 计数」以堵住再次脱节 | 报告本身会随代码过期——它的寿命只到下一次 batch 收口 | 每个 batch 结束重跑 §4 的脚本并更新计数 |
| E3 | 用户批准后才 commit / push | 通过 | 本轮审计全程只读：`git status --short` 前后一致（7 项未提交原样保留），未执行任何 `git add/commit/push/stash/checkout/reset` | 无（本条是本轮的合规自证，不评价历史提交） | 保持 |

## 2. §13 E10 生产就绪的 12 个领域（12 条）

| 编号 | 验收项 | 状态 | 证据 | 缺口 | 下一动作 |
| --- | --- | --- | --- | --- | --- |
| R1 | 部署形态（systemd/容器）与最小权限 | 部分（systemd 侧已可 verify） | **备份单元同批入库**：`rp-backup.service`/`rp-backup.timer` 与 `rp-server.service` 共用同一套硬化面（`ProtectSystem=strict`/`SystemCallFilter=@system-service`/空 capability/`UMask=0077`），校验脚本 40 PASS；新增 `containerfiles/systemd/rp-server.service`（`User=rip`、`CapabilityBoundingSet=` 全清、`ProtectSystem=strict`、`ProtectHome=yes`、`SystemCallFilter=@system-service`、`RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX`、`UMask=0077`、`StateDirectory=rip`、`RequiresMountsFor=/var/lib/rip`）+ `scripts/check_systemd_unit.sh`（**28 条断言全 PASS**：真 `systemd-analyze verify` 通过、`systemd-analyze security --offline` 打分 **1.5 OK**（阈值 ≤3.0）、21 条硬化项取值断言、4 条反向断言「不许 root/不许 capability/不许令牌入 unit」）+ `docs/operations/SYSTEMD-DEPLOY.md`（权限矩阵逐条「挡掉什么/谁证明」+ 部署步骤 + 回滚 + 容器形态对照）。普通用户手工起服务冒烟：`/api/overview` 与 `/` 均 200 | **真 systemd 启动未验**（装 unit 要 root，沙箱是否挡 syscall 只有真起一次才知）；容器形态本机无 runtime；`RP_API_AUDIT_LOG` 的轮转未实现（外部 logrotate 无人负责）；`ProtectProc=invisible` 需 systemd ≥247 | 部署窗口内做一次真启动 + `journalctl` 复核；容器形态留给有 Podman 的机器 |
| R2 | 数据库迁移（幂等、可回滚、漂移可控） | 已做（口径见右） | 上一版记的 5 条失败全是**链尾字面量**问题（`037` 之后十处 suite 断言 036/037），已由 `database::LATEST_MIGRATION_VERSION` 单一常量 + `chain_tail_matches_migrations_dir` 单测收口。本轮复验：`migration_replay` 3 passed、`wsw-message cas_e2e` 2 passed、`migration_dev_copy_p7_3` 1 passed、`lifecycle_full_path` 7 passed、`wsw-runtime fuzz_job` 16 passed（共 29 passed / 0 failed）；`wsw-runtime` 的 `assert_watermark()` 已改读常量并留注释说明改名史。**可回滚的口径**=恢复升级前归档，已由 D1 演练实证（v41→v42→恢复→签名逐字节回溯）；**幂等**由 `PRAGMA user_version` 跳过 + 重复执行 no-op 用例覆盖 | 破坏性迁移（DROP/数据改写）没有 down 脚本，回滚硬依赖升级前那次备份；在线迁移（双写/影子表）未做 | 若未来出现破坏性迁移，先补 down 或明确「只前进不后退」；在线迁移另立卡 |
| R3 | 多租户安全（workspace 隔离贯穿各层） | 已做（边界见 ADR-004） | **已隔离（2026-12-11 复核）**：`grep -rn workspace_id crates/*/src` 命中 intel-db 165 / knowledge-orchestrator 97 / context-broker 65 / verification-engine 36 / database 28 / mcp-server 22 / agent-engine 18 / tool-engine 16（共 18 个 crate）；`038_context_workspace_scope.sql` 给 `context_manifest` / `context_manifest_item` / `context_ref_log` 补 `workspace_id NOT NULL DEFAULT 'default'` 并建索引，读取路径 fail-closed（`crates/context-broker/src/manifest.rs:272`、`:316` 都带 `AND workspace_id = ?2`）；资源级授权走独立关系表 `resource_scope`（`041_resource_scope.sql`），`crates/database/src/resource_scope.rs:163` 的 `visible_filter_sql` 产出 `EXISTS (SELECT 1 FROM resource_scope … AND rs.workspace_id = ?)`。负向用例（全部 SQLite/内存库，本地可跑）：`crates/context-broker/tests/workspace_isolation.rs:72` `cross_workspace_manifest_read_is_rejected`、`:91` `cross_workspace_expand_is_rejected`、`crates/context-broker/tests/fold_ledger.rs:180` `cross_workspace_cannot_read_or_restore`、`crates/intel-db/tests/phase7_maintenance.rs:243-258`、`crates/memory-plane/tests/memory_plane.rs`。**不当缺口的**：`search-engine` / `plugin-runtime` 读的是平台目录（`tool`/`skill`/`plugin`/`resource`/`knowledge_source_entry`/`search_index_doc`），这些表 schema 层就没有 workspace 维度；`docs/adr/ADR-004-workspace-isolation-boundary.md` 决议「目录面全平台共享、租户隔离落在数据面与执行面」，并写明翻案条件（租户自建工具/插件、租户级资源库、索引层需按租户过滤） | 目录面按设计不隔离；若未来支持租户自建工具/插件，须新 ADR + 给目录表加列重建索引 | 无（翻案条件见 ADR-004 §4） |
| R4 | 备份恢复后的数据一致性（对账链） | 部分（对账链可跑了） | **本轮修的是「链本身跑不动」**：`migrations/verify.py` 里 manifest/受管资产的路径全是 2026-11-06 生成时的绝对路径（`/home/emo/code/pensting/research-platform/...`、`~/.dsh/redteam/...`），仓址迁到 `rip-core` 后第一步 `open()` 就 FileNotFoundError——矩阵记的「schema 漂移检查实际跑不动」就是这个。改法：`_manifest_path()`（先认 `migrations/sources-snapshot/` 同名冻结副本）+ `_asset()`（快照→`integrations/rtis` 新布局→旧绝对路径）+ `_skill_body()`（body_ref 按文件名重新定位）；源库/工具箱不在场时用 `--allow-missing-sources` 记 **SKIP**（与 PASS 分开计数，汇总里写明「这些项未被验证」）。实测：`python3 -I migrations/verify.py --allow-missing-sources` → **98 PASS / 0 FAIL / 28 SKIP**，`结果：PASS（含 28 项 SKIP）` | 28 项 SKIP = 26 个 engagement 库不在本机（旧 `~/.dsh/redteam` 已冻结迁出）+ tool 二进制实况 + `workflows.yaml`；**跨机恢复未演练**；PG 侧对账不在这条链里 | 需把 26 个 engagement 库放到某台可访问的机器上跑一次全量（D3/R10 同一台即可） |
| R5 | 密钥管理（轮换、撤销、不落日志） | 部分 | **2026-12-11 再补报表**：`rp-admin key-usage --db PATH [--caller-id ID] [--grace-hours N]` 按 caller 汇总 active/grace/expired/revoked 四态与**两侧最后使用时刻**（未吊销侧 vs 已吊销侧）——"轮换落地了没有"从此有可视证据（旧 key 的 last_used_at 还在往前走 = 还有客户端在用旧凭据）；判定用 `database::key_usage::classify`（revoked→expired→grace→active 顺序，`<=` 语义不留一秒口子），时刻统一毫秒形态（列 CHECK 是 `…SS.sssZ`，混排会让边界判错，这个坑已在第一次跑探针时踩到）；`cargo test -p database --lib key_usage` 4 passed + `scripts/tests/test_key_usage_report.py` 5 条判据（基线/宽限/旧 key 使用可见/零宽限进 revoked/过期不混 active）全绿，已进 CI；key 明文仍为一次性输出、库中只存 sha256；报表是**只读视图**，不含"谁在用旧 key"的调用方信息（只有时刻） | 轮换剧本闭环：`key-rotate` → `key-usage` 看旧 key 何时最后一次被用 → 到期自动失效；如需定位调用方，先加审计日志的 caller 维度 | 轮换剧本已可用：`key-rotate` → 观察 `key-list` 的 last_used_at → 到期自动失效 |
| R6 | 可观测性（指标/日志/告警/SLO/dashboard） | 部分（导出/告警/服务侧 SLI 已落；SLO 目标待运营签字） | **做了的**：trace 关联 3 例 + 审计链 5 例；`docs/phase10/METRICS-AND-ALERTS.md` §1-§2 量到过的数与 20% 不回归门；**新增 `crates/observability`（bin `rp-metrics`）**：读 perf 账本/`PERF-PERCENTILES.md`/`SOAK-EVIDENCE.md` → Prometheus textfile（`cargo test -p observability` 15+3 passed；实跑导出 14 条样本，`rip_perf_regression 0`）；§5 给 cron 接线 + 4 条告警规则（含 `absent()` 防「导出没跑」）；写文件走 `.tmp`+rename 防半截样本；**2026-12-11 补（服务侧 SLI 有来源了）**：新增 `crates/observability/src/slo.rs`（口径 + 9 条单测）与 `rp-slo` 二进制——从 `tool_run` 的 status/created_at/duration_ms 算出错误率、QPS、在办积压、卡住积压、p95。两条写死的纪律：①没有终态样本时**不发** `rip_slo_error_rate`（0% 与「没跑过」必须区分，后者由 `absent()` 告警）；②积压**不受窗口过滤**（1h 窗口里卡了 2h 的任务必须报出来）——第一版把积压也按窗口过滤，夹具实测 stuck 被算成 0，测试当场暴露并已修。夹具实测：21 行（18 成功/1 失败/1 取消/1 在跑/1 两小时前入队未走）→ error_rate 0.05、total 20、backlog_running 2、backlog_stuck 1、p95 117ms；负控：库不存在 → exit 1 且 stderr 说明原因（不返回全 0 报告）。新增 `containerfiles/systemd/rp-slo.{service,timer}`（每 5 分钟写 `/var/lib/rip/metrics/slo.prom`，`Persistent=yes`、非 root、无 capability、`MemoryMax=256M`），`scripts/check_systemd_unit.sh` 扩到 **PASS=51 FAIL=0** （新增 §7 七条；负控把 `--format prometheus` 改成 json → 当场红）。告警补 `RipSloErrorRateHigh`/`RipSloBacklogStuck`/`RipSloLatencyP95High`/`RipSloStale`；新增 `docs/operations/SLO.md`（PROVISIONAL 目标 + 仍测不了的项） | **仍缺**：无长驻 `/metrics`（按「没有对外服务面就不造假链路」继续用 textfile）；SLO 目标值待运营签字（PROVISIONAL）；磁盘增长仍靠 node_exporter 外部采样；连接池等待/检索 QPS/`wsw-runtime` 三组指标无来源（见 SLO.md §3） | 运营签 SLO 目标后把数值同步到告警规则；再接 node_exporter textfile collector 跑通一次端到端 |
| R7 | 执行安全（容器隔离、资源上限、网络策略） | 部分 | **实现了**：`crates/tool-engine/src/adapter/podman_host.rs:578-604` 组装 `--read-only --userns=keep-id --cap-drop ALL --pids-limit 256 --cpus 2.0 --memory 2GiB -v in:ro -v out:rw --tmpfs /tmp:size=14336M,nosuid,nodev`，出站走 `NetworkPlan::EgressAllowlist` 的 pasta `-T` 映射 + http(s)_proxy 环境收敛（`:560-575`）。**用例写了但不能跑**：`tests/podman_host_budget.rs`（8 例）、`tests/podman_host_egress.rs`（5 例：network_none、allowlist 正负、env frozen）——`podman` 在本机因 `/run/user/1000/libpod` 只读直接崩。**2026-12-11 补**：native_rust 进程级上限补齐 RLIMIT_NOFILE（`NativeRustConfig.max_open_files`，默认 `Some(1024)`），prlimit 落 `--nofile=N:N`、systemd-run 落 `-pLimitNOFILE=N`，CPU/AS 仍按 Manifest 走；4 条构造面单测覆盖两机制 + 显式关闭 + Unconfined；宿主实测 `prlimit --nofile=64:64` 把 `ulimit -n` 从 1048576 压到 64 | 隔离是「代码在、用例在、机器没有」——fd 护栏已进派发面，容器隔离与出站白名单仍无实测 | 在有可用 podman 的机器上跑 `podman_host_budget`/`podman_host_egress` 并回填证据 |
| R8 | 并发与容量（压测、上限、退避） | 部分 | `PERF-BASELINE.md`：`assemble_ms=2.399`（n=20 中位）、`dispatch_ms=0.474`（n=30），`#[ignore]` 不进 CI；`wsw-runtime` 有 `min_request_interval_enforced`、`rate_window_skip_budget` 用例（当前因 R2 红）；**2026-12-11 再补（分相位 profile + 热点修复）**：新增 `crates/context-broker/src/profile.rs`（`Phase::{Classify,Alloc,Candidates,Score,Sort,Install,Persist}` + 逐 source 累计，默认零成本、`Relaxed` 短路）与 `rp-context load --profile`。实测 c=1：`candidates`（source 扫描）占 **98.1%**、`persist` 1.9%，其余四段 <1ms；逐 source 拆开是 `plugin:knowledge.cve-v5` **3244 ms/次**（dev-p6.db 该插件 144 449 条 APPROVED、body 合计 29 MB，每次 assemble 全量拉进 Rust 打分）。修复：`PluginSource::approved_entries` 把「是否可能命中」下沉为 SQL `instr(lower(col), ?)` 预筛（逐列、非拼串、含 `substr(body,1,200)` 同窗口），只取打分真正用到的 `substr(body,1,200)`。**c=1 p50 3391ms → 509ms（6.7×）、吞吐 0.29 → 1.93 req/s**；c=4 1.10 → 1.94 req/s。召回安全由用例 `sql_prefilter_is_superset_of_relevance_scoring` 守（打分命中 ⇒ 预筛必有；含 tail-only 与 two-of-three 两个判别力对照组，负控把 OR 改 AND 当场红） | cve-v5 仍是**唯一**热点：预筛后单次 assemble 仍有 ~427ms 花在扫 144k×200B（≈29MB）正文上，`instr` 用不上索引；c≥4 吞吐饱和在 ~1.9 req/s（插件库 pool `max_connections=1` 串行）；退避/令牌桶策略仍未做 | 给 cve-v5 建 FTS5 外部内容索引（或按语料分片 + 单插件候选上限）把 427ms 压到 ms 级；插件库连接池放开到 >1 后再测并发饱和点 |
| R9 | 故障恢复（进程崩溃、任务不丢、可续跑） | 部分 | **做了的**：`multi_runner_failover` 4 passed（双 Runner 故障转移、WAITING 恢复不丢任务）；**真崩溃演练**：`scripts/tests/test_workflow_crash_resume.sh` → PASS，setsid 起 run 后 `kill -9` 整个进程组，再 `rp-workflow resume`：run 终态 `succeeded`、台账 `n1=1 n2=2 n3=1`（已完成节点不重跑、被杀节点重跑一次 attempt=2、后续节点一次）、节点行 `n1=succeeded|1` `n2=succeeded|2`；`run_tool_e2e` 的 cancel/恢复语义用例仍在（`mcp-server`）**没做的**：崩溃点在「节点执行中」已覆盖，「写库中途」与「多 Runner 同时争抢同一 run」没有独立演练 | 续跑语义有真 SIGKILL 证据，不再是「代码看着有」 | 后续补「写完一半被杀的续跑」与双 Runner 争抢 |
| R10 | 灾备（异地、演练、RTO 实测） | 部分 | 策略与 RPO/RTO 表在 `docs/operations/OFFSITE-BACKUP-POLICY.md`；本地链路 9 项判据实跑 PASS（见 D3 行，`selftest_offsite_backup.sh` 本地 vault 模式） | 异地未演练（脚本要 `[OFFSITE_HOST:PATH]`）；RTO 未实测 | 需远端主机（E9/D3） |
| R11 | 版本发布与升级路径 | 部分（判据与演练已落） | 新增 `crates/rollout`（`decide(old,new)` 四态决策表 + `http_probe` 零依赖探活，只做 TCP 明文、`https` 明确拒绝）+ `rp-rollout`（退出码 0=可切 / 3=回退 / 4=两侧都不健康 / 1=工具自身出错，`.tmp`+rename 落 JSON 记录）+ `scripts/rollout_drill.sh`：**真起两个 `rp_server` 制造五个局面，6/6 PASS**（promote→rollback→promote→advance→abort 与记录形状），`cargo test -p rollout` 7 passed，clippy `-D warnings` 干净；`docs/operations/ROLLOUT-DRILL.md`（判据表 + 探活为什么不用 HTTP 客户端 + systemd 蓝绿接法 + 退出码 1 与 4 的区别）；CI `rust` job 加演练步骤；**2026-12-11 CI 红根因（已修）**：`migrations/platform*.db` 在 `.gitignore`（`*.db`），干净检出**没有**种子库，脚本 `cp` 失败后服务起在空路径 → 探活 500 → 演练判红（看着像灰度逻辑坏了）。改为找不到就按 `migrations/0NN_*.sql` 现场建库（42 脚本→87 表）并断言 `tool`/`tool_run` 存在；顺带：二进制已存在时不再 `cargo build`（原顺序在无 Cargo.toml 的解包环境会假红）。干净检出复现：只拷 `scripts/ apps/ migrations/*.sql target/debug/rp-rollout` → **PASS=6 FAIL=0**；本机真库同口径 **PASS=6 FAIL=0** | **反代 upstream 热切换未演练**（Caddy/nginx reload、连接排空、SSE 长连接重连行为未测）；canary 按比例放量未实现（只做全量切/全量回）；蓝绿两侧共用单库是新单点 | 有反代环境时补一次真切换 + `curl -N /api/events` 重连观测 |
| R12 | 平台支持面（OS/架构/matrix 声明） | 已做 | `docs/phase10/SUPPORT-AND-UNSUPPORTED.md` §1.1 声明 runner OS=ubuntu-latest、架构=x86_64、工具链 1.99.1、**无 matrix**；新增 CI job `platform-guard`（断言 `RUNNER_OS==Linux` / `RUNNER_ARCH==X64` / `uname -m==x86_64`），换平台必红并指向声明；§1「本机没有验证过」逐条列 aarch64/armv7/riscv64/macOS/Windows/musl 并说明原因 | 声明本身不产生能力：非 x86_64 与非 Linux 仍是「未验证」而非「支持」；PG 一节已改为「CI 验证过、本机不可复现」，本机 PG 结论作废 | 需要真机或 CI matrix 才能扩（扩前先改声明） |

---

## 3. 当前工作树的反证：`cargo test --workspace` 明细（不作为单行，但支撑 B6/C4/E1/R2）

`cargo test --offline --workspace --no-fail-fast`（后台运行，输出经 grep 过滤；因管道，进程退出码 0 不代表通过）出现失败的 suite：

| suite | 失败用例 | 关键断言 |
| --- | --- | --- |
| `agent-engine --test migration_dev_copy_p7_3` | `migration_013_is_idempotent_on_dev_copy` | `migration_dev_copy_p7_3.rs:73`，期望 first-apply = [13..34]，实测 [13..37] |
| `agent-engine --test migration_idempotent` | `migrations_copy_is_idempotent_with_no_schema_diff` | 同类链尾漂移 |
| `plugin-runtime --test lifecycle_full_path` | `migration_009_idempotent_on_file_copy` | `lifecycle_full_path.rs:607`，`28 != 27` |
| `workflow-engine --test migration_replay` | `migration_017_replay_twice_is_idempotent` | `migration_replay.rs:148`，`37 != 36` |
| `wsw-message --test cas_e2e` | `dev_b1_copy_applies_migration_023_without_touching_source_database` | `cas_e2e.rs:138`，`37 != 36` |
| `wsw-message --lib` | 1 例（77 passed / 1 failed） | 未逐条归因 |
| `wsw-runtime --test fuzz_job` | 14 例（`scope_default_deny_zero_send`、`budget_truncation_budget_exhausted`、`rate_window_skip_budget` 等） | `fuzz_job.rs:145` → `persist.rs:916` 硬编码 `user_version=36` |
| `wsw-runtime --test exchange_persist` | `watermark_and_tables` | 同上（11 passed / 1 failed） |
| `registry-plane --test kernel_zero_touch` | `kernel_src_matches_baseline` | **另一类**：内核基线快照过期——`agent_loop.rs` / `bin/rp-agent.rs` / `tool_link.rs` 三个 blob 已偏离 |
| `rp-mcp-parity --test caller_auth` | 1 例 | 未逐条归因 |
| `mcp-server --test run_tool_e2e` | `cancel_run_marks_cancel_requested_at_for_waiting_run` | `run_tool_e2e.rs:622`，`Bool(false)` |

已单独复现确认的三类：(a) 链尾 036→037 漂移（5 个 suite 直接可证）；(b) `registry-plane` 内核基线快照未同步（独立一类）；(c) `mcp-server` 取消语义 1 例（未归因）。其余 3 例（`wsw-message --lib`、`rp-mcp-parity caller_auth`、`wsw-runtime exchange_persist`）未逐个复现。

对比：`docs/RIP-CORE-IMPLEMENTATION-STATUS.md` 2.18 记 2026-12-11 「workspace 回归 1,830 passed / 0 failed / 6 ignored」——**该记录与本机实测不一致**，说明要么当时链尾还是 036，要么那次回归在 037 落地之前。

---

## 4. ① 真正通过的比例

- 矩阵总行数：**33 行**（§16 的 21 条 + §13 的 12 个领域）。
- 状态分布：**通过 4 / 部分 23 / 未做 6 / 阻塞 0**。
- **通过比例 = 4 / 33 = 12.1%**。
- 如果把「部分」按 0.5 计权：`(4 + 23×0.5) / 33 = 15.5/33 = 47.0%`——这个数字仅供排序参考，**不作为结论**；本矩阵的结论用 12.1%。

## 5. ② 最危险的三个缺口

1. **多租户隔离在三个核心组件上是空的，且 schema 层没有承载字段**（R3）。`context-broker`、`search-engine`、`plugin-runtime` 的 `src/` 里 `workspace_id` 出现 0 次，`migrations/008_context_broker.sql:44` 的 `context_manifest` 连列都没有。这不是「少一个测试」，是「装配出来的上下文与检索结果天然跨租户可见」——上线即为数据泄漏面，且修复需要改 schema，越晚越贵。
2. **迁移链在长、链尾被十处硬编码，工作树现在是红的**（R2/B6/C4/E1）。`037_tool_run_progress.sql` 落链后，`agent-engine`/`workflow-engine`/`wsw-message`/`wsw-runtime`/`plugin-runtime` 至少 5 个 suite 的 `user_version` 断言失败，`registry-plane` 的内核基线快照另有一处过期。这意味着「CI 全绿」「P1 全部完成」「迁移幂等有证据」三条同时不成立，而修法是机械的——所以它危险不在于难修，而在于**它证明当前没有人跑全量回归**。
3. **生产就绪的「演练类」证据整体缺位：容量、告警、密钥轮换撤销、异地灾备全是纸面**（D2/D3/R5/R8/R10）。现有性能证据只有 `assemble_ms=2.399` / `dispatch_ms=0.474` 的单机单次中位数且 `#[ignore]` 不进 CI；密钥轮换与撤销零实现；异地备份脚本需要人工给 `[OFFSITE_HOST:PATH]` 从未真跑。生产事故里最先要的三件事（容量墙、告警、能不能换密钥）都没有实测答案。

## 6. ③ 本矩阵**没能验证**的项（诚实清单）

数量：**9 类**（覆盖 §16 的 B2 一半、B3 一半、B4 全部、B6 一半、C4 全部、D3 一半，及 R2/R3/R4/R7/R9 的相关面）。

1. **全部 PostgreSQL 侧用例**：`pg_isready` → `/run/postgresql:5432 - 没有响应`，`RP_TEST_PG_DSN` 未设置。涉及 `phase7_maintenance`（含跨 workspace 负向）、`knowledge_store_v2_pg`（6 passed 记录）、`ingestion_v2_pg`（5 passed 记录）、`reports_pg`、`run_manifest`、`report_generation_e2e`、`rip_pg_recovery_gate`。本机只有 psql 18.7 客户端，起不了服务。
2. **全部 Podman / 容器隔离用例**：`podman --version` 直接报 `Failed to obtain podman configuration: set sticky bit on: chmod /run/user/1000/libpod: read-only file system`。涉及 `podman_host_budget`（8 例）、`podman_host_egress`（5 例）——R7 的「出站白名单真的挡住了」没有实测证据。
3. **GitHub Actions 的 CI 结论**：无本地 runner，`ci.yml` 的 8 个 job 是否绿只能看远端；本机只能证「门禁脚本自身绿/红」，不能证「CI 通过」。C4 的「CI 全部门禁通过」因此判「部分」而非「通过」。
4. **远程 Git revision 消费者**（C1）：离线 + 无网络，E8.3 的实验（干净 CARGO_HOME + 固定 revision）无法复现。
5. **浏览器 / Playwright 视觉门**：`P10-4` 记 71 Playwright passed、axe 对比度清零，本次未复跑（需浏览器与前端依赖）。
6. **`workers/python` 全量测试**：`P10-2/17-SELFCHECK` 记「rtis.py 自测 10 过 7 败」，本次未跑 Python worker 套件（需 venv 与依赖），该项状态因此只能是「文档记录、本次未复核」。
7. **`cargo test --workspace` 的完整账**：本次是全量跑但输出经 grep 过滤且部分 suite 未逐个复现（§3 末列 3 例），因此「失败 suite 的确切总数」不是精确值，只有「至少 11 个 suite 有失败、其中 6 个已定位根因」。
8. **跨机/异地恢复**：无第二台机器与 `[OFFSITE_HOST:PATH]`，R4/D3 的跨机面未验证。
9. **长时间稳定性（soak）与并发阶梯**：无压测时长预算，R8 只有微基准。

## 7. 下一动作（按优先级，全部机械可执行）

1. **修链尾硬编码**：把 `crates/wsw-runtime/src/persist.rs:916` 的 `v != 36`、`lifecycle_full_path.rs:607` 的 `27`、`migration_replay.rs:148` / `cas_e2e.rs:138` 的 `36`、`migration_dev_copy_p7_3.rs:73` 的 `034` 全部改成「从 `migrations/` 目录推导最大编号」，再跑 `cargo test --offline --workspace --no-fail-fast`。
2. **同步 `registry-plane` 内核基线快照**（`kernel_zero_touch.rs` 的 baseline），或按测试注释的要求在 PR 说明里写清内核改动理由。
3. **复现并归因** `mcp-server --test run_tool_e2e` 的 `cancel_run_marks_cancel_requested_at_for_waiting_run`（`run_tool_e2e.rs:622`）。
4. **修 fmt**：`cargo fmt --all`（11 处 use 排序），否则 CI rust job 必红。
5. **把检查器实跑接进 CI**：`arch_three_way_check.py` / `arch_dep_check.py` / `arch_domain_coupling_check.py` / `f2_contract_check.py` / `file_size_audit.py` 目前只在 `python-workers` job 跑它们自己的单测，实跑缺失。
6. **给 context 层补 workspace 隔离**（R3），这是唯一需要设计评审而不是机械修的缺口。

---

## 8. P11 增量（2026-12-11）：上下文与记忆层

这一节是**本轮新增能力的就绪口径**，与 §2 的 33 行不混算——§2 保持审计当日的
原样（历史事实），本节的每一行都以本轮实跑输出为证据。

| ID | 能力 | 状态 | 证据（本轮实跑） | 缺口 |
|---|---|---|---|---|
| P11-1 | context-broker 的 workspace 隔离（R3 的其中一块） | 通过 | `migrations/038_context_workspace_scope.sql`；`crates/context-broker/tests/workspace_isolation.rs` 5 passed（含跨 workspace 错误串不含对方 id、直接 SQL 查 `workspace_id` 列）；读面 `manifest_in/items_in/expanded_tokens_in/ref_events_in` 全部 `AND workspace_id = ?` | search-engine / plugin-runtime 仍未下推（R3 剩余），`grep -rn workspace_id crates/search-engine/src` 与 `crates/plugin-runtime/src` 仍为 0 |
| P11-2 | 记忆三层（Runtime / Documents / Space） | 通过 | 新 crate `crates/memory-plane`；`cargo test -p memory-plane --offline` 8 passed；`cargo clippy -p memory-plane --all-targets -- -D warnings` 干净；`migrations/039_memory_plane.sql` 四表全带 `workspace_id` | 没有接到装配面（尚未在 `assemble_with_strategy` 里消费 memory 预算段）；`memory_history` 预算项仍是 0 |
| P11-3 | 折叠账本（compress / decompress / search_context / status） | 通过 | `migrations/040_context_fold.sql`；`crates/context-broker/tests/fold_ledger.rs` 8 passed；保真清单为空/无行号 path/区间过小/无收益四类请求均被拒 | 自动触发阈值未定（缺真实长会话数据）；`facts` 的机器校验只有「非空 + path 带行号」两条，语义完整性靠人工 |
| P11-4 | 选择策略可换 | 通过 | `crates/context-broker/src/strategy.rs` + `tests/strategy_order.rs` 6 passed + `tests/strategy_assemble.rs` 2 passed（同一候选集装填序真的翻转；默认入口与显式 Relevance 的 `selection_hash` 相等） | 策略只影响排序，不影响参与形态（降级链仍是设计稿 §5.3 固定条款）；online 学习排序因 `tool_execution` 数据恒空不做 |
| P11-5 | 折叠经济学可复算 | 通过 | `cargo run -q -p context-broker --bin rp-context-econ -- --self-test` → `self-test ok: folds, saved, repay, restored_cost, net_saved, breakeven, manifest_folds`（Rust 实现，取代 Python 版）；对 `migrations/platform-dryrun.db` 实跑输出 `no folds recorded`（该库无 `context_fold`） | 只读报表；没有接进 CI 趋势图（需要长期数据） |

**本节对外的一条硬话**：P11-1 的隔离**不是类型层强制**——`assemble()` 仍留在
`'default'` workspace，生产调用面必须走 `assemble_in(workspace, req)`。这条已经写进
`crates/context-broker/src/assemble.rs:136` 的 doc 注释与 P11 方案 §9.1，不靠记忆传递。

---

## 9. 第五批增量（2026-12-11）：备份恢复演练证据（R4 / D3 / R2 回滚路径）

§2 的 R4/D3 行保持审计当日原样；这一行是本轮实跑后的就绪口径。

| ID | 能力 | 状态 | 证据（本轮实跑） | 缺口 |
|---|---|---|---|---|
| P12-1 | 备份恢复演练：主库被毁后只用归档回到可查询状态 | 通过（本机） | `rp-admin drill-backup`（`crates/database/src/bin/rp-admin.rs` 的 `drill_backup()`）：备份 → 校验归档 → 落地基线 → **主文件覆盖成垃圾字节 + 删侧车** → 恢复 → `integrity_check`/`user_version`/表数三方对账。三跑：v1/17 表 6ms、v40/86 表 6ms、+200MiB/87 表 `restore_ms 403`；三次均 `integrity ok`、`user_version` 一致、`ok true`。单测 2 条（正常路径 + 归档截断负控）；CI 加演练步骤并断言五项。详见 `docs/phase10/BACKUP-DRILL-EVIDENCE.md` | 跨机恢复、异地副本、RPO 实测、>10 GiB 大库、PG 侧均未验证；在线恢复明确不支持（已写进 `SUPPORT-AND-UNSUPPORTED.md`） |

| P12-2 | 资源级 workspace 授权（R3 方案 A 第一步） | 通过（本机） | `migrations/041_resource_scope.sql`（多对多授权表 + `ix_resource_scope_workspace`）；`crates/database/src/resource_scope.rs` 七个 API；`cargo test -p database --lib resource_scope` 5 passed（fail-closed 默认/幂等授权不改首个授权人/多 workspace + 分页/撤销/空标识拒绝/过滤片段真实查询只放行本 workspace）；链尾 40→41，四处硬编码链尾断言同步，`cargo test -p database` 全绿 | 检索层（search-engine / plugin-runtime）尚未消费 `visible_filter_sql`，属 A 的第二步；索引侧真值来源另立设计任务 |
