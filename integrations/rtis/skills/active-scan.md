---
name: active-scan
description: 主动端口与服务扫描（nmap/masscan），严格遵守授权范围
whenToUse: 需要确认资产存活与开放端口时
role: recon
enabled: true
---

## 前置检查

1. 确认目标 CIDR 在授权范围内。
2. 确认当前时间窗口允许主动扫描。
3. **跑出口污染闸门**（见下一节）—— 没跑就扫出来的端口面一律不可信。

---

## ⛔ 第 0 步：出口污染闸门（每次扫描前必跑）

`nmap -sT` / `naabu` 默认 / 任何走 `connect()` 的程序，在本机开着
**tproxy / TUN / redirect 模式的代理**（dae、clash、v2ray、sing-box、surge 等）时，
会被代理**在本地先代目标完成三次握手**（accept-early）。上游连不上时代理不返 RST，
`connect()` 已经返回成功 → 扫描器判 `open`。

结果：`nmap -sT -p-` 得到 **65535/65535 全 open**，看起来像"目标开了所有端口"或"有 tarpit"，
实际是你自己的代理把所有端口都代答了。

### 三条判据（任一成立即判定出口被污染）

| # | 判据 | 干净时的期望 | 被污染时的表现 |
|---|---|---|---|
| J1 | `ping -c3 <target>` 的 RTT 与 `nc -z <target> 1` 的耗时对比 | 两者同量级（都 ~数百 ms 到国外主机） | connect 只用 **0.1–0.3 ms** 而 ping 是 **200+ ms** → 三次握手指向本地 |
| J2 | **TEST-NET 必关地址** `192.0.2.1:80`（RFC 5737 保留，永不提供服务） | `timeout` / 连接被拒 | **CONNECT_OK < 5 ms** → 一定有中间人在代答 |
| J3 | 同一主机上**必然关闭**的端口：`1.1.1.1:1`、`<target>:1`、`<target>:65534` | 失败 | 全部 CONNECT_OK → 全部是代答 |

J1 的算式最容易被忽略：`nmap` 输出第一行 `Host is up (0.00032s latency)` 就在那里，
0.32 ms 到一台欧洲主机物理上不可能（光速往返 ~40 ms 起）。做一次除法就能识破。

### 快速自检脚本

```bash
# 保存为 /tmp/egress_guard.py，退出码 0=干净 2=被代答 3=不确定
python3 - <<'PY'
import socket, subprocess, sys, time, re
TARGET, TESTNET = sys.argv[1] if len(sys.argv)>1 else "TARGET_IP", "192.0.2.1"

def tcp_ms(host, port, t=3.0):
    s = socket.socket(); s.settimeout(t); t0=time.time()
    try:    s.connect((host, port)); return (time.time()-t0)*1000, True
    except Exception: return (time.time()-t0)*1000, False
    finally: s.close()

def ping_ms(host):
    try:
        out = subprocess.run(["ping","-c","3","-W","2",host],
                             capture_output=True, text=True, timeout=12).stdout
        m = re.findall(r"time=([\d.]+) ms", out)
        return float(m[-1]) if m else None
    except Exception: return None

rtt = ping_ms(TARGET)
c_ms, c_ok = tcp_ms(TARGET, 1)
tn_ms, tn_ok = tcp_ms(TESTNET, 80)
print(f"ping RTT      : {rtt} ms")
print(f"connect :1    : {c_ok} in {c_ms:.3f} ms")
print(f"TEST-NET 80   : {tn_ok} in {tn_ms:.3f} ms")

if tn_ok and tn_ms < 5:
    print("VERDICT: POLLUTED (TEST-NET answered)"); sys.exit(2)
if c_ok and rtt and c_ms < 1.0 and rtt > 20:
    print("VERDICT: POLLUTED (connect faster than RTT)"); sys.exit(2)
print("VERDICT: CLEAN"); sys.exit(0)
PY

python3 /tmp/egress_guard.py <TARGET_IP>
```

### 修复：把扫描器钉到直连出口

**dae**（`~/.config/dae/config.dae`）：

```dae
# ⚠️ 写 `-> direct` 无效：dae 的 direct 仍走用户态转发，accept-early 照样发生。
#    必须用 must_direct（内核直连、不进 dae 处理链）
pname(nmap, naabu, masscan, nc, ncat, socat, zmap) -> must_direct
```

**通用工具**（clash/v2ray/sing-box 等没有按进程分流时）—— 用专属软链骗过 `pname` 匹配：

```bash
mkdir -p ~/bin
ln -sf /usr/bin/curl    ~/bin/ptcurl
ln -sf /usr/bin/nmap    ~/bin/ptnmap
ln -sf /usr/bin/nc      ~/bin/ptnc
```

然后配置里加 `pname(ptcurl, ptnmap, ptnc) -> must_direct`。
原理：dae 的 `pname()` 读 `/proc/<pid>/comm`，**软链执行时 comm = 软链的基名**，
所以 `ptcurl` 能被单独匹配，不必把系统 curl 整体踢出代理。

配置权限要求 ≤ 0640（`chmod 0644` 会报 `too open`，dae 拒绝加载）。

`clash` 系列：TUN 模式下无法按进程排除，改用 `tun.enable: false` + 显式 `http/socks` 代理，
再给需要的工具设 `ALL_PROXY=`；或者用 `iptables -m owner --uid-owner` 把某个用户绕过 REDIRECT。

### 修好之后的验证

```bash
python3 /tmp/egress_guard.py <TARGET>
# 期望：VERDICT: CLEAN，且 nmap -sT -p 22,80,443 只报真实开放的那几个
```

**为什么 `masscan` 之前 0 命中**：它用原始套接字自己发 SYN、不听内核 `connect()`
的结果，所以**天然免疫 accept-early**。当时它扫 22/80/443/3306/6379/27017 全 0 命中，
而 `nmap -sT` 全 open —— 这两个结果的差异本身就是"出口被污染"的最强证据，
却被误读成"目标有 tarpit / IPS"。

---

## 命令

- 快速存活：`nmap -sn <cidr>`
- 全端口（限速）：`nmap -sS -p- --min-rate 1000 -T4 <target> -oX runs/nmap-full.xml`
- 服务版本：`nmap -sV -sC -p <ports> <target> -oX runs/nmap-svc.xml`

> `-sS`（半开扫描）同样免疫 accept-early，因为它也自己构造 SYN。
> **只有 `-sT` 会被污染**。不确定出口是否干净时，优先用 `-sS`。

## 读结果的纪律

1. **先看 `Host is up (x latency)`**。`< 1 ms` 到境外主机 → 回去跑闸门。
2. **`tcpwrapped` 不等于"服务有防护"**。它常是代答的产物：握手成了但没人说话。
   用 `-sV` 看到 `tcpwrapped` 时，先确认出口干净，再怀疑目标。
3. **全端口全 open 几乎必然是假象**。真实主机从不会 65535 全开。
4. **多源交叉**：`masscan`（原始套接字）与 `nmap -sT`（connect）结果**不一致**时，
   以下者为准，并记录不一致本身作为污染证据。
5. **同一批结论不要跨出口混用**。经代理测的端口面与直连测的端口面是两个世界，
   不能互相引用、不能拼成一张表。

## 本地已备好的工具（绝对路径，优先用它们，不要手搓）

| 用途 | 命令 |
| --- | --- |
| 端口扫描 | `nmap` / `masscan` / `naabu`（SYN 需 root，否则加 `-scan-type c`） |
| 内网综合扫描 | `fscan`（技能 fscan-intranet） |
| 内网测绘/指纹 | `gogo`（技能 gogo-intranet） |
| HTTP 探测（ProjectDiscovery） | `~/go/bin/httpx`（**注意：`/usr/bin/httpx` 是 Python httpx 库的 CLI，不是这个**） |
| 子域/解析 | `subfinder`、`dnsx` |
| POC 扫描 | `nuclei`（模板已在 `/usr/share/nuclei-templates`） |
| 目录爆破 | `ffuf`、`dirsearch` |
| 隧道 | `suo5`、`chisel`、`frps` / `frpc` |
| 完整清单 | 现算，不依赖任何清单文件 ↓ |

**工具就位自检**（不需要 `清单.md`，直接问系统）：

```bash
for t in nmap masscan naabu fscan gogo subfinder dnsx nuclei ffuf dirsearch \
         sqlmap nikto suo5 chisel frpc frps katana ksubdomain python3 java; do
  p=$(command -v "$t" 2>/dev/null) && printf '  ✅ %-12s %s\n' "$t" "$p" \
                                     || printf '  ❌ %-12s 缺失\n' "$t"
done
printf '  ✅ %-12s %s\n' "httpx(PD)" "$HOME/go/bin/httpx"
ls -d /usr/share/nuclei-templates >/dev/null 2>&1 \
  && echo "  ✅ nuclei-templates $(find /usr/share/nuclei-templates -name '*.yaml' | wc -l) 个" \
  || echo "  ❌ nuclei-templates 缺失"
```

旧文档说的「`清单.md` 是说明文件，缺了不代表扫描器没装」是对的——但现在连 `toolkit/` 目录都没有，
所以**一切以 `command -v` 的实测为准**，不要相信文档里写的路径。Windows 与 ARM 构建确实不在本机。

## 落库要求

provenance = `active`，tool = `nmap`/`masscan`，记录 scan_run。
**结果里必须带出口判定**：`egress=direct` 或 `egress=proxied(<出口IP>)`；
被污染的结论不许落库成端口事实。

## 反知识（不能从这得出什么）

- 「全 open」≠「目标开了全部端口」，也 ≠ 「目标有 tarpit」。先排除自己的代理。
- 「masscan 0 命中」≠「目标无服务」。可能你给的端口集本身就不对，或目标只对特定源 IP 开。
- 「`Host is up`」≠「目标在线」。它只说明你的套接字连上了某个人。
- 「`-sV` 拿到了 banner」≠「出口干净」。代答之后，真上游仍可能回 banner（例如 nginx 默认页）。
- 判「桶是否被限速」这类问题同理：**先确认桶是满的还是空的**，再解释响应。
