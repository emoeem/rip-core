---
name: voip-sip-attack
description: VoIP / SIP 攻击面。SIP 设备与 PBX 指纹（Asterisk/FreeSWITCH/Cisco CUCM/Avaya/3CX/Yeastar）、OPTIONS/REGISTER 枚举与用户存在性 oracle、SIP 无认证 INVITE 国际长途滥用（toll fraud）、extension 弱口令 REGISTER 爆破、SIP 消息注入与 Via/Contact 伪造、RTP 抓包与未加密语音提取、TLS/SRTP 降级、CDR 与语音信箱越权读取。含"未授权 REGISTER 硬件话机"的合法停止条件与防诈骗纪律
whenToUse: 端口 5060/5061/5080(SIP)、5060+UDP、2000( Skinny/SCCP)、4569(IAX2)、5038(Asterisk AMI)、5222 出现；内网出现 IP 话机/呼叫中心/PBX
role: vuln-scan
enabled: true
---

# VoIP / SIP 攻击面

## 0. 三条红线

1. **不做国际长途盗打**。toll fraud 是真实资金损失，验证"可打外线"只需一次到**自有号码**的呼叫，或纯信令 `OPTIONS` 判定，不实际建立通话。
2. **不干扰生产话务**。REGISTER 抢注会让真实话机掉线；只在演练允许时对**测试分机**做，且测完立即注销。
3. **不录音他人通话**。RTP 抓包只用于证明"媒体未加密"，抓到即停，不落盘解码他人音频。

## 1. 指纹

| 端口 | 服务 | 判据 |
|---|---|---|
| 5060/udp+tcp | SIP | `OPTIONS sip:<ip> SIP/2.0` → 回 `200 OK` + `Server:` 头 |
| 5061 | SIP over TLS | TLS 握手 + `OPTIONS` |
| 5080 | SIP 备用 | 同 5060 |
| 2000/tcp | Cisco SCCP (Skinny) | 二进制，`\x00\x00\x00\x00` 注册报文 |
| 4569/udp | IAX2 (Asterisk 旧协议) | `IAX2` 帧 |
| 5038/tcp | Asterisk AMI | 明文 banner `Asterisk Call Manager/1.1` |
| 5222 | XMPP（部分 PBX 集成） | `<stream:stream` |

`Server:` 头直接给厂商：`Asterisk PBX`、`FreeSWITCH`、`Cisco-CUCM`、`3CX`、`Yeastar`、`Grandstream`、`Mitel`、`Avaya`。

## 2. OPTIONS 探针（无副作用）

```
OPTIONS sip:100@<ip> SIP/2.0
Via: SIP/2.0/UDP 1.2.3.4:5060;branch=z9hG4bK-1
From: <sip:probe@1.2.3.4>;tag=1
To: <sip:100@<ip>>
Call-ID: probe-1
CSeq: 1 OPTIONS
Contact: <sip:probe@1.2.3.4>
Max-Forwards: 70
Content-Length: 0
```
判据：
- `200 OK` + `Allow: INVITE, ACK, CANCEL, OPTIONS, BYE, ...` → 分机存在且活跃（大量 PBX 对任何分机都回 200，此时**不是 oracle**）。
- `404 Not Found` / `403` → 分机不存在或权限拒。
- 对比多个分机号（100/101/1000/8000）的响应差异，**只有存在差异才是 oracle**。

`Allow` 里若含 `MESSAGE`/`PUBLISH`/`SUBSCRIBE` → 可测 SIP 消息注入与未授权 presence。

## 3. 未授权 REGISTER（弱口令面）

```
REGISTER sip:<ip> SIP/2.0
...
Authorization: Digest username="100", realm="<realm>", nonce="<from 401>", uri="sip:<ip>", response="<computed>"
```
流程：先发无认证 REGISTER → 收 `401 Unauthorized` + `WWW-Authenticate: Digest ... realm=... nonce=...` → 用分机号+口令算 response。
弱口令表：`100/100`、`101/101`、`<ext>/<ext>`、`admin/admin`、`<ext>/1234`、`<ext>/123456`。
**停在这里**：一次成功 REGISTER 已证明"分机弱口令 + 可冒名接听/拨打"，不要真的去接听。

## 4. Toll fraud 判定（安全做法）

有认证分机后，测外线能力**只用**：
```
INVITE sip:1000@<ip> SIP/2.0     # 内部测试分机，不落 PSTN
```
或查 `Dialplan` 暴露（FreeSWITCH 的 `mod_xml_rpc` 未授权 `http://ip:8080/xml_rpcapi/`）→ 读 dialplan 里是否有 `_9XXX` 之类外线前缀 = 证明"可打外线"，不实际拨。

Asterisk AMI 未授权（5038 明文 banner 直接给，口令默认 `admin/amp111` 或 `admin/admin`）→ `Action: Originate` 可发起任意呼叫，**这条只读 `Action: Status` / `Action: CoreStatus` 证明面存在，不 Originate**。

## 5. RTP / 媒体面

- 抓包 `tcpdump -i eth0 -n udp portrange 10000-20000` → RTP 头 `80`/`V=2` → `rtpbreak`/`Wireshark` 可还原音频 → **证明未加密即停**。
- SRTP 判据：RTP payload type 与 `a=crypto:` in SDP。无 SRTP 才是"明文语音"。
- 语音信箱：`*98`/`*86`（Asterisk）、`*97` 常见；弱 PIN（`1234`/`0000`）可越权听他人留言 → 高危 PII。

## 6. 内网摆渡价值

- PBX 常是 Linux（Asterisk/FreeSWITCH）+ Web 管理面（FreeSWITCH `:8080`、Asterisk `:8088` `ari`）→ 弱口令即 shell。
- IP 话机（Grandstream/Yeastar/Cisco 79xx）常带**未授权 Web 管理**与 `cfg<MAC>.xml` 明文配置下载 → 里面直接有 SIP 口令 + TFTP 服务器地址。
  ```
  GET http://<phone>/cfg000b82xxxxxx.xml
  ```
  这条命中率很高且无副作用（只读一个文件）。
- 呼叫中心坐席 PC 与话务网同段 → 拿下坐席机可监听信令。

## 7. fail-closed 判据

- `OPTIONS` 对所有分机都回 `200` → **没有 oracle**，不要写"可枚举分机"。
- `401` 但 `WWW-Authenticate` 缺失 → 非标准实现，可能直接放行，需看后续 INVITE 是否 200。
- 5038 端口有 banner 但 `Action: Login` 一直 `Response: Error` → AMI 口令非默认，面存在但未破，记"发现"。
- 抓到 UDP 5060 流量但无 RTP → 只有信令，媒体走别的网段（可能被 VLAN 隔离）。
- 话机 Web 200 但要 digest → 不是未授权。

## 8. 工具

`sipp`（信令压测/构造）、`sipvicious`（`svmap`/`svwar`/`svcrack`）、`sipsak`、`nmap --script sip-methods,sip-enum-users`、`enumiax`、`rtpbreak`、`Wireshark`（Statistics → VoIP Calls）。
`svwar` 是最快的分机枚举（注意它对所有分机都可能报存在，须人工看响应差异）。
