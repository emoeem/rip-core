# ROLLOUT-DRILL — 灰度/回滚演练（E10 R11）

矩阵 R11 原来是「部分」：CHANGELOG 与兼容矩阵有了，但**灰度分批发布和回滚演练没有**。
这一页补的是后者：判据做成可穷举的决策表（Rust），编排写成可重跑的脚本，
演练在真实例上跑过并把结论留在 JSON 里。

- 判据：`crates/rollout`（`decide(old_healthy, new_healthy)`）
- 工具：`rp-rollout`（`crates/rollout/src/bin/rp-rollout.rs`）
- 演练：`bash scripts/rollout_drill.sh`（起两个真实例，走五个局面，断言退出码）

## 1. 为什么"切流量"要一个有判据的工具

手工切换的真实失败模式不是"命令写错"，而是**在错误的状态下切了**：

| 局面 | 手工常见做法 | 后果 |
|---|---|---|
| 新版没起来 | `systemctl restart` 之后没验证就切 | 全站 502，直到人发现 |
| 新版返回 5xx | curl 看到有应答就认为"在跑" | 全站 500 |
| 两侧都在报错 | 慌了，来回切 | 故障放大，日志被切换噪声淹掉 |
| 旧版在报错、新版健康 | 不敢切，等旧版恢复 | 故障持续，明明新版是好的 |

所以闸门只回答一个问题：**现在该动还是不该动，动哪边**。答案只有四个，
且每个都能说清理由（`Verdict.reason`）：

| old | new | 动作 | 退出码 | 为什么 |
|---|---|---|---|---|
| 健康 | 健康 | `promote` | 0 | 两侧都能服务，放量到新版 |
| 健康 | 不健康 | `rollback` | 3 | 新版不健康，旧版继续扛 |
| 不健康 | 健康 | `advance` | 0 | 旧版已在报错，留它就是持续故障 |
| 不健康 | 不健康 | `abort` | 4 | 动只会放大，交给人 |

**不确定偏向旧版**：`abort` 必须人工确认（`needs_human=true`），其余三种可脚本直行。

## 2. 探活为什么不用 HTTP 客户端

闸门要在**平台自己出问题时**还能跑。`reqwest`/`ureq` 会引入 TLS 栈、证书链、
版本约束——任何一样坏掉，闸门先死。所以 `probe.rs` 只做：解析 `host:port` →
`TcpStream::connect_timeout` → 发 `GET <path> HTTP/1.0` → 读第一行 → 判状态码类别。

- 连不上 → `Unreachable`（没人应答），**不是** 5xx。两者在决策表里含义不同。
- `https://` 明确拒绝：`"https 未支持（只做明文 TCP 探活，请在反代层探）"`。
  不假装支持 TLS——反代层（Caddy/nginx）本来就有更合适的探针。
- 认证头可选（`--auth "Bearer …"`），**不落日志**，记录里只有状态码。

## 3. 演练（真跑，不是"应该能跑"）

```bash
bash scripts/rollout_drill.sh          # 默认端口 7894/7895
```

脚本做的事：拷两份真库 → 起两个 `rp_server`（不同端口/不同库）→ 用 `rp-rollout`
依次制造五个局面 → 断言退出码 → 校验五份 JSON 记录的形状。

实测输出（2026-12-11，本机）：

```
== 场景 1：两侧都健康 → promote(0)      [PASS]
== 场景 2：新版下线 → rollback(3)        [PASS]
== 场景 3：新版回来 → promote(0)         [PASS]
== 场景 4：旧版下线（新版健康）→ advance(0) [PASS]
== 场景 5：两侧都下线 → abort(4)         [PASS]
== 记录形状校验                          [PASS]
== 汇总: PASS=6 FAIL=0
```

`abort` 那条是**真的两侧都连不上**（`Connection refused`），不是构造的假分支。

单元测试（`cargo test -p rollout`，7 passed）覆盖的是决策表的穷举、反向断言
（新版不健康时永远不 `promote`）、以及探活的四种响应（200/503/关端口/空响应）
和 `HTTP/1.1 200 OK` 这类状态行的解析边界。

## 4. 接进真实部署（systemd 蓝绿）

演练验证的是**判据**；真实切换是编排。两个实例用模板单元跑：

```bash
# /etc/systemd/system/rp-server@.service 里把 RP_PORT 设为端口变量（%i）
systemctl start rp-server@7801            # 新版（绿）
rp-rollout --old 127.0.0.1:7800 --new 127.0.0.1:7801 --auth "Bearer $T" \
           --json-out /var/lib/rip/rollout/last.json
case $? in
  0) # 放量：反代 upstream 指到 7801，然后 systemctl stop rp-server@7800 ;;
  3) # 回退：什么都不动，systemctl stop rp-server@7801 ;;
  4) # 停手：人工看两侧日志，别切 ;;
  *) echo "闸门自己出错（参数/写盘），别当成可以切" >&2 ;;
esac
```

**注意 `1` 与 `4` 的区别**：`1` 是工具自己出错（参数错、写盘失败），
`4` 是"两侧都不健康"。前者说明**闸门没给出结论**，此时切不切都不是它说的。

## 5. 没证明的东西

1. **反代 upstream 热切换未演练**：Caddy/nginx 的 reload 行为、连接排空时长、
   长连接（SSE，`/api/events`）在切换时的重连行为都没测。SSE 客户端在
   `systemctl stop` 时会收到断流，需要客户端重连——这一条在
   `docs/phase10/SOAK-EVIDENCE.md` 的口径之外，属未验证。
2. **分批（canary 百分比）未实现**：本工具只做"全量切/全量回"。按比例放量需要
   反代权重支持，属部署层，不在这个 crate 里。
3. **多副本一致性**：两个实例共用同一个 sqlite 会成为新的单点；真实蓝绿要么
   读写分离，要么在切换窗口内禁写。这一点与 `docs/operations/SYSTEMD-DEPLOY.md`
   §5 的"单库写"是同一个坑。

## 种子库：干净检出里根本没有

`migrations/platform*.db` 在 `.gitignore` 里（`*.db`），所以 CI 的干净检出**没有任何
种子库**。演练脚本原来的写法是 `cp migrations/platform-fullbatch.db …`，在 CI 上这个
`cp` 直接失败，随后服务起在空路径上、探活 500 → 整条演练判红。表现出来像"灰度逻辑
坏了"，实际是"没有库"——这是最容易误判的一类红。

现在的行为：找不到种子库就按 `migrations/[0-9][0-9][0-9]_*.sql` 顺序现场建一份
（42 个脚本 → 87 张表，SQLite 毫秒级），并断言 `tool` / `tool_run` 两张表存在。
建完再拷两份给 old/new 实例，保证两侧同源。

复验方式（不用 CI）：

```bash
W=$(mktemp -d /tmp/rp-drill.XXXX); mkdir -p "$W/target/debug" "$W/migrations"
cp -r scripts apps "$W"/; cp target/debug/rp-rollout "$W/target/debug/"
cp migrations/*.sql "$W/migrations/"      # 只拷 sql，不拷 db —— 复现干净检出
cd "$W" && bash scripts/rollout_drill.sh  # 期望 PASS=6 FAIL=0
```
