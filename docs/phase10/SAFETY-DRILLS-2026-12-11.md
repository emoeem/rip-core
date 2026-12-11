# 2026-12-11 三项演练与工具化（C3 / B6 / R9）

> 从 `docs/SESSION-HANDOFF.md` 拆出（E9.1 大文件治理）。这里是完整证据，
> handoff 只留摘要，矩阵对应行见 `docs/phase10/PRODUCTION-READINESS-MATRIX.md`。

- **C3（公共 API 面工具 Rust 化）**：新增 `crates/api-inventory`（lib `inventory` / `snapshot` / `toml_min`，bin `rp-api`）。
  - `rp-api inventory [--json PATH] [--markdown PATH]`：逐 crate 公共面清单（public items 九类、features、运行时依赖、
    MSRV/edition/license/publish/stability、错误类型）。契约面与 Python 版**逐字节一致**（parity 测试实测）。
  - `rp-api snapshot [--write|--check PATH] [--all]`：每 `pub` 声明折一行做签名基线；`--check` 删除/改签名=BREAKING、
    新增=ADDITIVE，两者 exit 1，基线缺失 exit 2；默认范围仍是四个独立发布候选（`DEFAULT_CRATES`）。
  - 相对路径按 `--root` 解析（原脚本按 CWD），CWD 无关。
  - 判据迁移：`scripts/api_inventory.py`、`scripts/public_api_snapshot.py`、`scripts/tests/test_public_api_snapshot.py` 退役；
    新增 `crates/api-inventory/tests/check_mode.rs`（6 例：committed 基线 clean、合成仓 ADDITIVE/BREAKING/改签名、
    基线缺失 exit 2、默认范围 4 包）与 `tests/parity.rs`（parity + `no_contract_crate_depends_on_database` 承接 E7 回归）。
  - CI：`公共 API 工具回归` 改 `cargo test --offline -p api-inventory`，`公共 API 基线检查` 改 `rp-api snapshot --check`。
  - 产物用新工具重生成：`docs/api/API-INVENTORY.md`、`docs/api/api-inventory.json`、`docs/api/public-api-baseline.txt`（仅生成器声明行变化）。

- **B6（幂等/并发演练）**：`scripts/tests/test_idempotency_and_concurrency.sh` → PASS。
  - 归档幂等：同一归档两次恢复的库 sha256 逐字节一致、覆盖式恢复幂等、backup 期间源库零写入。
  - 并发写：8 个 `rp-workflow run` 并发同一库 → 8/8 succeeded、40 节点行、24 `tool_run`、台账 24 end、零锁冲突。
  - **抓到真缺陷并修复**：`Pool::with_tx` 的 DEFERRED 事务在「先读后写」时升级 SHARED→RESERVED，
    与另一连接的 SHARED 互斥时 SQLite **立刻**返回 `database is locked` 且不走 busy_timeout →
    8 并发 4 个随机失败。改为 `BEGIN IMMEDIATE`（`PooledConn::transaction_immediate`），
    并给 `workflow_engine::store::writable_pool` 打开 WAL（补充项）。负控：只开 IMMEDIATE、WAL 关 → 8/8 绿，
    证明判据落在 IMMEDIATE 上。提交 `2517bae9`。

- **R9（崩溃续跑演练）**：`scripts/tests/test_workflow_crash_resume.sh` → PASS。
  真 `setsid` + `kill -9` 整个进程组后 `rp-workflow resume`：run `succeeded`、台账 `n1=1 n2=2 n3=1`、
  节点 `n1=succeeded|1` `n2=succeeded|2`——已完成节点不重跑、被杀节点重跑一次、后续各一次。
  坑：manifest 必须放子目录（目录会被整目录当 manifest 扫）、`--manifest-dirs` 是逗号 CSV、
  工作目录要落仓库内（`/tmp` 在本沙箱不跨调用）、计数只数 `begin` 行。

- **R9 补洞（2026-12-11 晚）**：`R9` 原先只有「节点执行中被杀」这一种崩溃点，另两个真部署里更常见的
  时刻没有独立演练——「事务写到一半被杀」和「两个 Runner 同时争抢同一 run」。两个都补成可重跑脚本，
  并且第二个把新实现的 run 级租约（`043_workflow_run_lease.sql`）作为被测物。

  - `scripts/tests/test_workflow_midwrite_crash.sh` → PASS。
    场景：run 推进到 n2（`running`）时，另一个进程**在 `BEGIN IMMEDIATE` 与 `COMMIT` 之间**往未提交事务里
    写一批「故意说谎」的行（`n2=succeeded` / `attempt=99` / `output_json` 含 `lie` / 假 `workflow_checkpoint`），
    然后被 `SIGKILL`。判据：崩溃后那批行必须**一行都不存在**（半截事务被 SQLite 整个丢掉）；正常提交的部分
    （n1 的终态）必须保留；`resume` 后 run `succeeded`、台账 `n1=1 n2=2 n3=1`。
    **负控**：同样写入但 `--commit` → 必须真的落库可见；不成立就说明「行不该存在」那条断言是空的。
    实测输出：`写进程已死于 SIGKILL（rc=137）` / `半截事务已回滚：n2=running|1 run=running` /
    `半截事务判据：n2=running|1 / 假 checkpoint=0 / 说谎 output=0`。
    坑：负控库**不能 `cp`**——run 正持有 WAL，`cp` 只拿到主文件，已提交页全丢，负控会假红；必须
    `sqlite3 "$DB" ".backup"`。

  - `scripts/tests/test_workflow_lease_contention.sh` → PASS。
    场景：进程 A 推进 run（n2 睡 6s），进程 B（**另一个进程，不是线程**）同时 `resume` 同一 run。
    判据：B 退出码必须是 **3**（可重试，与「参数错了=2 / run 失败=1」区分）、stderr 必须含 `is leased by`、
    B 撞锁前后 `workflow_run_node` 行**逐字节一致**（撞锁不能有副作用）、租约持有者 pid 仍是 A、
    A 跑完 `run=succeeded` 且台账 `n1=1 n2=1 n3=1`（撞锁没有产生重复执行）、A 结束后租约行清零。
    实测输出：`B 被拒：exit=3，租约仍归 A(pid=40)，节点行未被改动`。

  - 顺带补的两个判据（都指向真实缺陷面，不是仪式）：
    1. 崩溃演练里断言「持锁 pid 已不在 `/proc`」——证明 `resume` 走的是**pid 判活**那条路径，
       而不是等 900s TTL 到期。如果哪天有人把释放改成纯 TTL，这条会红。
    2. `rp-workflow` 的 `RunLeased` 从 `_ => 1` 里拿出来单独映射成 3。混进 1 的话，运维脚本看到
       「run 失败退出码」会去查节点日志，实际只是另一个 Runner 在跑。
