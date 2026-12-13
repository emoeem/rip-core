---
name: web-fingerprint
description: Web 服务指纹识别：框架、中间件、CMS、组件版本与 404/错误页指纹，用于锁定 Nday 与判断哪个后端在应答
whenToUse: 已发现 HTTP/HTTPS 服务，需要识别技术栈 / 分辨同一 IP 上多个 vhost 分别是什么 / 判断 404 页属于哪个产品时
role: recon
enabled: true
---

# Web 指纹

指纹的价值不在"知道它是什么"，而在**"知道它是什么版本、能不能找到 Nday、以及这个响应到底是哪个后端出来的"**。

## 五层判据（从便宜到贵）

1. **响应头**：`Server`、`X-Powered-By`、`Set-Cookie`（`JSESSIONID`=Java、`PHPSESSID`=PHP、`connect.sid`=Express、`laravel_session`=Laravel）、`CF-RAY`/`cf-cache-status`=Cloudflare、`x-vercel-id`=Vercel。
2. **404 页指纹（最实用）**：不同后端返回的 404 **字节数不同**，这是分辨 vhost 归属最快的办法。

   ```bash
   # 同一 IP / 不同 Host，打一个必定不存在的路径，看 body 长度与特征
   for h in a.example.com b.example.com; do
     printf '%-24s ' "$h"
     curl -s -o /tmp/b -w '%{http_code} %{size_download}B ' -H "Host: $h" https://<IP>/__nonexistent_$$
     head -c 60 /tmp/b | tr -d '\n'; echo
   done
   ```
   > 实战：`19B "404 page not found"` = Go 后端；`27163B` R2 自定义域页 = Cloudflare R2；`783B`/`547KB` HTML = SPA catch-all；`151B` = nginx。
   > **能靠 404 页大小分辨后端，就不需要去猜路径。**

3. **静态资源与 build 信息**：`/assets/index-<hash>.js` 的 hash、`__NEXT_DATA__`、`/_nuxt/`、`/static/js/main.<hash>.js`、`<meta name="generator">`。
   拿到主 bundle 后用正则掏 API 路径（比目录爆破准得多，见技能 `web2-recon`）。
4. **主动探测**：`nuclei -u <url> -tags tech`、`httpx -tech-detect`。
5. **版本比对**：把 vendor/product/version 落库，再去 RTIS 库查对应 Nday（`redteam_poc_search` 或 `mcp__rtis__redteam_poc_search`）。

```bash
# 批量存活 + 指纹（ProjectDiscovery 版必须用 ~/go/bin/httpx）
~/go/bin/httpx -l runs/subs.txt -tech-detect -title -status-code -web-server \
  -cdn -ip -o runs/httpx.txt

# 单点深挖
nuclei -u https://target -tags tech,exposure -silent
```

## 批量（内网 / 大网段）

用 `gogo`（技能 `gogo-intranet`），主动指纹要加 `-v`：

```bash
gogo -i 10.0.0.0/16 -p top2 -v --af -o runs/gogo-internal
```

## 落库

写 `fingerprint` 表：`category`（Web服务器/中间件/框架/CMS/数据库/VPN网关）、`vendor`、`product`、`version`、`confidence`（0–1）、`evidence`（判定依据：具体头/路径/banner 片段）。

## 反知识

- **`Server: nginx` 不代表只有 nginx**。反代后面可能是 Tomcat/Go/Java，真正的后端要靠 404 页大小、`X-Application-Context`、错误页堆栈区分。
- **favicon hash 弱**。next.js / 宝塔 / WordPress 默认 favicon 全站雷同，命中只能当线索，不能当结论（这条在测绘平台里误报率极高）。
- **`via`/`x-cache` 头会骗人**。CDN 回源失败时它照样带 `x-cache: HIT`，得看 `cf-cache-status` 或直接比对两次请求的 body hash。
- **WAF 的拦截页也是一种指纹**。Cloudflare 的 `Just a moment...`、长亭的 `403 Forbidden`、安全狗的 `网站防火墙` —— 认出 WAF 才知道后面该换编码/换路径而不是继续打。
- **版本号经常是假的或被剥掉**。`Server: nginx` 不带版本是常态；别因为看不到版本就跳过 Nday 排查，改用行为指纹（特定路径返回、特定 header 组合）。
