//! rp-mcp CLI（rmcp 迁移整改批次的 stdio 服务入口，ROADMAP §10.4 命令形）：
//!
//! ~~~text
//! RP_MCP_TOKEN=<t> cargo run --offline -p mcp-server --bin rp-mcp <<'EOF'
//! {"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}
//! {"jsonrpc":"2.0","method":"notifications/initialized"}
//! {"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}
//! {"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"rip.run_tool","arguments":{"tool_id":"rip.http.inspect","input":{"url":"https://example.com/"}}}}
//! EOF
//! ~~~
//!
//! 协议面（JSON-RPC 2.0 解析、initialize 生命周期、协议版本协商、错误信封、
//! 通知静默、stdio I/O）由 rmcp（MCP 官方 Rust SDK）承载，本 bin 只做：
//! 1. RP_MCP_TOKEN 授权边界 fail-closed 门（审计 §4.3 安全边界重定义）：
//!    stdio 子进程的环境变量注入即授权边界，宿主 spawn 时注入非空令牌 =
//!    授权本实例对外服务；缺失或空值一律 exit 2 拒启（stderr 显著告警），
//!    不实现也不发明 MCP 标准外的客户端协议认证字段；
//! 2. 数据面与执行通道环境变量装配（同 P9-1/P9-2 原口径）：
//!    - RP_DB_PATH        主库路径（默认 migrations/platform.db，按仓库根 CWD 相对）
//!    - RP_AUX_DB         aux 只读库（缺省不挂载；handle_tools 同款 aux 增量合并）
//!    - RP_PLUGIN_DB      插件库（P9-4 rip://plugins/catalog 读面；缺省
//!      migrations/dev-p6.db，rp_server RIP_PLUGIN_DB 同默认；缺席 = 诚实空态）
//!    - RP_RUN_DB         P9-2 运行库（可写数据面：tool_run / artifact /
//!      evidence / runtime_node 行；默认 rip-data/tool-runs.db，gitignore
//!      运行时数据；按仓库 migrations 全量迁移，生产 platform.db 零写）
//!    - RP_MIGRATIONS_DIR 迁移目录（默认 migrations）
//!    - RP_MANIFEST_DIRS  Manifest 目录 csv（runtime 块解析来源；默认
//!      manifests/tools,containerfiles/rip-tool-webresearch,containerfiles/rip-tool-coreutils）
//!    - RP_ARTIFACTS_DIR  Artifact 落盘根（默认 rip-data/artifacts）
//!    - RP_RUNTIME_NODE_ID 容器 Runner 节点 id（默认 host-local）
//!    - MA-3（D4）：RP_MCP_TOKEN 启动一次性解析 caller（sha256 → api_key
//!      JOIN caller 吊销判定，rp_server.py _resolve_caller_key 同款 SQL
//!      直查只读，主库 RP_DB_PATH 面）——未知/吊销 = 协作与 ingestion 派发工具
//!      结构化拒绝 fail-closed，目录既有 rip.* 零影响；
//!    - RP_AGENT_BIN / RP_KC_BIN / RP_INGEST_BIN 派发子进程可执行路径（缺省
//!      target/debug/rp-agent / target/debug/rp-kc / target/debug/rp-ingest）；
//!      rp-ingest 复用受信 MCP 进程继承的 RP_PG_DSN，调用方不得传 DSN；
//!      RP_SUBTASK_TIMEOUT_S 子任务超时秒（缺省 600）。
//! 3. rmcp serve（transport-io stdio transport）拉起服务并等连接收尾
//!    （EOF 即退出 0）。
//!
//! 纪律：stdout 只允许协议消息（rmcp transport 承担）；日志一律走 stderr；
//! 目录两库只读打开（SQLITE_OPEN_READ_ONLY）零 SQL 写；运行库为可写数据面
//! （gitignore 运行时数据，生产 platform.db 不在其内）。本 bin 不含业务
//! 逻辑：rmcp 业务 handler 在 service.rs（tests/mcp_protocol.rs 直测），
//! 目录读面在 catalog.rs（Tool Center 同源），执行通道在 dispatch.rs
//! （tool-engine Engine 派发，tests/run_tool_e2e.rs 直测）。

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::exit;

use database::rusqlite;

use rmcp::service::serve_server;

use mcp_server::dispatch::RunChannel;
use mcp_server::McpServer;

/// MA-3（D4）caller 解析（rp_server.py:209-248 _resolve_caller_key 同款
/// SQL 直查只读）：sha256(令牌全文) → api_key JOIN caller（吊销/停用判定）
/// 单行直查 → caller_id。主库 RP_DB_PATH 面（api_key/caller 026 表随
/// migrations 在位；表缺失/查询失败如实按 None 处理——协作派发工具
/// fail-closed，目录面零影响，不炸启动）。查询路径只读打开，零 SQL 写。
/// 主库连接池（P1-3 对账用；与 dispatch 侧同款 database::Pool）。
/// 主库只读池（BL-01）：主库是**生产注册面**，本进程只读它。
///
/// 之前这里是可写打开 + 启动期对账直接 UPDATE —— 于是「起一次服务」或
/// 「跑一次 e2e」就把 `tool` 表改一遍（实测库指纹 3dbd60da → 42266f36）。
/// 只读打开后，写动作只剩显式命令 `rp-tool reconcile --apply` 一条路径。
fn open_main_pool(path: &Path) -> Result<database::Pool, String> {
    database::Pool::open(database::PoolConfig::readonly_file(path)).map_err(|e| format!("{e}"))
}

fn resolve_caller_key(token: &str, main_db: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let key_hash = format!("{:x}", Sha256::digest(token.as_bytes()));
    let conn = sqlite_connect_ro(main_db)?;
    // R5（042 `api_key.expires_at`）：**到期与吊销必须同时判**。042 的迁移
    // 注释写得很清楚——「revoked_at 管人为吊销，expires_at 管到期，两者都为
    // NULL 即长期有效；校验路径必须同时判两者」。这里原来只判了 revoked，
    // 于是 key-rotate 写入的宽限期一到，旧 key 在 rp-mcp 这条路径上**仍然
    // 可用**，而 rp_server 那条路径已经拒了——同一个库、同一把 key，两个
    // 入口两套结论。过期比较用 `strftime('%Y-%m-%dT%H:%M:%fZ','now')`，
    // 与 042 列注释的毫秒形态（`…SS.sssZ`）和 rp_server.py 同款口径。
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT ak.key_hash, ak.caller_id \
             FROM api_key AS ak JOIN caller AS c ON c.caller_id = ak.caller_id \
             WHERE ak.key_hash = ?1 \
               AND ak.revoked_at IS NULL AND c.revoked_at IS NULL \
               AND (ak.expires_at IS NULL OR ak.expires_at > strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
            [&key_hash],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();
    let (stored_hash, caller_id) = row?;
    // 二道比对（rp_server.py compare_digest 同款口径；查询主键命中即同值，
    // 保留词形对齐）。
    if stored_hash != key_hash {
        return None;
    }
    Some(caller_id)
}

/// 主库只读连接（目录库只读纪律同款；SQLITE_OPEN_READ_ONLY 物理不可写）。
fn sqlite_connect_ro(db: &Path) -> Option<rusqlite::Connection> {
    rusqlite::Connection::open_with_flags(
        db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()
}

fn main() {
    // 授权边界（fail-closed）：RP_MCP_TOKEN 缺失或空值一律拒启（exit 2），
    // 不进入服务循环（宿主环境变量注入即授权，见模块文档第 1 条）。
    let token = std::env::var("RP_MCP_TOKEN")
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    if token.is_none() {
        eprintln!(
            "[rp-mcp] RP_MCP_TOKEN 未配置或为空：授权边界 fail-closed，拒绝启动（宿主须在 spawn 时注入非空令牌；exit 2）"
        );
        exit(2);
    }
    let main_db = std::env::var("RP_DB_PATH")
        .ok()
        .map(|p| PathBuf::from(p.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from("migrations/platform.db"));
    let aux_db = std::env::var("RP_AUX_DB")
        .ok()
        .map(|p| PathBuf::from(p.trim()))
        .filter(|p| !p.as_os_str().is_empty());
    // P9-4 插件库（rip://plugins/catalog 读面；RP_PLUGIN_DB=none 显式关闭）。
    let plugin_db = match std::env::var("RP_PLUGIN_DB") {
        Ok(v) if v.trim().eq_ignore_ascii_case("none") => None,
        _ => Some(
            std::env::var("RP_PLUGIN_DB")
                .ok()
                .map(|p| PathBuf::from(p.trim()))
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| PathBuf::from("migrations/dev-p6.db")),
        ),
    };

    // MA-3（D4）：caller 启动一次性解析（主库面；未知/吊销 = None，七枚
    // 协作派发工具结构化拒绝，目录面零影响）。
    let collab_caller = resolve_caller_key(token.as_deref().unwrap_or(""), &main_db);
    eprintln!(
        "[rp-mcp] collab caller {}（RP_MCP_TOKEN sha256 → api_key JOIN caller 吊销判定）",
        collab_caller.as_deref().unwrap_or("-")
    );

    // P9-2 执行通道（RP_RUN_DB 缺省即装配，rip-data 为 gitignore 运行时数据；
    // 显式 RP_RUN_DB=none 可关停执行面，run_tool 返回结构化未配置说明）。
    let run_channel = match std::env::var("RP_RUN_DB") {
        Ok(v) if v.trim().eq_ignore_ascii_case("none") => None,
        _ => {
            let run_db = std::env::var("RP_RUN_DB")
                .ok()
                .map(|p| PathBuf::from(p.trim()))
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| PathBuf::from("rip-data/tool-runs.db"));
            let migrations_dir = std::env::var("RP_MIGRATIONS_DIR")
                .ok()
                .map(|p| PathBuf::from(p.trim()))
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| PathBuf::from("migrations"));
            let manifest_dirs: Vec<PathBuf> = std::env::var("RP_MANIFEST_DIRS")
                .ok()
                .map(|v| {
                    v.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(PathBuf::from)
                        .collect()
                })
                .unwrap_or_else(|| {
                    vec![
                        PathBuf::from("manifests/tools"),
                        PathBuf::from("containerfiles/rip-tool-webresearch"),
                        PathBuf::from("containerfiles/rip-tool-coreutils"),
                    ]
                });
            let artifacts_dir = std::env::var("RP_ARTIFACTS_DIR")
                .ok()
                .map(|p| PathBuf::from(p.trim()))
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| PathBuf::from("rip-data/artifacts"));
            Some(RunChannel {
                run_db,
                migrations_dir,
                manifest_dirs,
                artifacts_dir,
                // PB-014 a 面实录：相对 workspaces_root 进 podman 卷名
                // （"names must match [a-zA-Z0-9]..."）必炸；env 覆盖与
                // RP_DOC_INPUT_ROOT 同口径，绝对化由调用面负责。
                workspaces_root: std::env::var("RP_WORKSPACES_ROOT")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("rip-data/workspaces")),
                runtime_node_id: std::env::var("RP_RUNTIME_NODE_ID")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "host-local".to_string()),
                working_dir: std::env::current_dir().ok(),
                // DI-1 native_rust 分支配置（受信文档输入根 + capability 种子；
                // env 覆盖与 RP_MANIFEST_DIRS 同口径）。
                document_input_root: std::env::var("RP_DOC_INPUT_ROOT")
                    .ok()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("rip-data/documents")),
                capability_seed_path: std::env::var("RP_CAPABILITY_SEED")
                    .ok()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| {
                        PathBuf::from("manifests/capabilities/host-catalog-seed.json")
                    }),
                // 仅本地工作树需要：dispatch.rs 的 WIP 给 RunChannel 加了
                // rtis_pocs_root / rtis_kb_db 两个字段（RTIS 路径兜底）。这两个
                // 字段未提交，所以 CI 上的 rp-mcp.rs 不能带这两行（E0560）。
                rtis_pocs_root: std::env::var("RP_RTIS_POCS_ROOT")
                    .map(PathBuf::from)
                    .unwrap_or_else(|_| PathBuf::from("integrations/rtis/pocs")),
                rtis_kb_db: std::env::var("RP_RTIS_KB_DB")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("integrations/rtis/knowledge.db")),
                // MA-3（D4）协作派发面：caller + 派发子进程路径 + 超时。
                collab_caller,
                agent_bin: std::env::var("RP_AGENT_BIN")
                    .ok()
                    .map(PathBuf::from)
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| PathBuf::from("target/debug/rp-agent")),
                kc_bin: std::env::var("RP_KC_BIN")
                    .ok()
                    .map(PathBuf::from)
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| PathBuf::from("target/debug/rp-kc")),
                ingest_bin: std::env::var("RP_INGEST_BIN")
                    .ok()
                    .map(PathBuf::from)
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| PathBuf::from("target/debug/rp-ingest")),
                subtask_timeout_s: std::env::var("RP_SUBTASK_TIMEOUT_S")
                    .ok()
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .filter(|v| *v >= 1)
                    .unwrap_or(600),
            })
        }
    };

    // P1-3：启动期 tool 表 ↔ manifest 目录一致性**巡检**（BL-01：默认 dry-run）。
    // `RIP-修复计划-2026-12-02.md` P1-3 缺陷：41 个 ACTIVE 工具的 health_state
    // 全为空 —— 注册只写静态校验结果、从不探测，于是「manifest 已删」「镜像
    // digest 全 0」「二进制不存在」的工具照样 ACTIVE 出现在 tools/list 里。
    // 这里在服务对外可用之前对账一次：DB 有行、磁盘无 manifest → 报出来。
    //
    // **只报不写**：写动作下沉到显式命令 `rp-tool reconcile --apply`。主库
    // 同时以只读方式打开（[`open_main_pool`]），本进程没有任何一条能改它的
    // SQL —— 两道保证不是重复：只读打开管「本进程能不能写」，dry-run 管
    // 「就算能写也不写」，任何一道被后来的改动拆掉，另一道仍然拦着。
    //
    // 失败不阻塞启动（对账是巡检，不是授权闸），只打 stderr。
    //
    // 只在主库已存在时对账：`Catalog::open` 要求主库文件在位，干净 checkout
    // 上没有 `migrations/platform.db`（gitignore 的运行时数据）。凭空建库会
    // 让「库不存在」与「库空」不再可区分 —— `crates/mcp-server/tests/
    // subtask_dispatch.rs` 正是靠该文件缺席来 SKIP 受控环境 e2e（worker
    // 硬编码只读打开它），空库一出现 SKIP 门失效，CI 就会去跑一个需要
    // worker venv 的用例并失败。
    if let Some(chan) = run_channel.as_ref().filter(|_| main_db.exists()) {
        match open_main_pool(&main_db) {
            Ok(pool) => {
                match tool_registry::store::reconcile_manifests(&pool, &chan.manifest_dirs, false)
                {
                    Ok(report) => {
                        for id in &report.unregistered {
                            eprintln!(
                                "[rp-mcp] manifest {id} 在磁盘上但 tool 表无行（未自动注册，须显式 rp-tool register）"
                            );
                        }
                        if report.orphaned.is_empty() && report.restored.is_empty() {
                            eprintln!(
                                "[rp-mcp] tool/manifest 对账巡检（dry-run，零写入）：无差异（manifest 目录 {} 个）",
                                report.manifest_dirs
                            );
                        } else {
                            eprintln!(
                                "[rp-mcp] tool/manifest 对账巡检（dry-run，零写入）：孤儿 {} 行 {}；待复原 {} 行 {}。要落库请显式跑 rp-tool reconcile --apply",
                                report.orphaned.len(),
                                report.orphaned.join(", "),
                                report.restored.len(),
                                report.restored.join(", ")
                            );
                        }
                    }
                    Err(e) => eprintln!("[rp-mcp] tool/manifest 对账失败（不阻塞启动）：{e}"),
                }
            }
            Err(e) => eprintln!("[rp-mcp] 对账跳过：主库打不开：{e}"),
        }
    }

    let server = McpServer {
        main_db: main_db.clone(),
        aux_db: aux_db.clone(),
        plugin_db: plugin_db.clone(),
        run_channel,
    };

    eprintln!(
        "[rp-mcp] ready name {} version {} db {} aux {} run_db {} protocol {}-{} (rmcp stdio)",
        mcp_server::SERVER_NAME,
        mcp_server::SERVER_VERSION,
        main_db.display(),
        aux_db
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "-".to_string()),
        server
            .run_channel
            .as_ref()
            .map(|c| c.run_db.display().to_string())
            .unwrap_or_else(|| "-".to_string()),
        mcp_server::PROTOCOL_VERSION,
        mcp_server::service::SERVER_SUPPORTED_VERSIONS_LAST,
    );

    // 交互式终端直接启动时给一行用法提示（stderr，不污染 stdout 协议消息）。
    if std::io::stdin().is_terminal() {
        eprintln!(
            "[rp-mcp] stdio MCP server（rmcp transport）：逐行喂 JSON-RPC 请求，EOF 退出；交互用法见本文件头注释"
        );
    }

    // rmcp serve：initialize 握手、版本协商与请求派发全部交给 SDK；
    // EOF（连接关闭）后 waiting() 收尾退出 0。
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap_or_else(|e| {
            eprintln!("[rp-mcp] tokio runtime build failed: {e}");
            exit(1);
        });
    runtime.block_on(async move {
        let transport = rmcp::transport::stdio();
        match serve_server(server, transport).await {
            Ok(running) => match running.waiting().await {
                Ok(reason) => {
                    eprintln!("[rp-mcp] service closed: {reason:?}");
                    exit(0);
                }
                Err(e) => {
                    eprintln!("[rp-mcp] service error: {e}");
                    exit(1);
                }
            },
            Err(e) => {
                eprintln!("[rp-mcp] serve failed: {e}");
                exit(1);
            }
        }
    });
}
