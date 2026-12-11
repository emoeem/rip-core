# RIP Core 第三方依赖风险台账

| 项 | 结果 |
|---|---:|
| 审计日期 | 2026-12-10 |
| Cargo.lock crate 依赖 | 509 |
| cargo audit 漏洞型公告 | 0 |
| 已允许的维护状态警告 | 8 |
| cargo audit 退出码 | 0 |

本台账记录的是维护状态与版本发布状态，不把 unmaintained 或 yanked 等同于已存在可利用漏洞。当前没有证据支持为了消除警告而进行无差别升级。

## 1. Unmaintained

| 依赖 | 锁定版本 | 公告 | 主要引入链 | 风险判断 | 决策 |
|---|---:|---|---|---|---|
| chrono | 0.4.45 | RUSTSEC-2026-0543 | rmcp → mcp-server；rtis-kit；schemars → rmcp | 上游维护状态警告，当前无修复版本 | 保持锁定，跟踪 rmcp 与 chrono 上游；不做跨生态替换 |
| fxhash | 0.2.1 | RUSTSEC-2025-0057 | jieba-rs → rtis-search → rtis-kit | 传递哈希实现，影响中文分词依赖链 | 等待 jieba-rs 更新或提供可验证替代；先做一致性与性能回归 |
| paste | 1.0.15 | RUSTSEC-2024-0436 | tokenizers → context-broker → agent-engine / workflow-engine | 过程宏依赖，无运行时服务暴露 | 保持锁定；升级 tokenizers 时复查宏展开与构建兼容性 |
| unsafe-libyaml | 0.2.11 | RUSTSEC-2024-0449 | serde_yaml_ng → intel-db、plugin-runtime、plugin-registry、tool-engine 等 | YAML 解析传递依赖；不能仅凭名称推断存在可利用漏洞 | 单独评估 serde-saphyr 等替代方案；先覆盖 YAML 兼容性、锚点、tag、错误定位和性能测试 |

## 2. Yanked

| 依赖 | 锁定版本 | 主要引入链 | 风险判断 | 决策 |
|---|---:|---|---|---|
| pin-project-lite | 0.2.17 | async-lock、futures、async-tungstenite、tokio 相关依赖 | crates.io 已撤回该版本，但 Cargo.lock 仍固定 | 不删除锁文件；跟随上游兼容版本更新 |
| serde | 1.0.229 | Workspace 多个 crate 与 jsonschema 等传递依赖 | 已 Yanked；影响面很广 | 作为统一升级批次处理，避免局部版本分裂 |
| serde_core | 1.0.229 | serde 1.0.229 | 与 serde 版本耦合 | 与 serde 同批升级 |
| serde_derive | 1.0.229 | serde 1.0.229 | 派生宏版本与 serde 版本耦合 | 与 serde 同批升级，并跑全 Workspace 编译与序列化回归 |

## 3. 明确不做的操作

- 不为了清空 warning 而强制升级或降级传递依赖。
- 不在没有兼容性测试的情况下替换 YAML 解析器。
- 不对 serde 家族做局部版本 override。
- 不将 unmaintained / yanked 警告误报为 CVE。
- 不删除 Cargo.lock 或改为浮动版本解析。

## 4. 复核命令

- cargo audit --no-fetch
- cargo tree --offline -i chrono --locked
- cargo tree --offline -i fxhash --locked
- cargo tree --offline -i paste --locked
- cargo tree --offline -i unsafe-libyaml --locked
- cargo tree --offline -i pin-project-lite --locked
- cargo tree --offline -i serde --locked

## 5. 触发升级的条件

1. 上游发布修复版本或维护状态恢复。
2. 现有版本出现新的漏洞公告。
3. 传递依赖上游已升级且兼容性测试覆盖完成。
4. YAML、分词、序列化或 MCP 协议测试证明替代方案无行为回归。

下一次复核应在升级 rmcp、tokenizers、jieba-rs、serde_yaml_ng 或 serde 家族时同步进行；其余情况下按既有 deny.toml 复查日期执行。
