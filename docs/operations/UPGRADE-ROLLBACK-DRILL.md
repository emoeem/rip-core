# UPGRADE-ROLLBACK-DRILL — 升级与回滚演练（E10 D1）

矩阵 D1 原来记的是「真机部署升级回滚未验」。整机部署要 root 与目标机，但
**升级与回滚的机制**——跑迁移、恢复归档、服务还能起来——在本机可以真跑，而且
跑的是真迁移文件、真 `rp_server`、真归档。这一页记录这个演练。

- 入口：`bash scripts/upgrade_rollback_drill.sh`
- 升级步骤：`rp-admin migrate --db PATH [--dir DIR] [--check]`（本轮新增）
- 回滚手段：`rp-admin backup` / `restore`（既有）
- 证据目录：`target/upgrade-drill/`（每次重跑清空重建）

## 1. 为什么"能备份能恢复"还不等于"能升级回滚"

`drill-backup`（R4/D3）证明的是「库坏了能拿归档救回来」。升级多两件事：

1. **前进一步**：迁移脚本在真库上跑得动，跑完 schema 真的变了（`user_version`
   抬升 + 目标列/索引在场）。
2. **退得回来**：用升级**前**的归档恢复后，库回到升级前的签名，而且服务还能起来
   读它。少这一步，"备份"只是文件躺在那里。

这两步合起来才是"一次升级可以安全回滚"的最小证据。

## 2. 演练形状

```
造 v41 旧库（只跑 001..041 真迁移）
  → 备份 pre.tar（升级前快照）
  → 升级（跑完整 migrations 目录到 042）
  → 断言：user_version 41→42、api_key.expires_at 列 + ix_api_key_expires 索引在场
  → 真起 rp_server 读升级后的库，/api/overview 200
  → 回滚（restore pre.tar）
  → 断言：签名逐字节等于 v41 签名（user_version / 表数 / api_key 列集合）、
          expires_at 消失
  → 再起 rp_server，/api/overview 200
```

"v41 旧库"不是手工改出来的：`rp-admin migrate --dir <只含 001..041 的目录>`
用真迁移文件跑到 041。这样"升级"这一步跑的是同一个执行器、同一批文件，只是
目录不同——不会出现"演练用的迁移器和生产的不是同一个"。

## 2.1 版本号不写死（2026-12-11 修）

断言原来是 `ck "升级后 user_version=42" "42" ...`。`043_workflow_run_lease.sql`
落地后，跑完整 `migrations/` 会到 43，这条断言就成了**假红**：CI 里
「升级/回滚演练（E10 D1）」连续两轮失败（run `48769933811` / `48773250339`），
而升级与回滚本身全部 PASS。

改法：目标版本由目录现况算出来，靶标仍是 042 那次真实结构变更。

```bash
LAST="$(ls migrations/[0-9][0-9][0-9]_*.sql | sed 's#.*/##' | cut -c1-3 | sort -n | tail -1)"
LAST="$((10#$LAST))"
ck "升级后 user_version=$LAST" "$LAST" "..."
```

判据没变松：仍然要求「升级把库推到迁移目录的最大编号」，只是把常量换成了
目录事实。同一类问题在 `rollout_drill.sh` 的种子库上也踩过一次（见
`docs/operations/ROLLOUT-DRILL.md`），凡是「写死迁移编号」的断言都会这样烂。

## 3. 实测（2026-12-11，本机）

```
== 0. 造一个 v41 的旧库
   v41 签名: {"api_key_cols":["caller_id","created_at","key_hash","label","last_used_at","revoked_at"],"tables":86,"user_version":41}
[PASS] 旧库 user_version=41
== 1. 备份
[PASS] 备份归档产出
[PASS] 归档自校验通过
== 2. 升级
   升级后签名: {...,"api_key_cols":[... "expires_at" ...],"user_version":43}
[PASS] 升级后 user_version=43
[PASS] 042 的 expires_at 列与索引在场
[PASS] 042 变更落地
== 3. 升级后服务可用
[PASS] 升级后 /api/overview 200
== 4. 回滚
[PASS] 回滚后签名 = 升级前签名
[PASS] 回滚后 042 的列已消失
[PASS] 回滚撤销 042
== 5. 回滚后服务仍可用
[PASS] 回滚后 /api/overview 200
== 汇总: PASS=11 FAIL=0
```

`rp-admin migrate` 的解析面另有 3 条单测（`crates/database/src/admin_cli.rs`
`mod migrate_cli_tests`）：flag 形状、**默认必须是 apply 而不是 check**
（防"默认变 dry-run 导致 CI 里升级其实没跑"）、`--check` 缺 `--db` 报错。
`cargo test -p database --lib` → 30 passed。

## 4. 没证明的东西

1. **停机窗口与连接排空**：演练里服务是"停掉→升级→起"，真实升级需要回答
   "升级这几秒里的请求怎么办"。当前口径是**离线升级**（`rp-admin restore`
   的契约本来就要求目标库无活跃写入方）。在线升级（双写/影子表）没做。
2. **迁移不可逆**：042 是加列，回滚靠"恢复旧库"。若某条迁移做了 `DROP`/数据改写，
   "恢复归档"仍是唯一退路——意味着**升级前的那次备份是硬依赖**，没有它就没有回滚。
   这一点写进 `docs/operations/SYSTEMD-DEPLOY.md` 部署步骤第 1 步之前的动作。
3. **真机（systemd 下的服务进程）升级**：演练用的是手工起的 `rp_server`。
   `systemctl stop` 触发的 SIGTERM 优雅退出、`TimeoutStopSec=20s` 是否够，
   要真机验——与 `SYSTEMD-DEPLOY.md` §5 第 1 条是同一个待验项。
