---
name: storage-san-iscsi
description: 存储协议攻击面（iSCSI 3260、NFS 2049、SMB 445、FC/Fibre Channel、CIFS 匿名、S3 兼容对象存储、备份系统）。iSCSI target 发现与 CHAP 缺失、LUN 直接挂载读全盘、NFS export 枚举与 no_root_squash、SMB 匿名 share 与签名判定、快照/备份系统（Veeam/NetBackup/Commvault）的未授权 API、对象存储 AK/SK 泄露后的桶接管。含"只读挂载、绝不 format/delete"的红线
whenToUse: 内网出现 3260/2049/445/111(rpcbind)/860/3260 端口；发现 NAS/存储阵列/备份服务器；已有主机权限需要直接读数据盘而不解 OS 层；发现 S3/MinIO 端点
role: internal
enabled: true
---

# 存储 / SAN 协议攻击面

## 0. 红线

- **只读挂载**。iSCSI/NFS/FC 挂载后一律 `mount -o ro`，绝不做 `mkfs`、`fdisk`、`rm`、`truncate`。
- 挂载生产 LUN 有**文件系统损坏风险**（多路径、日志回放）。第一选择是**快照/克隆**而不是直接挂。
- 取证只取 1-2 个能证明"可读"的文件（如 `/etc/hostname`、一个业务表头），不整盘导出。

## 1. iSCSI（3260/tcp）

```bash
# target 发现（SendTargets）
iscsiadm -m discovery -t sendtargets -p <ip>:3260
# 结果形如 iqn.2000-01.com.vendor:sn.12345
```
判据：
- 返回 IQN 列表 → **target 未做访问控制**（无需 CHAP 即发现）
- `iscsiadm -m node -T <iqn> -p <ip>:3260 -l` 能 login → **无 CHAP 认证**
- `/dev/sdX` 出现 → 直接 `blkid`、`mount -o ro`

高价值：VMware datastore LUN（VMFS，可用 `vmfs-fuse` 只读挂载，直接读所有虚机的 `.vmdk`）、SQL Server 数据盘（`.mdf` 直取）、备份 LUN。

**判据严格性**：`discovery` 成功只证明"可发现"，只有 `login` 成功才是"未授权访问"。

## 2. NFS（2049 + rpcbind 111）

```bash
showmount -e <ip>              # 列 exports
# 或 rpcinfo -p <ip>           # 确认 nfs/nfs_acl/mountd 版本
mount -t nfs -o ro,nolock <ip>:/export /mnt/x
```
高危配置：
- `*` 或无 host 限制 → 任何 IP 可挂
- `no_root_squash` → 挂载后 root 保持 root，可读所有文件、可 chown（**不要用**）
- export 的是 `/` 或 `/home` → 直接拿用户家目录（含 `.ssh/id_rsa`、`.aws/credentials`）

判据：`showmount -e` 返回列表 = 信息泄露；能 `mount -o ro` 且读到文件 = 未授权读。
**NFSv4 只在 2049**，无 rpcbind，用 `mount -t nfs4 -o ro <ip>:/` 直接试。

## 3. SMB / CIFS（445）

```bash
smbclient -L //<ip> -N            # 匿名列 share
smbclient //<ip>/<share> -N       # 匿名连
nmap --script smb2-security-mode,smb-enum-shares,smb-vuln-* -p445 <ip>
```
判据：
- 匿名列出 share → 信息泄露
- 匿名能 `ls` 且 `get` 到文件 → 未授权读
- `smb signing: disabled (workgroup)` → 可做 NTLM relay（配合 `ntlmrelayx`）
- `smb signing: enabled but not required` → 仍可 relay（很多实现不强制）
- `SMBv1 enabled` → 可测 MS17-010（**只做检测，不投递**）

## 4. Fibre Channel / 其他

- FC 需要 HBA，演练环境少见；核心是"交换机 zoning 过宽"→ 主机能看到不属于自己的 LUN。判定需在已控主机上 `lsscsi`/`multipath -ll` 看是否有多余设备。
- `111/tcp rpcbind` 开放 → `rpcinfo -p` 列全部 RPC 服务（NIS/NFS/mountd/statd），NIS 常带 `passwd.byname` 全量用户 hash。

## 5. 备份系统（最高价值）

| 产品 | 端口 | 未授权面 |
|---|---|---|
| Veeam Backup & Replication | 9419 (REST), 9392 | `/api/v1/...` 需认证，但 `/api/v1/serverInfo` 常匿名；CVE-2023-27532（凭据解密） |
| Veritas NetBackup | 1556 (PBX), 13721 | 未授权可枚举 master server |
| Commvault | 8400 (WebConsole), 8401 | `/commandcenter/` 默认口令 |
| Rubrik / Cohesity | 443 | API token 泄露面 |
| Bacula / Bareos | 9102-9103 (director) | Director 无口令即 `list clients`/`restore` |

备份系统里通常有**全量历史数据 + 域控备份（含 ntds.dit）** → 拿到一个 = 拿到整个域。

## 6. 对象存储（S3 / MinIO / OSS）

- MinIO：`9000` API + `9001` Console；`/minio/health/live` 匿名 200 是设计如此。
- 匿名桶列举：`GET /?list-type=2` → 若返 XML `ListBucketResult` = 桶公开可列（高危）。
- 拿到 AK/SK 后：`aws s3 ls --endpoint-url <url>`（MinIO 兼容）；先确认权限范围（`aws sts get-caller-identity` 等价），**不做 delete/put**。
- 判据：`AccessDenied` 是正常（有权限控制），**不要把它写成"存在越权"**。

## 7. fail-closed 判据

- `showmount -e` 超时但 2049 端口开 → 可能只支持 NFSv4（无 mountd），改用 `mount -t nfs4`。
- iSCSI `discovery` 成功但 `login` 报 `authorization failure` → 有 CHAP，**不是未授权**。
- SMB 445 开但 `smbclient -N` 报 `NT_STATUS_ACCESS_DENIED` → 匿名被禁，正常。
- 挂载后 `mount` 成功但 `ls` 报 I/O error → LUN 是 VMFS/其他格式，需对应驱动（`vmfs-fuse`），**不是"数据不可读"**。
- `rpcinfo` 只列 `portmapper` → 无 NFS/NIS，别扩大解释。

## 8. 工具

`iscsiadm`（open-iscsi）、`showmount`/`rpcinfo`、`smbclient`/`smbmap`/`enum4linux-ng`、`vmfs-fuse`/`vmfs6-fuse`、`ntlmrelayx`（impacket，仅签名关闭时）、`awscli`（`--endpoint-url` 指向 MinIO）、`mc`（MinIO client）。
