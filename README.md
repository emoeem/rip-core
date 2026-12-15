# RIP：Research Intelligence Platform

把 ERI/RTIS 工具链（资源入库、仓库元数据、检索 Resolver、知识库 gate）重建为可商业化平台的
工程线。当前状态：**RIP 2.0 十个阶段（Phase 0 到 10）已交付实现**（工具契约与容器执行面 /
Tool Packs / Context Broker / Web 工作台 / 插件系统 / Agent Engine / Workflow Studio /
MCP-REST-CLI 对外能力 / rmcp 官方 SDK 迁移 / 生态与发布合规）；**生产就绪度以
[`docs/phase10/PRODUCTION-READINESS-MATRIX.md`](docs/phase10/PRODUCTION-READINESS-MATRIX.md)
逐项审计为准：2026-12-11 快照 33 项中通过 4 / 部分完成 23 / 未做 6，尚未全部达到生产就绪**。M8 切换生效在前（RTIS 生产
Resolve 路径默认走本平台统一库），Web 工作台以 systemd 用户服务常驻本机。阶段级记录见
[`docs/README.md`](docs/README.md)。

维护者文档：[`docs/SESSION-HANDOFF.md`](docs/SESSION-HANDOFF.md)（跨会话唯一状态源）、
[`docs/README.md`](docs/README.md)（阶段记录与设计稿索引）、部署与运维四文档
[`docs/guides/`](docs/guides/)（INSTALL / BACKUP-RESTORE / MIGRATION / UPGRADE）、
[`docs/M8_READINESS.md`](docs/M8_READINESS.md)（M8 切换时点历史检查单）。

生产治理 P0 基线：[`PRODUCTION-BASELINE.md`](PRODUCTION-BASELINE.md)、
[`PRODUCTION-BLOCKERS.md`](PRODUCTION-BLOCKERS.md)、
[`PRODUCTION-TEST-MATRIX.md`](PRODUCTION-TEST-MATRIX.md)、
[`PRODUCTION-DEPENDENCY-MATRIX.md`](PRODUCTION-DEPENDENCY-MATRIX.md)、
[`PRODUCTION-DATA-INVENTORY.md`](PRODUCTION-DATA-INVENTORY.md)。

P1 生产基础设施交付批次：[P1-PRODUCTION-INFRASTRUCTURE.md](P1-PRODUCTION-INFRASTRUCTURE.md)。

## 架构

```text
legacy/                    ERI P0-P2 与 architecture-2.0 报告（rsync 归档，db/cache/tarball 不入库）
migrations/                Schema V1（001 到 019 迁移链）+ ETL（dryrun/evidence/tasks/m6）+ verify.py 对账
migrations/platform.db     生产化统一库（不入库；重建 = ETL 全量批 + verify 100%）
crates/                    Rust workspace：domain / database（备份/保留归档）/ audit-engine /
                           resource-engine / search-engine / quality-engine / tool-registry /
                           tool-engine（podman_host 执行面）/ runtime-gateway / context-broker /
                           plugin-registry / plugin-runtime / workflow-engine / agent-engine /
                           research-engine / mcp-server（rmcp）/ rp-mcp-parity（vendored 离线构建）
workers/python/            worker 与契约/功能测试（parsing / embedding / evaluation / catalog /
                           extension-audit 等安全工具 worker）
apps/server/               Web 工作台（stdlib http.server + Bearer Token 鉴权 + systemd 用户服务）
                           + 各阶段 selftest 脚本
web/                       React 19 工作台（Vite，多工作区导航与 Workflow Studio 画布）
containerfiles/            工具镜像族（base / webresearch / coreutils / source，digest 台账）
manifests/                 Tool Manifest 与插件 Manifest / 发布目录（catalog.json）
schemas/                   Tool Contract / Plugin / Workflow / Research 契约 Schema
integrations/rtis/         生产 rtis.py 的接入层与备份（RTIS_RESOLVER_MODE=rp|legacy|off）
```

## 快速上手

在仓库根目录原生执行。先用 vendored 依赖校验 `Cargo.lock`，失败时检查清单、锁和 `vendor/` 是否同步。

```bash
cargo metadata --offline --locked --format-version 1 > /dev/null
python3 scripts/verify_gates.py
cargo test --offline --locked --workspace   # Rust 全量测试（--locked 与 CI 同口径：锁文件不同步即红）
cargo clippy --offline --locked --workspace --all-targets -- -D warnings
python3 scripts/tests/test_readme_consistency.py
python3 -m unittest discover -s workers/python/tests   # worker 测试（无模型环境自动 skip）
```

Web 安装、构建、单测和浏览器门禁见 [Web 工作台](web/README.md)。具备本地快照后可运行 `python3 migrations/verify.py` 对账，`RP_TARGET_DB` 指定目标库。

CI：`.github/workflows/ci.yml` 覆盖 Rust 测试与 Clippy、PostgreSQL 集成、Python worker、
REST/MCP parity、Web 构建与 Vitest、浏览器可访问性/视觉、依赖安全扫描和 SQLite 性能 smoke；
`verify.py` 的对账对象含生产衍生快照，按纪律不入库，对账在本地执行。

## 部署形态（本机）

- 工作台：`apps/server/rp_service.sh {gen-token|install|start|stop|status|logs}`
  （systemd 用户服务，Bearer Token 鉴权，默认 127.0.0.1:7800）。
- 生产库：`migrations/platform.db`（M1 全量批：26 兼容库 evidence 700 行 + research_task 大 JSON 段）。
- embedding：bge-small-zh-v1.5 ONNX（ModelScope，见 `docs/M8_TAIL_EMBEDDING_REPORT.md`；
  模型不可用自动回退 hash 后端并在响应标注 backend）。
- 回滚：`RTIS_RESOLVER_MODE=legacy` 或还原 `integrations/rtis/backups`。

## 工程纪律

- 对账语义为**快照对快照**：源快照锁定在 `migrations/sources-snapshot/`，活源 drift 由
  registry 自愈豁免覆盖；一致率 100% 是切流与推送的硬前提。
- [Native-first，按需隔离](docs/phase0/NATIVE-FIRST-HYBRID-RUNTIME-STRATEGY.md)。Cargo 构建、测试、Clippy 和 GitHub CI 默认原生执行。可信 Python Worker 优先使用项目级 venv。依赖冲突、重型运行时或隔离需求成立时使用 rootless Podman，需更强边界时使用 VM 内容器。原生执行仅适用于经过审核的可信工具。
- 文档纪律与授权口径见仓库外层 AGENTS.md 与 `docs/` 各报告。

## License

私有工程线（随外层工作区，未附开源许可证）。
