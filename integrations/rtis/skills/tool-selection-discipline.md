---
name: tool-selection-discipline
description: 准备写脚本/工具/字典/payload 生成器/扫描器之前必读：先查本机已装的（名字可能不同）、再查本地字典库、最后按星数查 GitHub。含各品类标准答案表与「只该自研的 4 类」。
---

# 工具选型纪律：现成的优先

## 铁律

> 写代码前先问：GitHub 上有没有人已经做了十年？有就下载，别自己写。

## 三步必查

### 1. 本机已有的（名字可能不同）

```bash
pacman -Qo /usr/bin/* 2>/dev/null | grep -iE "关键字"
pacman -Ql <pkg> | grep bin/
```

实测踩过：
- `ligolo-ng` 装了但二进制叫 **`ligolo-ng-proxy` / `ligolo-ng-agent`**
- `netexec` 就是 `crackmapexec` 的新名字
- `impacket` 的 **`psexec.py`** 不等于 `impacket-psexec`
- `openldap` 包提供 `ldapsearch`，不是叫 `ldap-utils`

**判「缺工具」前必须按包名反查，否则会重复安装。**

### 2. 本地字典库

```bash
ls /usr/share/nuclei-templates   # 本机 14,633 个 yaml
ls /usr/share/seclists           # 本机 6,045 个 txt
```

覆盖：CVE 检测、默认口令、目录/子域字典、payload 列表。**不要自己写目录字典。**

### 3. GitHub 按星数

```bash
curl -s "https://api.github.com/search/repositories?q=<关键字>+in:name&sort=stars&per_page=3" \
 | python3 -c "import json,sys;[print(f\"{i['stargazers_count']:>7}* {i['full_name']} [{i['language']}] {(i['description'] or '')[:60]}\") for i in json.load(sys.stdin)['items']]"
```

判据：**≥500★ 且近期有提交** → 直接用；**<100★** → 先看代码；0★ → 别用。

## 各品类标准答案（别再自研）

| 需求 | 现成的 | 星数 |
|---|---|---|
| Java 反序列化 | frohoff/ysoserial | 9,125★ |
| .NET 反序列化 | pwntester/ysoserial.net | 3,817★ |
| PHP 反序列化 | ambionics/phpggc | 3,935★ |
| SQL 注入 | sqlmap（已装） | — |
| 命令注入 | commixproject/commix | 5,934★ |
| NoSQL 注入 | codingo/NoSQLMap | 3,378★ |
| 请求走私 | defparam/smuggler | 2,125★ |
| HTTP/2 走私 | BishopFox/h2csmuggler | 823★ |
| API 路由爆破 | assetnote/kiterunner | 3,327★ |
| 参数发现 | s0md3v/Arjun | 6,470★ |
| 被动参数挖掘 | devanshbatham/ParamSpider | 3,217★ |
| JWT 攻击 | ticarpi/jwt_tool | 6,847★ |
| WAF 指纹 | EnableSecurity/wafw00f | 6,625★ |
| 全品类 payload | swisskyrepo/PayloadsAllTheThings | 83,449★ |
| 漏洞模板 | nuclei-templates（已有） | 13,546★ |
| 字典 | SecLists（已有 6045 个） | — |
| 抓包/改包 | mitmproxy | — |
| 逆向 | ghidra 12.2 / jadx（已装） | — |

完整清单与装法：`runs/_toolgap/GITHUB-READY.md`

## 只该自研的 4 类

1. **目标专有协议/格式** — 例：ECDH P-256 + HKDF(salt=epk‖pub, info="frame-app-v1") + AES-256-GCM 信封，只在这一个产品存在。
2. **多工具胶水** — fscan 输出喂 nuclei 再喂 exploit，各自都在，只是没连起来。
3. **判据/定级逻辑** — 某个响应算不算命中，这是**知识**不是工具，写成 rule（见 `kb-write-discipline`）。
4. **现成工具明确不支持目标环境** — 必须能指出具体缺哪个功能，不能说"不好用"。

## 绝对不该自研

- ❌ SQLi 扫描器（sqlmap 20 年）
- ❌ 目录/口令字典（SecLists 6045 个）
- ❌ nuclei 模板（本机 14,633 个）
- ❌ 反序列化 gadget（ysoserial/phpggc）
- ❌ 端口扫描（nmap/masscan/naabu）
- ❌ 子域枚举（subfinder/dnsx）
- ❌ 加密实现（cryptography/openssl）

## 装完必须验证

```bash
ysoserial 2>&1 | head -3
phpggc -l 2>&1 | head -3
jwt_tool -h 2>&1 | head -3
```
**装而不验 = 演练时才发现跑不起来。**

## 硬件门槛（软件装了也没用）

| 技能 | 缺什么 | 本机实测 |
|---|---|---|
| `wifi-80211-attack` 主动段 | 网卡注入 | MT7921 **无注入**，只能被动嗅探+离线破解 |
| `ble-relay-proximity` | 蓝牙适配器 | 无 |
| `rfid-nfc-access` | Proxmark/ACR122U | 无 |
| `automotive-can-bus` 物理段 | CAN 接口/SDR | 无 |
