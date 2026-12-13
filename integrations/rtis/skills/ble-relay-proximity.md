---
name: ble-relay-proximity
description: BLE / 近距离无线攻击面。GATT 枚举与特征读写（无认证特征）、Just Works 强制配对降级、LE Secure Connections 绕过、主动中继（BLE relay / MITM）、Sniffle+CC1352 与 Ubertooth 嗅探、LE Legacy 配对密钥破解、车锁/门禁/医疗设备的 proximity 认证滥用、companion app 信任边界。含"无认证特征写入"的证明法与不触碰生产门禁的停止条件
whenToUse: 目标涉及蓝牙门锁/车钥匙/穿戴/医疗设备/共享设备锁；需要评估 BLE 配对强度、GATT 未授权读写、中继攻击可行性；使用 Sniffle/Ubertooth/Flipper
role: internal
enabled: true
---

# BLE / 近距离无线

## 0. 红线

- 门禁/车锁类：**只在自有设备或明确授权的测试设备**上做写入/开锁验证；对生产门禁只做**只读扫描与特征枚举**。
- 医疗设备（胰岛素泵、心率、起搏器）：只做被动嗅探与配对强度判定，**禁止写入任何特征**。
- 不长期占用设备连接（会耗电、可能触发防丢模式）。

## 1. 侦察

```bash
# 主动扫描（会发 SCAN_REQ，可被发现）
hcitool lescan --duplicates
bettercap -eval "ble.recon on"
# 被动嗅探（不可见）
Sniffle: sniffle -e -o capture.pcap -a <AA>
Ubertooth: ubertooth-btle -f -c capture.pcap
```
判据：
- 广播包含 `0x09`（Complete Local Name）→ 设备名
- 含 `0x07`（Complete List of 128-bit Service UUIDs）→ 服务类型
- `ADV_IND` 可连接；`ADV_NONCONN_IND` 只广播（beacon，无攻击面）

## 2. GATT 枚举（核心）

```bash
gatttool -b <MAC> -I
> primary            # 列服务
> characteristics    # 列特征 + 属性（READ/WRITE/NOTIFY）
> char-read-hnd 0x0016
> char-write-req 0x0018 01
```
或用 `bleah`/`Bettercap`：
```
ble.enum <MAC>
ble.write <MAC> <handle> <hex>
```
**判据（决定性）**：
- 连接**不弹配对**就能 `char-read` → 无认证读
- 连接不配对能 `char-write-req` 且回 `Characteristic value was written successfully` → **无认证写 = 高危**
- 需要配对但配对方式是 **Just Works**（无 PIN、无确认数字）→ 中间人可透传（见 §4）

典型高价值句柄：门锁的 `lock/unlock` 特征、车钥匙的 `challenge/response`、共享单车锁的 `unlock`。

## 3. 配对降级

- **Just Works 强制**：设备只支持 Just Works 时，攻击者可扮演中心角色完成配对，无需任何共享秘密。
- **LE Legacy 配对**：密钥可在链路层嗅探后离线破解（`crackle -i capture.pcap -o key`），前提是抓到完整配对过程 + 有 TK（Just Works 时 TK=0，直接可算）。
- **LE Secure Connections (LESC)**：ECDH，嗅探无法离线破解；但**主动中继**仍可行（见 §4）。
- 判据：`crackle` 输出 `TK found` → Legacy 配对可破；`LESC` 时 crackle 报 `not LE Legacy` → 换中继路线。

## 4. 中继（BLE relay / MITM）

原理：攻击者有两个 BLE 接口，一个扮演中心连真设备，一个扮演外设连真中心，双向透传。
- 对 LESC 有效（不需要破密钥，只做实时代理）。
- 工具：`BLE relay`（两套 nRF52 / 两个 CSR  Dongle）、`bettercap` 的 `ble.recon` + 自写脚本、`Sniffle` 的 follow 模式。
- 判据：手机以为连的是门锁，实际中继到真锁 → 手机发"开锁"→ 真锁开 → **成立**。
- **距离约束**：两段链路都要在 ~10m 内，实践中是"贴近受害者 + 贴近锁"。

## 5. Companion App 信任边界

APP 常用"设备 MAC 作为唯一标识"或"硬编码配对密钥"：
- 抓 APP 的 BLE 日志（Android `adb shell dumpsys bluetooth_manager`、iOS Console）→ 看是否明文特征值。
- 反编译找硬编码 key：`jadx` 搜 `Characteristic`/`writeCharacteristic` 附近的字节数组。
- 若 key 硬编码且设备不校验来源 → 任何人可写特征 → 伪造开锁。

## 6. 取证与不越界

- 只读特征值取证：截 `char-read-hnd` 的 hex 输出 + `gatttool` 会话记录。
- 无认证写取证：写到**日志/配置类**特征（如 device name、LED 颜色）而非执行类特征，能证明"可写"又不产生物理后果。
- 开锁类验证：优先用设备厂商提供的测试样机；对真实门禁只做"特征存在 + 无需配对可连接"的判定。

## 7. fail-closed 判据

- `gatttool` 连上但 `primary` 返回空 → 设备要求配对后才暴露 GATT（多数 iOS 外设如此），**不能报"无 GATT"**。
- `char-write-req` 回 `Error: Write was not permitted` → 有写保护，不是漏洞。
- 能连接但所有写都回 `Insufficient Authentication` → 有认证，只是配对弱（另立条目）。
- `crackle` 抓到包但报 `Missing packets` → 嗅探不完整，重抓，不要下"不可破"结论。
- 扫描到门锁 MAC 但设备不可连接（`ADV_NONCONN_IND`）→ 只能被动，无攻击面。

## 8. 工具

`gatttool`/`bluetoothctl`（BlueZ）、`bettercap`（ble.recon/ble.enum/ble.write）、`bleah`、`Sniffle` + TI CC1352、`Ubertooth One`、`crackle`、`nRF Connect`（手机侧枚举）、`Flipper Zero`（BLE 嗅探与重放，能力有限）。
