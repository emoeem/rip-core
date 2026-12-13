---
name: passive-recon
description: 被动信息收集：不接触目标主机，仅用公开数据源铺开子域、IP、证书与历史资产面
whenToUse: 开工第一步 / 不想在目标日志里留痕 / 需要找出主域之外的边缘资产与灰云 IP 时
role: recon
enabled: true
---

# 被动信息收集

**核心判据：任何一条请求打出去，目标侧日志里是否会出现你的 IP。** 不会出现的叫被动，会出现的（哪怕只是 DNS 查询打到它的权威服务器）都不够被动。

## 数据源与实战优先级（按命中率排序）

| 优先级 | 数据源 | 命令 | 备注 |
|---|---|---|---|
| ★★★ | **证书透明（certspotter）** | 见下 | crt.sh 经常 404/限流，certspotter 稳 |
| ★★★ | **DNS 灰云判定** | `dig +short A <sub>` | 找没挂 CDN 的子域 = 找源站 |
| ★★ | 被动 DNS / 历史解析 | SecurityTrails、OTX、VirusTotal | OTX 免 key：`otx.alienvault.com/api/v1/indicators/domain/<d>/passive_dns` |
| ★★ | 子域聚合器 | `subfinder -d <d> -all -silent` | 多源合并，比单源全 |
| ★ | 搜索引擎 dork | `site:<d> -www`、`inurl:<d>` | 找已收录但没在子域列表里的 |
| ★ | 代码托管 | GitHub code search、grep.app | 找配置里的内部域名与密钥 |
| ★ | 公开测绘 | FOFA / Quake / ZoomEye / Shodan | 需 API key；按证书/icon hash 反查最有效 |

### 证书透明（首选，因为 crt.sh 常挂）

```bash
D=example.com
# certspotter —— 实测可用，crt.sh 在 2026-12 已多次返回 404
curl -s "https://api.certspotter.com/v1/issuances?domain=$D&include_subdomains=true&expand=dns_names" \
  | jq -r '.[].dns_names[]' | sed 's/^\*\.//' | sort -u | tee runs/crt-$D.txt

# crt.sh 兜底（可能 404，别死磕）
curl -s "https://crt.sh/?q=%25.$D&output=json" | jq -r '.[].name_value' \
  | tr ',' '\n' | sed 's/^\*\.//' | sort -u >> runs/crt-$D.txt
```

### 灰云判定（最值钱的一步）

主域走 CDN 时，**逐个查子域 A 记录**，返回 IP 不在 CDN 段里的就是灰云源站：

```bash
CF='104.1[6-9]\.|104.2[0-9]\.|172.6[4-9]\.|172.7[0-1]\.'
for d in $(cat runs/crt-$D.txt); do
  ip=$(dig +short A "$d" @1.1.1.1 | head -1)
  [ -z "$ip" ] && continue
  echo "$ip" | grep -qE "^($CF)" && echo "CDN  $d -> $ip" || echo "GREY $d -> $ip"
done | tee runs/grey-$D.txt
grep '^GREY' runs/grey-$D.txt     # ← 这些是可以直连的
```

> 灰云命中后，把 `Host: <域名>` 打到那个 IP 上，能绕掉 CDN 层的 WAF 与限速。
> 实战：某演练主域全在 Cloudflare 后面，但一个子域灰云暴露源站 IP，
> 直连后出现了经 CDN **完全不可见**的一整套面板后端（60+ 路由），且登录限速宽松 19 倍。

### 历史与旁路

```bash
# Wayback：找曾经存在过的路径（备份文件、老接口、上传目录）
curl -s "http://web.archive.org/cdx/search/cdx?url=$D/*&output=json&collapse=urlkey&fl=original&limit=5000" \
  | jq -r '.[1:][] | .[0]' | sort -u > runs/wayback-$D.txt

# 反向 whois / ASN：找同组织持有的其他网段
whois -h whois.cymru.com " -v $IP"          # ASN
# 有了 ASN 再用 bgp.he.net 或 RIPEstat 找该 ASN 的其他前缀
curl -s "https://stat.ripe.net/data/prefix-overview/data.json?resource=AS<号>" | jq '.data.asns'
```

## 落库

每条发现立刻写库，`provenance` 固定 `passive`，`tool` 写**具体数据源名**（`certspotter` / `dig` / `otx` / `wayback` / `subfinder`）：

```
redteam_asset_add(ip=..., names=[{name:<domain>, provenance:"passive"}],
                  provenance="passive", tool="certspotter")
redteam_asset_link(src_kind="domain", src_id=<d>, dst_kind="asset", dst_id=<id>, relation="resolves")
```

## 反知识

- **DNS 查询不算完全被动**。查目标的权威 NS 会在它那边留日志；查 `1.1.1.1` / `8.8.8.8` 才算干净。
- **子域列表永远不全**。落库后必须再做一轮主动爆破（`dnsx -w <字典>`）补漏，只靠被动会漏掉内网风格的命名（`admin-uat`、`10-0-0-5`）。
- **crt.sh 挂了不代表没证书可查**。换 certspotter、Facebook CT、Google CT 的 API，别因为一个源 404 就下"无子域"的结论。
- **OTX / SecurityTrails 的历史记录经常指向已释放 IP**。那是别人的机器，直接打会打错人 —— 只当"这个子域曾存在"的提示。
- **`*.example.com` 泛解析会让爆破全绿**。先测随机子域（`dig +short A zzz-random-<rand>.example.com`），有返回就是泛解析，爆破结果全部作废。
