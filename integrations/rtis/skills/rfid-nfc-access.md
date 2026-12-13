---
name: rfid-nfc-access
description: RFID / NFC / 门禁与工牌攻击面。频段与协议族（125kHz LF：EM4100/HID Prox/Indala；13.56MHz HF：Mifare Classic/DESFire/NTAG/iClass；UHF EPC Gen2），Proxmark3 / Flipper / Chameleon / ACR122U 的选型与用法，Mifare Classic 密钥恢复（darkside/nested/hardnested/staticnonce）、卡片克隆与写 UID 卡、iClass 与 DESFire 的边界、门禁控制器与 Wiegand 协议、电梯/停车场/考勤机的横向、以及"不复制他人凭证、只做自有卡验证"的红线
whenToUse: 目标涉及门禁/工牌/停车场/食堂卡/考勤/酒店房卡；需要评估 Mifare Classic 加密强度、卡片可克隆性、Wiegand 弱配置；手上有 Proxmark3/Flipper/ACR122U
role: internal
enabled: true
---

# RFID / NFC / 门禁与工牌攻击面

## 0. 红线

- **只对自己名下或明确授权的卡做克隆验证**。复制同事/客户的门禁卡并实际使用 = 越权进入，即使技术上可行也不做。
- 证明"可克隆"的合法方式：克隆**自己**的卡 → 用克隆卡过自己有权进入的那扇门 → 立即停。
- 不长期携带克隆卡；不把卡数据（`.dump`/`.eml`）提交到仓库。

## 1. 频段与协议

| 频段 | 常见协议 | 典型用途 | 工具 |
|---|---|---|---|
| 125 kHz (LF) | EM4100/4102（只读 ID）、HID Prox、Indala、AWID | 老门禁、工牌、停车场 | Proxmark3 / Flipper / 便宜读卡器 |
| 13.56 MHz (HF) | Mifare Classic 1K/4K、Mifare DESFire EV1/EV2/EV3、NTAG213/215/216、iClass (PicoPass)、Felica | 门禁、食堂、公交、酒店房卡、NFC 支付 | Proxmark3 / ACR122U / Flipper |
| 860–960 MHz (UHF) | EPC Gen2 (ISO 18000-6C) | 仓储、车辆、部分停车场 | Proxmark3 RDV4 + UHF 天线 / 专用读写器 |
| 2.4 GHz | BLE（见 `ble-relay-proximity`） | 手机开门、共享设备 | — |

## 2. 工具选型

| 工具 | 能力 | 局限 |
|---|---|---|
| **Proxmark3 (RDV4)** | 全频段读写、Mifare 全攻击集、iClass、模拟、嗅探 Wiegand | 需固件/客户端匹配，学习曲线陡 |
| **Flipper Zero** | 125k 读/写/模拟、Mifare Classic 字典攻击、iButton、Sub-GHz | 13.56MHz 攻击力弱（无 hardnested）、UHF 需扩展 |
| **Chameleon Mini/Tiny** | 卡片模拟（可同时模拟多张）、Mifare 部分攻击 | 无写卡能力 |
| **ACR122U** | 13.56MHz 读写、配合 `mfoc`/`mfcuk` | 无 125k、部分固件对 hardnested 支持差 |
| **PN532** | 便宜、NFC 读写、`libnfc` | 攻击速度慢 |

## 3. 125 kHz：先判定"是否只读 ID"

```bash
# Proxmark3
proxmark3 /dev/ttyACM0
[usb] pm3 --> lf search
```
输出 `EM 410x ID 0x1A2B3C4D5E` → **纯 UID 卡，无加密** → 用可写 T5577 卡复制 UID 即完成克隆。
```bash
[usb] pm3 --> lf em 410x clone --id 1A2B3C4D5E
[usb] pm3 --> lf t55xx write b 0 d 00148048     # 或直接 lf em 410x_write
```
判据：克隆卡能被同一读卡器识别 → 成立（**只在自己有权进入的门上试**）。

HID Prox / Indala：需 `lf hid read` / `lf indala read`，克隆同样写 T5577。

## 4. 13.56 MHz：Mifare Classic（最高价值）

### 4.1 识别
```bash
[usb] pm3 --> hf search
# 输出 "MIFARE Classic 1K" + UID + ATQA/SAK
```
Mifare Classic 有**已知密码学缺陷**（Crypto1），密钥可被恢复。

### 4.2 密钥恢复（按成功率与速度排序）
```bash
# 有已知密钥时：nested（快，需至少一个已知 key）
[usb] pm3 --> hf mf nested --1k --blk 0 -a -k FFFFFFFFFFFF

# 无任何已知密钥：hardnested（慢但通用，需收集大量 nonce）
[usb] pm3 --> hf mf hardnested --blk 0 -a -k FFFFFFFFFFFF

# 老卡/弱随机：darkside（已在新固件中逐步失效）
[usb] pm3 --> hf mf darkside

# static nonce（部分国产卡）
[usb] pm3 --> hf mf staticnonce
```
默认密钥先试：`FFFFFFFFFFFF`、`A0A1A2A3A4A5`、`000000000000`、`D3F7D3F7D3F7`（NXP demo）、`B0B1B2B3B4B5`。

### 4.3 dump 与克隆
```bash
[usb] pm3 --> hf mf dump --1k
[usb] pm3 --> hf mf chk --1k -f mfc_default_keys.dic   # 批量试默认 key
```
得到 `dump.bin` + `keys.bin` 后写入 **UID 可写的 Magic Card（Gen1a/Gen2/Gen3）**：
```bash
[usb] pm3 --> hf mf cload -f dump.bin        # Gen1a 用 cload（后门指令）
[usb] pm3 --> hf mf restore --1k -f dump.bin  # Gen2 用 restore（需已知 key）
```
**判据**：克隆卡在门禁上被接受 → 成立。
注意：很多门禁只比对 UID（不看扇区数据）→ 那么只要有 UID 可写卡即可，扇区密钥无关。

### 4.4 只比 UID 的弱门禁（最常见）
```bash
[usb] pm3 --> hf mf cgetblk --blk 0     # 读厂商块，看是否有业务数据
```
若扇区为空/默认值，且门禁只认 UID → **安全缺陷：UID 可克隆即等于通行证**。这是门禁系统最普遍的问题，值得单独成一条漏洞。

## 5. DESFire / iClass / NTAG

- **Mifare DESFire EV1/EV2/EV3**：AES/DES 认证，**无已知实用攻击**。只能：
  - 试默认主密钥（`0000000000000000` 等）
  - 用 `hf mfdes` 做应用/文件枚举（需认证）
  - 结论写"加密强度合格"
- **iClass (PicoPass)**：老 iClass 有 `loclass` 攻击（可从 reader 的 mutual auth 恢复 master key），需 Proxmark + 抓到 reader 交互。
- **NTAG213/215/216**：无加密，UID 可读；若用于门禁则等同 125k 只读卡问题。注意 NTAG 有一次性可写配置位（可能锁死）。

## 6. Wiegand 与门禁控制器

- 门禁读卡器与控制器之间常用 **Wiegand**（D0/D1 两线，26/34/37 bit）。
- Proxmark 可嗅探 Wiegand（`[usb] pm3 --> wg snap`）→ 直接得到卡号格式与 facility code。
- 若 Wiegand 线可物理接触 → 可用单片机模拟任意卡号 → **绕过所有卡片加密**（因为控制器只看 Wiegand 帧）。这是物理渗透里最有效的门禁绕过。
- 判据：能嗅到 Wiegand 帧且格式解析出 facility/card number → 可伪造；能模拟并被控制器接受才是成立。

## 7. 从门禁横向

- 门禁控制器常是 Windows 主机 + 老版 SQL Server → `sa` 弱口令 → 全部卡号/人员表。
- 酒店房卡系统（VingCard/Onity 等）：Onity 有已知的便携式开锁器漏洞（DC 端口）；只做识别，不实际开他人房间。
- 停车场/食堂消费系统：Mifare 扇区里存**余额**且无签名 → 可改余额（属业务逻辑漏洞，但涉及真实资金 → 只在测试卡上验证）。

## 8. fail-closed 判据

- `hf search` 只返回 `ISO 14443-A` 无具体型号 → 可能是 DESFire/未知卡，**不要假设是 Mifare Classic**。
- `hardnested` 跑很久无结果 → 可能该扇区密钥是高熵随机（不可恢复），或收集的 nonce 不足；**不要报"可克隆"**。
- `hf mf dump` 部分块报 `auth failed` → 那些扇区密钥未恢复，dump 不完整，**不能直接 cload**。
- 克隆卡在门禁上"嘀"但不通 → 该门禁可能校验扇区数据或做了卡号白名单 → 记录为"UID 克隆不足以通行"。
- Flipper 的 Mifare 字典攻击失败 → Flipper 不支持 hardnested，换 Proxmark，**不是"卡安全"**。

## 9. 工具

`proxmark3`（client+固件需版本匹配）、`mfoc`/`mfcuk`（ACR122U 的 nested/darkside）、`libnfc`（`nfc-list`/`nfc-mfclassic`）、`Flipper Zero`（`mfkey32`/` Mifare Classic` 字典）、`ChameleonMini`（模拟）、`Logic Pro`/`Saleae`（Wiegand 嗅探）、`hackrf`（UHF EPC）。
