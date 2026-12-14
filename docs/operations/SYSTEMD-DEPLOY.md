# SYSTEMD-DEPLOY — 部署形态与最小权限矩阵（E10 R1）

矩阵 R1 原来的结论是「只在 Linux 实测；systemd/容器化部署形态无记录；最小权限矩阵
无实测」。这一页把三件事补上：**一个可 verify 的 unit**、**一张可机读的权限矩阵**、
**一个可复跑的打分**。仍然没做的那部分在 §5 明说。

- 制品：`containerfiles/systemd/rp-server.service`
- 校验：`bash scripts/check_systemd_unit.sh`（28 条断言，含真 `systemd-analyze`）
- 容器形态：`apps/server/Containerfile`（另一条路，见 §4）

## 1. 为什么需要它（不是为了"有个 unit 文件"）

服务用 `python3 -I apps/server/rp_server.py` 直接跑，只会监听 `127.0.0.1:7800`、
读写自己那个 sqlite。这意味着它的**真实权限需求接近于零**：
不需要 capability、不需要写 `/usr`、不需要 home、不需要设备、不需要新命名空间。

手工 `nohup` 跑的方式有三个具体问题：

1. 没有重启语义——进程挂了没人拉起来，而平台是"别人依赖它读数据"的服务。
2. 没有边界——以谁的身份跑、能写哪里、能看见什么，全靠当时那条命令行。
3. 没有记录——出事后无法回答"这个进程当时被允许做什么"。

unit 把这三件事变成文件；打分把"允许做什么"变成一个数字。

## 2. 最小权限矩阵（每条都能被脚本断言）

| 指令 | 取值 | 挡掉什么 | 由谁证明 |
|---|---|---|---|
| `User` / `Group` | `rip` | root 运行（提权面全开） | `check_systemd_unit.sh` §2 断言 + §3 反断言 `User=root` |
| `CapabilityBoundingSet` | 空 | 任何 capability（含 `CAP_SYS_ADMIN`/`CAP_NET_BIND_SERVICE`） | §2 断言在場 + `systemd-analyze security` 8 条 `✓` |
| `NoNewPrivileges` | `yes` | setuid/setcap 提权 | §2 |
| `ProtectSystem` | `strict` | `/usr` `/boot` `/etc` 写 | §2 + security `✓` |
| `ProtectHome` | `yes` | 读 `~/.ssh`、`~/.dsh` 等 | §2 |
| `PrivateTmp` | `yes` | 共享 `/tmp` 的投毒/窃取 | §2 |
| `PrivateDevices` | `yes` | 直接摸块设备/`/dev/mem` | §2 |
| `ProtectKernel{Tunables,Modules,Logs}` | `yes` | 改 sysctl、装模块、读 dmesg | §2 |
| `ProtectControlGroups` / `ProtectClock` / `ProtectHostname` | `yes` | 改 cgroup、改时钟、改主机名 | §2 |
| `ProtectProc=invisible` + `ProcSubset=pid` | — | 枚举别人的进程 | §2（`ProtectProc` 在老 systemd 上会告警，见 §5） |
| `RestrictNamespaces` | `yes` | 自建 namespace 逃逸 | §2 |
| `RestrictRealtime` / `RestrictSUIDSGID` | `yes` | RT 抢占、造 setuid 文件 | §2 |
| `LockPersonality` | `yes` | 切 ABI personality | §2 |
| `MemoryDenyWriteExecute` | `yes` | 运行时改可执行页（JIT/注入） | §2 |
| `SystemCallFilter=@system-service` + `SystemCallErrorNumber=EPERM` | — | 非服务类 syscall（`ptrace`/`bpf`/`mount`…） | §2（白名单是 systemd 维护的集合，不是我手写的） |
| `SystemCallArchitectures=native` | — | 32 位 syscall 面 | §2 |
| `RestrictAddressFamilies` | `AF_INET AF_INET6 AF_UNIX` | `AF_PACKET`（抓包）/`AF_NETLINK` | §2 + security 3 条 `✓` |
| `UMask` | `0077` | 新建文件对组/其他可读（令牌、审计日志） | §2 + security `✓` |
| `ReadWritePaths` / `StateDirectory` | `/var/lib/rip` / `rip` | 越界写盘 | §2 断言在場；`StateDirectory` 让 systemd 建目录并给正确的属主/模式 |
| `EnvironmentFile=-/etc/rip/rip.env` | — | 令牌写进 unit（unit 常被贴进 issue/仓库） | §3 反断言 `TOKEN|PASSWORD|SECRET=` |
| `RequiresMountsFor=/var/lib/rip` | — | 冷启动时库还没挂上就抢跑（会拿空库对外服务） | §2 断言在場 |

**打分**：`systemd-analyze security --offline=true rp-server.service` →
`Overall exposure level for rp-server.service: 1.5 OK :-)`（阈值写进脚本为 `≤ 3.0`）。
`1.5` 已经接近"没有更多可关的"——剩下的扣分项主要来自 `@system-service` 白名单
本身没收紧（要更严就得手写 syscall 列表，维护成本大于收益，见 §5）。

## 3. 部署步骤

```bash
# 1) 用户与目录（一次性）
useradd --system --home /var/lib/rip --shell /usr/sbin/nologin rip
install -d -o rip -g rip -m 0750 /var/lib/rip /etc/rip

# 2) 代码与依赖
git clone <repo> /srv/rip-core && cd /srv/rip-core   # 或 rsync 一份 release 树
python3 -c 'import sys; print(sys.version)'          # 3.11+；CI 用 3.14

# 3) 环境文件（令牌只在这里出现）
cat > /etc/rip/rip.env <<'EOF'
RP_PORT=7800
RP_HOST=127.0.0.1
RP_DB_PATH=/var/lib/rip/platform.db
RP_API_AUDIT_LOG=/var/lib/rip/api-audit.jsonl
RP_AUTH_TOKEN_FILE=/etc/rip/token
EOF
chown root:rip /etc/rip/rip.env && chmod 0640 /etc/rip/rip.env
./target/release/rp-admin key-gen --caller probe --role T1 > /etc/rip/token   # 见 rp-admin --help
chown root:rip /etc/rip/token && chmod 0640 /etc/rip/token

# 4) 装 unit 并校验
install -m 0644 containerfiles/systemd/rp-server.service /etc/systemd/system/
bash scripts/check_systemd_unit.sh                       # 先在仓库里过一遍
systemd-analyze security --offline=true /etc/systemd/system/rp-server.service
systemctl daemon-reload && systemctl enable --now rp-server

# 5) 验收（与 HTTPS runbook 的探针同一口径）
curl -fsS http://127.0.0.1:7800/api/overview -H "Authorization: Bearer $(cat /etc/rip/token)" | head -c 200
journalctl -u rp-server -n 20 --no-pager
```

回滚：`systemctl disable --now rp-server`，代码目录与库都不动——服务是只读+单库写，
停掉就是回到"没有后台服务"的状态。

## 3.5 定时备份（RPO 的唯一来源）

`rp-backup.service` + `rp-backup.timer`：每 15 分钟（`:00 :15 :30 :45`）跑一次
`backup → verify-archive → 软链 latest.tar → reten-archive`。

```bash
sudo install -m 0644 containerfiles/systemd/rp-backup.service /etc/systemd/system/
sudo install -m 0644 containerfiles/systemd/rp-backup.timer   /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now rp-backup.timer
systemctl list-timers rp-backup.timer --no-pager     # 看下一次触发
journalctl -u rp-backup.service -n 20 --no-pager     # 看上一次结果
```

三个设计约束，改这个单元前先读：

1. **`Persistent=yes`**：机器停机期间错过的节拍起来后补一次。没有它，RPO 会随停机
   时长无限拉长——而"备份悄悄没跑"正是最典型的失效形态。
2. **备份后自校验**：`verify-archive` 在同一条 `ExecStart` 里。只 `backup` 不校验，
   等于把"文件存在"当"备份可用"。
3. **保留策略必须串在链上**：`reten-archive` 每次都跑。timer 每秒 15 分钟写一个
   全量 tar，没有保留策略就是把盘写满的定时器。

## 4. 容器形态（对照）

`apps/server/Containerfile` 已存在（Podman 构建）。两者的取舍：

|  | systemd unit | 容器 |
|---|---|---|
| 边界 | 内核级沙箱（syscall/seccomp/namespace 组合） | namespace + cgroup，镜像自带 rootfs |
| 状态 | `/var/lib/rip`（`StateDirectory` 管属主） | volume |
| 可验 | `systemd-analyze verify/security`（本页） | 需要 `podman build` + `podman run --read-only` 实测 |
| 本机可跑 | 单元**静态**可验（已验）；真启动需要 root | **不可跑**：本机无容器运行时（见矩阵 D3/Podman 项） |

矩阵把 Podman 类 job 记成"环境不可用"就是第四行——不是没写，是本机没有 runtime。

## 5. 本页**没有**证明的东西

1. **真启动**：需要 root 创建用户/装 unit。本页只跑到「静态 parser + 打分 + 以普通
   用户手工起服务冒烟」（`RP_PORT=7899` 下 `/api/overview` 与 `/` 均 200）。systemd
   的沙箱生效后会不会挡掉某个 syscall，只有真起一次才知道——那是部署窗口的验收项。
2. **`ProtectProc=invisible`/`ProcSubset=pid` 的兼容性**：systemd < 247 不认，会报
   warning 并忽略（不会失败）。目标机若是老发行版，把这两行删掉，其余不变。
3. **日志轮转**：`LogsDirectory=rip` 只管目录，journald 的 `SystemMaxUse` 是宿主策略。
   审计 JSONL（`RP_API_AUDIT_LOG`）**自带轮转**（R1 起）：`RP_API_AUDIT_MAX_BYTES`
   默认 64 MiB，超过即把当前文件滚成 `.1`、旧份顺移，保留 `RP_API_AUDIT_KEEP`
   份（默认 5）；`MAX_BYTES=0` 回到「交给外部 logrotate」的旧行为。多线程下
   整段持锁，不会滚出 `.1.1` 这种残废名字。判据探针
   `scripts/tests/test_audit_log_rotation.py`（11 项 PASS）覆盖滚动、顺移、
   超份删除、KEEP=0 截断、MAX_BYTES=0 关闭五条路径。
4. **`MemoryMax=2G` 是防跑飞量级**，不是容量规划结论；容量结论看
   `docs/phase10/PERF-PERCENTILES.md` 与 `SOAK-EVIDENCE.md`。

## 6. SLO 采样单元（R6）

```bash
sudo install -m 0644 containerfiles/systemd/rp-slo.{service,timer} /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now rp-slo.timer
systemctl list-timers rp-slo.timer          # 看 Next elapse / Last trigger
journalctl -u rp-slo.service -n 30          # 看单次采样是否成功
```

落点：`/var/lib/rip/metrics/slo.prom`（Prometheus textfile 格式，node_exporter 的
textfile collector 直接吃）。三条注意：

1. **导出到 textfile 而不是 journal**：`rp-slo --format json` 只是给人看的一次性输出，
   接监控必须走 `--format prometheus --out`，否则没人抓、`absent()` 也不会响。
2. **失败要让它失败**：库路径不对/表不在时 `rp-slo` exit 1，systemd 记 failed；
   不要为了看起来绿而加 `|| true`。
3. **口径在 `docs/operations/SLO.md`**：target 是 PROVISIONAL，改阈值时同时改
   `docs/phase10/METRICS-AND-ALERTS.md` 里的告警规则。

## 7. RTIS 上游数据源刷新单元（P1-2）

`rp-rtis-refresh.service` + `rp-rtis-refresh.timer`：每天 04:20（Persistent=yes，
抖动 5 分钟）跑一次 `scripts/rtis_source_refresh.py refresh --json`，拉上游快照 →
调用 `scripts/security-intel/build_*_package.py` 重建知识包到 `target/*-package` →
成功后把 `last_synced / source_url / pinned_ref` 写进
`integrations/rtis/knowledge.db` 的 `k_source_sync` 账本（走 `rtis-search` 的
`source-sync`，与检索/统计同一份实现）。检索侧 `sources` / `stats` 会暴露过期来源。

```bash
sudo install -m 0644 containerfiles/systemd/rp-rtis-refresh.{service,timer} /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now rp-rtis-refresh.timer
systemctl list-timers rp-rtis-refresh.timer --no-pager
journalctl -u rp-rtis-refresh.service -n 30 --no-pager
python3 scripts/rtis_source_refresh.py check --fail-on-stale   # 人怕读账本时直接看表
```

三条注意：

1. **写权限**：服务以 `rip` 运行，需要能写 `/srv/rip-core/integrations/rtis/knowledge.db`
   与 `/srv/rip-core/target`；nuclei 模板目录（默认 `/usr/share/nuclei-templates`）
   非 git 时用 `nuclei -ut -ud <dir>` 更新，也要对该目录有写权限（没有就传可写的
   `--nuclei-templates-dir` 指向一个 git checkout）。
2. **失败不记账**：上游拉取或打包器失败时该源记为失败、不写 `k_source_sync`；
   service 退出非 0 由 systemd 记 failed，不吞错。
3. **是一次性的作业**：`--only nuclei,cisa-kev` 可只跑单个源；`cvelistV5` 全量包约
   700MB，首次冷缓存慢属正常，单元里 `TimeoutStartSec=3h` 是上限不是预期。

