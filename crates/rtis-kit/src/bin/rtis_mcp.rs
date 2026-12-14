//! rtis-mcp：RTIS 知识库 MCP 服务端（rmcp 3.10.0 stdio transport）。
//!
//! 启动：
//!   RTIS_HOME=integrations/rtis target/debug/rtis-mcp
//! 环境：
//!   RTIS_HOME / RTIS_DB / RTIS_RUN_ID / RTIS_SYNONYMS / RTIS_EMBED_PYTHON
//! stdout 只出 MCP 协议消息；日志走 stderr。

use std::process::exit;

use rtis_kit::mcp::RtisMcp;

fn main() {
    // 统一 env：rtis-kit 内部按 RT_KB / RT_HOME 找库，与 RTIS_* 对齐。
    unsafe {
        if std::env::var("RT_KB")
            .map(|v| v.trim().is_empty())
            .unwrap_or(true)
        {
            let db = std::env::var("RTIS_DB")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .map(std::path::PathBuf::from)
                .or_else(|| {
                    std::env::var("RTIS_HOME")
                        .ok()
                        .filter(|v| !v.trim().is_empty())
                        .map(|h| std::path::PathBuf::from(h).join("knowledge.db"))
                });
            if let Some(db) = db {
                std::env::set_var("RT_KB", db);
            }
        }
        if std::env::var("RT_HOME")
            .map(|v| v.trim().is_empty())
            .unwrap_or(true)
        {
            if let Ok(home) = std::env::var("RTIS_HOME") {
                if !home.trim().is_empty() {
                    std::env::set_var("RT_HOME", home);
                }
            }
        }
    }

    let server = RtisMcp::from_env();
    eprintln!(
        "[rtis-mcp] ready name rt-knowledge version 3.0.0 db {} root {} protocol 2024-11-05..2025-11-25 (rmcp stdio)",
        server.db.display(),
        server.root.display()
    );

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap_or_else(|e| {
            eprintln!("[rtis-mcp] tokio runtime build failed: {e}");
            exit(1);
        });
    runtime.block_on(async move {
        let transport = rmcp::transport::stdio();
        match rmcp::service::serve_server(server, transport).await {
            Ok(running) => match running.waiting().await {
                Ok(reason) => {
                    eprintln!("[rtis-mcp] service closed: {reason:?}");
                    exit(0);
                }
                Err(e) => {
                    eprintln!("[rtis-mcp] service error: {e}");
                    exit(1);
                }
            },
            Err(e) => {
                eprintln!("[rtis-mcp] serve failed: {e}");
                exit(1);
            }
        }
    });
}
