---
name: automotive-can-bus
description: 车联网/车载总线攻击面。OBD-II 物理口与 CAN 帧格式、UDS(ISO 14229) 诊断服务与安全访问 0x27 种子密钥、DoIP(ISO 13400) 以太网诊断、CAN 网关与 ID 枚举、CAN 注入/重放/模糊测试、J1939 商用车、LIN/K-Line 低速总线、T-Box 与 IVI 的远程面（蜂窝/WiFi/蓝牙）、车钥匙中继（keyfob relay）与无钥匙进入攻击、OTA 包与签名校验。含"绝不向行驶中车辆注入"的安全停止条件
whenToUse: 目标涉及车机/T-Box/IVI/诊断仪/车队管理平台；有 OBD-II 物理接触或 DoIP 端口 13400；需要分析车辆 CAN 日志、钥匙中继、OTA 包
role: internal
enabled: true
---

# 车联网 / 车载总线攻击面

## 0. 红线

1. **绝不对行驶中或点火状态的车辆发写帧**。制动/转向/气囊相关 ID 被注入可致命。所有测试在举升、驻车、点火 OFF 或台架（bench）上做。
2. **只用只读诊断服务**（`0x22 ReadDataByIdentifier`、`0x19 ReadDTCInformation`、`0x3E TesterPresent`）。
3. 需要证明"可写"时，用 `0x27 SecurityAccess` 的错误种子请求 + `0x31` 的非法例程号触发 `7F xx 12`（subFunctionNotSupported）来证明诊断栈可达，**不下发有效例程**。
4. 钥匙中继攻击只在**自有车辆**或书面授权的车队上做。

## 1. 物理与协议层

| 层 | 标准 | 速率 | 判据 |
|---|---|---|---|
| CAN 2.0A/B | ISO 11898 | 125k/250k/500k/1M | 需知道波特率；OBD-II 默认 500k（pin 6/14） |
| CAN-FD | ISO 11898-1:2015 | 数据段最高 8M | 帧尾有 FDF 位 |
| LIN | ISO 17987 | 1–20k | 单线，主从，pin 7 常见 |
| K-Line / KWP2000 | ISO 14230 | 10.4k | 老车 OBD pin 7 |
| DoIP | ISO 13400 | 以太网 | TCP/UDP 13400，`0x02` 车辆识别请求 |
| J1939 | SAE J1939 | 250k/500k | 29-bit ID，PGN 语义 |

OBD-II 引脚：4/5 地、6 CAN-H、14 CAN-L、7 K-Line、15 L-Line、16 常电 +12V、2/10 其他总线。

## 2. 帧 ID 枚举（只监听）

```bash
# 只读监听，不发帧
candump can0
# 看谁在周期性发（0x100 间隔 10ms 多半是动力/底盘，0x3xx 车身，0x7xx 诊断响应）
```
判据：
- 周期 10ms 且 ID 在 0x0xx–0x1xx → 动力总成（**禁区**）
- 0x2xx–0x3xx → 车身/舒适（门锁、灯、雨刮）
- 0x7E0–0x7E7 → UDS 诊断请求；0x7E8–0x7EF → 响应
- 0x18DAxxxx → J1939（29-bit）

## 3. UDS（ISO 14229）诊断

```
# 会话切换（只到扩展会话，不进编程会话）
03 10 03              → 50 03 ...
# 读 VIN
03 22 F1 90           → 62 F1 90 <17 bytes VIN>
# 读 ECU 零件号
03 22 F1 87
# 读 DTC
03 19 02 09           → 59 02 ...
# SecurityAccess 请求种子（只请求种子，不发送密钥）
02 27 01              → 67 01 <seed>
```
关键：`27 01` 返回种子 = 安全访问算法存在；**拿到种子不算绕过**。想证明弱算法，需离线分析 seed→key（很多车厂算法已公开，如 FCA/Continental 的 2-byte 或 4-byte 变换），但这属于漏洞研究，产线演练通常只记"种子可获取"。

编程会话（`10 02`）+ `27 02` + `34/36/37`（RequestDownload/TransferData/TransferExit）可刷 ECU → **这是变砖风险最高的一步，演练必须明确授权且准备备份**。

## 4. DoIP

```
# 车辆识别请求（UDP 13400，payload type 0x0001）
02 FD 00 01 00 00 00 00
→ 回 02 FD 00 04 <VIN> <logical addr> ...
# 路由激活（TCP 13400，payload type 0x0005）
```
拿到 logical address 后可在 TCP 上直接跑 UDS（`7E0` 的以太网等价）。DoIP 无认证 → 接入车载以太网即等于接入诊断总线。

## 5. 钥匙中继（keyfob relay / relay attack）

- 原理：UHF 双向放大（433/868/915MHz），把钥匙信号与车内基站"拉近"，车认为钥匙在旁 → 开锁 + 一键启动。
- 设备：两套 SDR（HackRF/£30 relay box）或成品 relay box；需**同时**中继低频（125kHz 唤醒）与 UHF（433MHz 响应）。
- 判据：车门解锁（可听/可看）即成立。**不实际开走车辆**。
- 防御侧（写报告用）：UWB（超宽带测距）、keyless 运动检测（静止钥匙不响应）、加密时间戳。

## 6. T-Box / IVI 远程面

- T-Box 常跑 Linux/Android，带蜂窝模组（`AT` 命令、`/dev/ttyUSB*`）、GPS、CAN 网关。
- 常见问题：ADB 默认开（`5555`）、调试串口可登（无口令 root）、OTA 包未签名或签名校验在客户端。
- OTA 包分析：`unzip`/`simg2img`/`payload_dumper` 解 `payload.bin` → 检查 `META-INF` 签名与实际校验点；若服务端只校验"版本号"不校验哈希 → 可下发恶意包。
- IVI（Android Automotive / AAOS）：`adb shell` 后 `dumpsys` 看 `car_service`，`content query --uri content://` 可读车辆属性；**只读取，不 set**。

## 7. 车队管理平台（云侧）

- 平台 API 常按 `vehicle_id`/`device_sn` 做鉴权 → 典型 BOLA：换 `vehicle_id` 读别家车的位置/里程/故障码。
- 判据：两个不同账号的 `vehicle_id` 互换成功 = 越权（用**自有**两辆车或测试账号）。
- GPS 轨迹 = 高敏 PII，取证只取 1-2 条坐标即停，导出全量属越界。

## 8. fail-closed 判据

- `candump` 只有 0x7DF（广播功能寻址）而无 0x7E0 响应 → 车辆未进诊断会话或网关过滤，**不能报"可诊断"**。
- UDS 返回 `7F 10 12`（subFunctionNotSupported）→ 该 ECU 不支持此会话，换 ECU 地址再试，**不是漏洞**。
- `27 01` 返回 `7F 27 11`（serviceNotSupported）→ 无安全访问，别写"种子泄露"。
- DoIP 13400 端口开着但 `02 FD 00 01` 无响应 → 可能只监听 TCP 或需先路由激活。
- keyfob relay 试了但车没开 → 可能是 UWB/运动检测在起作用（防御有效），**记为"未成功"，不要归因于"信号弱"**。

## 9. 工具

`can-utils`（candump/cansend/cangen/canplayer）、`python-can`、`udsoncan`、`scapy`（`scapy.layers.can` / `contrib.isotp`）、` Caring Caribou`（DoIP/UDS 全流程）、`Kayak`（需 Vector 硬件）、`ICSim`（台架模拟）、HackRF + `gqrx`（钥匙中继）、`binwalk`/`payload_dumper`（OTA）。
