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
