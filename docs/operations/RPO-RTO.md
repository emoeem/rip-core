# RPO / RTO 实测（D3 的"数字"部分）

> 结论先行：**恢复路径够快（毫秒级），备份频率才是 RPO 的真实约束**——而备份还
> 没有定时器。所以现在的 RPO **等于"上次手工备份到故障发生"的间隔**，可以是任何值。

## 1. 实测（2026-12-11，本机，`migrations/platform-fullbatch.db` 3.75 MB）

5 次样本，`rp-admin` debug 构建：

| 动作 | 中位 | 最小 | 最大 |
|---|---|---|---|
| `rp-admin backup`（在线快照 + tar + 逐成员 sha256） | 85 ms | 85 ms | 86 ms |
| `rp-admin verify-archive`（再算一遍 sha256 + integrity_check） | 12 ms | — | — |
| `rp-admin restore`（解包校验后原子替换） | 14 ms | 13 ms | 15 ms |

**恢复全程（含校验）≈ 100 ms**，另有服务重启（`systemctl restart` 秒级，未在本机验）。
归档大小 = 源库大小（3.75 MB）——SQLite 快照不压缩。

## 2. 换算

```
每 MB 备份  ≈ 85 ms / 3.75 MB ≈ 23 ms/MB
每 MB 恢复  ≈ 14 ms / 3.75 MB ≈  4 ms/MB
```

1 GB 库的**外推**：备份 ≈ 23 s、恢复 ≈ 4 s（**未实测**：本机没有 1 GB 的库，
且 tar 全量重写的增长可能是超线性的——磁盘带宽上限在那里）。

## 3. RPO 怎么定

RPO 由**备份频率**决定，不由恢复速度决定。当前仓库里没有定时器：

| 方案 | RPO | 代价 | 现状 |
|---|---|---|---|
| 手工（现在） | = 距上次备份的时间，**不可承诺** | 0 | 已可执行，命令在 `SYSTEMD-DEPLOY.md` §3 |
| `systemd` timer 每 15 分钟 | ≤ 15 min | 一个 `.timer` + 保留策略（`rp-admin reten-archive`） | **已实现**：`containerfiles/systemd/rp-backup.{service,timer}`，`Persistent=yes`（停机补跑）+ 备份后自校验 + 保留策略串在同一条 ExecStart 里；`scripts/check_systemd_unit.sh` 40 PASS 断言其节拍与硬化面 |
| 每 15 分钟增量 | ≤ 15 min，体积小 | SQLite 没有原生物理增量；WAL 归档或 `VACUUM INTO` 全量 | 未做 |

**本报告的口径（2026-12-11 更新）**：timer 制品已入库并通过静态校验，但**尚未装到
任何机器上**——`systemctl enable --now rp-backup.timer` 要 root。所以：
**在有人把它装上去之前，RPO 仍等于"距上次手工备份"**。制品的意义是把"RPO=15min"
从一句承诺变成一条可核对的配置；装上之后才变成事实。

## 4. RTO 分解（真故障时的时间线）

```
T0 故障发生
T0        → 发现：取决于告警（ALERTING-RULES 已有 absent() 规则，抓的是"指标消失"）
T0+?      → 决策：谁拍板做恢复（人工，无自动化）
T0+?      → 取归档：从备份位置取（本机同盘 → 秒级；异地 → 未验）
T0+?      → 恢复：≈ 100 ms（表 1）
T0+?      → 起服务 + 冒烟：秒级（`/api/overview` 200）
```

诚实的 RTO ≈ **"发现 + 决策 + 取件" + 100 ms**。前三段是人的时间，不是磁盘的时间。
这也是为什么 `docs/operations/` 里把"谁在几点做什么"写成 runbook——压 RTO 的杠杆
在那三段，不在恢复命令。

## 5. 没证明的

1. **1 GB 级线性**：只有一个尺寸（3.75 MB）的实测。
2. **异地取件时间**：异地灾备需要 `[OFFSITE_HOST:PATH]`，没有就测不了。
3. **服务重启窗口**：`systemctl restart` 的停机秒数要真机验（见 `SYSTEMD-DEPLOY.md` §5）。
4. **边备份边写**：`backup` 用 Online Backup API（源库只读零写入，已在幂等演练里
   断言），但"备份过程中有大量并发写"的耗时没测。

## 6. 复现

```bash
cd rip-core && cargo build --offline -q -p database --bin rp-admin
python3 - <<'PY'
import subprocess, tempfile, time, os, shutil, statistics
B="./target/debug/rp-admin"; d=tempfile.mkdtemp()
src=os.path.join(d,"src.db"); shutil.copy("migrations/platform-fullbatch.db", src)
def t(a):
    s=time.perf_counter(); r=subprocess.run([B,*a],capture_output=True); e=time.perf_counter()-s
    assert r.returncode==0; return e
b,bk,r=[],[],[]
for i in range(5):
    a=os.path.join(d,f"a{i}.tar"); b.append(t(["backup","--db",src,"--out",a]))
    bk.append(t(["verify-archive","--archive",a]))
    r.append(t(["restore","--archive",a,"--db",os.path.join(d,f"r{i}.db")]))
print("backup",statistics.median(b)*1000,"ms; verify",statistics.median(bk)*1000,
      "ms; restore",statistics.median(r)*1000,"ms")
PY
```
