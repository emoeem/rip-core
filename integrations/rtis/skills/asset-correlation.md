---
name: asset-correlation
description: 资产关联：域名↔IP↔C 段↔证书↔服务的图谱化，用于从单点资产推出整片攻击面
whenToUse: 信息收集阶段性收口，需要形成资产关系视图 / 从一台机器找同源资产 / 判断两个域名是否同一套基础设施时
role: recon
enabled: true
---

# 资产关联（图谱化）

单个资产没有价值，**能推出「它还有哪些同伙」才有价值**。本技能负责把零散资产连成图。

## 五类边（全部用 `redteam_asset_link` 写）

| 边 | 起点 → 终点 | 怎么得到 |
|---|---|---|
| `resolves` | domain → asset(asset_id) | `dig +short A`、`dnsx -a -resp`、massdns 批量 |
| `contains` | segment(cidr) → asset | 把 IP 归到 `/24`，`ipaddress.ip_network(ip+'/24', strict=False)` |
| `exposes` | asset → port | 端口扫描结果（**注意：端口可能是 tarpit 假象，见 `active-scan` 的出口闸门**） |
| `shares_cert` | asset ↔ asset | 证书 SAN/CN 相同、或同一 `serialNumber`（crt.sh / certspotter / `openssl s_client`） |
| `trusts` | asset ↔ asset | 同一会话/同一 JWT 签发者/同一 OAuth client_id 通用于多站 |

## 三条最值钱的推理

1. **证书反推**：一张证书的 SAN 里常带**没被 DNS 记录暴露的内部域名**（`*.corp.inner`、`admin-uat`）。
   拿到证书就把每个 SAN 当候选域名解析一遍，命中即新增资产。
2. **C 段反推**：目标主站在云上时，C 段里往往有同组织的其他主机。
   判据不是"同 C 段"，而是**同 C 段 + 同证书/同 favicon hash/同 server header 组合**——单独同 C 段误报率极高（共享机房）。
3. **灰云反推（最有效）**：主域走 CDN，但**某个子域忘了开代理**，A 记录就是源站真实 IP。
   `dig +short A <sub>` 对每个子域逐个查，把返回的 IP 与已知 CDN 段（Cloudflare `104.16.0.0/13`、`172.64.0.0/13`）比对，
   **不在 CDN 段里的就是灰云**。这一步能直接把「只能在 CDN 后面打」变成「可以直连源站」。
   > 实战先例：chaosai 演练里 `admin-platform.<另一个域>` 灰云暴露 `178.63.4.133`，
   > 直连后拿到一整套经 CDN 完全不可见的面板后端（60+ 路由），并且限速宽松 19 倍。

## 收口动作

```bash
# 1) 枚举完子域后，逐个查 A 记录并标出灰云
for d in $(cat runs/subs.txt); do
  ip=$(dig +short A "$d" | head -1)
  [ -z "$ip" ] && continue
  case "$ip" in
    104.1[6-9].*|104.2[0-9].*|172.6[4-9].*|172.7[0-1].*) echo "CF   $d -> $ip" ;;
    *) echo "GREY $d -> $ip" ;;   # ← 灰云，重点看
  esac
done | tee runs/greycloud.txt

# 2) 把结果写进图谱
#    redteam_asset_add(ip=..., names=[{name:d, provenance:passive}], provenance=passive, tool="dig")
#    redteam_asset_link(src_kind="domain", src_id=d, dst_kind="asset", dst_id=<asset_id>, relation="resolves")
```

## 反知识

- **同 C 段 ≠ 同组织**。共享机房、云厂商的公网段里混着几百家客户，必须叠加第二个指纹才敢认。
- **favicon hash 不是强指纹**。大量站点用同一套模板（next.js 默认 favicon、宝塔默认页），命中了只能当线索。
- **DNS 历史记录经常骗人**。过期的 A 记录指向已释放的 IP，那是别人的机器，不是目标的。
  Wayback / SecurityTrails 的旧记录只能用来"提示还有哪些子域曾经存在"，**不能直接当当前资产打**。
- **`contains` 边不要给整个 /8 或 /16 建一条边**，会污染图谱；只对实际出现过的 /24 建。
