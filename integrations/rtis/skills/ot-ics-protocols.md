---
name: ot-ics-protocols
description: 工控/OT 协议攻击面（Modbus/TCP、S7comm、DNP3、BACnet、OPC-UA、PROFINET、EtherCAT、MELSEC、CIP/EtherNet-IP、HART/WirelessHART）。功能码语义与未授权写判定、单元/站号枚举、PLC 指纹（S7 的 COTP、MELSEC 的 0x5000）、OPC-UA 的 endpoint 匿名获取与匿名写入、BACnet Who-Is 广播、DNP3 的 outstation 地址扫描。含"读 vs 写"的授权红线与安全停止条件（决不下发停机命令）
whenToUse: 目标端口命中 502(Modbus)/102(S7)/20000(DNP3)/47808(BACnet)/4840(OPC-UA)/44818(EtherNet-IP)/5000+(MELSEC)/34962-34964(PROFINET)；内网出现 PLC/HMI/SCADA/水厂电厂轨交等场景
role: vuln-scan
enabled: true
---

# 工控 / OT 协议攻击面

## 0. 红线（先读这条）

OT 环境的一条错误写命令可以直接停机、损坏设备或造成人身风险。本文所有探针**默认只读**：
- **只允许**：读设备标识、读保持寄存器/输入寄存器、读线圈状态、读系统状态、读拓扑。
- **禁止**：写线圈（FC 05/15）、写寄存器（FC 06/16）、启停、复位、参数下发、固件升级。
- 需要证明"可写"时，用**越界/非法地址**触发异常码（返回 ILLEGAL DATA ADDRESS 即证明协议可达且解析正常），**不实际写入有效地址**。
- 客户未书面确认 OT 段可测时，只做被动识别（端口/指纹），不发功能码。

## 1. 协议与端口

| 协议 | 端口 | 指纹/判据 |
|---|---|---|
| Modbus/TCP | 502 | 发 FC03 读 0x0000 起 1 个寄存器，回 MBAP 头（`txid` 回显 + `proto=0` + `len`） |
| S7comm (Siemens) | 102 | 先 COTP CR（`11 e0 00 00 00 01 00`）→ CC 回 `11 d0`；再 S7 `Setup communication` |
| DNP3 | 20000 | 链路层 `05 64 <len> 05 c0 01 00 00 00`（Reset Link）→ 回 `05 64` |
| BACnet/IP | 47808/udp | `Who-Is` 广播 `81 0a 00 05 01 20 ff ff 00 ff 10 08` → 收 `I-Am` |
| OPC-UA | 4840 | binary `HEL` 报文 `HELF` + 版本；或 HTTPS 4840 的 `/discovery` |
| EtherNet/IP (CIP) | 44818 | `List Identity` 命令 `63 00` → 回 `63 00` + vendor/device type |
| PROFINET | 34962-34964 | DCP `Identify` 组播 `fe fe 05 00 ...` → 回 `fe fe 05 01` |
| MELSEC (Mitsubishi) | 5000-5007 | `5000 00 ff ff 03 00 0c 00 10 00 01 04 00 00` (CPU model read) |
| EtherCAT | 34980 | 主站扫描需 raw socket，一般只做端口识别 |

## 2. Modbus 读探针（安全）

```
# FC03 读保持寄存器，unit=1，addr=0，qty=1
txn=0001 proto=0000 len=0006 unit=01 fc=03 addr=0000 qty=0001
raw = 0001 0000 0006 01 03 0000 0001
```
判据：
- 回 `... 01 03 02 xx xx` → 真实 Modbus 从站，可读。
- 回 exception `... 01 83 02`（ILLEGAL DATA ADDRESS）→ 协议通、地址不存在 → **同样证明"无需认证即可发功能码"**，这是 OT 里最有力的未授权证据。
- 无响应 → 可能 unit id 错（遍历 0-255，但**限速 1 req/s**，很多 PLC 只有一个 unit 会响应且过量请求会掉线）。

**不要**用 nmap 的 `modbus-discover` 全 unit 扫（会打挂老 PLC），手工单发。

## 3. S7comm

两步：
1. COTP Connect Request：`03 00 00 16 11 e0 00 00 00 01 00 c1 02 01 00 c2 02 01 02 c0 01 0a`
   → 回 `03 00 00 16 11 d0 ...` = COTP 通。
2. S7 Setup Communication（`f0 00 00 01 00 01 03 c0`）→ 回 `f0` = S7 服务通。
3. 读 PLC 型号：`S7 Read SZL`（`04 01 12 04 11 44 01 00 ff 09 00 04 00 11 00 01`）→ 返回 `6ES7 ...` 型号串 → 直接映射到已知 CVE（如 CVE-2019-10929 的 S7-1200 面）。

**停在这里**：读 SZL 已足够证明"未认证可读 PLC 身份"，不需要 Function Block 上传/下载。

## 4. BACnet

UDP 47808 发 Who-Is（全局广播 `ff ff`），收 I-Am 就有 device instance + vendor id。
- 遍历 object list（ReadProperty `object-identifier=Device,<instance>`）可读设备名/型号/固件 → **只读**。
- 写优先级数组（WriteProperty priority 1-16）= 直接控制 → **禁止**。

## 5. OPC-UA

- `GET https://host:4840/discovery` 或 binary `GetEndpoints`（`HELF` 握手后 `OPN`）→ **多数部署允许匿名 GetEndpoints**，返回 security policy 列表与 endpoint URL → 这本身是有效发现，不是漏洞。
- 匿名 `Browse` 能读到地址空间 → 中风险（信息泄露）。
- 匿名 `Write`/`Call` → 高危，但**必须先确认客户授权**，写操作可能改生产参数。
- 常见错配：endpoint 声明 `Basic256Sha256` 但服务端 accept `None` → 用 `None` policy 连接测试（只 Connect + Read，不 Write）。

## 6. 内网摆渡价值

- PLC/HMI 常是**双网卡**：一个接 OT 网、一个接 IT 网（工程师维护口）→ 拿到 HMI 的 Windows 主机 = 进入 OT 的桥。
- HMI 常跑 Windows XP/7 + 老版 WinCC/FactoryTalk，且**关闭防火墙**、共享口令弱。
- SCADA 历史库（OSIsoft PI / Wonderware）常有 SQL Server `sa` 空口令或 `xp_cmdshell` 开启。

## 7. fail-closed 判据

- 端口 502 有响应但 MBAP 头 `proto != 0` → 不是 Modbus（可能是串口网关透传），换协议再判。
- S7 COTP 回 `d0` 但 Setup Communication 超时 → 会话数已满（老 CPU 只支持 1-2 个连接），**不能判"不存在"**，等 30s 重试一次。
- BACnet 只收到 `I-Am` 但 ReadProperty 全超时 → 设备只广播不响应单播，记"仅发现"。
- 任何协议读到非预期数据（如型号串是乱码）→ 停止，可能是蜜罐或私有变种。

## 8. 工具与纪律

- `nmap -sU -p 502,47808 --script modbus-discover,bacnet-info` —— **仅在客户允许时**，nmap 的 modbus 脚本会遍历 unit。
- `plcscan` / `s7scan` / `mbpoll`（单个寄存器读写）/ `opcua-client`
- 速率：OT 设备 CPU 极弱，**单协议 1 req/s 上限**，全段扫描前先确认维护窗口。
