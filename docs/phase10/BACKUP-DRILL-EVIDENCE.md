# 备份恢复演练证据（R4 / D3 / R2 回滚路径）

> 判据不是「`rp-admin backup` 能跑通」，而是「**主库被毁之后**，只用归档能不能回到
> 可查询状态，且状态与备份时刻一致」。本文件记录的是这个判据的实跑结果，命令与输出
> 一一对应，全部在本机（CachyOS / x86_64，本地 SSD）执行。

## 1. 演练入口

```
rp-admin drill-backup --db <源库> [--work <工作目录>] [--out <JSON>] [--keep]
```

代码：`crates/database/src/bin/rp-admin.rs`（`drill_backup()` / `probe_restored()` /
`read_user_version()`）。

六步，全程只读源库、只动工作目录：

| 步 | 动作 | 计时字段 |
| --- | --- | --- |
| 1 | `backup_to_archive`——Online Backup API 快照 + tar + manifest（逐成员 sha256） | `backup_ms` |
| 2 | `verify_archive` 校验归档，再 `restore_from_archive` 落地基线 primary | `seed_ms` |
| 3 | **故障注入**：primary 主文件覆盖成垃圾字节，并删除 `-wal`/`-shm`/`-journal` | `fault_bytes` |
| 4 | `restore_from_archive` 从同一归档恢复 primary | `restore_ms`（**即实测 RTO**） |
| 5 | `PRAGMA integrity_check` + `user_version` + `sqlite_master` 表数三方对账 | `integrity` / `user_version_after_restore` / `tables_after_restore` |
| 6 | 清理工作目录（`--keep` 时保留并回报路径） | `work_dir` |

`ok` 的判据是三条同时成立：`integrity == "ok"`、恢复后 `user_version` 与归档 manifest
一致、表数 > 0。任何一条不成立就是 `ok=false`（退出码仍为 0，由调用方按 JSON 判定）。

## 2. 三次实跑

### 2.1 旧 dryrun 库（user_version 1，17 张表）

```
$ ./target/debug/rp-admin drill-backup --db migrations/platform-dryrun.db --keep
backup_ms 39 · seed_ms 4 · restore_ms 4 · total_ms 54
archive_bytes 1120768 · db_bytes 1118208 · user_version 1 → 1
integrity ok · tables_after_restore 17 · fault_bytes 2752 · ok true
```

### 2.2 当前迁移链库（user_version 40，86 张表）

```
$ ./target/debug/rp-admin drill-backup --db migrations/drill-latest.db --out migrations/drill-latest.json
backup_ms 31 · seed_ms 6 · restore_ms 6 · total_ms 51
archive_bytes 1518080 · db_bytes 1515520 · user_version 40 → 40
integrity ok · tables_after_restore 86 · fault_bytes 2752 · ok true
```

### 2.3 体积放大（+200 MiB 填充表，87 张表，211 MiB）

用来回答「RTO 随体积怎么走」，不是上线容量承诺：

```
$ python3 -c '...INSERT 200 × 1MiB blob into drill_fill...'   # 201 MiB, 0.3s
$ ./target/debug/rp-admin drill-backup --db migrations/drill-big.db --keep
backup_ms 4631 · seed_ms 391 · restore_ms 403 · total_ms 5772
archive_bytes 211511808 · db_bytes 211509248 · user_version 40 → 40
integrity ok · tables_after_restore 87 · fault_bytes 2752 · ok true
```

读数：

- **RTO（本地恢复）**：211 MiB → 403 ms；1.5 MiB → 6 ms。恢复是「解包 + 逐成员
  sha256 校验 + 原子 rename」，与库大小近似线性。
- **备份**：211 MiB → 4631 ms，主要成本在快照复制与逐成员 sha256，不在 tar。
- 归档体积 ≈ 库体积（本批不做压缩，完整性由 sha256 承担，见 `backup.rs` 模块文档）。

## 3. 自动化与回归

- 单测（`cargo test -p database --bin rp-admin`，2 条新增）：
  - `drill_survives_primary_destruction_and_restores_version`——正常路径：`ok`、
    `integrity=ok`、version 对账、表数 ≥2、`fault_bytes>0`、**源库未被改动**；
  - `drill_reports_not_ok_when_archive_is_unusable`——负控：把归档截到 1/3，
    恢复必须显式报错（sha256/tar/manifest 之一），不得静默成功。
- CI（`.github/workflows/ci.yml`，python-workers job）：自造 500 行小库 → 演练 →
  断言 `ok/integrity/user_version/tables/fault_bytes` 五项。已在本机按同一条断言复现通过。

## 4. 这次演练**没有**覆盖的面（不要读成「已具备」）

| 面 | 状态 | 说明 |
| --- | --- | --- |
| 跨机恢复 | 未验证 | 归档只在本机解包验证过；跨机器（不同页大小/不同 SQLite 版本）未跑 |
| 异地副本 / RPO 实测 | 未验证 | 本机没有第二存储，RPO 只能是「上次备份时刻」这个定义，不是实测值 |
| 恢复期写入方在线 | 不支持 | 契约是离线恢复（`backup.rs` 模块文档）；在线恢复未设计 |
| 大库（>10 GiB） | 未验证 | 最大只测到 211 MiB |
| PG 侧备份恢复 | 未验证 | 本机 PG 不可用，见支持矩阵 |

这几行同时写进了 `docs/phase10/SUPPORT-AND-UNSUPPORTED.md` 的「未验证」清单。

## 5. 2026-12-11 复跑：`apps/server/selftest_offsite_backup.sh`（本地 vault 模式）

这条脚本是备份链的**端到端**自验，不是单元测试：一次性源库播种 → `rp-admin backup`
（在线快照 + manifest 逐成员 sha256）→ `verify-archive` → rsync 到 vault 并
`sha256sum -c` 对账 → `restore` 到副本后行数对账 → `reten-archive` 保留策略实跑 →
生产 `migrations/platform*.db` 指纹零写一致。

```text
[PASS] 源库 caller 行数
[PASS] backup exit 0
[PASS] verify-archive exit 0
[PASS] vault rsync exit 0
[PASS] 异地副本 sha256 对账
[PASS] restore exit 0
[PASS] 恢复副本 caller 行数对账
[PASS] reten-archive exit 0
[PASS] migrations/platform*.db 指纹零写一致
== 自验汇总: PASS=9 FAIL=0
```

上表 §4 里「异地副本 / RPO 实测」这一行**仍然成立**：缺省模式用的是本机 vault 目录
（`mktemp -d` 下的 `vault/`），证明的是「复制 + 校验 + 恢复」这条流水线的判据，
不是「跨主机」这件事。真异地要 `--offsite [OFFSITE_HOST:PATH]`，那一步需要一个
能 `ssh -o BatchMode=yes` 的远端主机。
