---
name: virt-esxi-vcenter
description: 虚拟化平台攻击面（VMware ESXi / vCenter / Proxmox / Hyper-V / KVM）。指纹识别（ESXi 443/902、vCenter 443/5480、Proxmox 8006）、vSphere Client 版本判定、已知 CVE 链（CVE-2021-21972 vROps 上传、CVE-2021-21985 vCenter 插件、CVE-2022-22954/22972 Workspace ONE、CVE-2023-34048 DCERPC 越界写、CVE-2021-22005 CEIP 上传）、SSO/STS 证书伪造面、ESXi 本地用户与 SSH、Proxmox PVEAuth 票据、快照与 vmdk 直取、hypervisor 到宿主机的溢出路径。含 fail-closed 判据与"不要拿 502 当不存在"
whenToUse: 目标出现 ESXi/vCenter/Proxmox/Hyper-V 指纹，或已拿到内网任意一台主机需要横向找 hypervisor；发现 902/443/5480/8006/8009 端口时
role: vuln-scan
enabled: true
---

# 虚拟化平台攻击面（ESXi / vCenter / Proxmox）

## 0. 为什么单列

虚拟化平台是内网最高价值节点：一台 vCenter 管理员 = 全部虚机 = 全部业务数据 + 可快照回滚取证。
但它的指纹、CVE 面、认证路径和普通 Web 完全不同，混在通用 Web 流程里会全部漏掉。

## 1. 指纹

| 端口 | 服务 | 判据 |
|---|---|---|
| 443 | ESXi Host Client | `/ui/` 302 到 `/ui/#/login`；`/sdk` 返回 SOAP `ServiceInstance`；响应头无 Server 或 `Server: VMware` |
| 443 | vCenter VAMI / vSphere Client | `/vsphere-client/` → 200；`/ui/` → 200；`/websso/` → 302 |
| 5480 | VAMI（vCenter Appliance Management） | 200 + `<title>vCenter Server Appliance Management</title>` |
| 902 | ESXi 认证 daemon（vSphere API over SOAP） | TCP 握手成功后再发字节才有响应；**只握手成功不能判开放** |
| 8006 | Proxmox VE | 200 + `<title>Proxmox Virtual Environment</title>`；`/api2/json/version` 返回 `{"data":{"version":...}}` |
| 8009 | Proxmox spiceproxy | TCP |
| 5988/5989 | CIM / WBEM（ESXi 硬件监控） | HTTP 401 + `WWW-Authenticate: Basic realm="VMware"` |

**反知识（必须先做）**：`connect()` 成功 + 零字节响应 ≠ 902 开放。用 ESXi SOAP 探针确认真服务：
```
POST /sdk HTTP/1.1
Content-Type: text/xml; charset=utf-8
SOAPAction: "urn:vim25/4.1"

<?xml version="1.0"?><soapenv:Envelope ...><soapenv:Body><RetrieveServiceContent><_this type="ServiceInstance">ServiceInstance</_this></RetrieveServiceContent></soapenv:Body></soapenv:Envelope>
```
返回含 `<returnval>` 且 `apiType` 有值 = 真 ESXi（此时**未认证也能读 apiVersion / productLineId / osType**）。

## 2. 版本 oracle（不需认证）

- **ESXi**：`/sdk` 未认证 `RetrieveServiceContent` → `<apiVersion>8.0.3.0</apiVersion>`、`<productLineId>esx</productLineId>`、`<osType>vmnix-x86</osType>` → 版本直接暴露，比指纹猜测可靠。
- **vCenter**：`GET /sdk/vimServiceVersions.xml` → 200 列出 `vim.version.version13` 等 → 映射到 vCenter 大版本。
- **VAMI**：`GET https://host:5480/` 页面 JS 里有 `build_number`；或 `/rest/appliance/system/version`（需认证）。
- **Proxmox**：`GET /api2/json/version` 匿名 200 → `{"data":{"release":"8.2","version":"8.2.4","repoid":"..."}}`。

## 3. CVE 链（按"验证成本 / 命中率"排序）

| CVE | 目标 | 前置 | 判定 |
|---|---|---|---|
| CVE-2021-21972 | vCenter vROps 插件 | 未认证 | `POST /ui/vropspluginui/rest/services/uploadova` 传 tar → 200/500 差异；`/ui/vropspluginui/rest/services/getstatus` → 200 则插件在 |
| CVE-2021-21985 | vCenter 插件（Virtual SAN Health Check） | 未认证 | `POST /ui/h5-vsan_health-ui/rest/healthcheck/...` 返回 200 且非 404 |
| CVE-2021-22005 | vCenter CEIP | 未认证 | `POST /analytics/telemetry/ph/api/hyper/send?_c=&_i=` → 非 404 |
| CVE-2022-22954 | Workspace ONE Access | 未认证 SSTI | `/catalog-portal/ui/oauth/verify?error=&deviceUdid=` 带 `${7*7}` 看是否回 49 |
| CVE-2023-34048 | vCenter DCERPC | 未认证 | 需工具（dcrtool），**不要盲打**：先确认 `vpxd` 端口 2012/2014 可达 |
| CVE-2020-3992 | ESXi OpenSLP | 未认证 RCE | UDP 427 有 SLP 响应（`srvc:service:VMware-infrastructure`） |
| CVE-2019-5544 | ESXi OpenSLP 堆溢出 | 未认证 | 同 427 |

**纪律**：CVE-2021-21972 的 uploadova 是**写文件到 webroot**，成功即等于已取得 root（vCenter 以 root 跑）。这一条命中不要继续叠加，直接收权限并停。

## 4. 认证面

- **ESXi**：`/ui/` 登录 POST `/ui/login`（form `username`/`password`）；默认 `root` 无口令（老版本）、`root:vmware`、`root:<hostname>`。
- **vCenter SSO**：`/websso/SAML2/SSO/POST`；`/sts/`（STS）是 SAML token endpoint。**STS 证书伪造（CVE 类"STS 签名证书泄露后可无限签 token"）只在拿到 `sts.cert`/`sts.key` 时成立**，不要凭"有 /sts/"就报。
- **Proxmox**：`POST /api2/json/access/ticket` body `username=root@pam&password=...` → 200 返 ticket + CSRFPreventionToken。用户枚举：`realm` 错 → `authentication failure`，`user` 错 → 同样文案 → **无 oracle**（这点和 VMware 不同）。

## 5. 拿到 shell 之后（内网价值）

- **vCenter**：`/etc/vmware-sso/vmware-sts/` 下有 STS keystore；`/etc/vmware/vpxd/` 有 DB 连接串；`vpxuser` 口令在 ESXi 上是 root 级。
- **ESXi**：`/etc/shadow` 直接有 root；`vim-cmd vmsvc/getallvms` 列全部虚机；`vim-cmd vmsvc/power.off` 可关机（**不要动，取证风险**）。
- **快照/磁盘直取**：拿到 ESXi 后 `.vmdk` 在 `/vmfs/volumes/<datastore>/<vm>/`，`qemu-img`/`vmware-vdiskmanager` 转换后离线读全盘；**只读挂载，不做写操作**。
- **Proxmox**：`/etc/pve/` 是 fuse 挂载的集群配置，含全部节点 root 口令 hash；`pct list` / `qm list` 列容器与虚机。

## 6. fail-closed 判据（避免误报）

- `/ui/` 302 到 SSO 是**正常行为**，不是漏洞。
- 502/503 出现在 ESXi 端口上 → 是 vpxd 挂了或反代问题，**不能写"未授权"**。
- `Server: VMware` 头缺失 → 可能被反代剥掉，用 `/sdk` SOAP 响应体判，不看头。
- Proxmox `/api2/json/version` 匿名 200 是**设计如此**（version/节点列表公开），不是未授权。

## 7. 工具

`nmap -sV --script vmware-version,http-vmware-path-vuln -p 443,902,5480,8006,8009`
`curl -sk "https://<host>/sdk/vimServiceVersions.xml"`
`curl -sk "https://<host>:8006/api2/json/version"`
取证脚本见 `pocs/` 下 `virt-*.sh`（若不存在，按本文探针自建）。
