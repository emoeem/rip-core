# RIP Core 生产就绪报告（2026-12-11，HEAD `8d4b8919`）

> 上一份结项报告是 `docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md`
> （Date: 2026-12-01，结论 **NOT PRODUCTION READY**）。它之后代码走了十天：037 迁移、
> 依赖治理、契约快照、可观测性、发布判据、升级回滚演练……但**没有一份报告跟上**。
> 这一份就是「当前 revision 的就绪报告」，对应矩阵 E2。

## 1. 结论

**仍不能宣布生产就绪。** 但"不能"的理由已经从 12-01 的「大量功能没做完」变成三类
可枚举的具体缺口：**环境不可得**、**未做的设计决策**、**复合项待前置**。

矩阵 33 项的当前分布（`docs/phase10/PRODUCTION-READINESS-MATRIX.md`，逐行读）：

| 状态 | 数量 | 含义 |
|---|---|---|
| 通过 | 4 | 审计项，判据达成 |
| 已做 | 6 | 有可重跑的证据链 |
| 部分 | 20 | 主链路已通，边界/环境类缺口写在该行 |
| 未做 | 3 | B4（依赖 E4）、E1（复合）、E2（本报告） |

对比审计基线（HEAD `619949d0`）的 `已做 4 / 部分 23 / 未做 6`：**未做从 6 降到 3，
已做从 4 升到 10**，且 20 个"部分"里每一项的缺口都写成了可执行的一句话。

## 2. 12-01 之后真正变了的十件事

| # | 变化 | 证据（可重跑） |
|---|---|---|
| 1 | **迁移链尾收敛到单一常量**：十处 suite 的 `037/036` 字面量断言改读 `database::LATEST_MIGRATION_VERSION`，并有单测扫真实 `migrations/` 目录 | `cargo test -p workflow-engine --test migration_replay` 等五套 29 passed |
| 2 | **升级与回滚可演练**：`rp-admin migrate --db PATH [--dir DIR] [--check]` + v41→v42→恢复→签名逐字节回溯 | `bash scripts/upgrade_rollback_drill.sh` → 11/11 PASS |
| 3 | **发布判据成为独立 crate**：`rollout` 四态决策 + 真进程探活，五局面演练（含真 `Connection refused`） | `bash scripts/rollout_drill.sh` → 6/6 PASS；`cargo test -p rollout` 7 passed |
| 4 | **公共 API 面可冻结、可门禁**：41 crate 清单入库、4 个承诺包签名基线、许可证门禁 | `rp-api snapshot --check` → baseline OK；`rp-api inventory --require-license` → 41 齐备 |
| 5 | **可观测性落到 textfile + 告警规则**：三份证据导出 Prometheus 指标，`absent()` 有判据样本 | `cargo run -p observability --bin rp-metrics -- --out /tmp/rip.prom` |
| 6 | **尾部延迟可量**：assemble/dispatch 的 p95/p99 由真实文档解析得出，回归判据写进 CI | `bash scripts/perf_percentiles.sh`；`docs/phase10/PERF-PERCENTILES.md` |
| 7 | **故障后续跑有演练**：进程崩溃后任务不丢、可续跑，含 audit 落库 | `bash scripts/rip_workflow_recovery_drill.sh`；`docs/phase10/SAFETY-DRILLS-2026-12-11.md` |
| 8 | **幂等/并发有实测**：同请求重放、并发提交的最终态可断言 | `docs/phase10/P10-*-BATCH-REPORT.md` 对应条目 |
| 9 | **部署形态有制品**：systemd unit 硬化到 exposure 1.5，且用 `systemd-analyze verify` 自证 | `bash scripts/check_systemd_unit.sh` → 28 PASS |
| 10 | **CI 从 9 绿到 10 job 全绿**，且新增步骤都是"判据不是打印" | run `48741250571` 9/9；本轮新增 d1/gates 步骤后见 run `48744715456` |

## 3. 未就绪的 23 项，按"卡在哪"分类

### 3.1 环境不可得（本机装不出、也不需要装）

| 条目 | 缺什么 | 补的条件 |
|---|---|---|
| B4 | PostgreSQL 真实例做 SQLite/PG parity | `[PG_HOST:PORT]` + 凭据；CI 已有 `pg` job，本机无服务 |
| D3 / R10 | 异地灾备 RTO 实测 | `[OFFSITE_HOST:PATH]`；本地链路已实跑（`BACKUP-DRILL-EVIDENCE.md`） |
| R7 | Podman 内容器隔离 | 本机无 container runtime；unit 已做 `SystemCallFilter`/`ProtectSystem` 层 |
| R1 剩余 | 真 systemd 起停（需 root） | 目标机上 `systemctl enable --now rp-server` |
| D1 剩余 | 真机离线升级窗口 | 同上；`TimeoutStopSec=20` 是否够要实测 |

### 3.2 未做的设计决策（不是补代码能解决）

| 条目 | 决策点 |
|---|---|
| R2 剩余 | 破坏性迁移要不要 down 脚本，还是明确"只前进不后退" |
| R2 剩余 | 在线迁移（双写/影子表）做不做 |
| A3 剩余 | 跨 crate 统一错误码的粒度 |
| R3 | workspace 隔离的授权模型（谁能跨 workspace 读） |
| R11 剩余 | canary 百分比与多副本共用单库的冲突怎么解 |

### 3.3 复合项（前置没齐就不能结）

| 条目 | 依赖 |
|---|---|
| E1 | 上面 20 个"部分"全部结案 |
| E2 | 本报告；后续每个 batch 结束要更新一次 revision |
| B6 剩余 | 与 E1 同源：审计/幂等/备份恢复的"实测证据"要覆盖到所有写面 |

## 4. 怎么复现这一页的数字

```bash
cd rip-core
git rev-parse --short HEAD                       # 8d4b8919

# 矩阵分布
python3 - <<'PY'
import io,re
rows=[[x.strip() for x in l.strip("|").split("|")] for l in
      io.open("docs/phase10/PRODUCTION-READINESS-MATRIX.md",encoding="utf-8")
      if l.startswith("| ") and l.count("|")>=6]
from collections import Counter
print(Counter(r[2].split("（")[0] for r in rows if re.match(r"^[A-E]\d$",r[0]) or re.match(r"^[RS]\d+$",r[0])))
PY

python3 scripts/verify_gates.py                   # 四道硬门禁
bash scripts/upgrade_rollback_drill.sh            # D1 升级回滚
bash scripts/rollout_drill.sh                     # R11 发布判据
bash scripts/check_systemd_unit.sh                # R1 部署形态
bash scripts/rip_workflow_recovery_drill.sh       # R9 崩溃后续跑
bash scripts/perf_percentiles.sh                  # D2 尾部延迟
cargo test --offline --workspace                  # 3589 例（以实际输出为准）
```

## 5. 这份报告与其它文档的边界

- **矩阵**（`PRODUCTION-READINESS-MATRIX.md`）是**逐条判据与缺口**的权威来源；本报告
  只回答"整体到哪一步了、卡在哪三类"。
- **`docs/SESSION-HANDOFF.md`** 是**过程**记录（谁在哪一轮做了什么）。
- 本报告**不重复** 12-01 报告里的功能细节，只记"变了什么 + 为什么还不能上线"。
- 任何一项从"部分"转"已做"，要同时改矩阵该行与本报告 §1 的计数——否则下一份
  报告又会和代码脱节，而这正是 12-01 之后十天空窗的成因。
