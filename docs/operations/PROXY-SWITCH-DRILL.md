# PROXY-SWITCH-DRILL — 反代 upstream 热切换 + SSE 排空演练（E10 R11）

`docs/phase10/PRODUCTION-READINESS-MATRIX.md` 的 R11 原来写着「反代 upstream 热切换未演练
（Caddy/nginx reload、连接排空、SSE 长连接重连行为未测）」。这一页补的正是这一条，
但**只补到语义层**，原因和边界都写在下面第 1 节，不许含糊成「反代已验证」。

- 反代模型：`scripts/proxy_switch_drill/proxy.py`（python stdlib，HTTP/1.1 明文）
- 上游：`scripts/proxy_switch_drill/backend.py`（`/health`、SSE `/events`、`/slow`）
- 演练：`bash scripts/proxy_switch_drill/drill.sh` → `target/proxy_drill/`

## 1. 这是什么 / 这不是什么（先看这段）

### 这是什么

python 手写的最小反代的**语义模型演练**。它验的是「切换语义」这四个行为：

| 语义 | 模型里的实现 | 对应真反代的什么 |
|---|---|---|
| 原子换指针 | `POST /__switch` 用一把 `threading.Lock` 保护 `active` | nginx `reload` 后新 worker 共享新配置、Caddy `admin /load` 换配置 |
| 在途连接绑老上游 | 请求**开始转发前**读一次 `active` 并绑在本连接 | nginx 老 worker 把在途请求做完才退（graceful shutdown） |
| SSE 逐块流式 | `readline()` → 逐块 chunked 写 + `flush()`，不整体 buffer | `proxy_buffering off` + `X-Accel-Buffering: no` |
| 排空计数 | 切换瞬间 `in_flight` 写进响应 `drained` | `worker_shutdown_timeout` 期间还在跑的连接数 |

出问题时「哪一条坏了」是可定位的：8 条判据（T1–T8）各自对应上表的一格。

### 这不是什么

**不是 nginx / Caddy / haproxy / envoy reload 的实测。** 本机这四个全部 MISSING
（`command -v caddy nginx haproxy envoy` 全空），无 sudo，装不了。所以：

| 真反代有、模型里没有 | 后果 |
|---|---|
| `worker_shutdown_timeout` 与 worker 生命周期的耦合 | 老 worker 到底等多久、等不到怎么强杀，没验 |
| upstream keepalive 连接池 | 换 upstream 时池里的空闲连接怎么处理（`keepalive_timeout` / 池是否按 upstream 隔离），没验 |
| `proxy_buffering` / `proxy_cache` | 服务端 buffer 开着时 SSE 是否被攒成一坨（这是最常见的线上 SSE 断流根因），没验 |
| HTTP/2 流复用、TLS 会话、ALPN | h2 下一条 TCP 上多路复用流如何在 reload 时处置，没验 |
| 多 worker / 多实例、共享内存 zone | 跨 worker 的 upstream 状态同步，没验 |
| 真实客户端重连（`EventSource` / `fetch` 的自动重连与 `Last-Event-ID`） | 只验了「不被打断」；断线后的续传语义没验 |

因此结论只能是：**切换语义已演练**，不是「反代已就绪」。矩阵 R11 的「缺口」列按这个口径写。

### 有反代环境时必须补的真机演练

给出骨架，环境就绪时照着跑，判据与 T1–T8 一一对应：

```bash
# 假定 nginx 两个 upstream: old:8001 new:8002，反代监听 :8080
# 1) 基线
curl -s -D- http://127.0.0.1:8080/health | grep -i 'x-upstream\|name'
# 2) 起长连接
curl -sN http://127.0.0.1:8080/events > /tmp/sse_real.txt &
SSE=$!
# 3) 改 upstream 段并 reload
sed -i 's/server 127.0.0.1:8001;/server 127.0.0.1:8002;/' /etc/nginx/conf.d/app.conf
nginx -t && nginx -s reload
# 4) 立刻打新请求，必须落在 new
curl -s -D- http://127.0.0.1:8080/health | grep -i 'x-upstream'
# 5) 老流必须完整跑完且全部来自 old
wait $SSE; grep -c '^data:' /tmp/sse_real.txt; grep -c '"name":"new"' /tmp/sse_real.txt
```

Caddy 等价：`caddy reload --config Caddyfile`（或 `POST /load` 到 admin API），
upstream 用 `reverse_proxy old:8001 new:8002 { lb_policy ... }` 时改为调 admin 改权重。
**注意**：真机演练要顺手把上表「模型里没有」的七项各打一次（尤其
`proxy_buffering off;` 与 `proxy_read_timeout`），否则只是把模型结论复述一遍。

## 2. 组件

### `proxy.py` — 最小语义反代

```
--listen 127.0.0.1:PORT
--upstream old=HOST:PORT --upstream new=HOST:PORT ...
--active old
```

| 路由 | 行为 |
|---|---|
| `GET /__state` | `{"active","in_flight","served":{"old":n,"new":m},"switches":n}` |
| `POST /__switch` `{"to":"new"}` | 仅回环可达；锁内换 `active`，返回 `{"ok":true,"active":"new","drained":N}` |
| 其它 | 转发到本连接绑定的 upstream；响应加 `X-Upstream: old|new` |

`Content-Type: text/event-stream` 走流式分支（chunked，逐行 flush）；其余整体读后带
`Content-Length` 回。连接级错误回 502 JSON，客户端先断（BrokenPipe）静默收尾。

`RP_PROXY_MUTATION` 只服务变异负控，生产路径不设：

| 值 | 注入的缺陷 | 应打红的判据 |
|---|---|---|
| `stream_rebind` | 每块都重读 `active` 并换上游 | T5（`全部来自 old`） |
| `no_drain` | 切换响应 `drained` 恒 0 | T7 |
| `stale_header` | `X-Upstream` 恒报 old | T4 / T8 |

### `backend.py` — 上游

`--name old|new --port N --events 40 --event-interval 0.05`
`/health` → `{"name":"old"}`；`/events` → 40 条 `data: {"name":..,"i":..}` 后
`data: {"done":true}` 关流；`/slow?ms=200` → sleep 后 `{"name":..}`。

### `drill.sh` — 编排

端口 `20000 + RANDOM % 1200` 起三个连续端口（old/new/proxy）；临时文件全部落
`target/proxy_drill/`（**不写 /tmp**，本环境 /tmp 跨调用会被清）；`trap` 杀全部子进程。
末尾 `PASS=n FAIL=n`，有 FAIL `exit 1`。

## 3. 八条判据

| 判据 | 断言 | 打红意味着 |
|---|---|---|
| T1 基线归属 | `/health` 的 `X-Upstream: old` 且 body `name=old` | 初始 active 或转发基本盘坏了 |
| T2 SSE 在途 | 0.5s 后已收到 1..40 条 `data:`，流仍在跑 | 流式转发根本没起来（退化成 buffer） |
| T3 热切换 | `/__switch {"to":"new"}` 返回 `active=new` | 控制面坏了 |
| T4 新请求走新上游 | `/health` 的 `X-Upstream: new` 且 body `name=new` | 指针换了但新连接没读到（原子性坏） |
| T5 老 SSE 跑完 | 41 条 `data:`（40 事件 + done）、含 `"done":true`、`name=new` 出现 0 次、`name=old` 40 条、`i` 覆盖 0..39 | **在途流被切断或被换上游** —— 本演练的核心判据 |
| T6 切换无 5xx | 切换前后各 20 并发 `/slow?ms=50` 全 200 | 切换把正常请求打挂 |
| T7 排空计数 | `/__switch` 响应 `drained >= 1`（SSE 在途） | 没有在途连接观测，等于瞎子切换 |
| T8 双向可切 | 切回 old 后 `/health` 的 `X-Upstream: old` | 只能单向切，回滚不可用 |

另加两条「还原」断言（干净 proxy 重新起起来后 `X-Upstream=old`），以及两条变异负控
（不计入 8 条，见第 5 节）。

## 4. 复验

```bash
cd rip-core
bash scripts/proxy_switch_drill/drill.sh; echo "EXIT=$?"
grep -c '^data:' target/proxy_drill/sse_before.txt
```

实测（Python 3.14.10 / curl 8.24.0，连跑 3 次稳定）：

```
== 端口 old=20713 new=20714 proxy=20715；工作目录 target/proxy_drill
== 三进程就绪
[PASS] T1 基线 header=old
[PASS] T1 基线 body=old
   切换前已到达 data 行数=10（期望 1..39，说明流还在跑）
[PASS] T2 SSE 正在途中（未结束）
[PASS] T6a 切换前 20 个 /slow 全 200
   switch -> {"ok": true, "active": "new", "drained": 1}
[PASS] T3 切换响应 active=new
[PASS] T4 新请求 header=new
[PASS] T4 新请求 body=new
[PASS] T6b 切换后 20 个 /slow 全 200
[PASS] T5 老 SSE 在 20s 内自行结束
   sse_before.txt: 82 行，其中 data 行=41
[PASS] T5 data 行=41（40 事件 + done）
[PASS] T5 含 done 终止帧
[PASS] T5 全部来自 old（new 出现 0 次）
[PASS] T5 old 事件数=40
[PASS] T5 事件序号 0..39 无缺口
   切换时 drained=1
[PASS] T7 drained>=1（切换时 SSE 在途）
[PASS] T8 切回 header=old
[PASS] T8 切回 body=old
   state -> {"active": "old", "in_flight": 0, "served": {"old": 23, "new": 21}, "switches": 2}
== NEG-1 变异：stream_rebind（每块重读 active 并换上游）→ T5 必须红
   变异流: data=52 old=11 new=40
[PASS] NEG-1 变异让流里出现 new（T5 会红）
== NEG-2 变异：no_drain（切换时 drained 恒 0）→ T7 必须红
   NEG-2 切换响应 -> {"ok": true, "active": "new", "drained": 0}
[PASS] NEG-2 drained=0（T7 会红）
== 还原：干净 proxy 复绿
[PASS] 还原后 X-Upstream=old
   restore state -> {"active": "old", "in_flight": 0, "served": {"old": 1, "new": 0}, "switches": 0}
== 汇总: PASS=20 FAIL=0
EXIT=0
```

`target/proxy_drill/sse_before.txt`：`grep -c '^data:'` = **41**，
`"name": "old"` 40 条、`"name": "new"` **0** 条，首末：

```
data: {"name": "old", "i": 0}
...
data: {"name": "old", "i": 39}
data: {"done": true}
```

## 5. 判据能不能真红（变异负控）

三类，逐级从严：

**① 注入式（drill 内置，每次运行都跑）**

- `RP_PROXY_MUTATION=stream_rebind`：每块重读 active → `data=52 old=11 new=40`，
  即 T5 的「`new` 出现 0 次」与「`data` 行 = 41」都会红。
- `RP_PROXY_MUTATION=no_drain`：`drained=0` → T7 红。

**② 源码级变异（证明判据绑的是源码行为，不是环境开关）**

把 `proxy.py` 里 `if mutation == "stream_rebind":` 直接改成 `if True:`（模拟
「实现者根本没写绑老上游」），重跑：

```
[FAIL] T5 data 行=41（40 事件 + done） (期望=41 实际=54)
[FAIL] T5 全部来自 old（new 出现 0 次） (期望=0 实际=40)
[FAIL] T5 old 事件数=40 (期望=40 实际=13)
== 汇总: PASS=17 FAIL=3
EXIT=1
```

改回后 `diff` 与原文件 IDENTICAL，演练回到 `PASS=20 FAIL=0 / EXIT=0`。

**③ 反向判据（T2 也承重）**

`stream_rebind` 下流会被切成两段（old 11 + new 40），`data` 行数变成 52 而不是 41 ——
说明 T5 的「行数精确 41」不是装饰，它能抓到「流被换上游」这一整类缺陷。

## 6. 与 canary 判定层的关系

R11 的判定层（`crates/rollout/src/canary.rs` + `rp-canary` + `scripts/canary_drill.sh`）
回答「某个 key 该去 old 还是 new」；这一页回答「算出归属之后，把它落到 upstream 上的
那一刻，在途连接怎么办」。两层之间**仍未接线**：

- 真接法：Caddy `lb_policy` 动态权重（`admin` API 改 upstream 权重），或 nginx
  `split_clients` + `map` 生成 upstream 组，再用 `reload` 生效；
- 已知单点：蓝绿两侧共用单库（矩阵 R11「风险」列），与反代层无关但切换时会一起暴露；
- 建议顺序：先在**有反代的环境**把第 1 节真机骨架跑通，再把 `rp-canary --show-per-key`
  的输出喂进反代权重，最后才谈「灰度自动放量」。

## 7. 边界副本（给评审的一句）

> 本演练验的是「最小反代模型里的切换语义」：原子换指针、在途连接绑老上游、
> SSE 逐块流式、排空计数，8 条判据 + 3 类变异负控。它**不覆盖** nginx/Caddy 的
> `worker_shutdown_timeout`、upstream keepalive 池、`proxy_buffering`、HTTP/2 流复用、
> 客户端 `Last-Event-ID` 续传。有反代环境时必须按第 1 节骨架重跑真机，那之前
> R11 的「反代层」仍是**未接**，只是缺口从「没演练」变成「模型语义已演练、待真机」。
