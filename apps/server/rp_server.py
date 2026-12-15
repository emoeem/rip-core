#!/usr/bin/env python3
"""RP Server: RIP M7 统一工作台（只读 + Token 鉴权）。

单文件 http.server 实现，Python stdlib-only：
- 静态页（apps/server/static/）
- 只读 JSON API（sqlite3 URI mode=ro 直查生产库 platform.db）：
  M7 四端点 /api/stats /api/resources /api/reviews /api/tasks；
  Phase 5 增量五端点 /api/overview /api/knowledge /api/tools /api/runs
  /api/runtime（对应 ROADMAP P5-4 的本阶段落地形态，api-server crate 化
  顺延，见 docs/phase5/PHASE5-PLAN.md 偏差登记 1）；
  P7-5 /api/traces（六 ID 统一关联）；P7-7 /api/agents /api/agent-runs
  （Agent Studio 读面：定义与能力绑定、AgentRun 列表、步骤轨迹与 013
  三记忆表视图，主库加 aux 双 schema 归并，只读 SELECT 零 SQL 写）；
  P8-3 /api/workflows /api/workflow-runs（Workflow Studio 读面：定义版本
  与 run 六态 + 018 六 ID 关联列 + awaiting_approval 控制行视图，写面
  run/pause/resume/retry 经 rp-workflow 子进程零直连 SQL 写）；
  P8-4 写面追加 /api/workflows put（画布保存：definition-v1 JSON 经
  rp-workflow put 同步子进程落库，版本由存储侧分配递增）与读面 ?id=
  详情逐版 graph 形状（版本历史回看渲染画布）
- 写端点采用显式白名单与 Bearer/Origin 防护；数据面写入一律委托给
  rp-tool/rp-workflow/rp-plugin/rp-doc 等既有子进程边界，本文件不直写
  ToolRun/Workflow/Plugin/Knowledge 主数据表。默认绑定 127.0.0.1
  （容器内通过 RP_HOST=0.0.0.0 覆盖）
- Bearer Token 鉴权：配置 RP_AUTH_TOKEN 或 RP_AUTH_TOKEN_FILE 后，
  所有 /api/* 请求必须携带有效令牌（constant-time 比较 + 失败节流）；
  未配置任何令牌时为本地开发模式（鉴权关闭，启动时显著告警）。
- RP_AUX_DB 只读 ATTACH 通道：Phase 1-4 数据面（tool_run/artifact/
  runtime_node 等）尚未并入主库时，经只读 ATTACH 挂载开发库副本读取；
  缺库缺表按 sqlite_master 守卫返回真实空态说明，不造假数据。
- P6-8 插件面增量（ROADMAP P6-8，计划 §10.4 E）：
  * 读端点 /api/plugins 与 /api/plugins/<id>（三级加载 ?level=1|2|3）：
    打开 RIP_PLUGIN_DB（插件数据面开发副本，009/010 迁移）只读直查，
    缺库守卫降级为真实空态说明，不造假数据；
  * 写端点 /api/plugins/*（enable/disable/uninstall/install/upgrade/ingest）：
    一律经 subprocess 调 rp-plugin CLI（plugin-runtime 状态机 + audit-engine
    唯一出口），本文件不新增任何直连 SQL 写（写面零 SQL，selftest 有静态断言）；
  * 写端点强制 Bearer Token（与 GET 同一 require_auth），鉴权关闭时拒绝写。
- P9-3 REST 对外契约收口（docs/phase9/REST-API-CONTRACT.md 同源）：
  * trace 关联透出（SESSION-HANDOFF §十 Phase 9 追加项）：run/trace 详情
    响应体带 correlation_id 顶层锚（六 ID 关联字段既有 correlation 字段不
    动），HTTP 层按 trace_response_headers 统一透出 X-Trace-Id 与
    X-Correlation-Id 响应头（锚不在场不发头）；
  * 全局限频：服务进程级滑动窗口（RP_RATE_LIMIT_RPM，默认 600 req/60s，
    0 关闭），超限 429 rate_limited + Retry-After；
  * 对外访问审计：RP_API_AUDIT_LOG 指向 JSONL 文件时每个 /api/* 请求落
    一行 api_access 事件（行形状与 migrations/019_external_api_audit.sql
    的 external_api_audit 表列对应）；本文件零 SQL 写纪律不变；
  * 子进程超时口径显式常量：rp-plugin 600s（PLUGIN_SUBPROCESS_TIMEOUT_S）、
    rp-workflow 同步 60s（WORKFLOW_SYNC_TIMEOUT_S）。
- P6 RTIS Research Task creation: authenticated POST /api/tasks delegates to
  the RTIS CLI and writes only RTIS task files; research_task remains an
  imported read-only projection.
- MA-4 SSE 事件推送面（GET /api/events，docs/rip3/MA-4-TASK.md D1/D2/D3）：
  * 多客户端订阅推送：进程内订阅注册表（threading.Lock + deque + 条件变量）
    + 单 tail 轮询 daemon 线程扇出（首个订阅者惰性启动；无订阅者自动退出；
    源扫描顺序固定 → N 订阅者同序）；
  * 事件源 = 既有表只读 tail 三形态 cursor（零引擎零 hook 零迁移）：
    ①append-only（audit_event.event_id / ma_message・task_claim rowid 新行面）
    ②updated_at 窗口重查（agent_run/tool_run/task_claim/ma_message，
    (主键, updated_at, 状态) 元组去重防同刻重发）③workflow_run 活跃态快照
    diff（017 无 updated_at 列：活跃行轮询 + 进程内 diff 发跃迁，跃迁出活跃
    态直查终态补发）；PG knowledge 面不进 SSE（双库分工 029:121）；
  * 帧 = `id: <source>:<cursor>` 单调 + `event: <kind>`（词表 additive：
    run_state/claim_state/message/guardrail/audit）+ `data: {ts, kind,
    entity_id, action, caller_id, run_id, detail}` JSON；空等心跳 `: ping`；
  * 流形状 = HTTP/1.0 close-delimited（protocol_version 全文件零设置保持，
    零 Content-Length；客户端读到连接关闭 = 流终；EventSource / curl -N /
    fetch 均可消费）；Last-Event-ID 起始 cursor 重放（回看窗 RP_SSE_REPLAY_MAX
    防 重放放大）；连接帽 RP_SSE_MAX_CLIENTS 超限 503 sse_capacity；
  * 只读纪律：事件源与重放全经 connect_ro（mode=ro + query_only），本面零
    SQL 写；限频长连接只计连接时刻一次（do_GET 顶部既有 check_rate_limit
    调用序不变）。

环境变量：
- RP_PORT            监听端口，默认 7800
- RP_HOST            监听地址，默认 127.0.0.1
- RP_DB_PATH         数据库路径，默认仓库内 migrations/platform.db
- RP_RTIS_ROOT       RTIS task data root（默认 integrations/rtis）
- RP_RTIS_BIN        RTIS task CLI 二进制（默认 target/debug/rtis-task；17a8e8ab
                      起 RTIS Python 面已整体移植为 Rust，rtis.py 不再存在）
- RP_RTIS_SCRIPT     旧 RTIS Python CLI 路径（仅老部署回退用；文件存在且
                      RP_RTIS_BIN 不可执行时才走它）
- RP_AUX_DB          Phase 1-4 数据面只读库（如 migrations/dev-b5.db），缺省不挂载
- RP_AUTH_TOKEN      明文令牌（优先）
- RP_AUTH_TOKEN_FILE 令牌文件路径（默认仓库根 .rp-workbench-token，权限应为 600）
- RIP_PLUGIN_DB       插件数据面开发副本（默认 migrations/dev-p6.db）
- RP_PLUGIN_BIN       rp-plugin 可执行（默认 cargo）
- RP_PLUGIN_BIN_ARGS  rp-plugin 前置参数（默认 run --offline -q -p plugin-runtime
                      --bin rp-plugin --；预编译后可换 target/debug/rp-plugin）
- RP_RATE_LIMIT_RPM   全局限频阈值（req/60s，默认 600；0 = 关闭）。P9-3：
                      服务进程级滑动窗口，只计 /api/* 请求（静态资源不计），
                      超限 429 rate_limited + Retry-After
- RP_API_AUDIT_LOG    对外访问审计 JSONL 落盘路径（缺省关闭）。P9-3：每个
                      /api/* 请求追加一行 api_access 事件（ts/method/path/
                      status/remote/duration_ms/trace_id/correlation_id/
                      rate_limited/auth_enabled），行形状与
                      migrations/019_external_api_audit.sql 的
                      external_api_audit 表列一一对应（供消费侧装载）；
                      MA-1 起行尾追加 caller 字段三态（default=legacy 单令牌
                      /caller_id=多 key 命中/"-"=匿名未过鉴权），019 表零 ALTER；
                      本文件零 SQL 写（Phase 6 静态门禁）不变
- RP_API_AUDIT_MAX_BYTES 审计 JSONL 单文件上限字节（默认 67108864 = 64 MiB；
                      0 = 不轮转，回到"交给外部 logrotate"的旧行为）。R1：
                      超过即滚动为 `.1`，旧的顺移，整段持锁防并发重名
- RP_API_AUDIT_KEEP  轮转保留份数（默认 5；0 = 不保留，直接截断）
- RP_SSE_POLL_MS      MA-4 SSE tail 轮询周期毫秒（默认 500）
- RP_SSE_HEARTBEAT_S  SSE 心跳注释行间隔秒（默认 15；`: ping` 保活探活）
- RP_SSE_MAX_CLIENTS  SSE 订阅连接帽（默认 16；超限 503 sse_capacity）
- RP_SSE_REPLAY_MAX   Last-Event-ID 重放回看窗行数帽（默认 500；防重放放大）
"""

from __future__ import annotations

import hashlib
import hmac
import base64
import json
import os
import posixpath
import re
import signal
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
from collections import deque
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlparse

APP_DIR = os.path.dirname(os.path.abspath(__file__))
STATIC_DIR = os.path.realpath(os.environ.get("RP_STATIC_DIR") or os.path.join(APP_DIR, "static"))
SPA_FALLBACK = os.environ.get("RP_SPA_FALLBACK", "0").strip() == "1"
REPO_ROOT = os.path.dirname(os.path.dirname(APP_DIR))
DEFAULT_DB = os.path.join(REPO_ROOT, "migrations", "platform.db")
DEFAULT_TOKEN_FILE = os.path.join(REPO_ROOT, ".rp-workbench-token")
# Curated RTIS POC search uses a separately rebuildable FTS index. Source databases
# and the RIP curation Overlay are opened read-only by rp-search-index; only this
# derived index is writable. Never reuse migrations/platform-search.db implicitly.
def _repo_path(value: str) -> str:
    return value if os.path.isabs(value) else os.path.join(REPO_ROOT, value)


CURATED_SEARCH_BIN = _repo_path((os.environ.get("RP_SEARCH_INDEX_BIN") or
                                  "target/debug/rp-search-index").strip())
CURATED_SEARCH_UNIFIED_BIN = _repo_path((os.environ.get("RP_SEARCH_UNIFIED_BIN") or
                                         "target/debug/rp-search-unified").strip())
CURATED_SEARCH_INDEX_SCHEMA_VERSION = 8
UNIFIED_SEARCH_QUERY_TIMEOUT_S = 45
CURATED_SEARCH_INDEX_DB = _repo_path(os.environ.get("RP_CURATED_SEARCH_INDEX_DB") or
                                     "rip-data/derived/curated-poc-search.db")

# M10 批次审核台账（rip_platform PG）经 rp-batch-review 子进程；本进程零直连 PG。
# 正式库 DSN 来自 RP_PLATFORM_PG_DSN（dev_up.sh 从 600 env 文件注入）；缺位 fail-closed。
BATCH_REVIEW_BIN = _repo_path((os.environ.get("RP_BATCH_REVIEW_BIN") or
                               "target/debug/rp-batch-review").strip())
BATCH_REVIEW_DSN = (os.environ.get("RP_PLATFORM_PG_DSN") or "").strip()
BATCH_REVIEW_TIMEOUT_S = int(os.environ.get("RP_BATCH_REVIEW_TIMEOUT_S") or "120")
KNOWLEDGE_INGESTION_BIN = _repo_path((os.environ.get("RP_INGEST_BIN") or
                                      "target/debug/rp-ingest").strip())
# 图谱读面（P6）：rp-graph-review 只读子命令，复用 rp-batch-review 的 DSN 口径。
GRAPH_REVIEW_BIN = _repo_path((os.environ.get("RP_GRAPH_REVIEW_BIN") or
                               "target/debug/rp-graph-review").strip())
GRAPH_READ_TIMEOUT_S = int(os.environ.get("RP_GRAPH_READ_TIMEOUT_S") or "45")
# 导出走真实 STIX 2.1 校验 ToolRun（python_worker），比 stats 的纯 SQL 慢。
GRAPH_EXPORT_TIMEOUT_S = int(os.environ.get("RP_GRAPH_EXPORT_TIMEOUT_S") or "240")
GRAPH_BIN = _repo_path((os.environ.get("RP_GRAPH_BIN") or
                        "target/debug/rp-graph").strip())
# 单次导出上限。ToolRun 侧 STIX 对象上限也是 10000，这里取更小的默认值：
# 每次导出都要经过完整 stix2 校验，两万条关系一次性导出会拖过 API 超时。
GRAPH_EXPORT_DEFAULT_LIMIT = 500
GRAPH_EXPORT_MAX_LIMIT = 10000
GRAPH_SOURCE_RE = re.compile(r"[A-Za-z0-9._:-]{1,300}\Z")
# skill 的 canonical_key 形如 `skill:active-scan`，也接受裸名（调用方手里
# 往往只有正文 front matter 里的 name）。
SKILL_GRAPH_SKILL_RE = re.compile(r"(?:skill:)?[A-Za-z0-9._-]{1,200}\Z")
GRAPH_RELATION_STATUSES = frozenset({"CANDIDATE", "APPROVED", "REJECTED"})
# 研究报告台账读面（P6）：report_repo 的 load_report / list_reports_by_task
# 此前只有测试与 maintenance 在用，报告落库了却没有任何读面——链路终点看不见。
REPORT_BIN = _repo_path((os.environ.get("RP_REPORT_BIN") or
                         "target/debug/rp-report").strip())
REPORT_READ_TIMEOUT_S = int(os.environ.get("RP_REPORT_READ_TIMEOUT_S") or "45")
REPORT_ID_RE = re.compile(r"rep-[A-Za-z0-9._:-]{1,120}\Z")
TASK_ID_RE = re.compile(r"[A-Za-z0-9._:-]{1,200}\Z")
REPORT_LIST_LIMIT_MAX = 200
KC_BIN = _repo_path((os.environ.get("RP_KC_BIN") or "target/debug/rp-kc").strip())
REVIEW_QUEUE_DIR = _repo_path("docs/knowledge-governance")
CURATED_SEARCH_CATALOG_DB = _repo_path(os.environ.get("RP_SEARCH_CATALOG_DB") or
                                       "migrations/sources-snapshot/catalog.db")
# S2（F5 C-3）：内核不再直读 RTIS 库。索引构建吃的是 domain 侧
# `rt poc export-index` 产出的中性 JSON（schema_version=1）。
# 这里不再有 RTIS_DB 常量：本进程也不该知道 domain 库在哪。
RT_BIN = _repo_path((os.environ.get("RP_RT_BIN") or "target/debug/rt").strip())
CURATED_SEARCH_RTIS_EXPORT = _repo_path(
    os.environ.get("RP_SEARCH_RTIS_EXPORT") or
    "rip-data/derived/rtis-neutral-index.json")
CURATED_SEARCH_EXPORT_TIMEOUT_S = 120
CURATED_SEARCH_OVERLAY = _repo_path(os.environ.get("RP_SEARCH_CURATION_OVERLAY") or
                                    "integrations/rtis/curation/k_meta_overlay.json")
CURATED_SEARCH_LOCK = threading.Lock()
CURATED_SEARCH_BUILD_TIMEOUT_S = 180
CURATED_SEARCH_QUERY_TIMEOUT_S = 20

HOST = os.environ.get("RP_HOST", "127.0.0.1")
PORT = int(os.environ.get("RP_PORT", "7800"))
DB_PATH = os.environ.get("RP_DB_PATH", DEFAULT_DB)
AUX_DB_PATH = (os.environ.get("RP_AUX_DB") or "").strip() or None
PLUGIN_DB_PATH = (os.environ.get("RIP_PLUGIN_DB") or "").strip() \
    or os.path.join(REPO_ROOT, "migrations", "dev-p6.db")
# P8-3 workflow 写面：rp-workflow 子进程落库（本进程零直连 SQL 写，
# plugin_write 同款纪律）；读面 workflow_run/workflow_definition 沿
# RP_AUX_DB 只读 ATTACH 通道（主库无 016/017/018 迁移，守卫降级空态说明）。
WORKFLOW_DB_PATH = (os.environ.get("RP_WORKFLOW_DB") or "").strip()     or (AUX_DB_PATH or "")
WORKFLOW_BIN = (os.environ.get("RP_WORKFLOW_BIN") or "target/debug/rp-workflow").strip()
# MA-3（D4②）：REST 派发面 rp-agent 子进程（三面同源 = 同一 rp-agent CLI
# 路径，零第二派发实现；本文件零直连 SQL 写红线维持）。
AGENT_BIN = (os.environ.get("RP_AGENT_BIN") or "target/debug/rp-agent").strip()
# RIP3 P1-2 文档面：rp-doc 子进程（intel-db PG 存取，python 侧零 PG 驱动依赖；
# 进程边界即数据边界：文档读取与导入一律经 rp-doc JSON stdout，本文件零直连 PG）。
DOC_BIN = (os.environ.get("RP_DOC_BIN") or "target/debug/rp-doc").strip()
# RIP3 P5-2 验证编排面：rp-verify 子进程（verification-engine，SQLite 020 运营
# 面；python 侧零直接 DB 依赖，进程边界即数据边界，rp-doc 惯例同款）。
VERIFY_BIN = (os.environ.get("RP_VERIFY_BIN") or "target/debug/rp-verify").strip()
# RTIS task files are the task source of truth; /api/tasks only reads their
# imported SQLite projection and must never write research_task directly.
# 2026-12-11 R1 修：rtis.py 已在 17a8e8ab 整体移植为 Rust 并删除，但这里仍
# 硬编码 `[sys.executable, rtis.py]` → 每次 /api/tasks 都 502
# `rtis_cmd_failed`（python 报 "can't open file .../rtis.py"）。改走 rtis-task
# 二进制；RP_RTIS_SCRIPT 仍保留——老部署（未升级的 rtis.py 副本）可以显式指回
# 脚本，两条路径都支持，判定按文件后缀。
RTIS_SCRIPT = _repo_path(os.environ.get("RP_RTIS_SCRIPT") or "integrations/rtis/rtis.py")
RTIS_BIN = (os.environ.get("RP_RTIS_BIN") or "target/debug/rtis-task").strip()
RTIS_ROOT = _repo_path(os.environ.get("RP_RTIS_ROOT") or "integrations/rtis")
RTIS_TASK_TIMEOUT_S = 30
# P6 ToolRun UI write face: the API delegates to the existing rp-tool → rp-mcp
# path. Runtime state is written only to the explicitly configured AUX/run DB;
# the main catalog is passed separately and remains read-only to the worker.
TOOL_BIN = (os.environ.get("RP_TOOL_BIN") or "target/debug/rp-tool").strip()
TOOL_MCP_BIN = (os.environ.get("RP_MCP_BIN") or "target/debug/rp-mcp").strip()
TOOL_RUN_DB_PATH = (os.environ.get("RP_TOOL_RUN_DB") or AUX_DB_PATH or "").strip()
TOOL_MANIFEST_DIRS = (
    os.environ.get("RP_MANIFEST_DIRS")
    or "manifests/tools,containerfiles/rip-tool-webresearch,containerfiles/rip-tool-coreutils"
).strip()
TOOL_RUN_TIMEOUT_MAX_S = 180
# status/cancel do not execute a tool: the MCP round-trip is a handshake plus one
# tools/call, so the budget is a fixed guard against a wedged child, not a tool
# timeout. It must not inherit TOOL_RUN_TIMEOUT_MAX_S (180s) or an API worker
# could hang three minutes on a read.
TOOL_RUN_STATUS_TIMEOUT_S = int(os.environ.get("RP_TOOL_RUN_STATUS_TIMEOUT_S") or 45)
# P5 bounded qrel review write/read sidecar. The server delegates persistence to
# a dedicated process and the CLI accepts only this isolated, non-migration store.
QREL_REVIEW_DB = (os.environ.get("RP_QREL_REVIEW_DB") or os.path.join(
    APP_DIR, ".qrel-review-dev", "review.sqlite3"
)).strip()
QREL_TASK_FILE = (os.environ.get("RP_QREL_TASK_FILE") or "").strip()
QREL_EVAL_DIR = os.path.realpath(os.path.join(
    REPO_ROOT, "docs", "knowledge-governance"
))
QREL_EVAL_FILE = (os.environ.get("RP_QREL_EVAL_FILE") or os.path.join(
    QREL_EVAL_DIR, "retrieval-qrel-labeled-v3-2026-11-28.jsonl"
)).strip()
QREL_EVAL_MAX_BYTES = 2_000_000
QREL_EVALUATOR = os.path.join(APP_DIR, "rip_retrieval_evaluator.py")
QREL_EVALUATOR_TIMEOUT_S = 15
QREL_HUMAN_CALLERS = {
    caller.strip()
    for caller in os.environ.get("RP_QREL_HUMAN_CALLERS", "").split(",")
    if caller.strip() and caller.strip() != "default"
}
QREL_REVIEW_STORE = os.path.join(APP_DIR, "rip_qrel_review_store.py")
QREL_REVIEW_TIMEOUT_S = 15
DOC_SUBPROCESS_TIMEOUT_S = int(os.environ.get("RP_DOC_TIMEOUT_S") or 120)
# RIP3 WSW-2 代理/CA/拦截面（WSW-2-TASK §二；W2-D3/D8）：rp-wsw 子进程
# （Rust-First；rcgen CA 与 listener 只在 Rust 侧），本文件只做进程编排与
# 状态文件读取。WSW DB 默认开发库副本 dev-b1（platform*.db 生产库零触碰）；
# 状态心跳文件由 listener 每隔 2s 原子写（rip-data/wsw-state/，gitignore 覆盖）。
RP_WSW_BIN = (os.environ.get("RP_WSW_BIN") or "target/debug/rp-wsw").strip()
WSW_DB_PATH = os.environ.get("RP_WSW_DB") or os.path.join(REPO_ROOT, "migrations", "dev-b1.db")
WSW_CA_DIR = os.environ.get("RP_WSW_CA_DIR") or os.path.join(REPO_ROOT, "rip-data", "wsw-ca")
WSW_STATE_DIR = os.environ.get("RP_WSW_STATE_DIR") or os.path.join(REPO_ROOT, "rip-data", "wsw-state")
WSW_DEFAULT_RULES = {"include": ["127.0.0.1"], "allow_private_targets": True}
WSW_LISTENER_BIND = os.environ.get("RP_WSW_BIND") or "127.0.0.1:3128"
WSW_LISTENER_LOG = os.path.join(WSW_STATE_DIR, "listener.log")
WSW_STATUS_FILE = os.path.join(WSW_STATE_DIR, "listener-status.json")
WSW_PID_FILE = os.path.join(WSW_STATE_DIR, "listener.pid")
WSW_EXPORT_PEM = os.path.join(WSW_STATE_DIR, "exported-ca.pem")
# 导入体上限（原始字节；base64 后 ~4/3；13-SECURITY 单文件帽 512MiB 的 P1 缺省收紧档）。
DOC_IMPORT_MAX_BYTES = int(os.environ.get("RP_DOC_IMPORT_MAX_BYTES") or 67_108_864)
WORKFLOW_LOG_DIR = os.environ.get("RP_WORKFLOW_LOG_DIR", "/tmp/rp-workflow-run-logs")
PLUGIN_BIN = (os.environ.get("RP_PLUGIN_BIN") or "cargo").strip()
# RP_PLUGIN_BIN_ARGS 语义：显式空串 = 无前置参数（直用预编译二进制时）；
# 未设置 = cargo run 默认前置。
_raw_bin_args = os.environ.get("RP_PLUGIN_BIN_ARGS")
PLUGIN_BIN_ARGS = (_raw_bin_args if _raw_bin_args is not None
                   else "run --offline -q -p plugin-orchestrator --bin rp-plugin --").split()
AUTH_FAIL_DELAY = 0.3

API_METRICS_LOCK = threading.Lock()
API_METRICS = {
    "requests": 0,
    "errors": 0,
    "latency_ms_total": 0,
    "status": {},
}


def record_api_metric(status: int, duration_ms: int) -> None:
    with API_METRICS_LOCK:
        API_METRICS["requests"] += 1
        API_METRICS["latency_ms_total"] += max(duration_ms, 0)
        if status >= 400:
            API_METRICS["errors"] += 1
        bucket = API_METRICS["status"]
        key = str(status)
        bucket[key] = bucket.get(key, 0) + 1


def handle_api_metrics(_conn, _params) -> dict:
    with API_METRICS_LOCK:
        requests = API_METRICS["requests"]
        latency_total = API_METRICS["latency_ms_total"]
        status = dict(API_METRICS["status"])
        errors = API_METRICS["errors"]
    return {
        "requests": requests,
        "errors": errors,
        "average_latency_ms": round(latency_total / requests, 3) if requests else 0.0,
        "status": status,
    }


def _load_auth_token() -> str | None:
    """令牌来源优先级：RP_AUTH_TOKEN > RP_AUTH_TOKEN_FILE > 默认令牌文件。"""
    env_token = os.environ.get("RP_AUTH_TOKEN", "").strip()
    if env_token:
        return env_token
    token_file = os.environ.get("RP_AUTH_TOKEN_FILE", DEFAULT_TOKEN_FILE)
    try:
        if os.path.isfile(token_file):
            mode = os.stat(token_file).st_mode & 0o777
            if mode & 0o077:
                print(
                    f"[rp-server] 警告：令牌文件权限 {oct(mode)} 过宽，应为 600：{token_file}", file=sys.stderr,
                )
            with open(token_file, encoding="utf-8") as fh:
                token = fh.read().strip()
            if token:
                return token
    except OSError as exc:
        print(f"[rp-server] 令牌文件读取失败：{exc}", file=sys.stderr)
    return None


AUTH_TOKEN = _load_auth_token()
AUTH_ENABLED = AUTH_TOKEN is not None

# MA-1 多 key 加载面（D3/D4）：legacy 单令牌之上并存 026 caller/api_key 两表
# 的多 key 通道（写入一律走 rp-admin CLI，本文件零写红线 3 不变）。
_caller_key_warned = False


def _load_caller_keys() -> dict | None:
    """多 key 加载面：直查 RP_DB_PATH 同库 026 两表（mode=ro，复用既有读面
    惯例），构建 key_hash→caller 内存映射。任一环节失败（库缺/表缺/查询错）
    记 warn 后返回 None 降级 legacy-only——server 不会因 026 缺表拒起
    （§7 回滚口径）。映射仅作加载面健康探针；鉴权判定一律走
    _resolve_caller_key 的每请求直查（无缓存，吊销即时生效，D4/判据 5）。"""
    if not os.path.isfile(DB_PATH):
        print(f"[rp-server] 多 key 加载面跳过（库不存在，legacy 单令牌模式）：{DB_PATH}", file=sys.stderr)
        return None
    try:
        conn = sqlite3.connect(f"file:{DB_PATH}?mode=ro", uri=True)
        try:
            conn.execute("PRAGMA query_only = ON")
            rows = conn.execute(
                "SELECT ak.key_hash, ak.caller_id, c.display_name, c.permission_level"
                " FROM api_key AS ak JOIN caller AS c ON c.caller_id = ak.caller_id"
                " WHERE ak.revoked_at IS NULL AND c.revoked_at IS NULL"
                # R5：到期 key 不进加载面（042 expires_at；NULL = 长期有效）。
                " AND (ak.expires_at IS NULL OR ak.expires_at > strftime('%Y-%m-%dT%H:%M:%fZ','now'))"
            ).fetchall()
        finally:
            conn.close()
    except sqlite3.Error as exc:
        print(f"[rp-server] 多 key 加载面失败，降级 legacy-only（026 两表缺失或不可读）：{exc}", file=sys.stderr)
        return None
    return {
        row[0]: {"caller_id": row[1], "display_name": row[2], "permission_level": row[3]}
        for row in rows
    }


CALLER_KEYS = _load_caller_keys()


def _resolve_caller_key(supplied: str) -> str | None:
    """多 key 校验路径（D2/D4）：sha256(请求 key) → api_key 主键单行直查
    （JOIN caller 吊销/停用判定）→ hmac.compare_digest 二道比对（对齐既有
    require_auth 常时比较口径）。返回 caller_id 或 None（None 走既有 401
    形状 + 节流）。每请求直查零缓存：key-revoke / caller 停用下一请求即
    生效（判据 5）；查询失败不崩 server，记一次 warn 后按未命中处理
    （多 key 路径失败自动落 legacy 分支，§7）。"""
    global _caller_key_warned
    if CALLER_KEYS is None or not supplied.startswith("Bearer "):
        return None
    token = supplied[len("Bearer "):]
    if not token:
        return None
    key_hash = hashlib.sha256(token.encode("utf-8")).hexdigest()
    try:
        conn = sqlite3.connect(f"file:{DB_PATH}?mode=ro", uri=True)
        try:
            conn.execute("PRAGMA query_only = ON")
            row = conn.execute(
                "SELECT ak.key_hash, ak.caller_id"
                " FROM api_key AS ak JOIN caller AS c ON c.caller_id = ak.caller_id"
                " WHERE ak.key_hash = ? AND ak.revoked_at IS NULL AND c.revoked_at IS NULL"
                # R5：过期 key 每请求直查即失效（无缓存，宽限期一到立刻生效）。
                " AND (ak.expires_at IS NULL OR ak.expires_at > strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
                (key_hash,),
            ).fetchone()
        finally:
            conn.close()
    except sqlite3.Error as exc:
        if not _caller_key_warned:
            print(f"[rp-server] 多 key 直查失败（降级 legacy-only，告警仅一次）：{exc}", file=sys.stderr)
            _caller_key_warned = True
        return None
    if row is None:
        return None
    stored_hash, caller_id = row[0], row[1]
    if not hmac.compare_digest(
        key_hash.encode("utf-8"), str(stored_hash).encode("utf-8")
    ):
        return None
    return str(caller_id)


MAX_LIMIT = 200
DEFAULT_LIMIT = 50
REVIEWS_PER_QUEUE_CAP = 100

# P9-3 对外契约显式常量（REST-API-CONTRACT.md §限频与超时口径同源）：
# - 子进程超时口径：rp-plugin 同步子进程 600s（504 plugin_cmd_timeout）；
#   rp-workflow 同步子进程 60s（504 workflow_cmd_timeout）；workflow run/
#   resume/retry 为异步承载（Popen 不等待，日志落 WORKFLOW_LOG_DIR），
#   不适用同步超时。
# - 全局限频：服务进程级滑动窗口，只计 /api/*（静态资源不计）；
#   RP_RATE_LIMIT_RPM=0 关闭；超限 429 rate_limited + Retry-After。
PLUGIN_SUBPROCESS_TIMEOUT_S = 600
WORKFLOW_SYNC_TIMEOUT_S = 60
RATE_LIMIT_WINDOW_S = 60
RATE_LIMIT_RPM = int((os.environ.get("RP_RATE_LIMIT_RPM") or "600").strip() or "600")
API_AUDIT_LOG = (os.environ.get("RP_API_AUDIT_LOG") or "").strip() or None
# R1：审计 JSONL 自带轮转（0 = 不轮转，保留旧行为；外部 logrotate 仍可接管）。
AUDIT_MAX_BYTES = int((os.environ.get("RP_API_AUDIT_MAX_BYTES") or str(64 * 1024 * 1024)).strip() or str(64 * 1024 * 1024))
AUDIT_KEEP = int((os.environ.get("RP_API_AUDIT_KEEP") or "5").strip() or "5")
_audit_lock = threading.Lock()

# MA-4 SSE 推送面四常量（D1/D3；详见头注 MA-4 段与 env 说明区）。
SSE_POLL_MS = int((os.environ.get("RP_SSE_POLL_MS") or "500").strip() or "500")
SSE_HEARTBEAT_S = float((os.environ.get("RP_SSE_HEARTBEAT_S") or "15").strip() or "15")
SSE_MAX_CLIENTS = int((os.environ.get("RP_SSE_MAX_CLIENTS") or "16").strip() or "16")
SSE_REPLAY_MAX = int((os.environ.get("RP_SSE_REPLAY_MAX") or "500").strip() or "500")

CONTENT_TYPES = {
    ".html": "text/html; charset=utf-8",
    ".css": "text/css; charset=utf-8",
    ".js": "application/javascript; charset=utf-8",
    ".svg": "image/svg+xml",
    ".png": "image/png",
    ".ico": "image/x-icon",
    ".json": "application/json; charset=utf-8",
}


class ApiError(Exception):
    def __init__(self, status: int, code: str, message: str):
        super().__init__(message)
        self.status = status
        self.code = code
        self.message = message


# ---------------------------------------------------------------------------
# P9-3 对外契约三件：全局限频 / 对外访问审计 / trace 关联头
# ---------------------------------------------------------------------------

_rate_lock = threading.Lock()
_rate_hits: deque[float] = deque()


def check_rate_limit() -> None:
    """全局限频（超限 429）：服务进程级滑动窗口，/api/* 每请求一个命中。
    ThreadingHTTPServer 多线程并发下用锁串行记账；静态资源不计。"""
    if RATE_LIMIT_RPM <= 0:
        return
    now = time.monotonic()
    with _rate_lock:
        while _rate_hits and now - _rate_hits[0] >= RATE_LIMIT_WINDOW_S:
            _rate_hits.popleft()
        if len(_rate_hits) >= RATE_LIMIT_RPM:
            raise ApiError(429, "rate_limited",
                           f"请求超过全局限频阈值（{RATE_LIMIT_RPM} req/"
                           f"{RATE_LIMIT_WINDOW_S}s），请稍后重试")
        _rate_hits.append(now)


def audit_api_access(record: dict) -> None:
    """对外访问审计：追加一行 JSON 到 RP_API_AUDIT_LOG（缺省关闭）。
    本文件零 SQL 写（Phase 6 selftest 静态门禁），审计落盘走 JSONL 流，
    行形状与 migrations/019_external_api_audit.sql 的 external_api_audit
    表列一一对应（rate_limited/auth_enabled 以 0/1 记，供装载对账）；
    MA-1（D5）起行尾追加 caller 字段（default/caller_id/"-"=匿名未过
    鉴权），019 表列形状零改动（external_api_audit 由 Rust 面写入）。

    R1（本节新增）：自带轮转。此前轮转要靠外部 logrotate，而"谁负责装"
    一直没人答——结果是审计会无声涨满盘。改为服务内按大小滚动：
    写入后如果超过 RP_API_AUDIT_MAX_BYTES，把当前文件改名为 `.1`，
    `.1`→`.2` 顺移，保留 RP_API_AUDIT_KEEP 份。整段持锁，多线程
    ThreadingHTTPServer 下不会两个线程同时滚出 `.1.1` 这种残废名字。
    """
    if not API_AUDIT_LOG:
        return
    with _audit_lock:
        try:
            with open(API_AUDIT_LOG, "a", encoding="utf-8") as fh:
                fh.write(json.dumps(record, ensure_ascii=False,
                                    separators=(",", ":")) + "\n")
        except OSError as exc:
            print(f"[rp-server] 审计写入失败（不阻塞响应）：{exc}", file=sys.stderr)
            return
        if AUDIT_MAX_BYTES <= 0:
            return
        try:
            if os.path.getsize(API_AUDIT_LOG) < AUDIT_MAX_BYTES:
                return
            _rotate_audit_log()
        except OSError as exc:
            # 轮转失败不阻塞响应，但要留痕：下次写之前没人知道盘满是因为它。
            print(f"[rp-server] 审计轮转失败（不阻塞响应）：{exc}", file=sys.stderr)


def _rotate_audit_log() -> None:
    """`x.jsonl` → `x.jsonl.1`，旧的 `.1`→`.2` …，丢弃超过 KEEP 的最旧一份。

    用 `os.replace`（同目录原子改名），不用「删掉再建」——后者在
    改名与重建之间会有窗口，消费侧 tail -F 会读到半个文件。
    """
    if AUDIT_KEEP <= 0:  # 0 = 不保留历史，直接截断
        open(API_AUDIT_LOG, "w", encoding="utf-8").close()
        return
    oldest = f"{API_AUDIT_LOG}.{AUDIT_KEEP}"
    if os.path.exists(oldest):
        os.unlink(oldest)
    for idx in range(AUDIT_KEEP - 1, 0, -1):
        src, dst = f"{API_AUDIT_LOG}.{idx}", f"{API_AUDIT_LOG}.{idx + 1}"
        if os.path.exists(src):
            os.replace(src, dst)
    os.replace(API_AUDIT_LOG, f"{API_AUDIT_LOG}.1")


def trace_response_headers(payload: dict) -> dict:
    """P9-3 trace 透出（SESSION-HANDOFF §十 Phase 9 追加项）：从响应载荷
    提取关联锚透出到响应头。取值顺序（第一个非空者胜）：
    - X-Trace-Id：顶层 trace_id > run.trace_id > correlation.trace_id；
    - X-Correlation-Id：顶层 correlation_id > run.run_id。
    锚不在场的载荷（列表页、空态说明）两个头都不发（契约见
    docs/phase9/REST-API-CONTRACT.md §trace 关联透出）。"""
    trace_id = payload.get("trace_id")
    if not trace_id:
        run = payload.get("run")
        if isinstance(run, dict) and run.get("trace_id"):
            trace_id = run["trace_id"]
        else:
            corr = payload.get("correlation")
            if isinstance(corr, dict):
                trace_id = corr.get("trace_id")
    correlation_id = payload.get("correlation_id")
    if not correlation_id:
        run = payload.get("run")
        if isinstance(run, dict) and run.get("run_id"):
            correlation_id = run["run_id"]
    headers: dict = {}
    if trace_id:
        headers["X-Trace-Id"] = str(trace_id)
    if correlation_id:
        headers["X-Correlation-Id"] = str(correlation_id)
    return headers


def connect_ro() -> sqlite3.Connection:
    """打开只读连接：URI mode=ro + query_only 双保险，不存在则 503。"""
    if not os.path.isfile(DB_PATH):
        raise ApiError(503, "db_missing", f"数据库文件不存在：{DB_PATH}")
    try:
        conn = sqlite3.connect(f"file:{DB_PATH}?mode=ro", uri=True)
    except sqlite3.Error as exc:
        raise ApiError(503, "db_unavailable", f"数据库打开失败：{exc}") from exc
    conn.execute("PRAGMA query_only = ON")
    conn.row_factory = sqlite3.Row
    attach_aux(conn)
    return conn


def attach_aux(conn: sqlite3.Connection) -> None:
    """尽力挂载 RP_AUX_DB 只读库（URI mode=ro，主连接已开 URI）。

    失败只告警不抛错：aux 缺失只影响 Phase 1-4 五端点的数据面，绝不能
    连累既有四端点（query_only 对整个连接生效，挂载的库同样只读）。
    """
    if not AUX_DB_PATH:
        return
    if not os.path.isfile(AUX_DB_PATH):
        print(f"[rp-server] 警告：RP_AUX_DB 文件不存在，aux 端点返回缺失说明：{AUX_DB_PATH}", file=sys.stderr)
        return
    try:
        conn.execute("ATTACH DATABASE ? AS aux", (f"file:{AUX_DB_PATH}?mode=ro",))
    except sqlite3.Error as exc:
        print(f"[rp-server] 警告：RP_AUX_DB 挂载失败，aux 端点返回缺失说明：{exc}", file=sys.stderr)


def query_all(conn: sqlite3.Connection, sql: str, params: tuple = ()) -> list:
    return [dict(row) for row in conn.execute(sql, params).fetchall()]


def query_one(conn: sqlite3.Connection, sql: str, params: tuple = ()):
    row = conn.execute(sql, params).fetchone()
    return dict(row) if row is not None else None


def like_escape(keyword: str) -> str:
    """转义 LIKE 通配符，保证关键词按字面匹配。"""
    return keyword.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")


def clean_str(params: dict, name: str) -> str | None:
    value = (params.get(name, [""])[0] or "").strip()
    return value or None


def parse_limit(params: dict) -> int:
    raw = params.get("limit", [str(DEFAULT_LIMIT)])[0]
    try:
        value = int(raw)
    except (TypeError, ValueError):
        raise ApiError(400, "bad_limit", f"limit 必须是整数，收到：{raw!r}")
    if value < 1 or value > MAX_LIMIT:
        raise ApiError(400, "bad_limit", f"limit 需在 1..{MAX_LIMIT} 之间，收到：{value}")
    return value


# ---------------------------------------------------------------------------
# Phase 1-4 数据面（RP_AUX_DB 通道）守卫
# ---------------------------------------------------------------------------


def attached_schemas(conn: sqlite3.Connection) -> set[str]:
    return {row[1] for row in conn.execute("PRAGMA database_list")}


def table_exists(conn: sqlite3.Connection, schema: str, table: str) -> bool:
    row = conn.execute(
        f"SELECT 1 FROM {schema}.sqlite_master WHERE type='table' AND name=?", (table,)
    ).fetchone()
    return row is not None


def has_column(conn: sqlite3.Connection, schema: str, table: str, column: str) -> bool:
    """列存在守卫（P7-5 trace 关联面）：同一表在主库/aux 库可能处于不同
    迁移水位（platform*.db 停在 001..004 词表面，开发副本已到 015），
    trace_id 列按库水位条件出现，读面按列存在与否降级，不炸查询。"""
    if not table_exists(conn, schema, table):
        return False
    cols = {
        row[1]
        for row in conn.execute(f"PRAGMA {schema}.table_info({table})").fetchall()
    }
    return column in cols


def phase14_sources(conn: sqlite3.Connection, table: str) -> list[str]:
    """返回同时承载该表的 schema（主库在前，aux 补充开发/运行数据）。"""
    schemas = attached_schemas(conn)
    return [
        schema for schema in ("main", "aux")
        if schema in schemas and table_exists(conn, schema, table)
    ]


def phase14_source(conn: sqlite3.Connection, table: str) -> str | None:
    """兼容单源读面的首选 schema；需要合并运行态记录的端点应使用 phase14_sources。"""
    sources = phase14_sources(conn, table)
    return sources[0] if sources else None


def phase14_unavailable(conn: sqlite3.Connection, table: str) -> dict:
    """数据面不可读时的真实空态说明（不是空数据集）：按缺什么说什么。"""
    schemas = attached_schemas(conn)
    if AUX_DB_PATH is None:
        reason = "aux_db_not_configured"
        message = f"未配置 RP_AUX_DB，且主库无 {table} 表：Phase 1-4 数据面暂不可读（真实空态说明，非空数据）"
    elif not os.path.isfile(AUX_DB_PATH):
        reason = "aux_db_missing"
        message = f"RP_AUX_DB 指向的文件不存在：{AUX_DB_PATH}，{table} 表不可读"
    elif "aux" not in schemas:
        reason = "aux_db_unavailable"
        message = f"RP_AUX_DB 挂载失败（详见服务端日志）：{AUX_DB_PATH}，{table} 表不可读"
    else:
        reason = "table_missing"
        message = f"aux 库（{os.path.basename(AUX_DB_PATH)}）中不存在 {table} 表：对应 Phase 迁移未应用"
    return {"available": False, "reason": reason, "table": table, "message": message, "total": 0, "items": []}


def parse_json_or_none(text: str | None):
    """JSON 文本列安全解析：解析失败保留原文（不静默丢字段）。"""
    if text is None or text == "":
        return None
    try:
        return json.loads(text)
    except (TypeError, ValueError):
        return {"_raw": text}


def check_enum(params: dict, name: str, allowed: tuple) -> str | None:
    value = clean_str(params, name)
    if value is not None and value not in allowed:
        raise ApiError(400, f"bad_{name}", f"{name} 仅支持 {'/'.join(allowed)}，收到：{value!r}")
    return value


def heartbeat_age_seconds(last_heartbeat_at: str | None) -> float | None:
    """ISO8601 心跳时刻到现在的时间；解析失败返回 None（不猜）。"""
    if not last_heartbeat_at:
        return None
    try:
        ts = datetime.fromisoformat(last_heartbeat_at.replace("Z", "+00:00"))
    except ValueError:
        return None
    if ts.tzinfo is None:
        ts = ts.replace(tzinfo=timezone.utc)
    return round((datetime.now(timezone.utc) - ts).total_seconds(), 3)


# ---------------------------------------------------------------------------
# API handlers
# ---------------------------------------------------------------------------


def handle_stats(conn: sqlite3.Connection) -> dict:
    grade_rows = query_all(
        conn, "SELECT quality_grade AS k, COUNT(*) AS n FROM resource GROUP BY quality_grade ORDER BY k"
    )
    knowledge_lifecycle = query_all(
        conn, "SELECT lifecycle AS k, COUNT(*) AS n FROM knowledge GROUP BY lifecycle ORDER BY n DESC"
    )
    knowledge_verified_rows = query_all(
        conn,
        "SELECT CASE WHEN verified = 1 THEN 'verified' WHEN verified = 0 THEN 'unverified'"
        " ELSE 'unknown' END AS k, COUNT(*) AS n FROM knowledge GROUP BY k",
    )
    review_pairs = query_all(
        conn,
        "SELECT target_type AS k, decision AS d, COUNT(*) AS n FROM review GROUP BY target_type, decision",
    )
    queues: dict[str, dict] = {}
    for row in review_pairs:
        bucket = queues.setdefault(row["k"], {"total": 0, "by_decision": {}})
        bucket["total"] += row["n"]
        bucket["by_decision"][row["d"]] = row["n"]
    task_states = query_all(
        conn, "SELECT state AS k, COUNT(*) AS n FROM research_task GROUP BY state ORDER BY n DESC"
    )
    task_types = query_all(
        conn, "SELECT task_type AS k, COUNT(*) AS n FROM research_task GROUP BY task_type ORDER BY n DESC"
    )
    evidence_types = query_all(
        conn, "SELECT evidence_type AS k, COUNT(*) AS n FROM evidence GROUP BY evidence_type"
    )
    recent_reviews = query_all(
        conn,
        "SELECT review_id, target_type, target_id, decision, confidence, reason, reviewer, reviewed_at"
        " FROM review ORDER BY reviewed_at DESC, review_id DESC LIMIT 8",
    )
    to_map = lambda rows: {r["k"]: r["n"] for r in rows}
    return {
        "database": {
            "file": os.path.basename(DB_PATH),
            "mode": "readonly",
            "schema_version": query_all(
                conn, "SELECT version, name, applied_at FROM schema_version ORDER BY version"
            ),
        },
        "resources": {
            "total": conn.execute("SELECT COUNT(*) FROM resource").fetchone()[0],
            "by_grade": to_map(grade_rows),
            "by_lifecycle": to_map(
                query_all(conn, "SELECT lifecycle AS k, COUNT(*) AS n FROM resource GROUP BY lifecycle")
            ),
        },
        "knowledge": {
            "total": conn.execute("SELECT COUNT(*) FROM knowledge").fetchone()[0],
            "by_lifecycle": to_map(knowledge_lifecycle),
            "by_verified": to_map(knowledge_verified_rows),
        },
        "reviews": {"total": conn.execute("SELECT COUNT(*) FROM review").fetchone()[0], "by_queue": queues},
        "tasks": {
            "total": conn.execute("SELECT COUNT(*) FROM research_task").fetchone()[0],
            "by_state": to_map(task_states),
            "by_type": to_map(task_types),
        },
        "evidence": {
            "total": conn.execute("SELECT COUNT(*) FROM evidence").fetchone()[0],
            "by_type": to_map(evidence_types),
        },
        "entity_alias": {"total": conn.execute("SELECT COUNT(*) FROM entity_alias").fetchone()[0]},
        "tools": {"total": conn.execute("SELECT COUNT(*) FROM tool").fetchone()[0]},
        "skills": {"total": conn.execute("SELECT COUNT(*) FROM skill").fetchone()[0]},
        "recent_reviews": recent_reviews,
    }


RESOURCE_COLUMNS = (
    "resource_id, identity, canonical_url, resource_type, name, description, owner, repo_name,"
    " lifecycle, source_status, quality_score, quality_final_score, quality_grade,"
    " quality_adoption_blocked, quality_reasons, first_seen, last_seen, source_system"
)


def handle_resources(conn: sqlite3.Connection, params: dict) -> dict:
    keyword = clean_str(params, "keyword")
    grade = clean_str(params, "grade")
    if grade is not None and grade not in ("A", "B", "C", "D"):
        raise ApiError(400, "bad_grade", f"grade 仅支持 A/B/C/D，收到：{grade!r}")
    limit = parse_limit(params)

    where, args = [], []
    if keyword:
        needle = f"%{like_escape(keyword)}%"
        like_fields = ["name", "repo_name", "identity", "description", "canonical_url", "owner"]
        clauses = " OR ".join(f"{f} LIKE ? ESCAPE '\\'" for f in like_fields)
        where.append(f"({clauses})")
        args.extend([needle] * len(like_fields))
    if grade:
        where.append("quality_grade = ?")
        args.append(grade)
    where_sql = f"WHERE {' AND '.join(where)}" if where else ""

    total = conn.execute(f"SELECT COUNT(*) FROM resource {where_sql}", args).fetchone()[0]
    items = query_all(
        conn,
        f"SELECT {RESOURCE_COLUMNS} FROM resource {where_sql}"
        " ORDER BY quality_final_score DESC, name COLLATE NOCASE ASC LIMIT ?",
        tuple(args) + (limit,),
    )
    result = {
        "total": total,
        "returned": len(items),
        "limit": limit,
        "filters": {"keyword": keyword, "grade": grade},
        "items": items,
    }
    if total == 0:
        result["message"] = "没有匹配的资源，调整关键词或等级后重试"
    return result


VALID_QUEUES = ("d5", "license", "mapping")
REVIEW_QUEUE_LABELS = {"d5": "D5 重复对", "license": "License 许可", "mapping": "Mapping 映射"}


def _batch_id_arg(params_or_body) -> str:
    """batch_id 入参校验（URL query 或 POST body 通用）。"""
    raw = params_or_body.get("batch_id") or ""
    if isinstance(raw, list):
        raw = (raw[0] if raw else "")
    batch_id = str(raw).strip()
    if not batch_id or len(batch_id) > 128 or not re.fullmatch(r"[A-Za-z0-9._-]+", batch_id):
        raise ApiError(400, "bad_batch_id", f"batch_id 非法：{batch_id!r}")
    return batch_id


def _rp_batch_review_json(extra_args: list, timeout_s: int = 0) -> dict:
    """跑 rp-batch-review 子进程并解析 JSON stdout。本进程不直连 rip_platform。"""
    import subprocess

    if not BATCH_REVIEW_DSN:
        raise ApiError(503, "batch_review_unconfigured",
                       "缺 RP_PLATFORM_PG_DSN（正式库连接）；dev_up.sh 会从 "
                       "rip-data/dev/rip-platform-dsn.env 注入")
    env = dict(os.environ)
    env["RP_PG_DSN"] = BATCH_REVIEW_DSN
    try:
        proc = subprocess.run(
            [BATCH_REVIEW_BIN, *extra_args], capture_output=True, text=True,
            timeout=timeout_s or BATCH_REVIEW_TIMEOUT_S, cwd=REPO_ROOT, env=env,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "batch_review_timeout", f"rp-batch-review 超时：{exc}") from exc
    except OSError as exc:
        raise ApiError(502, "batch_review_spawn_failed", f"rp-batch-review 启动失败：{exc}") from exc
    if proc.returncode != 0:
        inner = {}
        for stream in (proc.stdout, proc.stderr):
            try:
                parsed = json.loads(stream) if stream.strip() else {}
            except json.JSONDecodeError:
                parsed = {}
            if isinstance(parsed, dict) and parsed.get("error"):
                inner = parsed["error"]
                break
        raise ApiError(502, inner.get("code", "batch_review_failed"),
                       inner.get("message", f"rp-batch-review 退出码 {proc.returncode}"))
    try:
        return json.loads(proc.stdout) if proc.stdout.strip() else {}
    except json.JSONDecodeError as exc:
        raise ApiError(502, "batch_review_bad_output", f"rp-batch-review 返回非 JSON：{exc}")


def _rp_knowledge_ingestion_json(extra_args: list) -> dict:
    """Run rp-ingest via the configured platform DSN; the server never writes PG directly."""
    import subprocess

    if not BATCH_REVIEW_DSN:
        raise ApiError(503, "knowledge_ingestion_unconfigured",
                       "缺 RP_PLATFORM_PG_DSN（正式知识库连接）")
    env = dict(os.environ)
    env["RP_PG_DSN"] = BATCH_REVIEW_DSN
    try:
        proc = subprocess.run(
            [KNOWLEDGE_INGESTION_BIN, *extra_args], capture_output=True, text=True,
            timeout=BATCH_REVIEW_TIMEOUT_S, cwd=REPO_ROOT, env=env,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "knowledge_ingestion_timeout",
                       f"rp-ingest 超时：{exc}") from exc
    except OSError as exc:
        raise ApiError(502, "knowledge_ingestion_spawn_failed",
                       f"rp-ingest 启动失败：{exc}") from exc
    if proc.returncode != 0:
        message = proc.stderr.strip() or proc.stdout.strip() or \
            f"rp-ingest 退出码 {proc.returncode}"
        for line in (proc.stderr + "\n" + proc.stdout).splitlines():
            try:
                parsed = json.loads(line)
            except json.JSONDecodeError:
                continue
            if isinstance(parsed, dict) and parsed.get("error"):
                message = str(parsed["error"])
                break
        if "idempotency_key was already used" in message:
            raise ApiError(409, "idempotency_conflict", message)
        if "already belongs to workspace" in message:
            raise ApiError(409, "ingestion_workspace_conflict", message)
        if "report not found" in message or "document revision not found" in message:
            raise ApiError(404, "ingestion_source_not_found", message)
        if "must be parsed before ingestion" in message:
            raise ApiError(409, "ingestion_source_not_parsed", message)
        if "ingestion not found" in message:
            raise ApiError(404, "ingestion_not_found", message)
        if "candidate not found" in message:
            raise ApiError(404, "ingestion_candidate_not_found", message)
        raise ApiError(502, "knowledge_ingestion_failed", message)
    try:
        return json.loads(proc.stdout) if proc.stdout.strip() else {}
    except json.JSONDecodeError as exc:
        raise ApiError(502, "knowledge_ingestion_bad_output",
                       f"rp-ingest 返回非 JSON：{exc}") from exc


def knowledge_ingestion_post(body: dict, requester: str) -> dict:
    """Submit stored Report IR or a parsed Document Revision."""
    if not isinstance(body, dict):
        raise ApiError(400, "bad_body", "JSON object body required")
    workspace = str(body.get("workspace_id") or "").strip()
    idempotency_key = str(body.get("idempotency_key") or "").strip()
    source = body.get("source")
    if not workspace or len(workspace) > 200:
        raise ApiError(400, "bad_workspace_id", "workspace_id 必须为 1-200 字符")
    if workspace != "default":
        raise ApiError(403, "ingestion_workspace_forbidden",
                       "当前摄入 API 仅允许 default workspace，直到 caller-workspace ACL 建立")
    if not idempotency_key or len(idempotency_key) > 256:
        raise ApiError(400, "bad_idempotency_key", "idempotency_key 必须为 1-256 字符")
    if not isinstance(source, dict):
        raise ApiError(400, "unsupported_ingestion_source",
                       "source 必须是 JSON object")
    source_kind = source.get("kind")
    if source_kind == "research_report":
        report_id = str(source.get("report_id") or "").strip()
        if not re.fullmatch(r"rep-[A-Za-z0-9._-]+", report_id):
            raise ApiError(400, "bad_report_id", "source.report_id 格式无效")
        args = ["report", "--report-id", report_id]
    elif source_kind == "document_revision":
        document_id = str(source.get("document_id") or "").strip()
        revision_id = str(source.get("revision_id") or "").strip()
        if not re.fullmatch(r"doc-[A-Za-z0-9._-]+", document_id):
            raise ApiError(400, "bad_document_id", "source.document_id 格式无效")
        if not re.fullmatch(r"drev-[A-Za-z0-9._-]+", revision_id):
            raise ApiError(400, "bad_revision_id", "source.revision_id 格式无效")
        args = [
            "document", "--document-id", document_id, "--revision-id", revision_id,
        ]
    else:
        raise ApiError(400, "unsupported_ingestion_source",
                       "source.kind 必须为 research_report 或 document_revision")
    args.extend([
        "--workspace", workspace,
        "--idempotency-key", idempotency_key, "--requester", requester,
    ])
    return _rp_knowledge_ingestion_json(args)


def knowledge_ingestion_status(ingestion_id: str, workspace: str) -> dict:
    if not re.fullmatch(r"ing-[A-Za-z0-9._-]+", ingestion_id):
        raise ApiError(400, "bad_ingestion_id", "ingestion_id 格式无效")
    if not workspace or len(workspace) > 200:
        raise ApiError(400, "bad_workspace_id", "workspace_id 必须为 1-200 字符")
    if workspace != "default":
        raise ApiError(403, "ingestion_workspace_forbidden",
                       "当前摄入 API 仅允许 default workspace，直到 caller-workspace ACL 建立")
    return _rp_knowledge_ingestion_json(
        ["status", "--ingestion-id", ingestion_id, "--workspace", workspace]
    )


def knowledge_ingestion_candidate(
    ingestion_id: str, candidate_id: str, workspace: str
) -> dict:
    if not re.fullmatch(r"ing-[A-Za-z0-9._-]+", ingestion_id):
        raise ApiError(400, "bad_ingestion_id", "ingestion_id 格式无效")
    if not re.fullmatch(r"ingc-[A-Za-z0-9._-]+", candidate_id):
        raise ApiError(400, "bad_ingestion_candidate_id", "candidate_id 格式无效")
    if not workspace or len(workspace) > 200:
        raise ApiError(400, "bad_workspace_id", "workspace_id 必须为 1-200 字符")
    if workspace != "default":
        raise ApiError(403, "ingestion_workspace_forbidden",
                       "当前摄入 API 仅允许 default workspace，直到 caller-workspace ACL 建立")
    return _rp_knowledge_ingestion_json([
        "candidate", "--ingestion-id", ingestion_id,
        "--candidate-id", candidate_id, "--workspace", workspace,
    ])


def knowledge_ingestion_retry(ingestion_id: str, workspace: str) -> dict:
    if not re.fullmatch(r"ing-[A-Za-z0-9._-]+", ingestion_id):
        raise ApiError(400, "bad_ingestion_id", "ingestion_id 格式无效")
    if not workspace or len(workspace) > 200:
        raise ApiError(400, "bad_workspace_id", "workspace_id 必须为 1-200 字符")
    if workspace != "default":
        raise ApiError(403, "ingestion_workspace_forbidden",
                       "当前摄入 API 仅允许 default workspace，直到 caller-workspace ACL 建立")
    return _rp_knowledge_ingestion_json(
        ["retry", "--ingestion-id", ingestion_id, "--workspace", workspace]
    )


def _qrel_review_json(action: str, *arguments: str) -> dict:
    command = [
        sys.executable,
        QREL_REVIEW_STORE,
        action,
        "--db",
        QREL_REVIEW_DB,
        *arguments,
    ]
    try:
        proc = subprocess.run(
            command,
            capture_output=True,
            text=True,
            timeout=QREL_REVIEW_TIMEOUT_S,
            cwd=REPO_ROOT,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "qrel_review_timeout", "qrel review store command timed out") from exc
    except OSError as exc:
        raise ApiError(502, "qrel_review_store_unavailable", str(exc)) from exc
    try:
        payload = json.loads(proc.stdout.strip().splitlines()[-1])
    except (IndexError, json.JSONDecodeError) as exc:
        raise ApiError(502, "qrel_review_store_bad_output", "qrel review store returned invalid JSON") from exc
    if proc.returncode != 0:
        status = payload.get("status", 502)
        code = str(payload.get("error") or "qrel_review_store_failed")
        message = str(payload.get("message") or proc.stderr.strip() or code)
        raise ApiError(status if 400 <= status <= 599 else 502, code, message)
    return payload


def qrel_review_get(batch_id: str | None = None, caller: str | None = None) -> dict:
    if batch_id:
        return {
            **_qrel_review_json("show", "--batch-id", batch_id),
            "reviewer": caller,
            "human_review_enabled": caller in QREL_HUMAN_CALLERS,
        }
    return {
        "available": True,
        "source_configured": bool(QREL_TASK_FILE),
        "reviewer": caller,
        "human_review_enabled": caller in QREL_HUMAN_CALLERS,
        **_qrel_review_json("list"),
    }


def qrel_review_create(body: dict) -> dict:
    if not isinstance(body, dict) or set(body) != {"batch_id"}:
        raise ApiError(400, "bad_qrel_review_body", "Only a new batch_id may be supplied")
    if not isinstance(body.get("batch_id"), str):
        raise ApiError(400, "bad_batch_id", "batch_id must be a string")
    batch_id = body["batch_id"].strip()
    if not QREL_TASK_FILE:
        raise ApiError(
            503,
            "qrel_task_snapshot_not_configured",
            "Set RP_QREL_TASK_FILE to an ungraded retrieval-qrel-task*.jsonl snapshot",
        )
    return _qrel_review_json(
        "create",
        "--batch-id",
        batch_id,
        "--task-file",
        QREL_TASK_FILE,
    )


def qrel_review_judge(batch_id: str, body: dict, caller: str | None) -> dict:
    if not isinstance(body, dict) or set(body) - {"task_key", "grade", "notes"}:
        raise ApiError(
            400,
            "bad_qrel_judgment_body",
            "Judgment accepts only task_key, explicit grade and notes; annotator comes from the authenticated caller",
        )
    if not isinstance(body.get("task_key"), str):
        raise ApiError(400, "bad_task_key", "task_key must be a string")
    if "notes" in body and not isinstance(body["notes"], str):
        raise ApiError(400, "bad_notes", "notes must be a string")
    task_key = body["task_key"].strip()
    grade = body.get("grade")
    notes = body.get("notes", "")
    if not task_key or len(task_key) > 256:
        raise ApiError(400, "bad_task_key", "task_key is required and limited to 256 characters")
    if type(grade) is not int or grade not in (0, 1, 2, 3):
        raise ApiError(400, "invalid_grade", "Select an explicit integer grade from 0 to 3")
    if not caller or caller == "-":
        raise ApiError(403, "authenticated_caller_required", "A verified API caller is required")
    if caller == "default":
        raise ApiError(
            403,
            "individual_reviewer_identity_required",
            "The shared legacy caller cannot identify an individual human reviewer",
        )
    if caller not in QREL_HUMAN_CALLERS:
        raise ApiError(
            403,
            "human_reviewer_not_allowlisted",
            "Configure this named authenticated caller in RP_QREL_HUMAN_CALLERS before reviewing",
        )
    if len(notes) > 512:
        raise ApiError(400, "notes_too_long", "notes must be 512 characters or fewer")
    return _qrel_review_json(
        "judge",
        "--batch-id",
        batch_id,
        "--task-key",
        task_key,
        "--grade",
        str(grade),
        "--caller",
        caller,
        "--notes",
        notes,
    )


def handle_review_batches(_conn: sqlite3.Connection, params: dict) -> dict:  # noqa: ARG001
    """GET /api/review-batches：批次列表（各决策状态计数）。"""
    return _rp_batch_review_json(["list"])


def handle_review_batch_detail(_conn: sqlite3.Connection, params: dict) -> dict:  # noqa: ARG001
    """GET /api/review-batches/detail：批次条目分页（payload 随行供证据展示）。"""
    batch_id = _batch_id_arg(params)
    args = ["show", "--batch", batch_id]
    decision = (params.get("decision") or [""])[0].strip().upper()
    if decision:
        if decision not in {"PENDING", "APPROVED", "REJECTED", "DEFERRED"}:
            raise ApiError(400, "bad_decision",
                           "decision 仅支持 PENDING/APPROVED/REJECTED/DEFERRED")
        args += ["--decision", decision]
    limit = parse_limit(params)
    args += ["--limit", str(limit)]
    raw_offset = (params.get("offset") or ["0"])[0].strip()
    try:
        offset = max(0, min(int(raw_offset), 10_000_000))
    except ValueError as exc:
        raise ApiError(400, "bad_pagination", "offset 必须为整数") from exc
    args += ["--offset", str(offset)]
    return _rp_batch_review_json(args)


def handle_review_batch_export(_conn: sqlite3.Connection, params: dict) -> dict:  # noqa: ARG001
    """GET /api/review-batches/export：批次决策台账导出（含完整历史）。"""
    batch_id = _batch_id_arg(params)
    return _rp_batch_review_json(["export", "--batch", batch_id])


def review_batches_post(action: str, body: dict) -> dict:
    """POST /api/review-batches/{decide,undo,apply,import}：dry-run 默认，
    body["apply"]=true 才提交（decide/undo）或执行权威路由（apply）。"""
    if not isinstance(body, dict):
        raise ApiError(400, "bad_body", "JSON object body required")
    if action in {"decide", "undo", "apply"}:
        batch_id = _batch_id_arg(body)
    reviewer = str(body.get("reviewer") or "").strip()
    if reviewer:
        if len(reviewer) > 64 or not re.fullmatch(r"[A-Za-z0-9._@-]+", reviewer):
            raise ApiError(400, "bad_reviewer", "reviewer 仅允许 [A-Za-z0-9._@-]{1,64}")
    reason = str(body.get("reason") or "").strip()
    if len(reason) > 512:
        raise ApiError(400, "bad_reason", "reason 最长 512 字符")
    ids = body.get("ids")
    if ids is not None:
        if not isinstance(ids, list) or not ids or len(ids) > 500:
            raise ApiError(400, "bad_ids", "ids 必须为非空数组且 ≤500 条")
        ids = [str(x).strip() for x in ids]
        if any(not x or len(x) > 300 for x in ids):
            raise ApiError(400, "bad_ids", "ids 内含非法 candidate_id")

    if action == "decide":
        decision = str(body.get("decision") or "").strip().upper()
        if decision not in {"APPROVED", "REJECTED", "DEFERRED"}:
            raise ApiError(400, "bad_decision",
                           "decision 仅支持 APPROVED/REJECTED/DEFERRED")
        if not reason:
            raise ApiError(400, "reason_required", "每次决策必须给 reason（审核纪律）")
        if not reviewer:
            reviewer = "web-workbench"
        args = ["decide", "--batch", batch_id, "--decision", decision,
                "--reviewer", reviewer, "--reason", reason]
        band = str(body.get("band") or "").strip().upper()
        if ids:
            args += ["--ids", ",".join(ids)]
        elif band:
            if band not in {"P0", "P1", "P2", "P3"}:
                raise ApiError(400, "bad_band", "band 仅支持 P0/P1/P2/P3")
            args += ["--band", band]
        elif body.get("pending") is True:
            args += ["--pending"]
        else:
            raise ApiError(400, "selector_required",
                           "需要 ids / band / pending 之一作为条目选择器")
        if body.get("apply") is True:
            args.append("--apply")
        return _rp_batch_review_json(args)

    if action == "undo":
        if not ids:
            raise ApiError(400, "ids_required", "undo 需要 ids")
        if not reviewer:
            reviewer = "web-workbench"
        args = ["undo", "--batch", batch_id, "--ids", ",".join(ids),
                "--reviewer", reviewer]
        if reason:
            args += ["--reason", reason]
        if body.get("apply") is True:
            args.append("--apply")
        return _rp_batch_review_json(args)

    if action == "apply":
        args = ["apply", "--batch", batch_id]
        if ids:
            args += ["--ids", ",".join(ids)]
        if body.get("apply") is True:
            args.append("--apply")
        return _rp_batch_review_json(args)

    if action == "import":
        name = str(body.get("file") or "").strip()
        if not name or "/" in name or "\\" in name or ".." in name or not name.endswith(".json"):
            raise ApiError(400, "bad_file",
                           "file 必须为 docs/knowledge-governance 下的纯文件名（*.json）")
        path = (REVIEW_QUEUE_DIR / name).resolve()
        if not str(path).startswith(str(REVIEW_QUEUE_DIR.resolve())):
            raise ApiError(400, "bad_file", "file 越界")
        if not path.is_file():
            raise ApiError(404, "batch_file_not_found", f"批次文件不存在：{name}")
        args = ["import", "--file", str(path)]
        domain = str(body.get("domain") or "").strip()
        if domain:
            args += ["--domain", domain]
        return _rp_batch_review_json(args)

    raise ApiError(404, "unknown_review_action", f"未知动作：{action}")


def handle_reviews(conn: sqlite3.Connection, params: dict) -> dict:
    queue_raw = clean_str(params, "queue")
    limit = parse_limit(params)
    if queue_raw is not None and queue_raw.lower() not in VALID_QUEUES:
        raise ApiError(
            400,
            "bad_queue",
            f"queue 仅支持 {'/'.join(VALID_QUEUES)}，收到：{queue_raw!r}",
        )
    wanted = None if queue_raw is None else queue_raw.lower()

    pairs = query_all(
        conn,
        "SELECT target_type AS k, decision AS d, COUNT(*) AS n FROM review GROUP BY target_type, decision",
    )
    items_by_queue: dict[str, list] = {}
    for q in VALID_QUEUES:
        rows = query_all(
            conn,
            "SELECT review_id, target_type, target_id, decision, confidence, reason, reviewer, reviewed_at,"
            " source_system FROM review WHERE target_type = ?"
            " ORDER BY reviewed_at DESC, review_id DESC LIMIT ?",
            (q, limit),
        )
        items_by_queue[q] = rows

    queues = {}
    for q in VALID_QUEUES:
        if wanted is not None and q != wanted:
            continue
        by_decision = {r["d"]: r["n"] for r in pairs if r["k"] == q}
        total = sum(by_decision.values())
        queues[q] = {
            "label": REVIEW_QUEUE_LABELS[q],
            "total": total,
            "by_decision": by_decision,
            "returned": len(items_by_queue[q]),
            "items": items_by_queue[q],
        }
    grand_total = conn.execute("SELECT COUNT(*) FROM review").fetchone()[0]
    return {
        "total": grand_total,
        "queues": queues,
        "filters": {"queue": wanted, "limit": limit},
    }


def _rtis_argv() -> list[str]:
    """RTIS task CLI 的启动 argv 前缀。

    优先 rtis-task 二进制（移植后的唯一实现）；只有当它不可执行、且
    RP_RTIS_SCRIPT 指向的 Python 脚本真的存在时才回退——
    两种都不可用就直接抛，别让 subprocess 去报一个"文件不存在"的模糊错误。
    """
    if os.access(RTIS_BIN, os.X_OK):
        return [RTIS_BIN]
    if RTIS_SCRIPT.endswith(".py") and os.path.exists(RTIS_SCRIPT):
        return [sys.executable, RTIS_SCRIPT]
    raise ApiError(
        502, "rtis_bin_missing",
        f"RTIS task CLI 不可用：{RTIS_BIN} 不可执行，且回退脚本 {RTIS_SCRIPT} 不存在",
    )


def _rtis_json(extra_args: list[str], timeout_s: int = RTIS_TASK_TIMEOUT_S,
               missing_task_id: str | None = None) -> dict:
    """Run the RTIS task CLI against the configured source root."""
    env = os.environ.copy()
    env["RTIS_ROOT"] = RTIS_ROOT
    try:
        proc = subprocess.run(
            [*_rtis_argv(), *extra_args],
            capture_output=True,
            text=True,
            timeout=timeout_s,
            cwd=REPO_ROOT,
            env=env,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "rtis_cmd_timeout", f"RTIS task command timed out ({timeout_s}s)") from exc
    except OSError as exc:
        raise ApiError(502, "rtis_cmd_spawn_failed", f"RTIS task command could not start: {exc}") from exc
    try:
        payload = json.loads(proc.stdout) if proc.stdout.strip() else {}
    except json.JSONDecodeError as exc:
        raise ApiError(502, "rtis_cmd_bad_output", f"RTIS task command returned non-JSON output: {exc}") from exc
    if proc.returncode != 0:
        error = payload.get("error")
        if missing_task_id and error == f"任务不存在: {missing_task_id}":
            raise ApiError(404, "no_task", f"研究任务不存在：{missing_task_id}")
        raise ApiError(502, "rtis_cmd_failed", str(error or f"RTIS task command exited {proc.returncode}"))
    if not isinstance(payload, dict) or payload.get("ok") is not True:
        raise ApiError(502, "rtis_cmd_bad_result", "RTIS task command did not return a successful JSON object")
    return payload


def _rtis_task_row(value: dict) -> dict:
    """Project an RTIS task document or list row into the existing /api/tasks shape."""
    task = value.get("task") if isinstance(value.get("task"), dict) else value
    task_id = task.get("id") or task.get("task_id")
    if not isinstance(task_id, str) or not TASK_ID_RE.fullmatch(task_id):
        raise ApiError(502, "rtis_task_bad_result", "RTIS returned a task without a valid task_id")
    history = task.get("status_history") or []
    if isinstance(history, str):
        status_history = history
    else:
        status_history = json.dumps(history, ensure_ascii=False)
    return {
        "task_id": task_id,
        "title": task.get("title"),
        "objective": task.get("objective") or "",
        "target": task.get("target") or "",
        "task_type": task.get("task_type"),
        "state": task.get("status") or task.get("state") or "CREATED",
        "status_history": status_history,
        "source_file": f"{task_id}.json",
        "source_system": "rtis-tasks",
        "created_at": task.get("created_at"),
        "updated_at": task.get("updated_at"),
        "schema_version": 1,
    }


def research_task_create(body: dict) -> dict:
    """Create a task through RTIS, preserving RTIS as its source of truth."""
    allowed = {"objective", "target", "task_type", "authorized_assets", "excluded_assets"}
    unexpected = sorted(set(body) - allowed)
    if unexpected:
        raise ApiError(400, "bad_task_fields", f"unsupported task fields: {unexpected}")

    raw_objective = body.get("objective")
    if not isinstance(raw_objective, str):
        raise ApiError(400, "bad_task_objective", "objective must be a string")
    objective = raw_objective.strip()
    if not objective or len(objective) > 2000 or any(
        ord(char) < 32 and char not in "\r\n\t" for char in objective
    ):
        raise ApiError(400, "bad_task_objective", "objective is required and must be <= 2000 characters")

    raw_target = body.get("target", "")
    if raw_target is None:
        raw_target = ""
    if not isinstance(raw_target, str):
        raise ApiError(400, "bad_task_target", "target must be a string")
    target = raw_target.strip()
    if len(target) > 2048 or any(ord(char) < 32 for char in target):
        raise ApiError(400, "bad_task_target", "target must be <= 2048 printable characters")

    task_type = body.get("task_type", "recon")
    if not isinstance(task_type, str) or task_type not in {
        "recon", "vuln", "exploit", "internal", "full"
    }:
        raise ApiError(400, "bad_task_type", "task_type must be recon, vuln, exploit, internal, or full")

    def asset_list(field: str) -> list[str]:
        values = body.get(field, [])
        if not isinstance(values, list) or len(values) > 100:
            raise ApiError(400, f"bad_{field}", f"{field} must be an array of at most 100 strings")
        cleaned: list[str] = []
        for value in values:
            if not isinstance(value, str):
                raise ApiError(400, f"bad_{field}", f"{field} entries must be strings")
            item = value.strip()
            if (
                not item
                or len(item) > 500
                or "," in item
                or any(ord(char) < 32 for char in item)
            ):
                raise ApiError(400, f"bad_{field}", f"{field} entries must be 1..500 printable characters without commas")
            cleaned.append(item)
        if len(set(cleaned)) != len(cleaned):
            raise ApiError(400, f"bad_{field}", f"{field} entries must be unique")
        return cleaned

    authorized = asset_list("authorized_assets")
    excluded = asset_list("excluded_assets")
    overlap = sorted(set(authorized) & set(excluded))
    if overlap:
        raise ApiError(400, "task_scope_conflict", f"assets cannot be both authorized and excluded: {overlap}")

    args = ["task", "new", "--objective", objective, "--type", task_type]
    if target:
        args.extend(["--target", target])
    if authorized:
        args.extend(["--authorized", ",".join(authorized)])
    if excluded:
        args.extend(["--excluded", ",".join(excluded)])
    payload = _rtis_json(args)
    if (
        payload.get("status") != "CREATED"
        or not isinstance(payload.get("task"), dict)
        or payload.get("task_id") != (payload["task"].get("task") or {}).get("id")
    ):
        raise ApiError(502, "rtis_task_create_bad_result", "RTIS did not return the created task document")
    return {"item": _rtis_task_row(payload["task"]), "source": "rtis"}


def handle_tasks(conn: sqlite3.Connection, params: dict) -> dict:
    # RTIS task files are authoritative; imported rows remain a read-only
    # projection and are merged so newly-created tasks appear immediately.
    task_id = clean_str(params, "task_id")
    if task_id:
        if task_id.startswith("rtis-"):
            try:
                payload = _rtis_json(["task", "show", task_id], missing_task_id=task_id)
                return {"available": True, "item": _rtis_task_row(payload.get("task") or {}),
                        "task_id": task_id, "source": "rtis"}
            except ApiError as exc:
                if exc.status != 404:
                    raise
        item = query_one(conn, "SELECT * FROM research_task WHERE task_id = ?", (task_id,))
        if item is None:
            raise ApiError(404, "no_task", f"研究任务不存在：{task_id}")
        return {"available": True, "item": item, "task_id": task_id, "source": "imported-mirror"}

    limit = parse_limit(params)
    total = conn.execute("SELECT COUNT(*) FROM research_task").fetchone()[0]
    by_state = {
        r["k"]: r["n"]
        for r in query_all(
            conn, "SELECT state AS k, COUNT(*) AS n FROM research_task GROUP BY state ORDER BY n DESC"
        )
    }
    by_type = {
        r["k"]: r["n"]
        for r in query_all(
            conn, "SELECT task_type AS k, COUNT(*) AS n FROM research_task GROUP BY task_type ORDER BY n DESC"
        )
    }
    db_items = query_all(
        conn,
        "SELECT task_id, title, objective, target, task_type, state, source_file, source_system,"
        " created_at, updated_at, status_history FROM research_task"
        " ORDER BY updated_at DESC, task_id DESC LIMIT ?",
        (limit,),
    )
    db_index = {
        row["task_id"]: row
        for row in query_all(conn, "SELECT task_id, state, task_type FROM research_task")
    }
    rtis_payload = _rtis_json(["task", "list", "--limit", "1000"])
    live_items = rtis_payload.get("tasks")
    if not isinstance(live_items, list):
        raise ApiError(502, "rtis_task_list_bad_result", "RTIS task list did not return a tasks array")

    merged = {row["task_id"]: row for row in db_items}
    for raw in live_items:
        if not isinstance(raw, dict):
            raise ApiError(502, "rtis_task_list_bad_result", "RTIS task list contains a malformed task")
        row = _rtis_task_row(raw)
        previous = db_index.get(row["task_id"])
        if previous is None:
            total += 1
            if row["state"]:
                by_state[row["state"]] = by_state.get(row["state"], 0) + 1
            if row["task_type"]:
                by_type[row["task_type"]] = by_type.get(row["task_type"], 0) + 1
        else:
            if previous["state"] != row["state"]:
                by_state[previous["state"]] = max(0, by_state.get(previous["state"], 0) - 1)
                by_state[row["state"]] = by_state.get(row["state"], 0) + 1
            if previous["task_type"] != row["task_type"]:
                if previous["task_type"]:
                    by_type[previous["task_type"]] = max(
                        0, by_type.get(previous["task_type"], 0) - 1
                    )
                if row["task_type"]:
                    by_type[row["task_type"]] = by_type.get(row["task_type"], 0) + 1
        merged[row["task_id"]] = row

    items = sorted(
        merged.values(),
        key=lambda row: (str(row.get("updated_at") or ""), row["task_id"]),
        reverse=True,
    )[:limit]
    result = {
        "total": total,
        "by_state": {key: value for key, value in by_state.items() if value},
        "by_type": {key: value for key, value in by_type.items() if value},
        "limit": limit,
        "items": items,
        "source": "rtis+imported-mirror",
    }
    if total == 0:
        result["message"] = "暂无研究任务。"
    return result


# ---------------------------------------------------------------------------
# Phase 5 增量五端点（ROADMAP P5-4 本阶段落地形态，只读）
# ---------------------------------------------------------------------------

KNOWLEDGE_LIFECYCLE = ("DISCOVERED", "FETCHED", "PARSED", "CANDIDATE", "VERIFIED", "INDEXED", "STALE")
TOOL_LIFECYCLE = ("REGISTERED", "VALIDATED", "ENABLED", "DISABLED", "DEPRECATED")
TOOL_GOVERNANCE = ("ACTIVE", "QUARANTINED", "REJECTED", "ARCHIVED")
RUN_STATUS = ("QUEUED", "WAITING_FOR_RUNNER", "PREPARING", "RUNNING",
              "SUCCEEDED", "FAILED", "TIMED_OUT", "CANCELLED")

KNOWLEDGE_LIST_COLUMNS = (
    "knowledge_id, record_kind, lifecycle, governance, title, content_kind, category, cve,"
    " component, versions, severity, language, evidence_level, verified, verified_note,"
    " hit_count, tags, source, source_url, updated_at"
)

TOOL_LIST_COLUMNS = (
    "tool_id, name, kind, lifecycle, governance, install_state, health_state,"
    " permission_level, timeout_s, source_system, created_at, updated_at"
)

# Skill 目录列：正文正文只经 body 读取端点回读（列表不携带 body，避免
# 125 条技能正文一次性撑爆响应）。roles/required_tools/knowledge_refs 是
# JSON 文本列，读取时解析；解析失败保留原文（不静默丢字段）。
SKILL_LIST_COLUMNS = (
    "skill_id, name, version, roles, description, when_to_use, enabled,"
    " governance, lifecycle, source_system, created_at, updated_at"
)

# Skill 正文回读帽：最大技能正文 android-security-audit.md 48,357 字节；
# 帽设在 1 MiB 是为了给未来更长的技能留余量，同时防止误读超大文件。
SKILL_BODY_CAP = 1024 * 1024

SKILL_GOVERNANCE = ("ACTIVE", "QUARANTINED", "REJECTED", "ARCHIVED")

RUN_LIST_COLUMNS = (
    "run_id, tool_id, tool_version, task_id, workspace_id, status, error_category,"
    " duration_ms, created_at, started_at, finished_at, updated_at"
)


def run_list_columns(conn: sqlite3.Connection, src: str) -> str:
    """P7-5：trace_id 列按库水位条件追加（015 迁移之后的开发副本含列）。
    MA-4（D5①）：caller_id 同款条件追加（027 之后的开发副本含列；按库水位
    条件出现、旧库不伪造——RunsPage caller 徽标列同款先例）。"""
    cols = RUN_LIST_COLUMNS
    if has_column(conn, src, "tool_run", "trace_id"):
        cols += ", trace_id"
    if has_column(conn, src, "tool_run", "caller_id"):
        cols += ", caller_id"
    return cols


def handle_overview(conn: sqlite3.Connection, params: dict) -> dict:
    """Overview 页聚合：M 面计数取主库（与 /api/stats 同源缩小版），
    Phase 1-4 面（tools/runs/runtime）走守卫，缺什么说什么。"""
    result: dict = {
        "database": {
            "file": os.path.basename(DB_PATH),
            "mode": "readonly",
            "aux": {
                "configured": AUX_DB_PATH is not None,
                "file": os.path.basename(AUX_DB_PATH) if AUX_DB_PATH else None,
                "attached": "aux" in attached_schemas(conn),
            },
        }
    }
    result["knowledge"] = {
        "total": conn.execute("SELECT COUNT(*) FROM knowledge").fetchone()[0],
        "by_lifecycle": {
            r["k"]: r["n"]
            for r in query_all(conn, "SELECT lifecycle AS k, COUNT(*) AS n FROM knowledge GROUP BY lifecycle")
        },
        "by_verified": {
            r["k"]: r["n"]
            for r in query_all(
                conn,
                "SELECT CASE WHEN verified = 1 THEN 'verified' WHEN verified = 0 THEN 'unverified'"
                " ELSE 'unknown' END AS k, COUNT(*) AS n FROM knowledge GROUP BY k",
            )
        },
    }
    result["tasks"] = {
        "total": conn.execute("SELECT COUNT(*) FROM research_task").fetchone()[0],
        "by_state": {
            r["k"]: r["n"]
            for r in query_all(conn, "SELECT state AS k, COUNT(*) AS n FROM research_task GROUP BY state")
        },
    }
    for name, table in (("resources", "resource"), ("evidence", "evidence"), ("reviews", "review")):
        result[name] = {"total": conn.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0]}

    tools_src = phase14_source(conn, "tool")
    if tools_src:
        result["tools"] = {
            "available": True,
            "source": tools_src,
            "total": conn.execute(f"SELECT COUNT(*) FROM {tools_src}.tool").fetchone()[0],
        }
    else:
        result["tools"] = phase14_unavailable(conn, "tool")
    runs_src = phase14_source(conn, "tool_run")
    if runs_src:
        result["runs"] = {
            "available": True,
            "source": runs_src,
            "total": conn.execute(f"SELECT COUNT(*) FROM {runs_src}.tool_run").fetchone()[0],
            "by_status": {
                r["k"]: r["n"]
                for r in query_all(
                    conn, f"SELECT status AS k, COUNT(*) AS n FROM {runs_src}.tool_run GROUP BY status"
                )
            },
        }
    else:
        result["runs"] = phase14_unavailable(conn, "tool_run")
    runtime_src = phase14_source(conn, "runtime_node")
    if runtime_src:
        result["runtime"] = {
            "available": True,
            "source": runtime_src,
            "total": conn.execute(f"SELECT COUNT(*) FROM {runtime_src}.runtime_node").fetchone()[0],
            "by_health": {
                r["k"]: r["n"]
                for r in query_all(
                    conn, f"SELECT health AS k, COUNT(*) AS n FROM {runtime_src}.runtime_node GROUP BY health"
                )
            },
        }
    else:
        result["runtime"] = phase14_unavailable(conn, "runtime_node")
    return result


def _refresh_rtis_export() -> None:
    """让 domain 侧重新导出中性索引，供内核构建 FTS 使用。

    S2 之后内核不打开 RTIS 库，因此「RTIS 有新数据」这件事只能由 domain 自己说。
    导出是幂等全量覆盖（原子 rename），失败即 fail-closed：宁可 503 也不要拿
    过期投影建索引。
    """
    if not os.path.isfile(RT_BIN) or not os.access(RT_BIN, os.X_OK):
        raise ApiError(503, "poc_search_binary_unavailable",
                       f"rt 不可执行（需要 rt poc export-index）：{RT_BIN}")
    os.makedirs(os.path.dirname(CURATED_SEARCH_RTIS_EXPORT) or ".", exist_ok=True)
    try:
        proc = subprocess.run(
            [RT_BIN, "poc", "export-index", "--out", CURATED_SEARCH_RTIS_EXPORT],
            capture_output=True, text=True,
            timeout=CURATED_SEARCH_EXPORT_TIMEOUT_S, cwd=REPO_ROOT)
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "poc_search_index_timeout",
                       f"中性索引导出超时（{CURATED_SEARCH_EXPORT_TIMEOUT_S}s）") from exc
    except OSError as exc:
        raise ApiError(502, "poc_search_index_spawn_failed", str(exc)) from exc
    if proc.returncode != 0:
        detail = (proc.stderr or proc.stdout or "unknown export error").strip()[-1200:]
        raise ApiError(502, "poc_search_index_build_failed",
                       f"中性索引导出失败：{detail}")


def _ensure_curated_search_index() -> None:
    """Build/rebuild the disposable FTS index when any read-only source is newer."""
    sources = [DB_PATH, PLUGIN_DB_PATH, CURATED_SEARCH_CATALOG_DB,
               CURATED_SEARCH_OVERLAY]
    missing = [path for path in sources if not os.path.isfile(path)]
    if missing:
        raise ApiError(503, "poc_search_sources_unavailable",
                       "POC 搜索源不可用：" + ", ".join(missing))
    try:
        newest_source = max(os.path.getmtime(path) for path in sources)
    except OSError as exc:
        raise ApiError(503, "poc_search_sources_unavailable", str(exc)) from exc
    # 中性导出每次按需刷新：它是 domain 侧对自身库的投影，本进程不读那个库，
    # 也就无法用 mtime 判断「domain 是否有新数据」。导出本身很便宜（一次全表
    # 元数据 SELECT），放在构建前跑一遍，比判断新鲜度更可靠。
    _refresh_rtis_export()
    try:
        newest_source = max(newest_source, os.path.getmtime(CURATED_SEARCH_RTIS_EXPORT))
    except OSError as exc:
        raise ApiError(503, "poc_search_sources_unavailable", str(exc)) from exc

    with CURATED_SEARCH_LOCK:
        index_schema_version = None
        if os.path.isfile(CURATED_SEARCH_INDEX_DB):
            try:
                index_uri = "file:" + os.path.abspath(CURATED_SEARCH_INDEX_DB) + "?mode=ro"
                index_conn = sqlite3.connect(index_uri, uri=True)
                try:
                    row = index_conn.execute(
                        "SELECT value FROM search_index_meta WHERE key='schema_version'"
                    ).fetchone()
                    index_schema_version = int(row[0]) if row else None
                finally:
                    index_conn.close()
            except (sqlite3.Error, TypeError, ValueError, OSError):
                index_schema_version = None
        if (index_schema_version == CURATED_SEARCH_INDEX_SCHEMA_VERSION and
                os.path.isfile(CURATED_SEARCH_INDEX_DB) and
                os.path.getmtime(CURATED_SEARCH_INDEX_DB) >= newest_source):
            return
        if not os.path.isfile(CURATED_SEARCH_BIN) or not os.access(CURATED_SEARCH_BIN, os.X_OK):
            raise ApiError(503, "poc_search_binary_unavailable",
                           f"rp-search-index 不可执行：{CURATED_SEARCH_BIN}")
        os.makedirs(os.path.dirname(CURATED_SEARCH_INDEX_DB) or ".", exist_ok=True)
        command = [CURATED_SEARCH_BIN, "build", "--platform-db", DB_PATH,
                   "--plugin-db", PLUGIN_DB_PATH,
                   "--catalog-db", CURATED_SEARCH_CATALOG_DB,
                   "--rtis-export", CURATED_SEARCH_RTIS_EXPORT,
                   "--curation-overlay", CURATED_SEARCH_OVERLAY,
                   "--index-db", CURATED_SEARCH_INDEX_DB, "--rebuild"]
        try:
            proc = subprocess.run(command, capture_output=True, text=True,
                                  timeout=CURATED_SEARCH_BUILD_TIMEOUT_S, cwd=REPO_ROOT)
        except subprocess.TimeoutExpired as exc:
            raise ApiError(504, "poc_search_index_timeout",
                           f"POC 搜索索引构建超时（{CURATED_SEARCH_BUILD_TIMEOUT_S}s）") from exc
        except OSError as exc:
            raise ApiError(502, "poc_search_index_spawn_failed", str(exc)) from exc
        if proc.returncode != 0:
            detail = (proc.stderr or proc.stdout or "unknown build error").strip()[-1200:]
            raise ApiError(502, "poc_search_index_build_failed", detail)


def handle_curated_poc_search(_conn: sqlite3.Connection, params: dict) -> dict:
    """Curated POC FTS endpoint; returns metadata only, never POC source bodies."""
    query = ((params.get("q") or params.get("keywords") or [""])[0] or "").strip()
    if len(query) > 200:
        raise ApiError(400, "bad_query", "搜索关键词最多 200 个字符")
    raw_limit = (params.get("limit") or ["30"])[0]
    raw_offset = (params.get("offset") or ["0"])[0]
    try:
        limit = max(1, min(int(raw_limit), 100))
        offset = max(0, min(int(raw_offset), 10000))
    except ValueError as exc:
        raise ApiError(400, "bad_pagination", "limit/offset 必须为整数") from exc

    filters = {
        "evidence_level": ("--evidence-level", {f"K{i}" for i in range(5)}, True),
        "knowledge_lifecycle": ("--knowledge-lifecycle",
                                {"Candidate", "Researched", "Lab-validated"}, False),
        "poc_severity": ("--poc-severity", {"critical", "high", "medium", "low", "info"}, True),
        "poc_source_integrity": ("--poc-source-integrity", {"complete", "partial", "missing"}, True),
        "poc_verification_result": ("--poc-verification-result", {"candidate_not_verified", "historical_evidence_supported", "not_applicable"}, True),
        "poc_dedup_status": ("--poc-dedup-status", {"independent", "related-family", "duplicate_candidate", "duplicate"}, True),
    }
    cli_args = ["query", "--index-db", CURATED_SEARCH_INDEX_DB,
                "--keywords", query, "--resource-type", "rtis_poc",
                "--limit", str(limit), "--offset", str(offset)]
    applied = {"resource_type": "rtis_poc"}
    for key, (flag, allowed, upper) in filters.items():
        value = (params.get(key) or [""])[0].strip()
        if value:
            normalized = value.upper() if upper and key == "evidence_level" else (
                value.lower() if upper else value)
            if normalized not in allowed:
                raise ApiError(400, "bad_poc_filter", f"{key} 不支持值：{value!r}")
            cli_args.extend([flag, normalized])
            applied[key] = normalized

    category = (params.get("poc_category") or [""])[0].strip()
    if category:
        if len(category) > 80 or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._:-]*", category):
            raise ApiError(400, "bad_poc_filter", f"poc_category 非法：{category!r}")
        cli_args.extend(["--poc-category", category.lower()])
        applied["poc_category"] = category.lower()
    cve = (params.get("poc_cve_id") or [""])[0].strip().upper()
    if cve:
        if len(cve) > 32 or not re.fullmatch(r"CVE-\d{4}-\d{4,}", cve):
            raise ApiError(400, "bad_poc_filter", f"poc_cve_id 非法：{cve!r}")
        cli_args.extend(["--poc-cve-id", cve])
        applied["poc_cve_id"] = cve

    missing_evidence = (params.get("poc_missing_evidence") or [""])[0].strip().lower()
    if missing_evidence:
        if missing_evidence not in {"true", "false"}:
            raise ApiError(400, "bad_poc_filter", "poc_missing_evidence 仅支持 true/false")
        cli_args.extend(["--poc-missing-evidence", missing_evidence])
        applied["poc_missing_evidence"] = missing_evidence

    if not query and len(applied) == 1:
        raise ApiError(400, "poc_search_query_required",
                       "请提供关键词或至少一个结构化筛选条件")

    _ensure_curated_search_index()
    try:
        proc = subprocess.run([CURATED_SEARCH_BIN, *cli_args], capture_output=True,
                              text=True, timeout=CURATED_SEARCH_QUERY_TIMEOUT_S,
                              cwd=REPO_ROOT)
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "poc_search_timeout", "POC 搜索超时") from exc
    except OSError as exc:
        raise ApiError(502, "poc_search_spawn_failed", str(exc)) from exc
    if proc.returncode != 0:
        detail = (proc.stderr or proc.stdout or "unknown query error").strip()[-1200:]
        raise ApiError(502, "poc_search_failed", detail)
    try:
        result = json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        raise ApiError(502, "poc_search_bad_output", "rp-search-index 返回非 JSON") from exc
    return {"available": True, "source": "rtis-curation-overlay+search-engine",
            "query": query, "filters": applied,
            "total": int(result.get("total_matched", 0)),
            "returned": len(result.get("hits") or []),
            "hits": result.get("hits") or [],
            "search_status": result.get("search_status", "ok"),
            "elapsed_ms": result.get("elapsed_ms")}


def handle_unified_search(_conn: sqlite3.Connection, params: dict) -> dict:
    """Authenticated unified metadata search; never returns source bodies."""
    query = ((params.get("q") or params.get("query") or params.get("keywords") or [""])[0] or "").strip()
    if not query:
        raise ApiError(400, "search_query_required", "请提供搜索关键词")
    if len(query) > 200:
        raise ApiError(400, "bad_query", "搜索关键词最多 200 个字符")

    raw_limit = (params.get("limit") or ["30"])[0]
    try:
        limit = max(1, min(int(raw_limit), 100))
    except ValueError as exc:
        raise ApiError(400, "bad_pagination", "limit 必须为整数") from exc

    # The current REST token is shared rather than mapped to per-user workspace ACLs.
    # Fail closed to the default workspace until that authorization mapping exists.
    workspace = ((params.get("workspace_id") or ["default"])[0] or "default").strip()
    if workspace != "default":
        raise ApiError(403, "search_workspace_forbidden",
                       "当前统一搜索 API 仅允许 default workspace")

    filter_map = {
        "grade": "grade",
        "license_status": "license",
        "maintenance_status": "maintenance",
        "resource_type": "resource-type",
        "nuclei_severity": "nuclei-severity",
        "nuclei_protocol": "nuclei-protocol",
        "cve_id": "cve-id",
        "cwe_id": "cwe-id",
        "canonical_key": "canonical-key",
        "vulnerability_id": "vulnerability-id",
        "evidence_level": "evidence-level",
        "knowledge_lifecycle": "knowledge-lifecycle",
        "poc_severity": "poc-severity",
        "poc_category": "poc-category",
        "poc_cve_id": "poc-cve-id",
        "poc_source_integrity": "poc-source-integrity",
        "poc_verification_result": "poc-verification-result",
        "poc_dedup_status": "poc-dedup-status",
        "poc_missing_evidence": "poc-missing-evidence",
        "include_candidates": "include-candidates",
    }
    filters = []
    applied = {}
    for param_name, cli_name in filter_map.items():
        value = (params.get(param_name) or [""])[0].strip()
        if not value:
            continue
        if len(value) > 128 or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._:/+@-]*", value):
            raise ApiError(400, "bad_search_filter", f"{param_name} 格式非法")
        if param_name in {"cve_id", "poc_cve_id", "vulnerability_id"}:
            value = value.upper()
            if not re.fullmatch(r"CVE-[0-9]{4}-[0-9]{4,}", value):
                raise ApiError(400, "bad_search_filter", f"{param_name} 不是有效 CVE ID")
        elif param_name == "cwe_id":
            value = value.upper()
            if not re.fullmatch(r"CWE-[0-9]{1,6}", value):
                raise ApiError(400, "bad_search_filter", f"{param_name} 不是有效 CWE ID")
        elif param_name in {"poc_missing_evidence", "include_candidates"}:
            value = value.lower()
            if value not in {"true", "false"}:
                raise ApiError(400, "bad_search_filter", f"{param_name} 仅支持 true/false")
        filters.append(f"{cli_name}={value}")
        applied[param_name] = value

    _ensure_curated_search_index()
    if not os.path.isfile(CURATED_SEARCH_UNIFIED_BIN) or not os.access(CURATED_SEARCH_UNIFIED_BIN, os.X_OK):
        raise ApiError(503, "unified_search_binary_unavailable",
                       f"rp-search-unified 不可执行：{CURATED_SEARCH_UNIFIED_BIN}")

    command = [
        CURATED_SEARCH_UNIFIED_BIN,
        "--query", query,
        "--workspace", workspace,
        "--limit", str(limit),
        "--index-db", CURATED_SEARCH_INDEX_DB,
    ]
    if filters:
        command.extend(["--sqlite-filters", ",".join(filters)])
    try:
        proc = subprocess.run(
            command, capture_output=True, text=True,
            timeout=UNIFIED_SEARCH_QUERY_TIMEOUT_S, cwd=REPO_ROOT,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "unified_search_timeout", "统一搜索超时") from exc
    except OSError as exc:
        raise ApiError(502, "unified_search_spawn_failed", str(exc)) from exc
    try:
        payload = json.loads(proc.stdout) if proc.stdout.strip() else {}
    except json.JSONDecodeError as exc:
        raise ApiError(502, "unified_search_bad_output", "rp-search-unified 返回非 JSON") from exc

    if proc.returncode != 0 or payload.get("error"):
        error = payload.get("error") or {}
        code = error.get("code")
        if code in {"pg_unavailable", "index_db_unavailable"}:
            raise ApiError(503, "unified_search_backend_unavailable",
                           str(error.get("message") or code))
        detail = (proc.stderr or error.get("message") or proc.stdout or "unknown search error").strip()[-1200:]
        raise ApiError(502, "unified_search_failed", detail)

    hits = payload.get("hits") or []
    return {
        "available": True,
        "source": "unified-search",
        "query": query,
        "workspace": workspace,
        "sqlite_filters": applied,
        "channel_counts": payload.get("channels") or {},
        "returned": len(hits),
        "hits": hits,
    }



def handle_curated_poc_governance(_conn: sqlite3.Connection, params: dict) -> dict:
    """Read-only M3 assessment projection and per-POC retest history metadata."""
    try:
        with open(CURATED_SEARCH_OVERLAY, "r", encoding="utf-8") as handle:
            overlay = json.load(handle)
    except FileNotFoundError as exc:
        raise ApiError(503, "poc_curation_unavailable", "POC curation Overlay 不可用") from exc
    except (OSError, json.JSONDecodeError) as exc:
        raise ApiError(503, "poc_curation_invalid", f"POC curation Overlay 无法读取：{exc}") from exc

    entries = overlay.get("entries")
    relations = overlay.get("relations") or []
    external_entities = overlay.get("external_entities") or []
    defaults = overlay.get("poc_assessment_defaults")
    if not isinstance(entries, list) or not isinstance(defaults, dict) or not isinstance(relations, list):
        raise ApiError(503, "poc_curation_invalid", "POC curation Overlay 缺少 entries/assessment defaults")
    required_defaults = {
        "evidence_completeness": "not_assessed",
        "artifact_validity": "not_assessed",
        "remediation_status": "unknown",
        "license_status": "unknown",
    }
    if any(defaults.get(key) != value for key, value in required_defaults.items()):
        raise ApiError(503, "poc_curation_invalid", "POC assessment defaults 不符合 fail-closed 契约")

    external_titles = {
        row.get("code"): row.get("title")
        for row in external_entities if isinstance(row, dict) and row.get("code")
    }

    def project(entry: dict) -> dict:
        assessment = entry.get("poc_assessment") or {}
        if not isinstance(assessment, dict):
            assessment = {}
        state = {**required_defaults, **assessment}
        code = entry.get("code")
        related = []
        for relation in relations:
            if not isinstance(relation, dict):
                continue
            if relation.get("src") == code:
                target = relation.get("dst")
                related.append({"direction": "outgoing", "target": target,
                                "target_title": external_titles.get(target, target),
                                "type": relation.get("type"), "confidence": relation.get("confidence"),
                                "note": relation.get("note")})
            if relation.get("dst") == code:
                source = relation.get("src")
                related.append({"direction": "incoming", "target": source,
                                "target_title": external_titles.get(source, source),
                                "type": relation.get("type"), "confidence": relation.get("confidence"),
                                "note": relation.get("note")})
        return {
            "poc_id": entry.get("knowledge_id"),
            "title": entry.get("code") or entry.get("title") or f"RTIS POC {entry.get('knowledge_id')}",
            "evidence_level": entry.get("evidence_level"),
            "lifecycle": entry.get("lifecycle"),
            "verification_result": entry.get("verification_result"),
            "review_gate": entry.get("review_gate"),
            "missing_evidence": entry.get("missing_evidence") or [],
            "evidence_refs": entry.get("evidence_refs") or [],
            "related_relations": related,
            "source_path": entry.get("source_path"),
            "source_commit": entry.get("source_commit"),
            "assessment": state,
        }

    raw_poc_id = (params.get("poc_id") or [""])[0].strip()
    if raw_poc_id:
        if not raw_poc_id.isdigit() or int(raw_poc_id) <= 0:
            raise ApiError(400, "bad_poc_id", "poc_id 必须为正整数")
        poc_id = int(raw_poc_id)
        entry = next((row for row in entries if row.get("knowledge_id") == poc_id), None)
        if entry is None:
            raise ApiError(404, "poc_not_curated", f"POC {poc_id} 不在当前 curated overlay")
        if not os.path.isfile(VERIFY_BIN) or not os.access(VERIFY_BIN, os.X_OK):
            raise ApiError(503, "verify_binary_unavailable", f"rp-verify 不可执行：{VERIFY_BIN}")
        env = os.environ.copy()
        env["RP_DB_PATH"] = DB_PATH
        try:
            proc = subprocess.run(
                [VERIFY_BIN, "poc-history", "--poc-id", str(poc_id)],
                capture_output=True, text=True, timeout=30, cwd=REPO_ROOT, env=env,
            )
        except subprocess.TimeoutExpired as exc:
            raise ApiError(504, "poc_history_timeout", "POC 复测历史查询超时") from exc
        except OSError as exc:
            raise ApiError(502, "poc_history_spawn_failed", str(exc)) from exc
        try:
            history = json.loads(proc.stdout) if proc.stdout.strip() else {}
        except json.JSONDecodeError as exc:
            raise ApiError(502, "poc_history_bad_output", "rp-verify 返回非 JSON") from exc
        if proc.returncode != 0 or history.get("error"):
            raise ApiError(502, "poc_history_failed", (proc.stderr or proc.stdout or "history query failed")[-1000:])
        return {"available": True, "item": project(entry), "retest_history": history}

    items = [project(entry) for entry in entries if isinstance(entry, dict)]
    summary = {
        "total": len(items),
        "assessed": sum(1 for item in items if item["assessment"].get("assessed_at")),
        "not_assessed": sum(1 for item in items if item["assessment"].get("artifact_validity") == "not_assessed"),
        "evidence_gaps": sum(len(item["missing_evidence"]) for item in items),
        "relation_count": len(relations),
    }
    return {"available": True, "source": "curation-overlay+research-ledger", "summary": summary, "items": items}


def handle_curated_poc_summary(_conn: sqlite3.Connection, _params: dict) -> dict:
    """Read-only summary of Overlay governance metadata; never opens POC bodies."""
    try:
        with open(CURATED_SEARCH_OVERLAY, "r", encoding="utf-8") as handle:
            overlay = json.load(handle)
    except FileNotFoundError as exc:
        raise ApiError(503, "poc_curation_unavailable", "POC curation Overlay 不可用") from exc
    except (OSError, json.JSONDecodeError) as exc:
        raise ApiError(503, "poc_curation_invalid", f"POC curation Overlay 无法读取：{exc}") from exc
    entries = overlay.get("entries")
    relations = overlay.get("relations")
    external_entities = overlay.get("external_entities") or []
    if not isinstance(entries, list) or not isinstance(relations, list):
        raise ApiError(503, "poc_curation_invalid", "POC curation Overlay 缺少 entries/relations")
    count = lambda key: {value: sum(1 for entry in entries if entry.get(key) == value)
                         for value in sorted({entry.get(key) for entry in entries if entry.get(key)})}
    missing_items = sum(len(entry.get("missing_evidence") or []) for entry in entries)
    source_paths = [entry.get("source_path") for entry in entries]
    source_urls = [entry.get("source_urls") or [] for entry in entries]
    return {
        "available": True,
        "source": "rip-curation-overlay",
        "total_curated": len(entries),
        "by_evidence_level": count("evidence_level"),
        "by_lifecycle": count("lifecycle"),
        "by_source_integrity": count("source_integrity"),
        "by_verification_result": count("verification_result"),
        "by_dedup_status": count("dedup_status"),
        "missing_evidence_entries": sum(1 for entry in entries if entry.get("missing_evidence")),
        "missing_evidence_items": missing_items,
        "entries_with_source_path": sum(1 for value in source_paths if value),
        "entries_without_source_path": sum(1 for value in source_paths if not value),
        "entries_with_source_commit": sum(1 for entry in entries if entry.get("source_commit")),
        "entries_without_source_commit": sum(1 for entry in entries if not entry.get("source_commit")),
        "entries_with_source_urls": sum(1 for urls in source_urls if urls),
        "entries_without_source_urls": sum(1 for urls in source_urls if not urls),
        "relation_count": len(relations),
        "external_entity_count": len(external_entities),
        "review_queue_count": sum(1 for entry in entries
                                   if entry.get("verification_result") == "candidate_not_verified"
                                   or entry.get("missing_evidence")),
        "metadata_incomplete_entries": sum(1 for entry in entries if any(
            key not in entry for key in ("source_integrity", "verification_result",
                                         "dedup_status", "independent_knowledge_status"))),
    }


def handle_knowledge(conn: sqlite3.Connection, params: dict) -> dict:
    """知识条目列表：主库 knowledge（M 面数据），q（keyword 别名）/lifecycle/verified
    过滤；?knowledge_id= 返回单条全字段详情。"""
    knowledge_id = clean_str(params, "knowledge_id")
    if knowledge_id:
        item = query_one(conn, "SELECT * FROM knowledge WHERE knowledge_id = ?", (knowledge_id,))
        if item is None:
            raise ApiError(404, "no_knowledge", f"知识条目不存在：{knowledge_id}")
        item["tags"] = parse_json_or_none(item.get("tags"))
        return {"available": True, "source": "main", "item": item}

    # q 为 keyword 的别名（Phase 5 Web 前端契约口径，P5-6 起两者等价）
    q_raw = clean_str(params, "q")
    keyword = q_raw if q_raw is not None else clean_str(params, "keyword")
    lifecycle = check_enum(params, "lifecycle", KNOWLEDGE_LIFECYCLE)
    verified_raw = clean_str(params, "verified")
    if verified_raw is not None and verified_raw not in ("true", "false"):
        raise ApiError(400, "bad_verified", f"verified 仅支持 true/false，收到：{verified_raw!r}")
    limit = parse_limit(params)

    where, args = [], []
    if keyword:
        needle = f"%{like_escape(keyword)}%"
        like_fields = ["title", "knowledge_id", "component", "cve", "category"]
        clauses = " OR ".join(f"{f} LIKE ? ESCAPE '\\'" for f in like_fields)
        where.append(f"({clauses})")
        args.extend([needle] * len(like_fields))
    if lifecycle:
        where.append("lifecycle = ?")
        args.append(lifecycle)
    if verified_raw is not None:
        where.append("verified = ?")
        args.append(1 if verified_raw == "true" else 0)
    where_sql = f"WHERE {' AND '.join(where)}" if where else ""

    total = conn.execute(f"SELECT COUNT(*) FROM knowledge {where_sql}", args).fetchone()[0]
    items = query_all(
        conn,
        f"SELECT {KNOWLEDGE_LIST_COLUMNS} FROM knowledge {where_sql}"
        " ORDER BY updated_at DESC, knowledge_id DESC LIMIT ?",
        tuple(args) + (limit,),
    )
    for item in items:
        item["tags"] = parse_json_or_none(item.get("tags"))
    result = {
        "available": True,
        "source": "main",
        "total": total,
        "returned": len(items),
        "limit": limit,
        "filters": {"keyword": keyword, "lifecycle": lifecycle, "verified": verified_raw},
        "items": items,
    }
    if total == 0:
        result["message"] = "没有匹配的知识条目，调整关键词或生命周期后重试"
    return result


def _skill_row(item: dict) -> dict:
    """Skill 行的规范化。

    `roles` 是**逗号分隔文本**（migrations/001_init.sql:326 "逗号分隔角色"），
    不是 JSON 数组——按 JSON 解析会把它变成 {"_raw": "recon"}，读者就看不到
    role 列表了。`required_tools` / `knowledge_refs` 在 schema 里没有列，
    这里只做存在性处理，避免未来加列时静默丢字段。
    """
    roles = item.get("roles")
    if isinstance(roles, str):
        item["roles"] = [r.strip() for r in roles.split(",") if r.strip()]
    if "enabled" in item:
        item["enabled"] = bool(item["enabled"])
    for key in ("required_tools", "knowledge_refs"):
        if key in item:
            item[key] = parse_json_or_none(item.get(key))
    return item


def handle_skills(conn: sqlite3.Connection, params: dict) -> dict:
    """Skill 目录（?skill_id= 详情；q/role/governance 过滤）。

    125 条技能此前在 Web 上完全没有读面：知识库有卡片，工具有目录，技能只有
    磁盘上的 markdown 和一张 DB 表。技能正文单独经
    /api/skills/<id>/body 回读（正文平均 8 KiB，列表携带会撑爆响应）。
    """
    src = phase14_source(conn, "skill")
    if src is None:
        return phase14_unavailable(conn, "skill")

    skill_id = clean_str(params, "skill_id")
    if skill_id:
        item = query_one(conn, f"SELECT * FROM {src}.skill WHERE skill_id = ?", (skill_id,))
        if item is None:
            raise ApiError(404, "no_skill", f"技能不存在：{skill_id}")
        return {"available": True, "source": src, "skill": _skill_row(item)}

    keyword = clean_str(params, "q") or clean_str(params, "keyword")
    role = clean_str(params, "role")
    governance = check_enum(params, "governance", SKILL_GOVERNANCE)
    limit = parse_limit(params)

    where, args = [], []
    if keyword:
        needle = f"%{like_escape(keyword)}%"
        like_fields = ["skill_id", "name", "description", "when_to_use", "roles"]
        where.append("(" + " OR ".join(f"{f} LIKE ? ESCAPE '\\'" for f in like_fields) + ")")
        args.extend([needle] * len(like_fields))
    if role:
        # roles 是逗号分隔文本（001_init.sql:326）。用逗号边界匹配而不是裸
        # LIKE '%recon%'，否则 "recon" 会命中 "recon-followup" 之类的邻值。
        where.append(
            "(roles = ? OR roles LIKE ? ESCAPE '\\' OR roles LIKE ? ESCAPE '\\'"
            " OR roles LIKE ? ESCAPE '\\')"
        )
        esc = like_escape(role)
        args.extend([role, f"{esc},%", f"%,{esc}", f"%,{esc},%"])
    if governance:
        where.append("governance = ?")
        args.append(governance)
    where_sql = f"WHERE {' AND '.join(where)}" if where else ""

    total = conn.execute(f"SELECT COUNT(*) FROM {src}.skill {where_sql}", args).fetchone()[0]
    items = query_all(
        conn,
        f"SELECT {SKILL_LIST_COLUMNS} FROM {src}.skill {where_sql}"
        " ORDER BY updated_at DESC, skill_id DESC LIMIT ?",
        tuple(args) + (limit,),
    )
    for item in items:
        _skill_row(item)
    result = {
        "available": True,
        "source": src,
        "total": total,
        "returned": len(items),
        "limit": limit,
        "filters": {"q": keyword, "role": role, "governance": governance},
        "items": items,
    }
    if total == 0:
        result["message"] = "没有匹配的技能，调整关键词、角色或治理态后重试"
    return result


def _skill_body_path(body_ref: str) -> Path:
    """把 skill.body_ref 解析成受信根内的真实文件。

    body_ref 是插件安装时写入的**绝对**路径（
    rip-data/plugins/installed/<plugin>/<version>/skills/<id>.md），不是用户
    可写字段；但它经数据库行进到本函数，仍按不可信处理：必须落在技能正文根
    （RP_SKILL_BODY_ROOT，缺省 rip-data/plugins/installed）内，不允许符号
    链接，必须是常规文件。
    """
    if not body_ref or not isinstance(body_ref, str):
        raise ApiError(404, "skill_body_unavailable", "该技能没有 body_ref")
    root = Path(SKILL_BODY_ROOT).resolve()
    candidate = Path(body_ref)
    if not candidate.is_absolute():
        candidate = Path(REPO_ROOT) / body_ref
    candidate = candidate.resolve()
    if not str(candidate).startswith(str(root) + os.sep):
        raise ApiError(400, "bad_skill_body_ref", "body_ref 必须落在技能正文根内")
    if candidate.is_symlink():
        raise ApiError(400, "bad_skill_body_ref", "body_ref 不允许符号链接")
    if not candidate.is_file():
        raise ApiError(404, "skill_body_missing", f"技能正文文件不存在：{body_ref}")
    return candidate


def get_skill_body(skill_id: str) -> dict:
    """GET /api/skills/<id>/body：按需回读技能正文（markdown 原文）。

    技能列表只给元数据；正文要单独取，这样 125 条技能不会在任何一次列表
    响应里被全量搬运。返回 body 的同时给出 sha256 与字节数，读者可以自己
    核对拿到的是哪一份正文。
    """
    if not re.fullmatch(r"[A-Za-z0-9._:-]{1,128}", skill_id):
        raise ApiError(400, "bad_skill_id", f"非法 skill_id：{skill_id!r}")
    conn = connect_ro()
    try:
        src = phase14_source(conn, "skill")
        if src is None:
            raise ApiError(503, "skill_unavailable", "技能表不可读（对应迁移未应用）")
        row = query_one(
            conn, f"SELECT skill_id, name, body_ref FROM {src}.skill WHERE skill_id = ?",
            (skill_id,),
        )
    finally:
        conn.close()
    if row is None:
        raise ApiError(404, "no_skill", f"技能不存在：{skill_id}")
    path = _skill_body_path(row.get("body_ref"))
    size = path.stat().st_size
    if size > SKILL_BODY_CAP:
        raise ApiError(413, "skill_body_too_large",
                       f"技能正文超单响应帽 {SKILL_BODY_CAP} 字节：{size}")
    data = path.read_bytes()
    return {
        "available": True,
        "skill_id": row["skill_id"],
        "name": row["name"],
        "body": data.decode("utf-8", errors="replace"),
        "size_bytes": size,
        "content_sha256": hashlib.sha256(data).hexdigest(),
        "source_ref": row.get("body_ref"),
    }


def handle_tools(conn: sqlite3.Connection, params: dict) -> dict:
    """工具目录（Phase 1 Registry 面）：?tool_id= 详情含 input/output Schema
    与 tool_version 行；数据面 aux 优先、主库回退，缺表返回真实空态说明。"""
    src = phase14_source(conn, "tool")
    if src is None:
        return phase14_unavailable(conn, "tool")
    # P6-9：aux 库 tool 表增量合并（Phase 6 工具脚手架注册面在开发副本；
    # 主库 tool 是 ETL 全量注册面，aux 只补主库没有的行）。

    tool_id = clean_str(params, "tool_id")
    if tool_id:
        tool = query_one(conn, f"SELECT * FROM {src}.tool WHERE tool_id = ?", (tool_id,))
        detail_src = src
        # 列表口径固定在主库注册面；详情按 id 精确查找，主库未命中且 aux 挂载
        # 时回退 aux（Phase 1 契约工具暂存开发库副本，含真实 input/output Schema）。
        if (
            tool is None
            and src == "main"
            and "aux" in attached_schemas(conn)
            and table_exists(conn, "aux", "tool")
        ):
            tool = query_one(conn, "SELECT * FROM aux.tool WHERE tool_id = ?", (tool_id,))
            detail_src = "aux"
        if tool is None:
            raise ApiError(404, "no_tool", f"工具不存在：{tool_id}")
        versions = query_all(
            conn,
            f"SELECT tv_id, tool_id, version, status, provenance_json, content_hash, validated_at, created_at"
            f" FROM {detail_src}.tool_version WHERE tool_id = ? ORDER BY created_at DESC, tv_id DESC",
            (tool_id,),
        )
        for version in versions:
            version["provenance"] = parse_json_or_none(version.pop("provenance_json", None))
        return {
            "available": True,
            "source": detail_src,
            "tool": tool,
            "input_schema": parse_json_or_none(tool.get("input_schema")),
            "output_schema": parse_json_or_none(tool.get("output_schema")),
            "versions": versions,
        }

    keyword = clean_str(params, "keyword")
    lifecycle = check_enum(params, "lifecycle", TOOL_LIFECYCLE)
    # governance 过滤（Phase 5 Web 前端 Tool Center 契约，P5-7 起提供）
    governance = check_enum(params, "governance", TOOL_GOVERNANCE)
    limit = parse_limit(params)
    total, items = _tool_catalog_rows(conn, src, keyword, lifecycle, governance, limit)
    return {
        "available": True,
        "source": src,
        "total": total,
        "returned": len(items),
        "limit": limit,
        "filters": {"keyword": keyword, "lifecycle": lifecycle, "governance": governance},
        "items": items,
    }


# MCP 能力面固定词表（crates/mcp-server/src/lib.rs CAPABILITY_TOOLS 的
# 同源镜像；P9-4 /api/mcp-catalog 对账用，wire 级一致由 rp-mcp-parity CI 门禁
# 断言：MCP tools/list 能力面 == 本词表）。
MCP_CAPABILITY_TOOLS = (
    "rip.list_tools",
    "rip.get_tool_schema",
    "rip.run_tool",
    "rip.search_knowledge",
    "rip.get_run_status",
    "rip.cancel_run",
    "rip.run_subtask",
    "rip.get_subtask_status",
    "rip.claim_task",
    "rip.complete_claim",
    "rip.send_message",
    "rip.fetch_messages",
    "rip.contribute_knowledge",
    "rip.submit_knowledge_ingestion",
    "rip.get_knowledge_ingestion_status",
    "rip.get_knowledge_ingestion_candidate",
    "rip.get_knowledge_detail",
    "rip.list_knowledge_review_queue",
    "rip.submit_knowledge_candidate",
    "rip.review_knowledge_candidate",
)


def _tool_catalog_rows(conn: sqlite3.Connection, src: str, keyword: str | None,
                       lifecycle: str | None, governance: str | None,
                       limit: int) -> tuple[int, list]:
    """工具目录合并读面（handle_tools 列表分支原逻辑抽为共用）：P9-4 起由
    /api/tools（分页列表）与 /api/mcp-catalog（MCP 目录同步对账）共用同一
    实现，不建第二套合并逻辑。返回 (total, items)。"""
    where, args = [], []
    if keyword:
        needle = f"%{like_escape(keyword)}%"
        where.append("(name LIKE ? ESCAPE '\\' OR tool_id LIKE ? ESCAPE '\\')")
        args.extend([needle, needle])
    if lifecycle:
        where.append("lifecycle = ?")
        args.append(lifecycle)
    if governance:
        where.append("governance = ?")
        args.append(governance)
    where_sql = f"WHERE {' AND '.join(where)}" if where else ""

    total = conn.execute(f"SELECT COUNT(*) FROM {src}.tool {where_sql}", args).fetchone()[0]
    items = query_all(
        conn,
        f"SELECT {TOOL_LIST_COLUMNS} FROM {src}.tool {where_sql}"
        " ORDER BY updated_at DESC, name COLLATE NOCASE ASC LIMIT ?",
        tuple(args) + (limit,),
    )
    # P6-9：aux 库 tool 表增量合并（工具脚手架注册面在开发副本；主库 tool
    # 是 ETL 全量注册面，aux 只补主库没有的行，不重复主库已有条目）。
    aux_ids = {item["tool_id"] for item in items}
    if "aux" in attached_schemas(conn) and table_exists(conn, "aux", "tool"):
        aux_items = query_all(
            conn,
            f"SELECT {TOOL_LIST_COLUMNS} FROM aux.tool"
            " ORDER BY updated_at DESC, name COLLATE NOCASE ASC",
        )
        for row in aux_items:
            if row["tool_id"] not in aux_ids:
                items.append(row)
                total += 1
                aux_ids.add(row["tool_id"])
    return total, items


def handle_mcp_catalog(conn: sqlite3.Connection, params: dict) -> dict:
    """P9-4 MCP 目录同步状态（Tool Center MCP 状态卡数据面）：目录条数 +
    读时对账结果。对账语义（rp_server 只读纪律，不落状态行，每次请求即对）：
    1. catalog_count = 合并注册面条数（与 MCP tools/list 注册面 total 同一
       读面，共用 _tool_catalog_rows）；
    2. 注册面投影完整性：tool_id 非空且无重复、lifecycle/governance 落词表
       （MCP 目录投影 rip.<tool_id> 与 Tool Center 列表同列，词表外即漂移）；
    3. 能力面词表 = MCP_CAPABILITY_TOOLS 六条（mcp-server lib 同源镜像）。
    跨通道 wire 级对账（MCP tools/list vs /api/tools vs 本端点）由
    crates/rp-mcp-parity CI 门禁常驻承载，本端点是读面快照不是替代品。"""
    src = phase14_source(conn, "tool")
    if src is None:
        return phase14_unavailable(conn, "tool")
    total, items = _tool_catalog_rows(conn, src, "", None, None, MAX_LIMIT)
    drift: list = []
    seen: set = set()
    for row in items:
        tool_id = row.get("tool_id") or ""
        if not tool_id:
            drift.append({"check": "tool_id_present", "tool_id": tool_id, "detail": "tool_id 为空"})
        elif tool_id in seen:
            drift.append({"check": "tool_id_unique", "tool_id": tool_id, "detail": "tool_id 重复"})
        else:
            seen.add(tool_id)
        lifecycle = row.get("lifecycle")
        if lifecycle is not None and lifecycle not in TOOL_LIFECYCLE:
            drift.append({"check": "lifecycle_wordlist", "tool_id": tool_id,
                          "detail": f"lifecycle={lifecycle} 不在词表"})
        governance = row.get("governance")
        if governance is not None and governance not in TOOL_GOVERNANCE:
            drift.append({"check": "governance_wordlist", "tool_id": tool_id,
                          "detail": f"governance={governance} 不在词表"})
    return {
        "available": True,
        "source": src,
        "catalog_count": total,
        "capability_count": len(MCP_CAPABILITY_TOOLS),
        "capability_tools": list(MCP_CAPABILITY_TOOLS),
        "reconciliation": {
            "ok": len(drift) == 0 and len(MCP_CAPABILITY_TOOLS) == 20,
            "reconciled_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "drift": drift,
            "scope": "读面对账（注册面完整性 + 能力面词表）；跨通道 wire 对账归 rp-mcp-parity CI 门禁",
        },
        "note": "MCP tools/list 注册面与 /api/tools 共用同一 tool 表读面（catalog.rs 对齐 handle_tools 口径）；本端点为 Tool Center MCP 状态卡数据面，读时对账不落状态行。",
    }


def handle_runs(conn: sqlite3.Connection, params: dict) -> dict:
    """工具运行列表（Phase 2 Run 面）：?run_id= 详情含全字段（JSON 列解析）
    与 artifact 列表；主库/aux 双库合并，主库同 ID 优先，缺表返回真实空态说明。"""
    run_sources = phase14_sources(conn, "tool_run")
    if not run_sources:
        return phase14_unavailable(conn, "tool_run")
    src = run_sources[0]

    run_id = clean_str(params, "run_id")
    if run_id:
        run = None
        for candidate_src in run_sources:
            run = query_one(
                conn,
                f"SELECT * FROM {candidate_src}.tool_run WHERE run_id = ?",
                (run_id,),
            )
            if run is not None:
                src = candidate_src
                break
        if run is None:
            # A workflow run is itself a persisted run record. The /api/runs
            # compatibility endpoint accepts its run_id as well as tool_run ids.
            for workflow_src in attached_schemas(conn):
                if not table_exists(conn, workflow_src, "workflow_run"):
                    continue
                workflow_row = query_one(
                    conn,
                    f"SELECT * FROM {workflow_src}.workflow_run WHERE run_id=?",
                    (run_id,),
                )
                if workflow_row is None:
                    continue
                workflow_row = dict(workflow_row)
                workflow_nodes = []
                if table_exists(conn, workflow_src, "workflow_run_node"):
                    workflow_nodes = query_all(
                        conn,
                        f"SELECT * FROM {workflow_src}.workflow_run_node WHERE run_id=? ORDER BY node_id",
                        (run_id,),
                    )
                for node_row in workflow_nodes:
                    for field in ("output_json", "error_json"):
                        if field in node_row:
                            node_row[field.replace("_json", "")] = parse_json_or_none(node_row[field])
                result_run = {
                    "run_id": run_id,
                    "status": workflow_row.get("state"),
                    "state": workflow_row.get("state"),
                    "trace_id": workflow_row.get("trace_id") or run_id,
                    "task_id": workflow_row.get("task_id"),
                    "workflow_id": workflow_row.get("workflow_id"),
                    "workflow_version": workflow_row.get("workflow_version"),
                    "started_at": workflow_row.get("started_at"),
                    "finished_at": workflow_row.get("finished_at"),
                    "input": parse_json_or_none(workflow_row.get("input_json")),
                    "error": parse_json_or_none(workflow_row.get("error_json")),
                    "nodes": workflow_nodes,
                    "source": "workflow_run",
                }
                correlation = {
                    "trace_id": result_run["trace_id"],
                    "task_id": result_run["task_id"],
                    "agent_run_id": workflow_row.get("agent_run_id"),
                    "tool_run_id": workflow_row.get("tool_run_id"),
                    "artifact_ids": [],
                    "evidence_ids": [],
                }
                return {
                    "available": True,
                    "source": f"{workflow_src}.workflow_run",
                    "run": result_run,
                    "artifacts": [],
                    "evidence": [],
                    "correlation": correlation,
                    "trace_id": result_run["trace_id"],
                    "correlation_id": run_id,
                    "source_note": "WorkflowRun is the persisted source for this run identifier.",
                }
            # Workflow tool nodes are also authoritative run records. Older workflow
            # execution paths can persist workflow_run_node.tool_run_id before the
            # tool engine has a corresponding tool_run row. Project the persisted
            # node (never fabricate stdout/stderr) so /api/runs remains traceable.
            for node_src in attached_schemas(conn):
                if not table_exists(conn, node_src, "workflow_run_node") or not table_exists(conn, node_src, "workflow_run"):
                    continue
                node = query_one(
                    conn,
                    f"SELECT * FROM {node_src}.workflow_run_node "
                    f"WHERE {_wf_col(conn,node_src,'workflow_run_node','tool_run_id')}=? LIMIT 1",
                    (run_id,),
                )
                if node is None:
                    continue
                node = dict(node)
                parent = query_one(
                    conn,
                    f"SELECT * FROM {node_src}.workflow_run WHERE run_id=?",
                    (node.get("run_id"),),
                ) or {}
                result_run = {
                    "run_id": run_id,
                    "status": node.get("state"),
                    "state": node.get("state"),
                    "trace_id": parent.get("trace_id") or parent.get("run_id"),
                    "task_id": parent.get("task_id"),
                    "workflow_run_id": node.get("run_id"),
                    "workflow_id": parent.get("workflow_id"),
                    "node_id": node.get("node_id"),
                    "node_kind": node.get("node_kind"),
                    "attempt": node.get("attempt"),
                    "started_at": node.get("started_at"),
                    "finished_at": node.get("finished_at"),
                    "output": parse_json_or_none(node.get("output_json")),
                    "error": parse_json_or_none(node.get("error_json")),
                    "source": "workflow_run_node",
                }
                correlation = {
                    "trace_id": parent.get("trace_id") or parent.get("run_id"),
                    "task_id": parent.get("task_id"),
                    "agent_run_id": node.get("agent_run_id"),
                    "tool_run_id": run_id,
                    "artifact_ids": [],
                    "evidence_ids": [],
                }
                return {
                    "available": True,
                    "source": f"{node_src}.workflow_run_node",
                    "run": result_run,
                    "artifacts": [],
                    "evidence": [],
                    "correlation": correlation,
                    "trace_id": node.get("trace_id"),
                    "correlation_id": run_id,
                    "source_note": "WorkflowRunNode is the persisted source for this tool execution; no tool_run row was found.",
                }
            raise ApiError(404, "no_run", f"Run 不存在：{run_id}")
        for column in ("input_refs_json", "permission_ctx", "budget_json", "error_json",
                       "usage_json", "environment_json", "replay_json"):
            if column in run:
                run[column] = parse_json_or_none(run[column])
        artifacts: list = []
        artifacts_note = None
        artifact_sources = phase14_sources(conn, "artifact")
        if artifact_sources:
            seen_artifacts: set[str] = set()
            for artifact_src in artifact_sources:
                artifact_cols = (
                    "artifact_id, run_id, role, uri, sha256, size_bytes, mime_type, provenance, created_at"
                    + (", trace_id" if has_column(conn, artifact_src, "artifact", "trace_id") else "")
                )
                for artifact in query_all(
                    conn,
                    f"SELECT {artifact_cols}"
                    f" FROM {artifact_src}.artifact WHERE run_id = ? ORDER BY created_at ASC",
                    (run_id,),
                ):
                    if artifact.get("artifact_id") not in seen_artifacts:
                        artifacts.append(artifact)
                        seen_artifacts.add(artifact.get("artifact_id"))
        else:
            artifacts_note = "artifact 表不存在（对应迁移未应用），返回空列表"
        result = {"available": True, "source": src, "run": run, "artifacts": artifacts}
        # P7-5 六 ID 关联面（读面聚合，不写库）：
        #   correlation 六字段 = trace_id / task_id / agent_run_id / tool_run_id /
        #   artifact_ids / evidence_ids；agent_run_id 从 submit_key
        #   「agent:{run}:{seq}:{tool}」（P7-4 步序形状）解析，非 agent 驱动
        #   为 None；evidence 行按 source_pk = run_id 归并（trace_id 列按库
        #   水位条件读取）。
        correlation: dict = {
            "trace_id": run.get("trace_id"),
            "task_id": run.get("task_id"),
            "agent_run_id": None,
            "tool_run_id": run_id,
            "artifact_ids": [a.get("artifact_id") for a in artifacts],
            "evidence_ids": [],
        }
        submit_key = run.get("submit_key") or ""
        if submit_key.startswith("agent:"):
            parts = submit_key.split(":")
            if len(parts) >= 3:
                correlation["agent_run_id"] = parts[1]
        evidence_note = None
        # evidence 证据面按 schema 逐库归并（主库 V1 有 evidence 表、工具运行
        # 证据行在 aux 开发副本；两库都可能承载，source_pk 归并去重）。
        evidence_schemas: list[str] = []
        if table_exists(conn, "main", "evidence"):
            evidence_schemas.append("main")
        if "aux" in attached_schemas(conn) and table_exists(conn, "aux", "evidence"):
            evidence_schemas.append("aux")
        result["evidence"] = []
        for evidence_src in evidence_schemas:
            evidence_cols = (
                "evidence_id, evidence_type, storage_ref, content_hash, captured_at, "
                "captured_by, task_ref, source_pk"
                + (", trace_id" if has_column(conn, evidence_src, "evidence", "trace_id") else "")
            )
            result["evidence"] += query_all(
                conn,
                f"SELECT {evidence_cols} FROM {evidence_src}.evidence"
                " WHERE source_pk = ? ORDER BY created_at ASC",
                (run_id,),
            )
        if not evidence_schemas:
            evidence_note = "evidence 表不可读（主库/aux 均缺），返回空列表"
        correlation["evidence_ids"] = [
            e.get("evidence_id") for e in result["evidence"]
        ]
        result["correlation"] = correlation
        # P9-3 对外契约：顶层 correlation_id = tool run_id（audit_event
        # correlation_id 同锚语义）；trace 关联头由 HTTP 层统一透出。
        result["correlation_id"] = run_id
        if evidence_note:
            result["evidence_note"] = evidence_note
        if artifacts_note:
            result["artifacts_note"] = artifacts_note
        return result

    status = check_enum(params, "status", RUN_STATUS)
    tool_filter = clean_str(params, "tool_id")
    caller_filter = clean_str(params, "caller")
    limit = parse_limit(params)
    list_sources = [
        candidate_src for candidate_src in run_sources
        if not caller_filter or has_column(conn, candidate_src, "tool_run", "caller_id")
    ]
    if not list_sources:
        # MA-4（D5①）：所有可读库均缺 027 caller 列时，?caller= 恒空集。
        return {
            "available": True,
            "source": "+".join(run_sources),
            "total": 0,
            "returned": 0,
            "limit": limit,
            "filters": {"status": status, "tool_id": tool_filter, "caller": caller_filter},
            "items": [],
        }

    where, args = [], []
    if status:
        where.append("status = ?")
        args.append(status)
    if tool_filter:
        where.append("tool_id = ?")
        args.append(tool_filter)
    if caller_filter:
        where.append("caller_id = ?")
        args.append(caller_filter)
    where_sql = f"WHERE {' AND '.join(where)}" if where else ""

    union_ids = " UNION ".join(
        f"SELECT run_id FROM {candidate_src}.tool_run {where_sql}"
        for candidate_src in list_sources
    )
    total = conn.execute(
        f"SELECT COUNT(*) FROM ({union_ids})",
        tuple(args) * len(list_sources),
    ).fetchone()[0]

    items_by_id: dict[str, dict] = {}
    for candidate_src in list_sources:
        rows = query_all(
            conn,
            f"SELECT {run_list_columns(conn, candidate_src)} FROM {candidate_src}.tool_run {where_sql}"
            " ORDER BY created_at DESC, run_id DESC LIMIT ?",
            tuple(args) + (limit,),
        )
        for item in rows:
            items_by_id.setdefault(item["run_id"], item)

    items = sorted(
        items_by_id.values(),
        key=lambda item: (item.get("created_at") or "", item.get("run_id") or ""),
        reverse=True,
    )[:limit]
    return {
        "available": True,
        "source": "+".join(list_sources),
        "total": total,
        "returned": len(items),
        "limit": limit,
        "filters": {"status": status, "tool_id": tool_filter, "caller": caller_filter},
        "items": items,
    }


def handle_runtime(conn: sqlite3.Connection, params: dict) -> dict:
    """运行时节点与心跳（Phase 2 Gateway 面）：节点行 + 心跳时龄推导；
    数据面 aux 优先、主库回退，缺表返回真实空态说明。"""
    src = phase14_source(conn, "runtime_node")
    if src is None:
        return phase14_unavailable(conn, "runtime_node")

    kind = check_enum(params, "kind", ("python_worker", "podman_host", "podman_vm"))
    limit = parse_limit(params)
    where, args = [], []
    if kind:
        where.append("kind = ?")
        args.append(kind)
    where_sql = f"WHERE {' AND '.join(where)}" if where else ""

    total = conn.execute(f"SELECT COUNT(*) FROM {src}.runtime_node {where_sql}", args).fetchone()[0]
    items = query_all(
        conn,
        f"SELECT node_id, kind, endpoint, health, version, last_heartbeat_at, created_at, updated_at"
        f" FROM {src}.runtime_node {where_sql} ORDER BY updated_at DESC, node_id ASC LIMIT ?",
        tuple(args) + (limit,),
    )
    for item in items:
        item["heartbeat_age_seconds"] = heartbeat_age_seconds(item.get("last_heartbeat_at"))
    result = {
        "available": True,
        "source": src,
        "total": total,
        "returned": len(items),
        "limit": limit,
        "filters": {"kind": kind},
        "items": items,
    }
    if total == 0:
        result["message"] = "暂无运行时节点：runtime_node 为空（Gateway 心跳尚未接入或节点未登记）"
    return result




# ---------------------------------------------------------------------------
# P6-8 插件面（ROADMAP P6-8，计划 §10.4 E）：读端点直查 RIP_PLUGIN_DB
# （mode=ro，缺库守卫降级），写端点经 rp-plugin 子进程走 plugin-runtime
# 状态机与 audit-engine，本文件零直连 SQL 写（selftest 静态断言）。
# ---------------------------------------------------------------------------


def connect_plugin_ro() -> sqlite3.Connection:
    """打开插件数据面只读连接；缺库抛 503（调用侧守卫降级）。"""
    if not os.path.isfile(PLUGIN_DB_PATH):
        raise ApiError(503, "plugin_db_missing", f"插件数据面不存在：{PLUGIN_DB_PATH}")
    try:
        conn = sqlite3.connect(f"file:{PLUGIN_DB_PATH}?mode=ro", uri=True)
    except sqlite3.Error as exc:
        raise ApiError(503, "plugin_db_unavailable", f"插件数据面打开失败：{exc}") from exc
    conn.execute("PRAGMA query_only = ON")
    conn.row_factory = sqlite3.Row
    return conn


def plugin_db_ready() -> bool:
    return os.path.isfile(PLUGIN_DB_PATH) and os.path.getsize(PLUGIN_DB_PATH) > 0


def plugin_unavailable() -> dict:
    return {
        "available": False,
        "reason": "plugin_db_not_configured",
        "message": f"插件数据面不存在或为空：{PLUGIN_DB_PATH}（rp-plugin install 会创建）",
        "items": [],
        "total": 0,
    }


def plugin_rows(conn: sqlite3.Connection) -> list:
    return query_all(
        conn,
        "SELECT plugin_id, version, name, kind, description, license, trust_level, state,"
        " update_pending, is_active, governance, source_type, source_ref, pinned_json,"
        " installed_dir, ingested_policy, source_uninstalled, updated_at"
        " FROM plugin ORDER BY plugin_id, version",
    )


def knowledge_source_stats(conn: sqlite3.Connection) -> dict:
    """SK-2：knowledge_source_entry 审核与策略统计（表缺失按空态守卫，
    迁移前的旧插件库不造数据）。"""
    table = query_one(
        conn,
        "SELECT name FROM sqlite_master WHERE type='table' AND name='knowledge_source_entry'",
    )
    if table is None:
        return {"available": False, "reason": "knowledge_source_entry_missing"}
    rights_table = query_one(
        conn,
        "SELECT name FROM sqlite_master WHERE type='table' AND name='knowledge_source_rights'",
    )
    if rights_table is None:
        return {"available": False, "reason": "knowledge_source_rights_missing"}
    # Plugin versions are immutable ingestion snapshots. Keep their statistics
    # separate so a plugin card/detail for one version never displays totals
    # accumulated across historical versions.
    by_review = query_all(
        conn,
        "SELECT e.plugin_id, e.plugin_version, e.review_status, COUNT(*) AS n"
        " FROM knowledge_source_entry e JOIN knowledge_source_rights r"
        " ON r.plugin_id=e.plugin_id AND r.plugin_version=e.plugin_version"
        " AND r.source_url=e.source_url AND r.source_commit=COALESCE(e.source_commit,'')"
        " WHERE r.rights_status='APPROVED'"
        " GROUP BY e.plugin_id, e.plugin_version, e.review_status",
    )
    by_kind = query_all(
        conn,
        "SELECT e.plugin_id, e.plugin_version, e.entry_kind, COUNT(*) AS n"
        " FROM knowledge_source_entry e JOIN knowledge_source_rights r"
        " ON r.plugin_id=e.plugin_id AND r.plugin_version=e.plugin_version"
        " AND r.source_url=e.source_url AND r.source_commit=COALESCE(e.source_commit,'')"
        " WHERE r.rights_status='APPROVED'"
        " GROUP BY e.plugin_id, e.plugin_version, e.entry_kind",
    )
    last_seen = query_all(
        conn,
        "SELECT e.plugin_id, e.plugin_version, MAX(e.last_seen_at) AS last_seen_at"
        " FROM knowledge_source_entry e JOIN knowledge_source_rights r"
        " ON r.plugin_id=e.plugin_id AND r.plugin_version=e.plugin_version"
        " AND r.source_url=e.source_url AND r.source_commit=COALESCE(e.source_commit,'')"
        " WHERE r.rights_status='APPROVED'"
        " GROUP BY e.plugin_id, e.plugin_version",
    )
    stats: dict[str, dict] = {}
    for row in by_review:
        slot = stats.setdefault(row["plugin_id"], {}).setdefault(row["plugin_version"], {})
        slot.setdefault("review", {})[row["review_status"]] = row["n"]
    for row in by_kind:
        slot = stats.setdefault(row["plugin_id"], {}).setdefault(row["plugin_version"], {})
        slot.setdefault("entry_kinds", {})[row["entry_kind"]] = row["n"]
    for row in last_seen:
        stats.setdefault(row["plugin_id"], {}).setdefault(row["plugin_version"], {})[
            "last_seen_at"
        ] = row["last_seen_at"]
    return {"available": True, "stats": stats}


def handle_plugins_list(conn: sqlite3.Connection, params: dict) -> dict:  # noqa: ARG001
    """/api/plugins：L1 目录级（元数据卡片：id/版本/state/kind/trust，无正文）。
    SK-2 增量：pinned（快照 Commit）与 knowledge_stats（审核/类型计数）。"""
    if not plugin_db_ready():
        return plugin_unavailable()
    try:
        ro = connect_plugin_ro()
    except ApiError as exc:
        return {**plugin_unavailable(), "reason": exc.code, "message": exc.message}
    try:
        rows = plugin_rows(ro)
        caps = query_all(
            ro,
            "SELECT plugin_id, plugin_version, capability_id, capability_type, summary"
            " FROM plugin_capability ORDER BY plugin_id, capability_id",
        )
        audits = query_all(
            ro,
            "SELECT action, COUNT(*) AS n FROM audit_event WHERE action LIKE 'plugin.%'"
            " GROUP BY action",
        )
        kse_stats = knowledge_source_stats(ro)
    finally:
        ro.close()
    stats_map = kse_stats.get("stats", {}) if kse_stats.get("available") else {}
    items = []
    for row in rows:
        item = dict(row)
        item["capabilities_count"] = sum(
            1 for c in caps
            if c["plugin_id"] == row["plugin_id"] and c["plugin_version"] == row["version"]
        )
        # SK-2：快照 Commit（009 pinned_json {kind, value}）与来源知识统计。
        if row["pinned_json"]:
            try:
                item["pinned"] = json.loads(row["pinned_json"])
            except json.JSONDecodeError:
                item["pinned"] = None
        else:
            item["pinned"] = None
        item["knowledge_stats"] = stats_map.get(row["plugin_id"], {}).get(row["version"])
        items.append(item)
    # 分类（计划 §10.4 E）：已安装 / 可更新 / 已禁用 / 其他（含已卸载）。
    categories = {
        "installed": [p["plugin_id"] for p in rows if p["is_active"] and p["state"] not in ("DISABLED", "UNINSTALLED")],
        "updatable": [p["plugin_id"] for p in rows if p["update_pending"]],
        "disabled": [p["plugin_id"] for p in rows if p["state"] == "DISABLED"],
        "uninstalled": [p["plugin_id"] for p in rows if p["state"] == "UNINSTALLED"],
    }
    return {
        "available": True,
        "db": PLUGIN_DB_PATH,
        "total": len(items),
        "items": items,
        "categories": categories,
        "audit_summary": audits,
    }


def _plugin_detail(conn: sqlite3.Connection, plugin_id: str, level: int) -> dict:
    """详情：L1 元数据卡片 → L2 +context.summary/capability 清单 → L3 +完整
    Manifest 与 docs 正文（三级按需加载，PLUGIN-CONTRACT §9）。"""
    row = query_one(
        conn,
        "SELECT plugin_id, version, name, kind, description, license, trust_level, state,"
        " update_pending, is_active, governance, source_type, source_ref, pinned_json,"
        " lock_sha256, manifest_json, installed_dir, ingested_policy, source_uninstalled,"
        " created_at, updated_at"
        " FROM plugin WHERE plugin_id = ?1 AND is_active = 1",
        (plugin_id,),
    )
    if row is None:
        raise ApiError(404, "plugin_not_found", f"插件不存在或非 active：{plugin_id}")
    detail = {
        "level": level,
        "plugin_id": row["plugin_id"],
        "version": row["version"],
        "name": row["name"],
        "kind": row["kind"],
        "description": row["description"],
        "license": row["license"],
        "trust_level": row["trust_level"],
        "state": row["state"],
        "update_pending": bool(row["update_pending"]),
        "is_active": bool(row["is_active"]),
        "governance": row["governance"],
        "source_type": row["source_type"],
        "source_ref": row["source_ref"],
        "lock_sha256": row["lock_sha256"],
        "installed_dir": row["installed_dir"],
        "source_uninstalled": bool(row["source_uninstalled"]),
        "updated_at": row["updated_at"],
    }
    # SK-2：快照 Commit（pinned）与来源主页（manifest homepage）。
    if row["pinned_json"]:
        try:
            detail["pinned"] = json.loads(row["pinned_json"])
        except json.JSONDecodeError:
            detail["pinned"] = None
    else:
        detail["pinned"] = None
    if level >= 2:
        manifest = json.loads(row["manifest_json"])
        capability_rows = query_all(
            conn,
            "SELECT capability_id, capability_type, entry, summary, runtime, requires_json"
            " FROM plugin_capability WHERE plugin_id = ?1 AND plugin_version = ?2"
            " ORDER BY capability_id",
            (row["plugin_id"], row["version"]),
        )
        capabilities = []
        for cap in capability_rows:
            requires = []
            if cap["requires_json"]:
                try:
                    requires = json.loads(cap["requires_json"])
                except json.JSONDecodeError:
                    requires = []
            capabilities.append({
                "capability_id": cap["capability_id"],
                "capability_type": cap["capability_type"],
                "entry": cap["entry"],
                "summary": cap["summary"],
                "runtime": cap["runtime"],
                "requires": requires,
            })
        detail["context"] = manifest.get("context")
        detail["capabilities"] = capabilities
        detail["compatibility"] = manifest.get("compatibility")
        detail["dependencies"] = manifest.get("dependencies", [])
        # SK-2：来源主页、内容类型与 per-kind 许可/持久化策略（manifest provides）。
        detail["homepage"] = manifest.get("homepage")
        knowledge_provides = {}
        for cap in manifest.get("capabilities", []) or []:
            if cap.get("type") == "knowledge_source":
                provides = cap.get("provides") or {}
                knowledge_provides = {
                    "corpus_id": provides.get("corpus_id"),
                    "content_kinds": provides.get("content_kinds", []),
                    "kinds": {
                        k: {
                            "license_policy": v.get("license_policy"),
                            "source_path": v.get("source_path"),
                            "parser": v.get("parser"),
                        }
                        for k, v in (provides.get("kinds") or {}).items()
                    },
                }
                break
        detail["knowledge_provides"] = knowledge_provides
        kse_stats = knowledge_source_stats(conn)
        detail["knowledge_stats"] = (
            kse_stats.get("stats", {}).get(row["plugin_id"], {}).get(row["version"])
            if kse_stats.get("available") else None
        )
    if level >= 3:
        detail["manifest"] = manifest
        docs_body = None
        docs_path = manifest.get("context", {}).get("docs")
        installed_dir = row["installed_dir"]
        if docs_path and installed_dir:
            candidate = os.path.join(installed_dir, docs_path)
            if os.path.isfile(candidate) and os.path.realpath(candidate).startswith(
                os.path.realpath(installed_dir) + os.sep
            ):
                try:
                    with open(candidate, encoding="utf-8", errors="replace") as fh:
                        docs_body = fh.read(65536)
                except OSError as exc:
                    docs_body = f"(docs 读取失败：{exc})"
            else:
                docs_body = "(docs 文件不在安装目录内或超出读取上限)"
        detail["docs"] = {"path": docs_path, "body": docs_body}
    audit = query_all(
        conn,
        "SELECT event_id, ts, actor, action, entity_id, detail FROM audit_event"
        " WHERE entity_type = 'plugin' AND entity_id LIKE ?1"
        " ORDER BY event_id DESC LIMIT 50",
        (f"{row['plugin_id']}@%",),
    )
    detail["audit"] = audit
    return detail


def handle_plugin_detail(conn: sqlite3.Connection, params: dict, plugin_id: str) -> dict:
    """/api/plugins/<id>?level=1|2|3：三级按需加载。"""
    if not plugin_db_ready():
        return {**plugin_unavailable(), "plugin_id": plugin_id}
    try:
        ro = connect_plugin_ro()
    except ApiError as exc:
        return {**plugin_unavailable(), "reason": exc.code, "plugin_id": plugin_id}
    try:
        raw_level = (params.get("level", ["2"])[0] or "2").strip()
        try:
            level = int(raw_level)
        except ValueError:
            raise ApiError(400, "bad_level", f"level 必须是 1|2|3，收到：{raw_level!r}")
        if level not in (1, 2, 3):
            raise ApiError(400, "bad_level", f"level 必须是 1|2|3，收到：{level}")
        return _plugin_detail(ro, plugin_id, level)
    finally:
        ro.close()


PLUGIN_WRITE_ACTIONS = ("enable", "disable", "uninstall", "ingest", "review", "cleanup-rollback")

# P10-2：信任级策略表缓存（plugin-registry::trust_policy 单一事实来源，
# rp-plugin trust-policy 子命令承载；进程内缓存一次，CLI 词形漂移即失效）。
_TRUST_POLICY_CACHE: dict | None = None


def _rp_plugin_json(extra_args: list, timeout_s: int = PLUGIN_SUBPROCESS_TIMEOUT_S) -> dict:
    """跑 rp-plugin 子进程并解析单行 JSON stdout（no-db 只读子命令通道：
    manifest-inspect / trust-policy）。非零退出 → 502（stderr 机器可读
    JSON 原样透出 code/message）。"""
    import subprocess

    try:
        proc = subprocess.run(
            [PLUGIN_BIN, *PLUGIN_BIN_ARGS, *extra_args],
            capture_output=True, text=True, timeout=timeout_s, cwd=REPO_ROOT,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "plugin_cmd_timeout", f"rp-plugin 超时（{timeout_s}s）：{exc}") from exc
    except OSError as exc:
        raise ApiError(502, "plugin_cmd_spawn_failed", f"rp-plugin 启动失败：{exc}") from exc
    if proc.returncode != 0:
        try:
            err = json.loads(proc.stderr) if proc.stderr.strip() else {}
        except json.JSONDecodeError:
            err = {}
        raise ApiError(502, err.get("code", "plugin_cmd_failed"),
                       err.get("message", f"rp-plugin 退出码 {proc.returncode}"))
    try:
        return json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        raise ApiError(502, "plugin_cmd_bad_output", f"rp-plugin 输出非 JSON：{exc}") from exc


def load_trust_policy() -> dict:
    """四档信任级策略表（§6 确认强度分级 + D10；缓存一次）。"""
    global _TRUST_POLICY_CACHE
    if _TRUST_POLICY_CACHE is None:
        payload = _rp_plugin_json(["trust-policy"])
        _TRUST_POLICY_CACHE = payload.get("policy") or {}
        if not _TRUST_POLICY_CACHE.get("tiers"):
            raise ApiError(502, "trust_policy_unavailable",
                           "信任级策略表为空（rp-plugin trust-policy 输出异常）")
    return _TRUST_POLICY_CACHE


def trust_tier(trust: str) -> dict:
    """取单档策略（install_confirmation / required_confirm_fields 等）。"""
    for tier in load_trust_policy().get("tiers", []):
        if tier.get("trust_level") == trust:
            return tier
    raise ApiError(500, "trust_policy_missing_tier", f"策略表缺少信任级：{trust}")


def handle_plugin_trust_policy(_conn, params) -> dict:  # noqa: ARG001
    """/api/plugins/trust-policy：四档策略表（web 对话框与文档面单一来源）。"""
    return load_trust_policy()


def plugin_manifest_inspect(body: dict) -> dict:
    """POST /api/plugins/manifest-inspect：Manifest 只读预检（安装确认
    对话框的预览面：id/version/license + 来源推导信任档位与确认强度）。"""
    manifest_path = (body.get("manifest_path") or "").strip()
    if not manifest_path:
        raise ApiError(400, "manifest_path_required", "manifest-inspect 需要 manifest_path")
    rel = _resolve_repo_manifest(manifest_path)
    payload = _rp_plugin_json(["manifest-inspect", "--manifest", rel])
    return {"ok": True, "result": payload}


def _resolve_repo_manifest(manifest_path: str) -> str:
    """仓库内真实文件守卫（install/upgrade/manifest-inspect 共用）。"""
    real = os.path.realpath(os.path.join(REPO_ROOT, manifest_path))
    root = os.path.realpath(REPO_ROOT)
    if not (real.startswith(root + os.sep) and os.path.isfile(real)):
        raise ApiError(400, "manifest_path_outside_repo",
                       f"manifest_path 必须是仓库内的真实文件：{manifest_path}")
    return os.path.relpath(real, root)


def _active_plugin_trust(plugin_id: str) -> str:
    """当前 active 插件的信任级（upgrade 沿用；无 active 行 → 404）。"""
    if not plugin_db_ready():
        raise ApiError(503, "plugin_db_missing", f"插件数据面不存在：{PLUGIN_DB_PATH}")
    conn = connect_plugin_ro()
    try:
        row = query_one(
            conn,
            "SELECT trust_level FROM plugin WHERE plugin_id = ?1 AND is_active = 1",
            (plugin_id,),
        )
    finally:
        conn.close()
    if row is None:
        raise ApiError(404, "plugin_not_found", f"插件不存在或非 active：{plugin_id}")
    return row["trust_level"]


def _enforce_confirmation(trust: str, body: dict, plugin_id: str, manifest_rel: str) -> None:
    """安装/升级确认分级强制（§6 信任级驱动 + D10 语义的写入闸）：
    按策略表 required_confirm_fields 执行；remote 的 confirm_id 与
    Manifest id 对账（服务端 CLI 预检，fail-closed）。"""
    tier = trust_tier(trust)
    required = tier.get("required_confirm_fields") or []
    if "confirm" in required and not body.get("confirm"):
        raise ApiError(
            400, "install_confirmation_required",
            f"信任级 {trust}（{tier.get('confirmation_label', trust)}）需要 confirm=true",
        )
    if "confirm_id" in required:
        expected = _rp_plugin_json(["manifest-inspect", "--manifest", manifest_rel]).get("id")
        if not expected:
            raise ApiError(502, "manifest_inspect_failed",
                           f"Manifest id 解析失败：{manifest_rel}")
        if body.get("confirm_id") != expected:
            raise ApiError(
                400, "install_confirm_id_mismatch",
                f"信任级 {trust} 需要输入插件 id 二次确认：期望 {expected!r}，"
                f"收到 {body.get('confirm_id')!r}",
            )
    if not plugin_id:
        # install 场景 plugin_id 允许为空（body 只带 manifest_path）。
        return


def plugin_write(action: str, plugin_id: str, body: dict) -> dict:
    """写操作统一走 rp-plugin 子进程（plugin-runtime 状态机 + audit-engine），
    本进程零直连 SQL 写。返回 CLI 的 JSON stdout；非零退出 → 502 带错误 JSON。"""
    import subprocess

    # 前置参数已在 subprocess 命令头统一拼接；此处只累积子命令参数，
    # 避免默认 cargo run 参数被重复传给 rp-plugin。
    args = []
    if action == "install":
        manifest_path = (body.get("manifest_path") or "").strip()
        if not manifest_path:
            raise ApiError(400, "manifest_path_required", "install 需要 manifest_path")
        rel = _resolve_repo_manifest(manifest_path)
        args += ["install", "--manifest", rel]
        trust = (body.get("trust") or "local").strip()
        if trust not in ("official", "community", "local", "remote"):
            raise ApiError(400, "bad_trust", f"trust 取值非法：{trust!r}")
        args += ["--trust", trust]
        # P10-2：安装确认强度分级强制（§6 信任级驱动，策略表单一来源
        # plugin-registry::trust_policy）。official 无额外字段；community/
        # local 需 confirm=true；remote 需 confirm=true 且 confirm_id 与
        # Manifest id 一致（服务端 CLI 预检解析，fail-closed）。
        _enforce_confirmation(trust, body, plugin_id, rel)
    elif action == "upgrade":
        manifest_path = (body.get("manifest_path") or "").strip()
        if not manifest_path:
            raise ApiError(400, "manifest_path_required", "upgrade 需要 manifest_path（新版本 Manifest）")
        rel = _resolve_repo_manifest(manifest_path)
        # P10-2：升级信任级沿用当前 active 插件信任级（§6 信任级驱动升级
        # 确认强度；CLI 缺省 local 会静默降档，server 侧显式对齐）。
        current_trust = _active_plugin_trust(plugin_id)
        args += ["upgrade", plugin_id, "--manifest", rel, "--trust", current_trust]
        _enforce_confirmation(current_trust, body, plugin_id, rel)
    elif action == "review":
        # SK-1：知识条目审核只通过 rp-plugin review 子命令写入，
        # 由 knowledge_review 写 review_status 并发出 audit-engine 事件。
        item_keys = body.get("item_keys")
        if not plugin_id:
            raise ApiError(400, "plugin_id_required", "review 需要 plugin_id")
        if not isinstance(item_keys, list) or not 1 <= len(item_keys) <= 100:
            raise ApiError(400, "review_keys_invalid", "item_keys 必须是 1–100 项的数组")
        normalized_keys = []
        for key in item_keys:
            if (not isinstance(key, str) or not key.strip() or len(key) > 512
                    or "," in key or "\x00" in key):
                raise ApiError(400, "review_key_invalid", "item_keys 包含非法条目键")
            normalized_keys.append(key.strip())
        if len(set(normalized_keys)) != len(normalized_keys):
            raise ApiError(400, "review_keys_duplicate", "item_keys 不允许重复")
        version = str(body.get("version") or "").strip()
        if not re.fullmatch(r"(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?", version):
            raise ApiError(400, "review_version_invalid", "review 需要有效的 plugin semver version")
        reason = str(body.get("reason") or "").strip()
        if not reason or len(reason) > 1000 or "\x00" in reason:
            raise ApiError(400, "review_reason_invalid", "reason 必须为 1–1000 字符的非空审核理由")
        status = str(body.get("status") or "").strip().upper()
        if status not in {"APPROVED", "REJECTED", "DEPRECATED", "UNREVIEWED", "DISCOVERED"}:
            raise ApiError(400, "review_status_invalid", "status 必须是受支持的审核状态")
        args += ["review", plugin_id, "--version", version, "--keys", ",".join(normalized_keys),
                 "--status", status, "--reason", reason]
    elif action == "cleanup-rollback":
        # P10-2 D6：回滚窗口清理（§5.3 第 5 步，用户确认后清理）。
        args += ["cleanup-rollback", plugin_id]
        if body.get("confirm"):
            args += ["--confirm"]
    else:
        args += [action, plugin_id]
    try:
        proc = subprocess.run(
            [PLUGIN_BIN, *PLUGIN_BIN_ARGS, "--db", PLUGIN_DB_PATH, *args],
            capture_output=True, text=True, timeout=PLUGIN_SUBPROCESS_TIMEOUT_S,
            cwd=REPO_ROOT,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "plugin_cmd_timeout",
                       f"rp-plugin {action} 超时（{PLUGIN_SUBPROCESS_TIMEOUT_S}s）：{exc}") from exc
    except OSError as exc:
        raise ApiError(502, "plugin_cmd_spawn_failed", f"rp-plugin 启动失败：{exc}") from exc
    payload: dict = {}
    if proc.stdout.strip():
        try:
            payload = json.loads(proc.stdout)
        except json.JSONDecodeError:
            payload = {"raw": proc.stdout[-4000:]}
    if proc.returncode != 0:
        err = {}
        if proc.stderr.strip():
            try:
                err = json.loads(proc.stderr)
            except json.JSONDecodeError:
                err = {"code": "plugin_cmd_failed", "message": proc.stderr[-2000:]}
        raise ApiError(502, err.get("code", "plugin_cmd_failed"),
                       err.get("message", f"rp-plugin {action} 退出码 {proc.returncode}"))
    return {"ok": True, "action": action, "plugin_id": plugin_id, "result": payload}


def handle_knowledge_sources(_conn: sqlite3.Connection, params: dict) -> dict:
    """SK-2 知识来源条目（knowledge_source_entry，011 迁移）：插件摄取的
    catalog_entry / document_markdown / skill_candidate 元数据列表，展示
    来源、分类、许可状态、快照 Commit 与审核状态（P6-10 第 6 条）。
    数据面 = RIP_PLUGIN_DB（只读直查，与 /api/plugins 同一守卫模式）。
    过滤：plugin_id / entry_kind / review_status / q（标题与 URL LIKE）；
    附 per-plugin 汇总。表缺失按真实空态守卫（旧插件库不造数据）。"""
    if not plugin_db_ready():
        return {
            **plugin_unavailable(),
            "items": [],
            "total": 0,
            "plugins": [],
            "summary": [],
        }
    try:
        conn = connect_plugin_ro()
    except ApiError as exc:
        return {
            "available": False,
            "reason": exc.code,
            "message": exc.message,
            "items": [],
            "total": 0,
            "plugins": [],
            "summary": [],
        }
    try:
        return _knowledge_sources_payload(conn, params)
    finally:
        conn.close()


def _knowledge_sources_payload(conn: sqlite3.Connection, params: dict) -> dict:
    table = query_one(
        conn,
        "SELECT name FROM sqlite_master WHERE type='table' AND name='knowledge_source_entry'",
    )
    plugins = query_all(
        conn,
        "SELECT plugin_id, name, version, state, license FROM plugin WHERE is_active = 1"
        " ORDER BY plugin_id",
    )
    if table is None:
        return {
            "available": False,
            "reason": "knowledge_source_entry_missing",
            "message": "knowledge_source_entry 表不存在（需 011 迁移的插件库副本）",
            "plugins": [{"plugin_id": p["plugin_id"], "name": p["name"],
                         "state": p["state"], "license": p["license"]} for p in plugins],
            "items": [],
            "total": 0,
        }
    rights_table = query_one(
        conn,
        "SELECT name FROM sqlite_master WHERE type='table' AND name='knowledge_source_rights'",
    )
    if rights_table is None:
        return {
            "available": False,
            "reason": "knowledge_source_rights_missing",
            "message": "knowledge_source_rights 表不存在（需 034 来源权利迁移）",
            "plugins": [{"plugin_id": p["plugin_id"], "name": p["name"],
                         "state": p["state"], "license": p["license"]} for p in plugins],
            "items": [],
            "total": 0,
        }

    plugin_id = clean_str(params, "plugin_id")
    entry_kind = check_enum(params, "entry_kind",
                            ("catalog_entry", "document_markdown", "skill_candidate", "nuclei_template"))
    review_status = check_enum(params, "review_status",
                               ("DISCOVERED", "UNREVIEWED", "APPROVED", "REJECTED", "DEPRECATED"))
    q_raw = clean_str(params, "q")
    limit = parse_limit(params)

    where, args = [], []
    if plugin_id:
        where.append("e.plugin_id = ?")
        args.append(plugin_id)
    if entry_kind:
        where.append("e.entry_kind = ?")
        args.append(entry_kind)
    if review_status:
        where.append("e.review_status = ?")
        args.append(review_status)
    if q_raw:
        needle = f"%{like_escape(q_raw)}%"
        where.append("(e.title LIKE ? ESCAPE '\\' OR e.item_key LIKE ? ESCAPE '\\'"
                     " OR e.canonical_url LIKE ? ESCAPE '\\' OR e.description LIKE ? ESCAPE '\\')")
        args.extend([needle, needle, needle, needle])
    where_sql = f"WHERE {' AND '.join(where)}" if where else ""

    total = conn.execute(
        "SELECT COUNT(*) FROM knowledge_source_entry e"
        " JOIN knowledge_source_rights r"
        " ON r.plugin_id=e.plugin_id AND r.plugin_version=e.plugin_version"
        " AND r.source_url=e.source_url AND r.source_commit=COALESCE(e.source_commit,'')"
        " AND r.rights_status='APPROVED'"
        f" {where_sql}",
        args,
    ).fetchone()[0]
    items = query_all(
        conn,
        "SELECT e.plugin_id, e.plugin_version, e.corpus_id, e.entry_kind, e.item_key, e.title,"
        " e.description, e.category_path_json, e.canonical_url, e.license_status, e.rights_policy,"
        " e.review_status, e.source_commit, e.source_url, e.source_location_json,"
        " CASE WHEN r.storage_scope='full_text' AND e.rights_policy='approved_only'"
        " THEN e.body_bytes ELSE 0 END AS body_bytes,"
        " e.first_seen_at, e.last_seen_at, e.meta_json,"
        " r.storage_scope AS rights_storage_scope, r.license_identifier AS rights_license_identifier"
        " FROM knowledge_source_entry e JOIN knowledge_source_rights r"
        " ON r.plugin_id=e.plugin_id AND r.plugin_version=e.plugin_version"
        " AND r.source_url=e.source_url AND r.source_commit=COALESCE(e.source_commit,'')"
        " AND r.rights_status='APPROVED'"
        f" {where_sql} ORDER BY e.plugin_id, e.entry_kind, e.item_key LIMIT ?",
        tuple(args) + (limit,),
    )
    for item in items:
        item["category_path"] = parse_json_or_none(item.get("category_path_json")) or []
        item["source_location"] = parse_json_or_none(item.get("source_location_json")) or {}
        meta = parse_json_or_none(item.pop("meta_json", None)) or {}
        can_expose_source_metadata = (
            item.get("rights_storage_scope") == "full_text"
            and item.get("rights_policy") == "approved_only"
        )
        if not can_expose_source_metadata:
            meta = {}
        if item.get("entry_kind") == "nuclei_template":
            item["nuclei_template"] = meta.get("nuclei_template") or {}
        cve_record = meta.get("cve_record")
        if isinstance(cve_record, dict):
            item["cve_record"] = cve_record
        pocindex_record = meta.get("pocindex_record")
        if isinstance(pocindex_record, dict):
            item["pocindex_record"] = pocindex_record
        item.pop("category_path_json", None)
        item.pop("source_location_json", None)
    summary = query_all(
        conn,
        "SELECT e.plugin_id, e.entry_kind, e.review_status, COUNT(*) AS n"
        " FROM knowledge_source_entry e JOIN knowledge_source_rights r"
        " ON r.plugin_id=e.plugin_id AND r.plugin_version=e.plugin_version"
        " AND r.source_url=e.source_url AND r.source_commit=COALESCE(e.source_commit,'')"
        " AND r.rights_status='APPROVED'"
        " GROUP BY e.plugin_id, e.entry_kind, e.review_status ORDER BY e.plugin_id",
    )
    review_history = []
    audit_table = query_one(
        conn, "SELECT name FROM sqlite_master WHERE type='table' AND name='audit_event'"
    )
    if audit_table is not None:
        history_where = "action = ? AND entity_type = ?"
        history_args = ["plugin.knowledge.review", "plugin"]
        if plugin_id:
            history_where += " AND entity_id = ?"
            history_args.append(plugin_id)
        events = query_all(
            conn,
            "SELECT event_id, ts, actor, entity_id, detail FROM audit_event WHERE "
            + history_where + " ORDER BY event_id DESC LIMIT 20",
            tuple(history_args),
        )
        for event in events:
            detail = parse_json_or_none(event.get("detail")) or {}
            review_history.append({
                "event_id": event.get("event_id"),
                "ts": event.get("ts"),
                "actor": event.get("actor"),
                "plugin_id": event.get("entity_id"),
                "status": detail.get("to"),
                "item_keys": detail.get("item_keys") or [],
                "updated": detail.get("updated", 0),
            })
    return {
        "available": True,
        "total": total,
        "returned": len(items),
        "limit": limit,
        "filters": {
            "plugin_id": plugin_id,
            "entry_kind": entry_kind,
            "review_status": review_status,
            "q": q_raw,
        },
        "plugins": [
            {
                "plugin_id": p["plugin_id"],
                "name": p["name"],
                "version": p["version"],
                "state": p["state"],
                "license": p["license"],
            }
            for p in plugins
        ],
        "summary": summary,
        "items": items,
        "review_history": review_history,
    }


def handle_traces(conn: sqlite3.Connection, params: dict) -> dict:
    """P7-5 统一只读关联查询（SESSION-HANDOFF §十追加项 1）：?id=<任一关联
    ID>（trace_id/task_id/agent_run_id/tool_run_id/artifact_id/evidence_id）
    按解析方向汇出任务/意图/上下文/工具/证据/审计全链。SQL 与 Rust 读面
    （agent-engine trace::trace_query）同拓扑：trace_id 五面列为锚，
    context_manifest（意图/上下文面）经 task_id（或无任务 run_id 兜底）
    关联，research_task（任务面）经 agent_run.task_id 关联。
    只读 SELECT；主库与 aux 同表不同迁移水位（platform*.db 停在 V1，
    evidence/audit_event 两库并存），按 schema 逐库查询后归并排序，
    trace_id 列按库水位条件出现，缺列库零贡献（不炸、不伪造）。"""
    query_id = clean_str(params, "id")
    if not query_id:
        raise ApiError(400, "missing_id", "需 ?id=<关联 ID>（六 ID 之一）")
    limit = parse_limit(params)
    limit = max(1, min(limit, 200))

    def schemas_with(table: str) -> list[str]:
        out = []
        if table_exists(conn, "main", table):
            out.append("main")
        if "aux" in attached_schemas(conn) and table_exists(conn, "aux", table):
            out.append("aux")
        return out

    tool_schemas = schemas_with("tool_run")
    agent_schemas = schemas_with("agent_run")
    if not tool_schemas or not agent_schemas:
        return {
            "available": False,
            "reason": "trace_tables_missing",
            "message": "tool_run/agent_run 数据面不可读（对应迁移未应用或库未挂载）：trace 关联面暂不可查",
            "query_id": query_id,
            "trace_ids": [],
            "counts": {},
        }
    audit_schemas = schemas_with("audit_event")
    ev_schemas = schemas_with("evidence")
    art_schemas = schemas_with("artifact")
    wf_schemas = schemas_with("workflow_run")

    def col(src: str, table: str, column: str) -> str:
        return column if has_column(conn, src, table, column) else f"NULL AS {column}"

    def probe_all(template: str, schemas: list[str]) -> list[str]:
        rows: list[str] = []
        for src in schemas:
            try:
                rows += [
                    r[0]
                    for r in conn.execute(template.format(s=src), (query_id,)).fetchall()
                ]
            except sqlite3.Error:
                continue
        return rows

    # ---- 解析 trace_id 集合（探测顺序与 Rust 读面一致）----
    probes = [
        ("agent_run_id",
         "SELECT DISTINCT trace_id FROM {s}.agent_run WHERE run_id = ? AND trace_id IS NOT NULL",
         agent_schemas),
        ("tool_run_id",
         "SELECT DISTINCT trace_id FROM {s}.tool_run WHERE run_id = ? AND trace_id IS NOT NULL",
         tool_schemas),
        ("artifact_id",
         "SELECT DISTINCT trace_id FROM {s}.artifact WHERE artifact_id = ? AND trace_id IS NOT NULL",
         art_schemas),
        ("artifact_id",
         "SELECT DISTINCT tr.trace_id FROM {s}.tool_run tr JOIN {s}.artifact a"
         " ON a.run_id = tr.run_id WHERE a.artifact_id = ? AND tr.trace_id IS NOT NULL",
         tool_schemas),
        ("evidence_id",
         "SELECT DISTINCT trace_id FROM {s}.evidence WHERE evidence_id = ? AND trace_id IS NOT NULL",
         ev_schemas),
        ("evidence_id",
         "SELECT DISTINCT tr.trace_id FROM {s}.tool_run tr JOIN {s}.evidence e"
         " ON e.source_pk = tr.run_id WHERE e.evidence_id = ? AND tr.trace_id IS NOT NULL",
         tool_schemas),
        ("trace_id",
         "SELECT DISTINCT trace_id FROM {s}.audit_event WHERE trace_id = ? AND trace_id IS NOT NULL",
         audit_schemas),
        ("trace_id",
         "SELECT DISTINCT trace_id FROM {s}.audit_event WHERE correlation_id = ?"
         " AND trace_id IS NOT NULL",
         audit_schemas),
        ("task_id",
         "SELECT DISTINCT trace_id FROM {s}.agent_run WHERE task_id = ? AND trace_id IS NOT NULL",
         agent_schemas),
        ("task_id",
         "SELECT DISTINCT trace_id FROM {s}.tool_run WHERE task_id = ? AND trace_id IS NOT NULL",
         tool_schemas),
    ]
    trace_ids: list[str] = []
    matched_via: str | None = None
    # P8-3：workflow_run 反查入参（wfr- run id 即链锚 trace_id，018 关联列）
    # 前置于六 ID 探测（run_id = query_id 直命中；017 库缺列零贡献）。
    if wf_schemas:
        probes = [
            ("workflow_run_id",
             "SELECT trace_id FROM {s}.workflow_run WHERE run_id = ? AND trace_id IS NOT NULL",
             wf_schemas),
            ("trace_id",
             "SELECT trace_id FROM {s}.workflow_run WHERE trace_id = ? AND trace_id IS NOT NULL",
             wf_schemas),
        ] + probes
    for via, template, schemas in probes:
        if not schemas:
            continue
        rows = probe_all(template, schemas)
        if rows:
            trace_ids, matched_via = rows, via
            break
    if not trace_ids and schemas_with("context_manifest"):
        task_row = None
        for man_src in schemas_with("context_manifest"):
            try:
                task_row = conn.execute(
                    f"SELECT task_id FROM {man_src}.context_manifest WHERE manifest_id = ?",
                    (query_id,),
                ).fetchone()
                if task_row and task_row[0]:
                    break
            except sqlite3.Error:
                continue
        if task_row and task_row[0]:
            rows = probe_all(
                "SELECT DISTINCT trace_id FROM {s}.agent_run"
                " WHERE (task_id = ? OR run_id = ?) AND trace_id IS NOT NULL",
                agent_schemas,
            )
            # 反查入参是 task 值本身，重跑参数化探针。
            rows = []
            for src in agent_schemas:
                try:
                    rows += [
                        r[0]
                        for r in conn.execute(
                            f"SELECT DISTINCT trace_id FROM {src}.agent_run"
                            " WHERE (task_id = ?1 OR run_id = ?1) AND trace_id IS NOT NULL",
                            (task_row[0],),
                        ).fetchall()
                    ]
                except sqlite3.Error:
                    continue
            if rows:
                trace_ids, matched_via = rows, "context_manifest_id"
    ph = ",".join("?" for _ in trace_ids)
    args = tuple(trace_ids)

    def q_all(templates: list[tuple[str, str]], params: tuple, order: str) -> list[dict]:
        """逐 schema 查询后归并排序（order 为 SQL ORDER BY 列，作用于归并行）。"""
        rows: list[dict] = []
        for sql, src in templates:
            try:
                cols = [d[0] for d in conn.execute(sql, params).description]
                for row in conn.execute(sql, params).fetchall():
                    item = dict(zip(cols, row))
                    item["_src"] = src
                    rows.append(item)
            except sqlite3.Error:
                continue

        def sort_key(item: dict):
            v = item.get(order.split(" ")[0].split(".")[-1])
            return (v is None, str(v) if v is not None else "")
        rows.sort(key=sort_key)
        return rows[:limit]

    chain: dict = {
        "available": True,
        "query_id": query_id,
        "trace_ids": trace_ids,
        "matched_via": matched_via,
        # P9-3 对外契约：correlation_id = 请求的关联锚（query_id）；单锚命中
        # 时 trace_id = 唯一链锚（多锚命中不猜，仍走 trace_ids 列表）。
        "correlation_id": query_id,
        "trace_id": trace_ids[0] if len(trace_ids) == 1 else None,
    }
    if not trace_ids:
        chain["counts"] = {}
        chain["message"] = (
            f"{query_id} 未解析到任何 trace_id（六 ID 方向均未命中；"
            "015 之前落库行 trace_id 为 NULL 不参与关联）"
        )
        return chain

    chain["agent_runs"] = q_all(
        [
            (
                f"SELECT a.run_id, a.task_id, a.agent_id, a.agent_version, a.state,"
                f" {col(src, 'agent_run', 'trace_id')}, a.created_at, a.started_at, a.finished_at"
                f" FROM {src}.agent_run a WHERE a.trace_id IN ({ph})",
                src,
            )
            for src in agent_schemas
        ],
        args,
        "created_at",
    )
    task_ids = [r["task_id"] for r in chain["agent_runs"] if r.get("task_id")]
    chain["tasks"] = []
    task_schemas = schemas_with("research_task")
    if task_ids and task_schemas:
        tph = ",".join("?" for _ in task_ids)
        chain["tasks"] = q_all(
            [
                (
                    f"SELECT task_id, title, objective, target, task_type, state,"
                    f" created_at, updated_at"
                    f" FROM {src}.research_task WHERE task_id IN ({tph})",
                    src,
                )
                for src in task_schemas
            ],
            tuple(task_ids),
            "task_id",
        )
    # 意图/上下文面（manifest 按 run.task_id 或 run_id 兜底）。
    chain["manifests"] = []
    chain["context_items"] = []
    man_schemas = schemas_with("context_manifest")
    anchors = list(dict.fromkeys(task_ids + [r["run_id"] for r in chain["agent_runs"]]))
    if anchors and man_schemas:
        aph = ",".join("?" for _ in anchors)
        chain["manifests"] = q_all(
            [
                (
                    f"SELECT manifest_id, task_id, intent_json, intent_status, created_at"
                    f" FROM {src}.context_manifest WHERE task_id IN ({aph})",
                    src,
                )
                for src in man_schemas
            ],
            tuple(anchors),
            "created_at",
        )
        manifest_ids = [m["manifest_id"] for m in chain["manifests"]]
        item_schemas = schemas_with("context_manifest_item")
        if manifest_ids and item_schemas:
            mph = ",".join("?" for _ in manifest_ids)
            chain["context_items"] = q_all(
                [
                    (
                        f"SELECT manifest_id, item_id, layer, kind, included, ref_id,"
                        f" source, title"
                        f" FROM {src}.context_manifest_item WHERE manifest_id IN ({mph})",
                        src,
                    )
                    for src in item_schemas
                ],
                tuple(manifest_ids),
                "item_id",
            )
    chain["tool_runs"] = q_all(
        [
            (
                f"SELECT run_id, tool_id, tool_version, task_id, workspace_id, submit_key,"
                f" status, error_category, {col(src, 'tool_run', 'trace_id')},"
                f" created_at, started_at, finished_at"
                f" FROM {src}.tool_run WHERE trace_id IN ({ph})",
                src,
            )
            for src in tool_schemas
        ],
        args,
        "created_at",
    )
    chain["artifacts"] = q_all(
        [
            (
                f"SELECT artifact_id, run_id, role, uri, sha256, size_bytes, mime_type,"
                f" {col(src, 'artifact', 'trace_id')}, created_at"
                f" FROM {src}.artifact WHERE trace_id IN ({ph})",
                src,
            )
            for src in art_schemas
        ],
        args,
        "created_at",
    )
    chain["evidence"] = q_all(
        [
            (
                f"SELECT evidence_id, evidence_type, storage_ref, content_hash, captured_at,"
                f" captured_by, task_ref, source_pk, {col(src, 'evidence', 'trace_id')},"
                f" created_at"
                f" FROM {src}.evidence WHERE trace_id IN ({ph})",
                src,
            )
            for src in ev_schemas
        ],
        args,
        "created_at",
    )
    chain["audit_events"] = q_all(
        [
            (
                f"SELECT event_id, ts, actor, action, entity_type, entity_id,"
                f" correlation_id, {col(src, 'audit_event', 'trace_id')}, source_system"
                f" FROM {src}.audit_event WHERE trace_id IN ({ph})",
                src,
            )
            for src in audit_schemas
        ],
        args,
        "event_id",
    )
    # P8-3：workflow_run 面入链（run_id 即链锚，trace_id/run_id 双向命中；
    # 018 六 ID 关联列按库水位条件出现，缺列库 NULL 占位不炸）。
    chain["workflow_runs"] = []
    if wf_schemas:
        chain["workflow_runs"] = q_all(
            [
                (
                    f"SELECT run_id, workflow_id, workflow_version, state,"
                    f" {_wf_col(conn, src, 'workflow_run', 'trace_id')},"
                    f" {_wf_col(conn, src, 'workflow_run', 'task_id')},"
                    f" {_wf_col(conn, src, 'workflow_run', 'agent_run_id')},"
                    f" {_wf_col(conn, src, 'workflow_run', 'tool_run_id')},"
                    f" {_wf_col(conn, src, 'workflow_run', 'artifact_id')},"
                    f" {_wf_col(conn, src, 'workflow_run', 'evidence_id')},"
                    f" created_at, started_at, finished_at"
                    f" FROM {src}.workflow_run"
                    f" WHERE trace_id IN ({ph}) OR run_id IN ({ph})",
                    src,
                )
                for src in wf_schemas
            ],
            args + args,
            "created_at",
        )
    chain["counts"] = {
        "tasks": len(chain["tasks"]),
        "agent_runs": len(chain["agent_runs"]),
        "manifests": len(chain["manifests"]),
        "context_items": len(chain["context_items"]),
        "tool_runs": len(chain["tool_runs"]),
        "artifacts": len(chain["artifacts"]),
        "evidence": len(chain["evidence"]),
        "audit_events": len(chain["audit_events"]),
        "workflow_runs": len(chain["workflow_runs"]),
    }
    return chain


# ---------------------------------------------------------------------------
# P7-7 Agent Studio 读面（SESSION-HANDOFF §11.4 接入点 4）：/api/agents 与
# /api/agent-runs，只读 SELECT 零 SQL 写；主库与 aux 双 schema 归并同款
# （handle_traces 的 schemas_with 逐库查询模式，缺表守卫不炸、不伪造）。
# ---------------------------------------------------------------------------

AGENT_RUN_STATES = ("QUEUED", "PAUSED", "RUNNING", "SUCCEEDED", "FAILED", "CANCELLED")

AGENT_RUN_LIST_COLUMNS = (
    "run_id, task_id, agent_id, agent_version, state, memory_refs_json,"
    " created_at, started_at, finished_at, updated_at"
)

# 013 三记忆表视图（P7-7 Agent Studio 第三区）：task / evidence / research
# 三族各自的列表列（content_json / refs_json 由 parse_json_or_none 解析）。
AGENT_MEMORY_TABLES = {
    "task": "agent_task_memory",
    "evidence": "agent_evidence_memory",
    "research": "agent_research_memory",
}


def schemas_with_table(conn: sqlite3.Connection, table: str) -> list[str]:
    """承载某张表的 schema 列表（主库优先、aux 兜底；与 handle_traces 内
    schemas_with 同拓扑，提为模块级供 Agent Studio 读面复用）。"""
    out = []
    if table_exists(conn, "main", table):
        out.append("main")
    if "aux" in attached_schemas(conn) and table_exists(conn, "aux", table):
        out.append("aux")
    return out


def select_merged(conn: sqlite3.Connection, statements: list[tuple[str, str]], params: tuple) -> list[dict]:
    """逐 schema 执行同一参数化 SELECT 后归并（_src 标注来源库）。
    单库 sqlite3.Error 视为该库水位不支持该查询，跳过不炸（与
    handle_traces.probe_all 同纪律）。"""
    rows: list[dict] = []
    for sql, src in statements:
        try:
            for row in conn.execute(sql, params).fetchall():
                item = dict(row)
                item["_src"] = src
                rows.append(item)
        except sqlite3.Error:
            continue
    return rows


def sort_by(rows: list[dict], column: str) -> list[dict]:
    """归并行 None 安全排序（升序列名或 'col DESC'）。"""
    desc = column.strip().upper().endswith(" DESC")
    key = column.split(" ")[0]
    rows.sort(
        key=lambda item: (item.get(key) is None, str(item.get(key) or "")),
        reverse=desc,
    )
    return rows


def agent_run_list_sql(conn: sqlite3.Connection, src: str) -> str:
    """agent_run 列表列：trace_id 列按库水位条件追加（015 之后开发副本含列），
    steps_count 子查询在 agent_run_step 同库在场时带上（缺表库不伪造计数）。
    MA-3：caller_id 列按库水位条件追加（027 之后开发副本含列；判据 3
    REST 派发面 caller 归属读面可见）。"""
    cols = AGENT_RUN_LIST_COLUMNS
    if has_column(conn, src, "agent_run", "trace_id"):
        cols += ", trace_id"
    if has_column(conn, src, "agent_run", "caller_id"):
        cols += ", caller_id"
    if table_exists(conn, src, "agent_run_step"):
        cols += f", (SELECT COUNT(*) FROM {src}.agent_run_step s WHERE s.run_id = a.run_id) AS steps_count"
    return f"SELECT {cols} FROM {src}.agent_run a"


def capability_refs_of(text: str | None) -> list:
    """capability_refs_json 解析（失败保留原文不静默丢）。"""
    value = parse_json_or_none(text)
    return value if isinstance(value, list) else []


def handle_agents(conn: sqlite3.Connection, params: dict) -> dict:
    """Agent 定义与能力绑定（P7-7 第一区读面）：agent_definition 列表；
    ?id=<agent_id> 详情 = 全版本定义（capability_refs 逐条对账 tool 注册面）
    + 该 agent 的 run 摘要（run_id/task_id/trace_id/steps_count 六 ID 关联
    字段）。主库与 aux 双 schema 归并，只读 SELECT 零 SQL 写。"""
    agent_id = clean_str(params, "id")
    limit = parse_limit(params)
    def_schemas = schemas_with_table(conn, "agent_definition")
    run_schemas = schemas_with_table(conn, "agent_run")

    def merged_definitions(where: str = "", args: tuple = ()) -> list[dict]:
        statements = [
            (
                f"SELECT agent_id, version, name, context_policy, capability_refs_json,"
                f" created_at, updated_at FROM {src}.agent_definition{where}"
                f" ORDER BY updated_at DESC, agent_id, version LIMIT ?",
                src,
            )
            for src in def_schemas
        ]
        merged: list[dict] = []
        seen: set[tuple[str, str]] = set()
        for item in select_merged(conn, statements, args + (limit,)):
            key = (item.get("agent_id") or "", item.get("version") or "")
            if key in seen:
                continue
            seen.add(key)
            item["context_policy"] = parse_json_or_none(item.pop("context_policy", None))
            item["capability_refs"] = capability_refs_of(item.pop("capability_refs_json", None))
            merged.append(item)
        return merged

    def merged_runs(where: str, args: tuple, cap: int) -> list[dict]:
        statements = [
            (f"{agent_run_list_sql(conn, src)}{where} ORDER BY created_at DESC LIMIT ?", src)
            for src in run_schemas
        ]
        merged: list[dict] = []
        seen: set[str] = set()
        for item in select_merged(conn, statements, args + (cap,)):
            run_key = item.get("run_id") or ""
            if run_key in seen:
                continue
            seen.add(run_key)
            item["memory_refs"] = parse_json_or_none(item.pop("memory_refs_json", None))
            merged.append(item)
        sort_by(merged, "created_at DESC")
        return merged

    def runs_summary(runs: list[dict]) -> dict:
        by_state: dict[str, int] = {}
        for item in runs:
            by_state[item.get("state") or "?"] = by_state.get(item.get("state") or "?", 0) + 1
        return {"by_state": by_state}

    if agent_id:
        # 详情：全版本定义 + 能力绑定对账（tool 注册面 lifecycle）+ run 摘要。
        definitions = [
            d
            for d in merged_definitions(" WHERE agent_id = ?", (agent_id,))
            if d.get("agent_id") == agent_id
        ]
        if not definitions:
            raise ApiError(404, "no_agent", f"Agent 定义不存在：{agent_id}")
        tool_schemas = schemas_with_table(conn, "tool")
        bindings: dict[str, dict] = {}
        for definition in definitions:
            for ref in definition["capability_refs"]:
                tool = ref.get("tool_id") if isinstance(ref, dict) else None
                if not tool or tool in bindings:
                    continue
                binding: dict = {"tool_id": tool, "version": ref.get("version")}
                if tool_schemas:
                    # 主库（ETL 全量注册面）优先，aux 开发副本回退（handle_tools
                    # 详情同款：契约工具暂存开发副本时主库可能没有该行）。
                    row = None
                    for tool_src in tool_schemas:
                        row = query_one(
                            conn,
                            f"SELECT name, lifecycle, governance FROM {tool_src}.tool"
                            f" WHERE tool_id = ?",
                            (tool,),
                        )
                        if row:
                            break
                    if row:
                        binding.update({"registered": True, **row})
                    else:
                        binding["registered"] = False
                else:
                    binding["registered"] = None
                bindings[tool] = binding
        runs = merged_runs(" WHERE a.agent_id = ?", (agent_id,), limit)
        summary = runs_summary(runs)
        return {
            "available": True,
            "agent_id": agent_id,
            "definitions": definitions,
            "tool_bindings": list(bindings.values()),
            "runs": runs,
            "runs_total": len(runs),
            "runs_by_state": summary["by_state"],
        }

    items = merged_definitions()
    runs = merged_runs("", (), MAX_LIMIT)
    summary = runs_summary(runs)
    return {
        "available": True,
        "total": len(items),
        "agents": len({item.get("agent_id") for item in items}),
        "returned": len(items),
        "limit": limit,
        "source": "+".join(def_schemas) if def_schemas else "missing",
        "items": items,
        "runs_total": len(runs),
        "runs_by_state": summary["by_state"],
        **(
            {}
            if def_schemas
            else {
                "message": "agent_definition 表不可读（主库/aux 均缺 006 迁移）："
                "Agent 定义面暂不可查（真实空态说明，非空数据）"
            }
        ),
    }


def handle_agent_runs(conn: sqlite3.Connection, params: dict) -> dict:
    """AgentRun 列表与详情（P7-7 第二/三区读面）：?id=<run_id> 详情 =
    agent_run 全行 + agent_run_step 步骤轨迹（seq 升序，014 权威面）
    + 013 三记忆表视图（task/evidence/research，run_id 归并）
    + agent_run_control 控制行（goal/retry 请求位）+ correlation 六 ID
    （trace_id/task_id/agent_run_id/tool_run_ids/artifact_ids/evidence_ids，
    tool_run_id 跳 RunDetail，其余跳 /traces）。主库与 aux 双 schema 归并，
    只读 SELECT 零 SQL 写。"""
    run_id = clean_str(params, "id")
    limit = parse_limit(params)
    run_schemas = schemas_with_table(conn, "agent_run")

    if run_id:
        run: dict | None = None
        run_src: str | None = None
        for src in run_schemas:
            found = query_one(conn, f"SELECT * FROM {src}.agent_run WHERE run_id = ?", (run_id,))
            if found is not None:
                run = dict(found)
                run_src = src
                break
        if run is None or run_src is None:
            raise ApiError(404, "no_agent_run", f"AgentRun 不存在：{run_id}")
        run["memory_refs"] = parse_json_or_none(run.pop("memory_refs_json", None))

        # 步骤轨迹（014 agent_run_step，seq 升序；跨库按 seq 去重归并）。
        step_schemas = schemas_with_table(conn, "agent_run_step")
        steps = select_merged(
            conn,
            [
                (
                    f"SELECT seq, round, tool_id, tool_version, tool_run_id, status,"
                    f" artifact_id, evidence_id, input_json, content_hash, summary,"
                    f" error, elapsed_ms, created_at, updated_at"
                    f" FROM {src}.agent_run_step WHERE run_id = ? ORDER BY seq ASC",
                    src,
                )
                for src in step_schemas
            ],
            (run_id,),
        )
        seen_seq: set[int] = set()
        unique_steps: list[dict] = []
        for step in steps:
            seq = step.get("seq")
            if seq in seen_seq:
                continue
            seen_seq.add(seq)
            step["input"] = parse_json_or_none(step.pop("input_json", None))
            unique_steps.append(step)
        sort_by(unique_steps, "seq")

        # 013 三记忆表视图（run_id 归并；content/refs JSON 列解析）。
        memories: dict[str, list[dict]] = {}
        for view, table in AGENT_MEMORY_TABLES.items():
            mem_schemas = schemas_with_table(conn, table)
            rows = select_merged(
                conn,
                [
                    (f"SELECT * FROM {src}.{table} WHERE run_id = ? ORDER BY created_at ASC", src)
                    for src in mem_schemas
                ],
                (run_id,),
            )
            for row in rows:
                if view == "research":
                    row["refs"] = parse_json_or_none(row.pop("refs_json", None))
                elif view != "evidence":
                    row["content"] = parse_json_or_none(row.pop("content_json", None))
                row.pop("content_json", None)
                row.pop("refs_json", None)
            sort_by(rows, "created_at")
            memories[view] = rows

        # 控制行（014 agent_run_control：goal/retry/协作请求位快照）。
        control: dict | None = None
        for src in schemas_with_table(conn, "agent_run_control"):
            control = query_one(
                conn,
                f"SELECT goal_text, retry_of_run_id, pause_requested_at, cancel_requested_at"
                f" FROM {src}.agent_run_control WHERE run_id = ?",
                (run_id,),
            )
            if control is not None:
                break

        # P7-5 六 ID 关联面（读面聚合，不写库）：tool_run_ids/artifact_ids/
        # evidence_ids 从步骤轨迹与 evidence memory 台账归并去重。
        def collect(column: str) -> list[str]:
            out: list[str] = []
            for step in unique_steps:
                value = step.get(column)
                if value and value not in out:
                    out.append(value)
            for row in memories["evidence"]:
                value = row.get(column)
                if value and value not in out:
                    out.append(value)
            return out

        trace_id = run.get("trace_id")
        correlation = {
            "trace_id": trace_id if trace_id else None,
            "task_id": run.get("task_id"),
            "agent_run_id": run_id,
            "tool_run_ids": collect("tool_run_id"),
            "artifact_ids": collect("artifact_id"),
            "evidence_ids": collect("evidence_id"),
        }
        return {
            "available": True,
            "source": run_src,
            "run": run,
            "steps": unique_steps,
            "memories": memories,
            "control": control,
            "correlation": correlation,
            # P9-3 对外契约：顶层 correlation_id = agent_run_id（AgentRun 的
            # 审计关联锚；trace 关联头由 HTTP 层按 correlation.trace_id 透出）。
            "correlation_id": run_id,
            "counts": {
                "steps": len(unique_steps),
                "task_memory": len(memories["task"]),
                "evidence_memory": len(memories["evidence"]),
                "research_memory": len(memories["research"]),
            },
        }

    state = check_enum(params, "state", AGENT_RUN_STATES)
    agent_filter = clean_str(params, "agent_id")
    caller_filter = clean_str(params, "caller")
    where, args = [], []
    if state:
        where.append("a.state = ?")
        args.append(state)
    if agent_filter:
        where.append("a.agent_id = ?")
        args.append(agent_filter)
    statements = []
    stmt_args: tuple = ()
    for src in run_schemas:
        conds, cond_args = list(where), list(args)
        if caller_filter:
            # MA-4（D5①）：?caller= 等值过滤 additive；缺 027 caller 列的
            # schema 在过滤下零贡献（旧库不伪造）。
            if not has_column(conn, src, "agent_run", "caller_id"):
                continue
            conds.append("a.caller_id = ?")
            cond_args.append(caller_filter)
        where_sql = f" WHERE {' AND '.join(conds)}" if conds else ""
        statements.append(
            (f"{agent_run_list_sql(conn, src)}{where_sql} ORDER BY a.created_at DESC LIMIT ?", src)
        )
        stmt_args = tuple(cond_args)
    merged: list[dict] = []
    seen: set[str] = set()
    for item in select_merged(conn, statements, stmt_args + (limit,)):
        run_key = item.get("run_id") or ""
        if run_key in seen:
            continue
        seen.add(run_key)
        item["memory_refs"] = parse_json_or_none(item.pop("memory_refs_json", None))
        merged.append(item)
    sort_by(merged, "created_at DESC")
    total = len(merged)
    result = {
        "available": True,
        "source": "+".join(run_schemas) if run_schemas else "missing",
        "total": total,
        "returned": len(merged),
        "limit": limit,
        "filters": {"state": state, "agent_id": agent_filter, "caller": caller_filter},
        "items": merged,
        **(
            {}
            if run_schemas
            else {
                "message": "agent_run 表不可读（主库/aux 均缺 006 迁移）："
                "Agent 运行面暂不可查（真实空态说明，非空数据）"
            }
        ),
    }
    if total == 0 and run_schemas:
        result["message"] = "暂无 AgentRun：rp-agent run 端到端链未产生运行记录"
    return result


# ---------------------------------------------------------------------------
# P8-3 Workflow Studio 读面与写面：/api/workflows 与 /api/workflow-runs，
# 只读 SELECT 零 SQL 写（agent 读面同款 schemas_with 逐库查询模式，缺表
# 守卫不炸、不伪造）；写面 run/pause/resume/retry 一律经 subprocess 调
# rp-workflow CLI（run-request-v1 契约形状校验 + 生产库守卫镜像），本文件
# 对 workflow 面零直连 SQL 写（selftest 有静态断言）。
# ---------------------------------------------------------------------------

WORKFLOW_RUN_STATES = ("queued", "running", "paused", "succeeded", "failed", "cancelled")


def _wf_col(conn: sqlite3.Connection, src: str, table: str, column: str) -> str:
    """018 追加列按库水位条件出现（缺列库零贡献，不炸不伪造）。"""
    return column if has_column(conn, src, table, column) else f"NULL AS {column}"


def _wf_control_rows(conn: sqlite3.Connection, src: str, run_id: str) -> dict:
    """018 workflow_run_control 控制行投影（缺表库返回真实空说明形状）。"""
    if not table_exists(conn, src, "workflow_run_control"):
        return {}
    row = None
    try:
        row = conn.execute(
            f"SELECT pause_requested_at, cancel_requested_at, approval_node_id,"
            f" approval_request_json, approval_json, approval_updated_at"
            f" FROM {src}.workflow_run_control WHERE run_id = ?",
            (run_id,),
        ).fetchone()
    except sqlite3.Error:
        return {}
    if not row:
        return {}
    return {
        "pause_requested_at": row[0],
        "cancel_requested_at": row[1],
        "approval_node_id": row[2],
        "approval_request": parse_json_or_none(row[3]),
        "approval": parse_json_or_none(row[4]),
        "approval_updated_at": row[5],
        "awaiting_approval": bool(row[2]) and row[4] is None,
        "_src": src,
    }


def handle_workflows(conn: sqlite3.Connection, params: dict) -> dict:
    """Workflow 定义读面（P8-3 第一区）：workflow_definition 列表；?id= 详情 =
    全版本定义（版本管理历史逐版可查）+ 逐版 graph 形状（P8-4 历史回看渲染
    画布消费）。主库与 aux 双 schema 归并（platform*.db 停在 V1 无 016，
    守卫降级为真实空态说明）。"""
    workflow_id = clean_str(params, "id")
    limit = parse_limit(params)
    schemas = schemas_with_table(conn, "workflow_definition")
    merged: list[dict] = []
    seen: set[tuple[str, int]] = set()
    for src in schemas:
        where = " WHERE workflow_id = ?" if workflow_id else ""
        args: tuple = (workflow_id,) if workflow_id else ()
        try:
            rows = conn.execute(
                f"SELECT workflow_id, version, name, description, compat, node_count,"
                f" edge_count, input_schema_json, source, created_at,"
                f" definition_json"
                f" FROM {src}.workflow_definition{where}"
                f" ORDER BY workflow_id, version LIMIT ?",
                args + (limit,),
            ).fetchall()
        except sqlite3.Error:
            continue
        for row in rows:
            key = (row["workflow_id"], row["version"])
            if key in seen:
                continue
            seen.add(key)
            item = dict(row)
            item["_src"] = src
            merged.append(item)
    sort_by(merged, "created_at")
    for item in merged:
        item["input_schema"] = parse_json_or_none(item.pop("input_schema_json", None))
        # P8-4：逐版 graph 形状（definition_json 规范文本内的 graph 节点/边
        # 向量，历史回看按版本渲染只读画布）。?id= 详情随行返回；列表路径
        # 不带 payload（节点图可能数百 KB）。缺列库（无 definition_json 列）
        # 解析得 None，页面按空 graph 呈现不伪造。
        if workflow_id:
            parsed_doc = parse_json_or_none(item.pop("definition_json", None))
            item["graph"] = parsed_doc.get("graph") if isinstance(parsed_doc, dict) else None
        else:
            item.pop("definition_json", None)
    total_ids = len({item["workflow_id"] for item in merged})
    result = {
        "available": True,
        "source": "+".join(schemas) if schemas else "missing",
        "total_workflows": total_ids,
        "total_versions": len(merged),
        "items": merged,
        **(
            {}
            if schemas
            else {
                "message": "workflow_definition 表不可读（主库/aux 均缺 016 迁移）："
                "Workflow 定义面暂不可查（真实空态说明，非空数据）"
            }
        ),
    }
    if total_ids == 0 and schemas:
        result["message"] = "暂无 workflow 定义：rp-workflow put 端到端链未产生定义记录"
    return result


def handle_workflow_runs(conn: sqlite3.Connection, params: dict) -> dict:
    """WorkflowRun 读面（P8-3 第二区）：run 列表（六态 + 六 ID 关联列）；
    ?id= 详情 = run 头行 + 节点状态行 + 018 控制行（awaiting_approval 判定）
    + checkpoint 计数 + 六 ID 对账面。主库与 aux 双 schema 归并。"""
    run_id = clean_str(params, "id")
    caller_filter = clean_str(params, "caller")
    limit = parse_limit(params)
    schemas = schemas_with_table(conn, "workflow_run")
    merged: list[dict] = []
    seen: set[str] = set()
    for src in schemas:
        conds: list[str] = []
        cond_args: list = []
        if run_id:
            conds.append("run_id = ?")
            cond_args.append(run_id)
        if caller_filter:
            # MA-4（D5①）：?caller= 等值过滤 additive；缺 027 caller 列的
            # schema 在过滤下零贡献（旧库不伪造）。
            if not has_column(conn, src, "workflow_run", "caller_id"):
                continue
            conds.append("caller_id = ?")
            cond_args.append(caller_filter)
        where = f" WHERE {' AND '.join(conds)}" if conds else ""
        args: tuple = tuple(cond_args)
        try:
            rows = conn.execute(
                f"SELECT run_id, workflow_id, workflow_version, state, input_json,"
                f" output_json, error_json, created_at, started_at, finished_at,"
                f" {_wf_col(conn, src, 'workflow_run', 'trace_id')},"
                f" {_wf_col(conn, src, 'workflow_run', 'task_id')},"
                f" {_wf_col(conn, src, 'workflow_run', 'agent_run_id')},"
                f" {_wf_col(conn, src, 'workflow_run', 'tool_run_id')},"
                f" {_wf_col(conn, src, 'workflow_run', 'artifact_id')},"
                f" {_wf_col(conn, src, 'workflow_run', 'evidence_id')},"
                f" {_wf_col(conn, src, 'workflow_run', 'caller_id')}"
                f" FROM {src}.workflow_run{where} ORDER BY created_at DESC, run_id LIMIT ?",
                args + (limit,),
            ).fetchall()
        except sqlite3.Error:
            continue
        for row in rows:
            key = row["run_id"]
            if key in seen:
                continue
            seen.add(key)
            item = dict(row)
            item["_src"] = src
            merged.append(item)
    sort_by(merged, "created_at DESC")
    if run_id and merged:
        item = merged[0]
        src = item["_src"]
        detail: dict = {"run": {k: v for k, v in item.items() if k != "input_json"}}
        detail["run"]["input"] = parse_json_or_none(item.get("input_json"))
        detail["run"]["output"] = parse_json_or_none(item.get("output_json"))
        detail["run"]["error"] = parse_json_or_none(item.get("error_json"))
        detail["nodes"] = []
        if table_exists(conn, src, "workflow_run_node"):
            try:
                for row in conn.execute(
                    f"SELECT node_id, node_kind, state, attempt, output_json, error_json,"
                    f" started_at, finished_at,"
                    f" {_wf_col(conn, src, 'workflow_run_node', 'tool_run_id')},"
                    f" {_wf_col(conn, src, 'workflow_run_node', 'agent_run_id')}"
                    f" FROM {src}.workflow_run_node WHERE run_id = ? ORDER BY node_id",
                    (run_id,),
                ).fetchall():
                    node = dict(row)
                    node["output"] = parse_json_or_none(node.pop("output_json", None))
                    node["error"] = parse_json_or_none(node.pop("error_json", None))
                    detail["nodes"].append(node)
            except sqlite3.Error:
                pass
        detail["checkpoint_seq"] = None
        if table_exists(conn, src, "workflow_checkpoint"):
            try:
                row = conn.execute(
                    f"SELECT MAX(seq) FROM {src}.workflow_checkpoint WHERE run_id = ?",
                    (run_id,),
                ).fetchone()
                detail["checkpoint_seq"] = row[0] if row else None
            except sqlite3.Error:
                pass
        detail["control"] = _wf_control_rows(conn, src, run_id)
        detail["correlation"] = {
            "trace_id": item.get("trace_id"),
            "task_id": item.get("task_id"),
            "agent_run_id": item.get("agent_run_id"),
            "tool_run_id": item.get("tool_run_id"),
            "artifact_id": item.get("artifact_id"),
            "evidence_id": item.get("evidence_id"),
        }
        # P9-3 对外契约：顶层 correlation_id = run_id（audit_event.correlation_id
        # 同锚语义，015）；trace 关联头（X-Trace-Id/X-Correlation-Id）由 HTTP
        # 层按 trace_response_headers 统一透出。
        detail["correlation_id"] = run_id
        # 015 trace 面双向对账入口：trace_id 即链锚（= run_id），全链经
        # /api/traces?id=<trace_id> 汇出。
        detail["trace_query"] = f"/api/traces?id={item.get('trace_id')}" if item.get("trace_id") else None
        return {
            "available": True,
            "source": "+".join(schemas),
            "query_id": run_id,
            **detail,
        }
    result = {
        "available": True,
        "source": "+".join(schemas) if schemas else "missing",
        "total": len(merged),
        "returned": len(merged),
        "limit": limit,
        "filters": {"caller": caller_filter},
        "items": [{k: v for k, v in item.items() if k != "input_json"} for item in merged],
        **(
            {}
            if schemas
            else {
                "message": "workflow_run 表不可读（主库/aux 均缺 017 迁移）："
                "WorkflowRun 运行面暂不可查（真实空态说明，非空数据）"
            }
        ),
    }
    if len(merged) == 0 and schemas:
        result["message"] = "暂无 WorkflowRun：rp-workflow run 端到端链未产生运行记录"
    return result


# ---------------------------------------------------------------------------
# P8-3 workflow 写面（run/pause/resume/retry，经 rp-workflow 子进程）：
# 形状按 schemas/workflow/run-request-v1.schema.json 语义手工核对（stdlib-only
# 无 jsonschema 运行时）；run/resume/retry 异步承载（Popen 不等待，run_id
# 预生成钉定，状态经 GET /api/workflow-runs 轮询），pause 同步（请求位写入
# 即返回）。
# ---------------------------------------------------------------------------

WORKFLOW_WRITE_ACTIONS = ("pause", "resume", "retry")

# run id 形状（run-request-v1 同口径；domain::RunId 兼容 wfr- 前缀连字符词形，
# CLI 钉定 id 如 wfr-p83-agent 均合法）。
_RUN_ID_RE = re.compile(r"^wfr-[A-Za-z0-9._-]+$")


def _workflow_db_guard() -> str:
    """写面目标库守卫（镜像 rp-workflow CLI production_db_refused）：缺配置
    或指向 platform*.db 一律拒绝。"""
    if not WORKFLOW_DB_PATH:
        raise ApiError(503, "workflow_db_not_configured",
                       "写面不可用：未配置 RP_WORKFLOW_DB（workflow 开发库路径）")
    name = os.path.basename(WORKFLOW_DB_PATH)
    if name.startswith("platform"):
        raise ApiError(403, "production_db_refused",
                       "写面拒绝：RP_WORKFLOW_DB 指向 platform*.db（红线 ROADMAP §13）")
    return WORKFLOW_DB_PATH


def _generate_run_id() -> str:
    """run id 预生成（wfr- + 128bit 十六进制，domain::RunId 形状兼容）。"""
    import uuid
    return "wfr-" + uuid.uuid4().hex


def _spawn_workflow(args: list[str], log_name: str, bin_path: str | None = None) -> dict:
    """异步承载子进程（stdout/stderr 落日志文件，不等待）。缺省 rp-workflow；
    REST 子任务派发传 AGENT_BIN——MA-4 修正（MA-3 移交缺陷）：subtask_dispatch
    原实现误用 WORKFLOW_BIN，agent_id 被当 workflow_id 解析恒失败（spawn 日志
    「workflow definition <agent_id> not found」），MA-3 selftest 只钉 HTTP
    200/403 词形未测运行完成故未暴露；本修正对齐 subtask_dispatch 既有文档
    契约原文「spawn `rp-agent run <agent_id> ...` 子进程」，委派纪律不变
    （子进程承载 + 日志落盘 + 本进程零直连 SQL 写）。"""
    binary = bin_path or WORKFLOW_BIN
    os.makedirs(WORKFLOW_LOG_DIR, exist_ok=True)
    log_path = os.path.join(WORKFLOW_LOG_DIR, log_name)
    try:
        with open(log_path, "ab", buffering=0) as log_fh:
            proc = subprocess.Popen(
                [binary, *args],
                stdout=log_fh,
                stderr=log_fh,
                cwd=REPO_ROOT,
                start_new_session=True,
            )
    except OSError as exc:
        if bin_path:
            raise ApiError(502, "subtask_spawn_failed",
                           f"rp-agent 启动失败（构建产物在位? {binary}）：{exc}") from exc
        raise ApiError(502, "workflow_cmd_spawn_failed",
                       f"rp-workflow 启动失败（构建产物在位? {WORKFLOW_BIN}）：{exc}") from exc
    return {"pid": proc.pid, "log": log_path}


def _run_workflow_sync(args: list[str], timeout: int = WORKFLOW_SYNC_TIMEOUT_S) -> dict:
    """同步承载 rp-workflow 子进程（pause/put 用；JSON stdout 解析失败带原文）。
    同步超时口径 = WORKFLOW_SYNC_TIMEOUT_S（60s，超限 504 workflow_cmd_timeout）。"""
    try:
        proc = subprocess.run(
            [WORKFLOW_BIN, *args],
            capture_output=True, text=True, timeout=timeout,
            cwd=REPO_ROOT,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "workflow_cmd_timeout",
                       f"rp-workflow 超时（{timeout}s）：{exc}") from exc
    except OSError as exc:
        raise ApiError(502, "workflow_cmd_spawn_failed", f"rp-workflow 启动失败：{exc}") from exc
    payload: dict = {}
    if proc.stdout.strip():
        try:
            payload = json.loads(proc.stdout.strip().splitlines()[-1])
        except json.JSONDecodeError:
            payload = {"stdout": proc.stdout[-800:]}
    if proc.returncode != 0:
        stderr_tail = (proc.stderr or "")[-800:]
        return {"ok": False, "returncode": proc.returncode, "stderr_tail": stderr_tail, **payload}
    return {"ok": True, "returncode": proc.returncode, **payload}


def workflow_put(body: dict) -> dict:
    """P8-4 画布保存（POST /api/workflows）：definition-v1 JSON 落临时文件，
    rp-workflow put 同步子进程四道门后追加一版定义（版本由存储侧分配 =
    现有最大版本 + 1），本进程零直连 SQL 写（与 run/pause/resume/retry 同
    一纪律）。CLI exit 0 = PUT；exit 1 = 静态校验拒绝（422 带 REJECTED 汇
    总）；exit 2 = 装载失败（400，Schema/JSON 违规）。临时文件即落即删。"""
    definition = body.get("definition")
    if not isinstance(definition, dict):
        raise ApiError(400, "definition_required",
                       "put 需要 definition（workflow/definition-v1 形状 JSON object）")
    # 最小形状核对（调用方第一道护栏；全量装载门 + 静态校验由 rp-workflow put 承担）
    if definition.get("schema") != "workflow/definition-v1":
        raise ApiError(400, "bad_definition_schema",
                       "definition.schema 必须为 \"workflow/definition-v1\"")
    workflow_id = (definition.get("workflow_id") or "").strip()
    if not workflow_id or len(workflow_id) > 128:
        raise ApiError(400, "bad_workflow_id", "definition.workflow_id 非空且不超过 128 字符")
    graph = definition.get("graph")
    if not isinstance(graph, dict) or not isinstance(graph.get("nodes"), list) \
            or not isinstance(graph.get("edges"), list):
        raise ApiError(400, "bad_graph", "definition.graph.nodes/edges 必须是数组（definition-v1）")
    db = _workflow_db_guard()
    os.makedirs(WORKFLOW_LOG_DIR, exist_ok=True)
    fd, tmp_path = tempfile.mkstemp(prefix="wf-def-", suffix=".json", dir=WORKFLOW_LOG_DIR)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            json.dump(definition, fh, ensure_ascii=False)
        out = _run_workflow_sync(["put", tmp_path, "--db", db])
    finally:
        try:
            os.unlink(tmp_path)
        except OSError:
            pass
    if out.get("ok"):
        return {"result": "put", "workflow_id": out.get("workflow_id"),
                "version": out.get("version"), "nodes": out.get("nodes"),
                "edges": out.get("edges"),
                "status_query": f"/api/workflows?id={out.get('workflow_id')}"}
    code = out.get("returncode")
    if code == 1:
        raise ApiError(422, "definition_rejected",
                       f"definition 静态校验拒绝（REJECTED）：{out.get('stderr_tail') or out}")
    raise ApiError(400, "definition_unparsable",
                   f"definition 装载失败（JSON/Schema 违规）：{out.get('stderr_tail') or out}")


def workflow_write(action: str, run_id: str | None, body: dict,
                   caller: str | None = None) -> dict:
    """workflow 写面统一入口（run/pause/resume/retry）：形状校验 → CLI 子进程。
    本进程零直连 SQL 写；非零退出 → 502 带错误 JSON（CLI stderr 尾部透传）。
    MA-3（D4③）：caller 恒取鉴权面（多 key 命中的 caller_id；legacy default
    = None → workflow_run.caller_id 落 NULL 零回归），body 传入的 caller 键
    拒绝——身份不信任 body。"""
    if not os.path.isfile(WORKFLOW_BIN):
        raise ApiError(502, "workflow_bin_missing",
                       f"rp-workflow 可执行缺失：{WORKFLOW_BIN}（先 cargo build --offline -p workflow-engine --bin rp-workflow）")
    db = _workflow_db_guard()
    common = ["--db", db]

    if action == "run":
        workflow_id = (body.get("workflow_id") or "").strip()
        if not workflow_id or len(workflow_id) > 128:
            raise ApiError(400, "workflow_id_required", "run 需要 workflow_id（非空 <=128）")
        inp = body.get("input")
        if inp is None:
            inp = {}
        if not isinstance(inp, dict):
            raise ApiError(400, "bad_input", "input 必须是 JSON object（run-request-v1）")
        # MA-3（D4③）：caller 键不信任 body（身份恒取鉴权面）。
        if "caller_id" in body:
            raise ApiError(400, "caller_in_body_rejected",
                           "caller_id 不接受 body 传入（身份恒取鉴权面；多 key 命中自动署名）")
        args = ["run", workflow_id, "--input", json.dumps(inp, ensure_ascii=False)]
        version = body.get("version")
        if version is not None:
            if not isinstance(version, int) or version < 1:
                raise ApiError(400, "bad_version", "version 必须是 >= 1 的整数")
            args += ["--version", str(version)]
        run_id = (body.get("run_id") or "").strip() or _generate_run_id()
        if not _RUN_ID_RE.match(run_id):
            raise ApiError(400, "bad_run_id", "run_id 形状须为 wfr-<alnum>（run-request-v1）")
        if caller:
            args += ["--caller-id", caller]
        args += ["--run-id", run_id, *common]
        spawned = _spawn_workflow(args, f"run-{run_id}.log")
        return {"result": "accepted", "action": "run", "run_id": run_id,
                "correlation_id": run_id, **spawned,
                "status_query": f"/api/workflow-runs?id={run_id}"}

    if not run_id or not run_id.startswith("wfr-"):
        raise ApiError(400, "run_id_required", f"{action} 需要 run_id（wfr- 形状）")

    if action == "pause":
        out = _run_workflow_sync(["pause", run_id, *common])
        if not out.get("ok"):
            raise ApiError(502, "workflow_cmd_failed",
                           f"rp-workflow pause 失败：{out.get('stderr_tail') or out}")
        return {"result": "pause-requested", "action": "pause", "run_id": run_id,
                "correlation_id": run_id, **out}

    if action == "resume":
        args = ["resume", run_id]
        inject = body.get("inject")
        if inject is not None:
            if not isinstance(inject, dict):
                raise ApiError(400, "bad_inject",
                               "inject 必须是 JSON object（原样经 resume --input 并入恢复态；"
                               "批准参数按 human 节点 params.key 包键，缺省 approval）")
            args += ["--input", json.dumps(inject, ensure_ascii=False)]
        args += common
        spawned = _spawn_workflow(args, f"resume-{run_id}.log")
        return {"result": "accepted", "action": "resume", "run_id": run_id,
                "correlation_id": run_id, **spawned,
                "status_query": f"/api/workflow-runs?id={run_id}"}

    if action == "retry":
        node_id = (body.get("node_id") or "").strip()
        if not node_id or len(node_id) > 64:
            raise ApiError(400, "node_id_required", "retry 需要 node_id（非空 <=64）")
        args = ["retry", run_id, "--node", node_id]
        new_run_id = (body.get("new_run_id") or "").strip() or _generate_run_id()
        if not _RUN_ID_RE.match(new_run_id):
            raise ApiError(400, "bad_new_run_id", "new_run_id 形状须为 wfr-<alnum>（run-request-v1）")
        args += ["--run-id", new_run_id, *common]
        spawned = _spawn_workflow(args, f"retry-{new_run_id}.log")
        return {"result": "accepted", "action": "retry", "run_id": run_id,
                "new_run_id": new_run_id, "correlation_id": new_run_id, **spawned,
                "status_query": f"/api/workflow-runs?id={new_run_id}"}

    raise ApiError(404, "no_route", f"未知 workflow 写动作：{action}")


# MA-3（D4②）REST 派发面：POST /api/subtasks —— 外部 AI 经 REST 派发子任务
# 契约（计划 :54「caller 由 MCP 会话鉴权映射」同构：REST 面鉴权映射 = require_auth
# 多 key 三态）。caller 未署名（legacy default / 鉴权关闭）→ 403 fail-closed
# （派发必须署名，硬验收需要 caller 归属可测）；多 key 命中 → spawn
# `rp-agent run <agent_id> --goal <goal> --caller-id <caller> --db
# <RP_WORKFLOW_DB>` 子进程（_spawn_workflow 先例同型；本进程零直连 SQL 写
# 红线维持；RP_WORKFLOW_DB 开发副本守卫复用 _workflow_db_guard，生产
# platform*.db 零触碰）。既有 POST /api/agents 与 /api/agent-runs 405 钉值
# 零改动（selftest_phase7_agents.sh:236-237）——REST 派发走新路径。
def subtask_dispatch(body: dict, caller: str | None) -> dict:
    """REST 子任务派发（署名面 fail-closed + rp-agent 子进程异步承载）。"""
    if not caller or caller == "default":
        raise ApiError(403, "caller_required",
                       "派发必须署名：多 key 命中的 caller 才可派发子任务"
                       "（legacy 单令牌/鉴权关闭 = 未署名，fail-closed）")
    if not os.path.isfile(AGENT_BIN):
        raise ApiError(502, "agent_bin_missing",
                       f"rp-agent 可执行缺失：{AGENT_BIN}（先 cargo build --offline -p agent-engine --bin rp-agent）")
    agent_id = (body.get("agent_id") or "").strip()
    if not agent_id or len(agent_id) > 128:
        raise ApiError(400, "agent_id_required", "subtask 需要 agent_id（非空 <=128）")
    goal = body.get("goal")
    if not isinstance(goal, str) or not goal.strip():
        raise ApiError(400, "goal_required", "subtask 需要 goal（非空文本）")
    db = _workflow_db_guard()
    args = ["run", agent_id, "--goal", goal, "--caller-id", caller, "--db", db]
    task_id = (body.get("task_id") or "").strip()
    if task_id:
        if len(task_id) > 128:
            raise ApiError(400, "bad_task_id", "task_id 非空 <=128")
        args += ["--task-id", task_id]
    workspace = (body.get("workspace_id") or "").strip()
    if workspace:
        args += ["--workspace", workspace]
    max_tool_calls = body.get("max_tool_calls")
    if max_tool_calls is not None:
        if not isinstance(max_tool_calls, int) or max_tool_calls < 1:
            raise ApiError(400, "bad_max_tool_calls", "max_tool_calls 必须是 >= 1 的整数")
        args += ["--max-tool-calls", str(max_tool_calls)]
    # 子任务幂等钉定：agent run id 由 rp-agent 受理面生成（wfr- 同款预生成
    # 是 workflow run 面语义；agent run 回执经 /api/agent-runs caller_id 对账）。
    # MA-4 修正：spawn 二进制 WORKFLOW_BIN→AGENT_BIN（MA-3 移交缺陷，见
    # _spawn_workflow docstring；MA-4-TASK 判据 2 硬验收 POST /api/subtasks
    # 真进程运行完成依赖本修正）。
    spawned = _spawn_workflow(args, f"subtask-{_generate_run_id()}.log", bin_path=AGENT_BIN)
    return {"result": "accepted", "action": "subtask", "caller": caller,
            "agent_id": agent_id, **spawned,
            "status_query": "/api/agent-runs"}


# ---------------------------------------------------------------------------
# RIP3 文档面（P1-2）：rp-doc 子进程通道（PG 情报核，ADR-0001）
# ---------------------------------------------------------------------------

def _rp_doc_json(extra_args: list, timeout_s: int = DOC_SUBPROCESS_TIMEOUT_S) -> dict:
    """跑 rp-doc 子进程并解析 JSON stdout。非零退出 → 502（stdout 的
    error JSON 原样透出 code/message；rp-doc 的错误帧走 stdout）。"""
    import subprocess

    try:
        proc = subprocess.run(
            [DOC_BIN, *extra_args],
            capture_output=True, text=True, timeout=timeout_s, cwd=REPO_ROOT,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "doc_cmd_timeout", f"rp-doc 超时（{timeout_s}s）：{exc}") from exc
    except OSError as exc:
        raise ApiError(502, "doc_cmd_spawn_failed", f"rp-doc 启动失败：{exc}") from exc
    if proc.returncode != 0:
        try:
            err = json.loads(proc.stdout) if proc.stdout.strip() else {}
        except json.JSONDecodeError:
            err = {}
        inner = err.get("error") or {}
        raise ApiError(502, inner.get("code", "doc_cmd_failed"),
                       inner.get("message", f"rp-doc 退出码 {proc.returncode}"))
    try:
        return json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        raise ApiError(502, "doc_cmd_bad_output", f"rp-doc 输出非 JSON：{exc}")


# ---------------------------------------------------------------------------
# RIP3 验证编排面（P5-2）：rp-verify 子进程通道（SQLite 020 运营面，rp-doc 惯例）
# ---------------------------------------------------------------------------

def _rp_verify_json(extra_args: list, timeout_s: int = 60) -> dict:
    """跑 rp-verify 子进程并解析 JSON stdout。非零退出 → 502（stdout 的
    error JSON 原样透出 code/message；守卫拒绝也走该通道，不静默）。"""
    import subprocess

    env = os.environ.copy()
    env["RP_DB_PATH"] = DB_PATH
    env["RP_REPO_ROOT"] = REPO_ROOT
    try:
        proc = subprocess.run(
            [VERIFY_BIN, *extra_args],
            capture_output=True, text=True, timeout=timeout_s, cwd=REPO_ROOT, env=env,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "verify_cmd_timeout", f"rp-verify 超时（{timeout_s}s）：{exc}") from exc
    except OSError as exc:
        raise ApiError(502, "verify_cmd_spawn_failed",
                       f"rp-verify 启动失败（RP_VERIFY_BIN={VERIFY_BIN}）：{exc}") from exc
    try:
        payload = json.loads(proc.stdout) if proc.stdout.strip() else {}
    except json.JSONDecodeError as exc:
        raise ApiError(502, "verify_cmd_bad_output", f"rp-verify 输出非 JSON：{exc}") from exc
    if proc.returncode != 0:
        inner = payload.get("error") or {}
        raise ApiError(502, inner.get("code", "verify_cmd_failed"),
                       inner.get("message", f"rp-verify 退出码 {proc.returncode}"))
    return payload


# ---------------------------------------------------------------------------
# P6 ToolRun UI execution face: T0 + network:none only
# ---------------------------------------------------------------------------

def _tool_manifest_for_ui(tool_id: str) -> dict:
    """Load a repository-owned manifest from the fixed native tools directory.

    UI execution is intentionally narrower than MCP: only T0 tools with no
    network and no secrets are eligible. Network-capable / higher-tier tools
    remain available through their separately governed workflows, not this
    generic browser button.
    """
    if not re.fullmatch(r"[a-z0-9][a-z0-9._:-]{0,127}", tool_id):
        raise ApiError(400, "bad_tool_id", "tool_id must be a stable identifier")
    manifest_path = (Path(REPO_ROOT) / "manifests" / "tools" / f"{tool_id}.json").resolve()
    manifest_root = (Path(REPO_ROOT) / "manifests" / "tools").resolve()
    if manifest_root not in manifest_path.parents or not manifest_path.is_file():
        raise ApiError(404, "tool_manifest_not_found",
                       f"没有找到受支持的本地 Tool Manifest：{tool_id}")
    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        raise ApiError(503, "tool_manifest_unreadable", f"Tool Manifest 无法读取：{exc}") from exc
    if manifest.get("id") != tool_id:
        raise ApiError(503, "tool_manifest_identity_mismatch", "Manifest id 与请求 tool_id 不一致")
    runtime = manifest.get("runtime") or {}
    network = manifest.get("network") or {}
    if (
        manifest.get("kind") != "tool"
        or manifest.get("permission_level") != "T0"
        or network.get("mode") != "none"
        or manifest.get("secrets") not in ([], None)
        or runtime.get("type") != "python_worker"
    ):
        raise ApiError(
            403,
            "tool_ui_execution_policy_denied",
            "浏览器试运行目前只允许 repo-owned T0、network:none、无 secrets 的 python_worker 工具",
        )
    return manifest


def _rp_tool_run_json(tool_id: str, tool_input: dict, workspace_id: str,
                      task_id: str | None, timeout_s: int,
                      caller_token: str | None = None) -> dict:
    """Delegate to rp-tool → rp-mcp; never implement a second dispatch path."""
    import subprocess

    if not TOOL_RUN_DB_PATH or TOOL_RUN_DB_PATH.lower() == "none":
        raise ApiError(503, "tool_run_store_unconfigured",
                       "未配置独立 ToolRun 数据库（设置 RP_TOOL_RUN_DB 或 RP_AUX_DB）")
    run_db = Path(TOOL_RUN_DB_PATH).resolve()
    if not run_db.is_file():
        raise ApiError(503, "tool_run_store_missing", f"ToolRun 数据库不存在：{run_db}")
    main_db = Path(DB_PATH).resolve()
    try:
        same_database_file = os.path.samefile(run_db, main_db)
    except OSError:
        same_database_file = False
    if run_db == main_db or same_database_file:
        raise ApiError(
            403,
            "tool_run_store_not_isolated",
            "ToolRun 写库必须与主目录数据库分离；拒绝向 RP_DB_PATH 写入运行记录",
        )
    tool_bin = Path(TOOL_BIN)
    if not tool_bin.is_absolute():
        tool_bin = (Path(REPO_ROOT) / tool_bin).resolve()
    mcp_bin = Path(TOOL_MCP_BIN)
    if not mcp_bin.is_absolute():
        mcp_bin = (Path(REPO_ROOT) / mcp_bin).resolve()
    if not tool_bin.is_file() or not os.access(tool_bin, os.X_OK):
        raise ApiError(503, "tool_binary_unavailable", f"rp-tool 不可执行：{tool_bin}")
    if not mcp_bin.is_file() or not os.access(mcp_bin, os.X_OK):
        raise ApiError(503, "mcp_binary_unavailable", f"rp-mcp 不可执行：{mcp_bin}")

    manifest_dirs = [
        str((Path(REPO_ROOT) / item.strip()).resolve())
        for item in TOOL_MANIFEST_DIRS.split(",") if item.strip()
    ]
    env = os.environ.copy()
    env.update({
        "RP_DB_PATH": DB_PATH,
        "RP_RUN_DB": str(run_db),
        "RP_MCP_BIN": str(mcp_bin),
        "RP_MANIFEST_DIRS": ",".join(manifest_dirs),
        "RP_MIGRATIONS_DIR": str(Path(REPO_ROOT) / "migrations"),
    })
    if caller_token:
        # Forward only the already-validated bearer key to the rp-tool process
        # environment; it is never logged or added to request JSON/audit output.
        env["RP_TOOL_CALLER_TOKEN"] = caller_token
    args = [
        str(tool_bin), "run", "--db", str(run_db), "--db-main", DB_PATH,
        "--tool", tool_id, "--input", json.dumps(tool_input, ensure_ascii=False, separators=(",", ":")),
        "--workspace", workspace_id, "--manifest-dirs", ",".join(manifest_dirs),
        "--migrations-dir", str(Path(REPO_ROOT) / "migrations"),
    ]
    if task_id:
        args.extend(["--task", task_id])
    try:
        proc = subprocess.run(
            args, capture_output=True, text=True, timeout=timeout_s,
            cwd=REPO_ROOT, env=env,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "tool_run_cli_timeout",
                       f"rp-tool 执行超时（{timeout_s}s）") from exc
    except OSError as exc:
        raise ApiError(502, "tool_run_cli_spawn_failed", f"rp-tool 启动失败：{exc}") from exc

    raw = (proc.stdout or "").strip()
    try:
        payload = json.loads(raw) if raw else {}
    except json.JSONDecodeError as exc:
        detail = (proc.stderr or raw or "rp-tool returned non-JSON output").strip()[-1200:]
        raise ApiError(502, "tool_run_bad_output", detail) from exc
    if proc.returncode != 0 or payload.get("ok") is not True:
        error = payload.get("error") or {}
        message = error.get("message") or (proc.stderr or "ToolRun was rejected").strip()[-1200:]
        category = str(error.get("category") or error.get("code") or "").upper()
        status = 403 if category in {"POLICY", "AUTHORIZATION"} else 422
        raise ApiError(status, "tool_run_rejected", message)
    if not re.fullmatch(r"rn-[A-Za-z0-9._:-]+", str(payload.get("run_id") or "")):
        raise ApiError(502, "tool_run_bad_result", "rp-tool 未返回有效 ToolRun id")
    return payload


def _tool_run_store() -> Path:
    """Resolve the isolated ToolRun store, refusing the main catalog database.

    Shared by create/status/cancel so all three faces agree on one store and one
    isolation rule; a status read that silently fell back to RP_DB_PATH would
    report runs the create path is forbidden to write.
    """
    if not TOOL_RUN_DB_PATH or TOOL_RUN_DB_PATH.lower() == "none":
        raise ApiError(503, "tool_run_store_unconfigured",
                       "未配置独立 ToolRun 数据库（设置 RP_TOOL_RUN_DB 或 RP_AUX_DB）")
    run_db = Path(TOOL_RUN_DB_PATH).resolve()
    if not run_db.is_file():
        raise ApiError(503, "tool_run_store_missing", f"ToolRun 数据库不存在：{run_db}")
    main_db = Path(DB_PATH).resolve()
    try:
        same_database_file = os.path.samefile(run_db, main_db)
    except OSError:
        same_database_file = False
    if run_db == main_db or same_database_file:
        raise ApiError(
            403,
            "tool_run_store_not_isolated",
            "ToolRun 写库必须与主目录数据库分离；拒绝向 RP_DB_PATH 写入运行记录",
        )
    return run_db


def _tool_run_cli(command: str, run_id: str) -> dict:
    """Delegate status/cancel to `rp-tool status|cancel` — never re-implement it.

    `rp-tool` forwards to rp-mcp (`rip.get_run_status` / `rip.cancel_run`), the
    same channel an external MCP client uses, so the API cannot drift from the
    governed path. A cancel that returned 200 while an unfixed second code path
    handled the transition is exactly the failure this delegation prevents.
    """
    import subprocess

    if not re.fullmatch(r"rn-[A-Za-z0-9._:-]+", run_id):
        raise ApiError(400, "bad_run_id", "run_id 格式无效")
    run_db = _tool_run_store()
    tool_bin = Path(TOOL_BIN)
    if not tool_bin.is_absolute():
        tool_bin = (Path(REPO_ROOT) / tool_bin).resolve()
    mcp_bin = Path(TOOL_MCP_BIN)
    if not mcp_bin.is_absolute():
        mcp_bin = (Path(REPO_ROOT) / mcp_bin).resolve()
    if not tool_bin.is_file() or not os.access(tool_bin, os.X_OK):
        raise ApiError(503, "tool_binary_unavailable", f"rp-tool 不可执行：{tool_bin}")
    if not mcp_bin.is_file() or not os.access(mcp_bin, os.X_OK):
        raise ApiError(503, "mcp_binary_unavailable", f"rp-mcp 不可执行：{mcp_bin}")

    manifest_dirs = [
        str((Path(REPO_ROOT) / item.strip()).resolve())
        for item in TOOL_MANIFEST_DIRS.split(",") if item.strip()
    ]
    env = os.environ.copy()
    env.update({
        "RP_DB_PATH": DB_PATH,
        "RP_RUN_DB": str(run_db),
        "RP_MCP_BIN": str(mcp_bin),
        "RP_MANIFEST_DIRS": ",".join(manifest_dirs),
        "RP_MIGRATIONS_DIR": str(Path(REPO_ROOT) / "migrations"),
    })
    args = [
        str(tool_bin), command, "--db", str(run_db), "--db-main", DB_PATH,
        "--run", run_id,
        "--manifest-dirs", ",".join(manifest_dirs),
        "--migrations-dir", str(Path(REPO_ROOT) / "migrations"),
    ]
    try:
        proc = subprocess.run(
            args, capture_output=True, text=True,
            timeout=TOOL_RUN_STATUS_TIMEOUT_S, cwd=REPO_ROOT, env=env,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "tool_run_cli_timeout",
                       f"rp-tool {command} 超时（{TOOL_RUN_STATUS_TIMEOUT_S}s）") from exc
    except OSError as exc:
        raise ApiError(502, "tool_run_cli_spawn_failed", f"rp-tool 启动失败：{exc}") from exc

    raw = (proc.stdout or "").strip()
    try:
        payload = json.loads(raw) if raw else {}
    except json.JSONDecodeError as exc:
        detail = (proc.stderr or raw or "rp-tool returned non-JSON output").strip()[-1200:]
        raise ApiError(502, "tool_run_bad_output", detail) from exc
    if proc.returncode != 0 or payload.get("ok") is False:
        error = payload.get("error") or {}
        message = error.get("message") or (proc.stderr or "ToolRun command was rejected").strip()[-1200:]
        # A run id the store has never seen is a client error, not a server fault.
        not_found = "not found" in message.lower() or "unknown run" in message.lower()
        raise ApiError(
            404 if not_found else 422,
            "tool_run_not_found" if not_found else "tool_run_command_rejected",
            message,
        )
    # The two faces answer with different envelopes: `cancel` returns
    # {"ok": true, ...} while `status` returns the bare run record, which has no
    # `ok` key at all. Requiring ok is True here rejected every successful status
    # read — the exact bug a mocked test cannot catch because the mock chose the
    # envelope. Success is therefore "child exited 0 and did not say ok=false".
    return payload


def tool_run_status(run_id: str) -> dict:
    """GET /api/tool-runs/<run_id>：状态与终态引用（Artifact/Evidence）。"""
    payload = _tool_run_cli("status", run_id)
    payload["execution_policy"] = {
        "permission_level": "T0",
        "network": "none",
        "secrets": "none",
        "dispatch": "rp-tool → rp-mcp → Tool Engine",
    }
    return payload


def tool_run_cancel(run_id: str) -> dict:
    """POST /api/tool-runs/<run_id>/cancel：协作式取消请求（D-TC-04）。

    Only RUNNING and WAITING_FOR_RUNNER accept a request; the engine answers
    `accepted: false` for any other state rather than pretending it cancelled.
    """
    payload = _tool_run_cli("cancel", run_id)
    payload["execution_policy"] = {
        "permission_level": "T0",
        "network": "none",
        "secrets": "none",
        "dispatch": "rp-tool → rp-mcp → Tool Engine",
    }
    return payload


def tool_run_create(body: dict, requested_by: str | None = None,
                     caller_token: str | None = None) -> dict:
    """Create a ToolRun only after catalog, manifest and execution-policy checks."""
    allowed = {"tool_id", "input", "workspace_id", "task_id"}
    unexpected = sorted(set(body) - allowed)
    if unexpected:
        raise ApiError(400, "bad_tool_run_fields", f"unsupported ToolRun fields: {unexpected}")
    tool_id = body.get("tool_id")
    if not isinstance(tool_id, str) or not tool_id.strip():
        raise ApiError(400, "bad_tool_id", "tool_id is required")
    tool_id = tool_id.strip()
    if not re.fullmatch(r"[a-z0-9][a-z0-9._:-]{0,127}", tool_id):
        raise ApiError(400, "bad_tool_id", "tool_id must be a stable identifier")
    tool_input = body.get("input")
    if not isinstance(tool_input, dict):
        raise ApiError(400, "bad_tool_input", "input must be a JSON object")
    if len(json.dumps(tool_input, ensure_ascii=False).encode("utf-8")) > 65_536:
        raise ApiError(413, "tool_input_too_large", "ToolRun input exceeds 64 KiB")
    workspace_id = body.get("workspace_id", "default")
    if not isinstance(workspace_id, str):
        raise ApiError(400, "bad_workspace_id", "workspace_id must be a string")
    workspace_id = workspace_id.strip()
    if not re.fullmatch(r"[A-Za-z0-9._:-]{1,64}", workspace_id):
        raise ApiError(400, "bad_workspace_id", "workspace_id must be a stable identifier")
    task_id = body.get("task_id")
    if task_id is not None and (
        not isinstance(task_id, str)
        or not re.fullmatch(r"[A-Za-z0-9._:-]{1,128}", task_id)
    ):
        raise ApiError(400, "bad_task_id", "task_id must be a stable identifier")

    manifest = _tool_manifest_for_ui(tool_id)
    runtime = manifest.get("runtime")
    if isinstance(runtime, dict) and runtime.get("dispatch_scope") == "orchestrator_only":
        raise ApiError(
            403,
            "tool_orchestrator_only",
            "该工具只能由其所属编排器调用，不能从通用 ToolRun 入口运行",
        )
    # Read current registry state through the same API read model; no DB writes
    # occur in rp-server. Tool Engine revalidates manifest/version at dispatch.
    conn = connect_ro()
    try:
        detail = handle_tools(conn, {"tool_id": [tool_id]})
    finally:
        conn.close()
    tool = detail.get("tool") or {}
    if tool.get("governance") != "ACTIVE" or tool.get("lifecycle") not in {"VALIDATED", "ENABLED"}:
        raise ApiError(403, "tool_not_approved_for_ui_run",
                       "工具必须处于 ACTIVE 且 VALIDATED/ENABLED 状态")
    if tool.get("permission_level") != "T0":
        raise ApiError(403, "tool_permission_tier_denied", "浏览器试运行仅允许 T0 工具")
    timeout_s = manifest.get("resources", {}).get("timeout_seconds", 30)
    if not isinstance(timeout_s, int) or isinstance(timeout_s, bool) or timeout_s < 1:
        timeout_s = 30
    timeout_s = min(timeout_s, TOOL_RUN_TIMEOUT_MAX_S) + 15
    result = _rp_tool_run_json(
        tool_id, tool_input, workspace_id, task_id, timeout_s, caller_token
    )
    result["requested_by"] = requested_by
    result["execution_policy"] = {
        "permission_level": "T0",
        "network": "none",
        "secrets": "none",
        "dispatch": "rp-tool → rp-mcp → Tool Engine",
    }
    return result


def _domain_limit(params: dict, default: int = 50) -> int:
    raw = (params.get("limit") or [str(default)])[0]
    try:
        return max(1, min(int(raw), 100))
    except ValueError:
        raise ApiError(400, "bad_limit", f"limit 非法：{raw!r}")


def handle_projects(_conn, params) -> dict:  # noqa: ARG001
    workspace = (params.get("workspace_id") or ["default"])[0]
    args = ["project-list", "--workspace", workspace, "--limit", str(_domain_limit(params))]
    for key, flag in (("status", "--status"), ("q", "--q")):
        value = (params.get(key) or [""])[0].strip()
        if value:
            args.extend([flag, value])
    payload = _rp_verify_json(args)
    return {"items": payload.get("items") or [], "total": len(payload.get("items") or []),
            "workspace_id": workspace, "available": True, "source": "verification-engine"}


def handle_project_detail(project_id: str, workspace: str = "default") -> dict:
    if not project_id.startswith("prj-") or "/" in project_id:
        raise ApiError(400, "bad_project_id", f"非法 project_id：{project_id!r}")
    try:
        return _rp_verify_json(["project-get", "--project", project_id, "--workspace", workspace])
    except ApiError as exc:
        if exc.code == "not_found":
            raise ApiError(404, "not_found", f"Project 不存在于工作区 {workspace}: {project_id}") from exc
        raise


def handle_research_assets(_conn, params) -> dict:  # noqa: ARG001
    workspace = (params.get("workspace_id") or ["default"])[0]
    args = ["asset-list", "--workspace", workspace, "--limit", str(_domain_limit(params))]
    for key, flag in (("type", "--type"), ("q", "--q")):
        value = (params.get(key) or [""])[0].strip()
        if value:
            args.extend([flag, value])
    payload = _rp_verify_json(args)
    return {"items": payload.get("items") or [], "total": len(payload.get("items") or []),
            "workspace_id": workspace, "available": True, "source": "verification-engine"}


def handle_research_asset_detail(asset_id: str, workspace: str = "default") -> dict:
    if not asset_id.startswith("ast-") or "/" in asset_id:
        raise ApiError(400, "bad_asset_id", f"非法 asset_id：{asset_id!r}")
    try:
        return _rp_verify_json(["asset-get", "--asset", asset_id, "--workspace", workspace])
    except ApiError as exc:
        if exc.code == "not_found":
            raise ApiError(404, "not_found", f"Research Asset 不存在于工作区 {workspace}: {asset_id}") from exc
        raise


def research_plan_create(body: dict) -> dict:
    """Create a draft verification plan through the rp-verify CLI boundary."""
    allowed = {"title", "task_ref", "workspace_id", "target_summary", "budget"}
    unexpected = sorted(set(body) - allowed)
    if unexpected:
        raise ApiError(400, "bad_plan_fields", f"unsupported plan fields: {unexpected}")

    raw_title = body.get("title")
    if not isinstance(raw_title, str):
        raise ApiError(400, "bad_plan_title", "title must be a string")
    title = raw_title.strip()
    raw_task_ref = body.get("task_ref", "")
    raw_workspace = body.get("workspace_id", "default")
    raw_target = body.get("target_summary", "")
    if raw_task_ref is not None and not isinstance(raw_task_ref, str):
        raise ApiError(400, "bad_task_ref", "task_ref must be a string")
    if raw_workspace is not None and not isinstance(raw_workspace, str):
        raise ApiError(400, "bad_workspace_id", "workspace_id must be a string")
    if raw_target is not None and not isinstance(raw_target, str):
        raise ApiError(400, "bad_target_summary", "target_summary must be a string")
    task_ref = (raw_task_ref or "").strip()
    workspace = (raw_workspace or "default").strip()
    target = (raw_target or "").strip()
    budget = body.get("budget")

    if not title or len(title) > 200:
        raise ApiError(400, "bad_plan_title", "title is required and must be <= 200 characters")
    if task_ref and (len(task_ref) > 128 or not re.fullmatch(r"[A-Za-z0-9._:-]+", task_ref)):
        raise ApiError(400, "bad_task_ref", "task_ref must be a stable identifier")
    if not workspace or len(workspace) > 64 or not re.fullmatch(r"[A-Za-z0-9._:-]+", workspace):
        raise ApiError(400, "bad_workspace_id", "workspace_id must be a stable identifier")
    if len(target) > 512:
        raise ApiError(400, "bad_target_summary", "target_summary must be <= 512 characters")
    if budget is not None and (not isinstance(budget, dict) or len(json.dumps(budget)) > 8192):
        raise ApiError(400, "bad_plan_budget", "budget must be a JSON object <= 8 KiB")

    args = ["plan-create", "--title", title, "--workspace", workspace]
    if task_ref:
        args.extend(["--task", task_ref])
    if target:
        args.extend(["--target", target])
    if budget is not None:
        args.extend(["--budget", json.dumps(budget, ensure_ascii=False, sort_keys=True)])
    payload = _rp_verify_json(args)
    if payload.get("status") != "draft" or not str(payload.get("plan_id") or "").startswith("vp-"):
        raise ApiError(502, "plan_create_bad_result", "rp-verify did not return a valid draft plan")
    return payload


def handle_research_plans(_conn, params) -> dict:  # noqa: ARG001
    """/api/research/plans：验证计划列表（rp-verify plan-list 子进程）。"""
    limit_raw = (params.get("limit") or ["50"])[0]
    try:
        limit = max(1, min(int(limit_raw), 200))
    except ValueError:
        raise ApiError(400, "bad_limit", f"limit 非法：{limit_raw!r}")
    payload = _rp_verify_json(["plan-list", "--limit", str(limit)])
    return {"items": payload.get("items") or [], "limit": limit,
            "available": True, "source": "rp-verify"}


def handle_research_plan_detail(plan_id: str) -> dict:
    """/api/research/plans/<id>：计划详情（plan + items + events 三面聚合）。"""
    if not plan_id or "/" in plan_id or not plan_id.startswith("vp-"):
        raise ApiError(400, "bad_plan_id", f"非法 plan_id：{plan_id!r}")
    plan = _rp_verify_json(["plan-get", "--plan", plan_id])
    items = _rp_verify_json(["item-list", "--plan", plan_id])
    events = _rp_verify_json(["event-list", "--plan", plan_id])
    return {"plan": plan, "items": items.get("items") or [],
            "events": events.get("items") or [], "plan_id": plan_id}


def handle_research_item_detail(item_id: str) -> dict:
    """/api/research/items/<id>：计划项详情（五态与依据面）。"""
    if not item_id or "/" in item_id or not item_id.startswith("vi-"):
        raise ApiError(400, "bad_item_id", f"非法 item_id：{item_id!r}")
    return _rp_verify_json(["item-get", "--item", item_id])


def handle_research_evidence(_conn, params) -> dict:  # noqa: ARG001
    """/api/research/evidence：证据档列表（P5-9b，rp-verify evidence-list
    子进程；plan 与 item 域二选一，021 research_evidence 检索入口）。"""
    plan = (params.get("plan") or [""])[0].strip()
    item = (params.get("item") or [""])[0].strip()
    if bool(plan) == bool(item):
        raise ApiError(400, "bad_evidence_scope",
                       "需要且仅需要 plan 或 item 查询参数其一")
    if plan:
        if not plan.startswith("vp-"):
            raise ApiError(400, "bad_plan_id", f"非法 plan_id：{plan!r}")
        payload = _rp_verify_json(["evidence-list", "--plan", plan])
        return {"plan_id": plan, "items": payload.get("items") or [],
                "available": True, "source": "rp-verify"}
    if not item.startswith("vi-"):
        raise ApiError(400, "bad_item_id", f"非法 item_id：{item!r}")
    payload = _rp_verify_json(["evidence-list", "--item", item])
    return {"item_id": item, "items": payload.get("items") or [],
            "available": True, "source": "rp-verify"}


def _tool_evidence_detail_from_conn(conn: sqlite3.Connection, evidence_id: str) -> dict:
    """Read a Tool Engine Evidence row from main/aux without mutating either DB."""
    schemas = attached_schemas(conn)
    # ToolRun records normally live in AUX_DB; prefer that copy, then fall back
    # to main for older deployments that stored runtime rows in one database.
    for schema in ("aux", "main"):
        if schema not in schemas or not table_exists(conn, schema, "evidence"):
            continue
        columns = [
            "evidence_id", "evidence_type", "storage_ref", "content_hash",
            "captured_at", "captured_by", "task_ref", "permission_level",
            "sensitivity", "lifecycle", "governance", "source_system",
            "source_pk", "created_at", "updated_at", "trace_id", "payload_json",
        ]
        available = [
            column for column in columns
            if has_column(conn, schema, "evidence", column)
        ]
        if "evidence_id" not in available:
            continue
        row = conn.execute(
            f"SELECT {', '.join(available)} FROM {schema}.evidence WHERE evidence_id = ?",
            (evidence_id,),
        ).fetchone()
        if row is None:
            continue
        record = dict(row)
        payload_raw = record.pop("payload_json", None)
        payload = parse_json_or_none(payload_raw) if payload_raw else None
        source_pk = record.get("source_pk")
        run_id = source_pk if isinstance(source_pk, str) and source_pk.startswith("rn-") else None
        return {
            "available": True,
            "source": schema,
            "evidence": record,
            "payload": payload,
            "payload_available": payload is not None,
            "run_id": run_id,
        }
    raise ApiError(404, "evidence_not_found", f"未找到 Tool Evidence：{evidence_id}")


EVIDENCE_PAYLOAD_CAP = 4 * 1024 * 1024  # 4MiB：单个 ToolRun artifact 的读取帽
EVIDENCE_ARTIFACTS_ROOT = (os.environ.get("RP_EVIDENCE_ARTIFACTS_DIR")
                           or os.path.join(REPO_ROOT, "rip-data", "artifacts"))

# 技能正文根（插件安装目录）：body_ref 是安装时写入的绝对路径，读取时仍
# 要求落在该根内，防止被篡改的 DB 行把任意文件当技能正文吐出来。
SKILL_BODY_ROOT = (os.environ.get("RP_SKILL_BODY_ROOT")
                   or os.path.join(REPO_ROOT, "rip-data", "plugins", "installed"))


def _evidence_payload_path(storage_ref: str) -> Path:
    """Resolve a ToolRun storage_ref to a real file inside the artifacts root.

    ToolRun writers may store either a repository-relative path or the absolute
    path returned by the configured Artifact directory. Opaque artifact URIs
    have no local payload to read. Every filesystem path is still treated as
    untrusted because it comes from a database row.
    """
    if not storage_ref or not isinstance(storage_ref, str):
        raise ApiError(404, "evidence_payload_unavailable", "该 Evidence 没有 storage_ref")
    if "://" in storage_ref:
        raise ApiError(
            404,
            "evidence_payload_unavailable",
            "该 Evidence 使用不含本地文件的 Artifact URI",
        )
    parts = Path(storage_ref).parts
    if any(part in ("..", "") for part in parts):
        raise ApiError(400, "bad_storage_ref", "storage_ref 不允许路径穿越")
    root_lexical = Path(EVIDENCE_ARTIFACTS_ROOT)
    if not root_lexical.is_absolute():
        root_lexical = Path(REPO_ROOT) / root_lexical
    root_lexical = root_lexical.absolute()
    root = root_lexical.resolve()
    candidate = Path(storage_ref)
    if not candidate.is_absolute():
        candidate = Path(REPO_ROOT) / candidate
    candidate = candidate.absolute()
    try:
        relative = candidate.relative_to(root_lexical)
    except ValueError:
        raise ApiError(400, "bad_storage_ref",
                       "storage_ref 必须落在 ToolRun artifacts 根内")
    current = root_lexical
    for part in relative.parts:
        current = current / part
        if current.is_symlink():
            raise ApiError(400, "bad_storage_ref", "storage_ref 不允许符号链接")
    candidate = candidate.resolve()
    if not candidate.is_relative_to(root):
        raise ApiError(400, "bad_storage_ref",
                       "storage_ref 必须落在 ToolRun artifacts 根内")
    if not candidate.is_file():
        raise ApiError(404, "evidence_payload_missing",
                       f"storage_ref 指向的文件不存在：{storage_ref}")
    return candidate


def get_evidence_payload(evidence_id: str) -> dict:
    """GET /api/research/evidence/<ev-id>/payload：按需回读 Evidence 正文。

    The Evidence row alone carries a hash and a storage_ref; without this face a
    reviewer can see that an artifact exists but cannot read it, which is the
    difference between "the run produced evidence" and "the evidence is
    inspectable". The response is returned only after the bytes hash to the
    recorded `content_hash` — a mismatched artifact is reported as an integrity
    failure rather than served.
    """
    if not re.fullmatch(r"ev-[A-Za-z0-9._:-]+", evidence_id):
        raise ApiError(400, "bad_evidence_id",
                       "payload 回读仅支持 ToolRun Evidence（ev-* 前缀）")
    conn = connect_ro()
    try:
        detail = _tool_evidence_detail_from_conn(conn, evidence_id)
    finally:
        conn.close()
    record = detail.get("evidence") or {}
    storage_ref = record.get("storage_ref")
    expected_sha = record.get("content_hash")
    path = _evidence_payload_path(storage_ref)
    size = path.stat().st_size
    if size > EVIDENCE_PAYLOAD_CAP:
        raise ApiError(413, "evidence_payload_too_large",
                       f"Evidence 正文超单响应帽 {EVIDENCE_PAYLOAD_CAP} 字节：{size}")
    data = path.read_bytes()
    actual_sha = hashlib.sha256(data).hexdigest()
    if expected_sha and actual_sha != expected_sha:
        raise ApiError(500, "evidence_payload_integrity_mismatch",
                       f"Evidence 正文完整性校验失败（记录 {str(expected_sha)[:12]}… "
                       f"实读 {actual_sha[:12]}…）")
    return {
        "available": True,
        "evidence_id": evidence_id,
        "run_id": detail.get("run_id"),
        "storage_ref": storage_ref,
        "content_hash": actual_sha,
        "len": len(data),
        "encoding": "base64",
        "payload": base64.b64encode(data).decode("ascii"),
    }


def handle_knowledge_graph(_conn, params) -> dict:  # noqa: ARG001
    """GET /api/graph：图谱总量与分布（rp-graph-review stats 子进程）。

    投影进生产库的 2.1 万条 ATT&CK 关系此前没有任何读面——只有 CLI 能看见
    它们，Web 工作台与 API 调用方看到的是一个空的 knowledge 区。这个路由把
    聚合口径暴露出来，且刻意只给计数：审核控制台要回答「还剩多少待审、
    来源是否已放行」，不需要把两万条关系搬进一次响应。
    """
    source = (params.get("source") or [""])[0].strip()
    if source and len(source) > 300:
        raise ApiError(400, "bad_source", "source 最长 300 字符")
    argv = ["stats"]
    if source:
        argv += ["--source", source]
    payload = _run_graph_review_cli(argv, GRAPH_READ_TIMEOUT_S, "graph_read")
    payload["available"] = True
    payload["source_system"] = "rp-graph-review"
    return payload


def _run_graph_review_cli(argv: list, timeout_s: int, failure_code: str) -> dict:
    """跑一次 rp-graph-review 并解包它的错误信封。

    读面（stats / skill-tools）共用这段：三处各写一遍子进程装配，迟早在某
    一处漏掉 `env["RP_PG_DSN"]` 或漏解 `code`，而漏掉的表现是 502 里只剩
    退出码，查不出原因。
    """
    if not BATCH_REVIEW_DSN:
        raise ApiError(503, "graph_unconfigured",
                       "缺 RP_PLATFORM_PG_DSN（图谱库连接）；dev_up.sh 会从 "
                       "rip-data/dev/rip-platform-dsn.env 注入")
    if not os.path.isfile(GRAPH_REVIEW_BIN):
        raise ApiError(503, "graph_cli_unavailable",
                       f"rp-graph-review 未构建：{GRAPH_REVIEW_BIN}")
    env = dict(os.environ)
    env["RP_PG_DSN"] = BATCH_REVIEW_DSN
    try:
        proc = subprocess.run(
            [GRAPH_REVIEW_BIN, *argv], capture_output=True, text=True,
            timeout=timeout_s, cwd=REPO_ROOT, env=env,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, f"{failure_code}_timeout",
                       f"rp-graph-review 超时：{exc}") from exc
    except OSError as exc:
        raise ApiError(502, f"{failure_code}_spawn_failed",
                       f"rp-graph-review 启动失败：{exc}") from exc
    if proc.returncode != 0:
        inner = {}
        for stream in (proc.stdout, proc.stderr):
            try:
                parsed = json.loads(stream) if stream.strip() else {}
            except json.JSONDecodeError:
                parsed = {}
            if isinstance(parsed, dict) and parsed.get("code"):
                inner = parsed
                break
        raise ApiError(502, inner.get("code", f"{failure_code}_failed"),
                       inner.get("message", f"rp-graph-review 退出码 {proc.returncode}"))
    try:
        payload = json.loads(proc.stdout) if proc.stdout.strip() else {}
    except json.JSONDecodeError as exc:
        raise ApiError(502, f"{failure_code}_bad_output",
                       f"rp-graph-review 返回非 JSON：{exc}") from exc
    if not isinstance(payload, dict):
        raise ApiError(502, f"{failure_code}_bad_output",
                       "rp-graph-review 返回的不是 JSON 对象")
    payload.pop("ok", None)
    payload.pop("command", None)
    return payload


def handle_skill_tool_graph(_conn, params) -> dict:  # noqa: ARG001
    """GET /api/skills/graph：技能 → 工具依赖视图（USES_TOOL 边）。

    这条视图此前只存在于 CLI。125 条技能与 146 条映射候选都在库里，但没有任何
    界面能回答「这条技能要用哪些工具、其中哪些还没人审过」。默认只看
    CANDIDATE：已批准的边不该占满待办列表。
    """
    skill = (params.get("skill") or [""])[0].strip()
    if skill and not SKILL_GRAPH_SKILL_RE.fullmatch(skill):
        raise ApiError(400, "bad_skill_id", f"非法 skill：{skill!r}")
    status = (params.get("status") or ["CANDIDATE"])[0].strip().upper()
    if status not in GRAPH_RELATION_STATUSES:
        raise ApiError(400, "bad_status",
                       f"status 必须是 {sorted(GRAPH_RELATION_STATUSES)} 之一")
    source = (params.get("source") or [""])[0].strip()
    if source and not GRAPH_SOURCE_RE.fullmatch(source):
        raise ApiError(400, "bad_source", f"非法 source：{source!r}")
    limit_raw = (params.get("limit") or ["200"])[0].strip()
    if limit_raw and not limit_raw.isdigit():
        raise ApiError(400, "bad_limit", f"limit 非法：{limit_raw!r}")
    limit = int(limit_raw) if limit_raw else 200
    if not 1 <= limit <= 2000:
        raise ApiError(400, "bad_limit", "limit 必须在 1..2000")
    argv = ["skill-tools", "--status", status, "--limit", str(limit)]
    if skill:
        argv += ["--skill", skill]
    if source:
        argv += ["--source", source]
    payload = _run_graph_review_cli(argv, GRAPH_READ_TIMEOUT_S, "skill_graph")
    payload["available"] = True
    payload["source_system"] = "rp-graph-review"
    return payload


def _rp_report_json(
    extra_args: list,
    failure_code: str = "report_read",
    timeout_s: int | None = None,
) -> dict:
    """跑 rp-report 子进程并解包它的错误信封（本进程零直连 PG）。

    与 `_kc_cli` / `_run_graph_review_cli` 同一形状：DSN 注入、bin 存在性、
    超时、OSError、非零退出、非 JSON 六类失败都收敛成 ApiError，避免四个
    调用点各写一遍而在某一处漏掉 `env["RP_PG_DSN"]`。
    """
    import subprocess

    if not BATCH_REVIEW_DSN:
        raise ApiError(503, "report_unconfigured",
                       "缺 RP_PLATFORM_PG_DSN（正式库连接）；dev_up.sh 会从 "
                       "rip-data/dev/rip-platform-dsn.env 注入")
    if not os.path.isfile(REPORT_BIN):
        raise ApiError(503, "report_cli_unavailable", f"rp-report 未构建：{REPORT_BIN}")
    env = dict(os.environ)
    env["RP_PG_DSN"] = BATCH_REVIEW_DSN
    env["RP_DB_PATH"] = DB_PATH
    env["RP_EVIDENCE_ARTIFACTS_DIR"] = EVIDENCE_ARTIFACTS_ROOT
    try:
        proc = subprocess.run(
            [REPORT_BIN, *extra_args], capture_output=True, text=True,
            timeout=timeout_s or REPORT_READ_TIMEOUT_S, cwd=REPO_ROOT, env=env,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, f"{failure_code}_timeout", f"rp-report 超时：{exc}") from exc
    except OSError as exc:
        raise ApiError(502, f"{failure_code}_spawn_failed", f"rp-report 启动失败：{exc}") from exc
    if proc.returncode != 0:
        message = proc.stderr.strip() or proc.stdout.strip() or (
            f"rp-report 退出码 {proc.returncode}"
        )
        inner_code = ""
        for line in (proc.stdout + "\n" + proc.stderr).splitlines():
            try:
                parsed = json.loads(line)
            except json.JSONDecodeError:
                continue
            if not isinstance(parsed, dict):
                continue
            if parsed.get("ok") is False and parsed.get("code"):
                inner_code = str(parsed.get("code") or "")
                message = str(parsed.get("message") or message)
            elif parsed.get("error"):
                error = parsed["error"]
                if isinstance(error, dict):
                    inner_code = str(error.get("code") or "")
                    message = str(error.get("message") or error)
                else:
                    message = str(error)
            break
        if inner_code == "report_not_found":
            raise ApiError(404, "report_not_found", message)
        if inner_code == "plan_not_found":
            raise ApiError(404, "plan_not_found", message)
        if inner_code == "plan_not_completed":
            raise ApiError(409, "plan_not_completed", message)
        if inner_code == "bad_plan_id":
            raise ApiError(400, "bad_plan_id", message)
        raise ApiError(422, inner_code or f"{failure_code}_failed", message)
    try:
        payload = json.loads(proc.stdout) if proc.stdout.strip() else {}
    except json.JSONDecodeError as exc:
        raise ApiError(502, f"{failure_code}_bad_output",
                       f"rp-report 返回非 JSON：{exc}") from exc
    if not isinstance(payload, dict):
        raise ApiError(502, f"{failure_code}_bad_output", "rp-report 返回的不是 JSON 对象")
    payload.pop("ok", None)
    payload.pop("command", None)
    return payload


def handle_research_reports(_conn, params) -> dict:  # noqa: ARG001
    """GET /api/research/reports：报告台账（摘要，不携带 report_ir）。

    研究链路的终点是报告：task → 计划 → 执行 → 证据 → 报告。此前 `reports`
    表有 12 行、`research_tasks` 有 7 行，但 API 完全没有读面——用户能看见
    任务和计划，看不见任何一份报告，链路在最后一跳断掉。

    列表刻意不带 `report_ir`：12 份报告的全量 IR 会让响应体变成兆级，而列表
    只需要回答「有哪些报告、多大、什么时候落的」。
    """
    limit_raw = (params.get("limit") or [""])[0].strip()
    if limit_raw:
        if not limit_raw.isdigit():
            raise ApiError(400, "bad_limit", f"limit 非法：{limit_raw!r}")
        limit = int(limit_raw)
        if not 1 <= limit <= REPORT_LIST_LIMIT_MAX:
            raise ApiError(400, "bad_limit",
                           f"limit 必须在 1..={REPORT_LIST_LIMIT_MAX}，收到 {limit}")
    else:
        limit = 50
    task_id = (params.get("task_id") or [""])[0].strip()
    workspace = (params.get("workspace_id") or [""])[0].strip()
    argv = ["list", "--limit", str(limit)]
    if task_id:
        if not TASK_ID_RE.fullmatch(task_id):
            raise ApiError(400, "bad_task_id", "task_id 格式无效")
        argv += ["--task", task_id]
    if workspace:
        if not FEEDBACK_WORKSPACE_RE.fullmatch(workspace):
            raise ApiError(400, "bad_workspace_id", "workspace_id 格式无效")
        argv += ["--workspace", workspace]
    payload = _rp_report_json(argv, "report_list")
    payload["available"] = True
    payload["source_system"] = "rp-report"
    return payload


def handle_research_report_detail(report_id: str) -> dict:
    """GET /api/research/reports/<rep-id>：单份报告（含 report_ir 与导出台账）。

    正文只在这里返回。`report_ir` 里的 `rtis://` 引用按 report_repo 的分层
    纪律零解析透传——平台不替调用方解析外部引用，也不把它当可信正文。
    """
    if not REPORT_ID_RE.fullmatch(report_id):
        raise ApiError(400, "bad_report_id", "report_id 必须以 rep- 开头且只含合法字符")
    payload = _rp_report_json(["show", "--report", report_id], "report_read")
    payload["available"] = True
    payload["source_system"] = "rp-report"
    return payload


def handle_research_report_evaluation(report_id: str) -> dict:
    """GET /api/research/reports/<rep-id>/evaluation: completeness, not a quality PASS."""
    if not REPORT_ID_RE.fullmatch(report_id):
        raise ApiError(400, "bad_report_id", "report_id 必须以 rep- 开头且只含合法字符")
    payload = _rp_report_json(
        ["evaluate", "--report", report_id],
        "report_evaluate",
    )
    assessment = payload.get("assessment")
    dimensions = assessment.get("dimensions") if isinstance(assessment, dict) else None
    valid_dimensions = (
        isinstance(dimensions, dict)
        and all(
            isinstance(dimension, dict) and isinstance(dimension.get("status"), str)
            for dimension in dimensions.values()
        )
    )
    if (
        payload.get("report_id") != report_id
        or not isinstance(assessment, dict)
        or assessment.get("report_id") != report_id
        or assessment.get("overall_status") != "INCOMPLETE"
        or payload.get("evaluation_status") != assessment.get("overall_status")
        or not valid_dimensions
    ):
        raise ApiError(
            502,
            "report_evaluation_bad_result",
            "rp-report did not return a valid, fail-closed report assessment",
        )
    payload["available"] = True
    payload["source_system"] = "rp-report"
    return payload


def handle_research_report_tasks(_conn, params) -> dict:  # noqa: ARG001
    """GET /api/research/report-tasks：研究任务台账（report_count / latest_report_id）。"""
    limit_raw = (params.get("limit") or [""])[0].strip()
    if limit_raw:
        if not limit_raw.isdigit():
            raise ApiError(400, "bad_limit", f"limit 非法：{limit_raw!r}")
        limit = int(limit_raw)
        if not 1 <= limit <= REPORT_LIST_LIMIT_MAX:
            raise ApiError(400, "bad_limit",
                           f"limit 必须在 1..={REPORT_LIST_LIMIT_MAX}，收到 {limit}")
    else:
        limit = 50
    payload = _rp_report_json(["tasks", "--limit", str(limit)], "report_task_list")
    payload["available"] = True
    payload["source_system"] = "rp-report"
    return payload


def handle_research_plan_report(plan_id: str) -> dict:
    """Generate and persist a Report IR v1 projection of a completed P5 plan."""
    if not _PLAN_ID_RE.fullmatch(plan_id):
        raise ApiError(400, "bad_plan_id", "plan_id 格式无效")
    payload = _rp_report_json(
        ["generate", "--plan", plan_id],
        "report_generate",
        timeout_s=max(REPORT_READ_TIMEOUT_S, 120),
    )
    if payload.get("plan_id") != plan_id or not REPORT_ID_RE.fullmatch(
        str(payload.get("report_id") or "")
    ):
        raise ApiError(
            502,
            "report_generate_bad_result",
            "rp-report did not return the requested plan and a valid report_id",
        )
    payload["available"] = True
    payload["source_system"] = "rp-report"
    return payload


def handle_graph_export(_conn, params) -> dict:  # noqa: ARG001
    """GET /api/graph/export：已批准图谱切片 → 经校验的 STIX 2.1 Bundle。

    导出只取 `review_status='APPROVED'` 的关系。投影写进去的一切都是
    CANDIDATE，所以没有人工批准就没有可导出的东西——这条路径因此也是
    「审核是否真的生效」的端到端证据。返回的是 Bundle 本体而不是落盘
    路径：API 调用方不该被要求读服务器文件系统。
    """
    source = (params.get("source") or [""])[0].strip()
    if source and not GRAPH_SOURCE_RE.fullmatch(source):
        raise ApiError(400, "bad_source",
                       "source 只允许字母数字与 . _ : -，最长 300 字符")
    raw_limit = (params.get("limit") or [""])[0].strip()
    if raw_limit:
        if not raw_limit.isdigit():
            raise ApiError(400, "bad_limit", "limit 必须是正整数")
        limit = int(raw_limit)
        if limit < 1 or limit > GRAPH_EXPORT_MAX_LIMIT:
            raise ApiError(400, "bad_limit",
                           f"limit 必须在 1..{GRAPH_EXPORT_MAX_LIMIT} 之间")
    else:
        limit = GRAPH_EXPORT_DEFAULT_LIMIT
    if not BATCH_REVIEW_DSN:
        raise ApiError(503, "graph_unconfigured",
                       "缺 RP_PLATFORM_PG_DSN（图谱库连接）；dev_up.sh 会从 "
                       "rip-data/dev/rip-platform-dsn.env 注入")
    if not os.path.isfile(GRAPH_BIN):
        raise ApiError(503, "graph_cli_unavailable",
                       f"rp-graph 未构建：{GRAPH_BIN}")
    env = dict(os.environ)
    env["RP_PG_DSN"] = BATCH_REVIEW_DSN
    argv = [GRAPH_BIN, "export", "--db", DB_PATH, "--limit", str(limit)]
    if source:
        argv += ["--source", source]
    try:
        proc = subprocess.run(
            argv, capture_output=True, text=True,
            timeout=GRAPH_EXPORT_TIMEOUT_S, cwd=REPO_ROOT, env=env,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "graph_export_timeout",
                       f"rp-graph export 超时：{exc}") from exc
    except OSError as exc:
        raise ApiError(502, "graph_export_spawn_failed",
                       f"rp-graph 启动失败：{exc}") from exc
    if proc.returncode != 0:
        inner = {}
        for stream in (proc.stdout, proc.stderr):
            try:
                parsed = json.loads(stream) if stream.strip() else {}
            except json.JSONDecodeError:
                parsed = {}
            if isinstance(parsed, dict) and parsed.get("code"):
                inner = parsed
                break
        raise ApiError(502, inner.get("code", "graph_export_failed"),
                       inner.get("message", f"rp-graph 退出码 {proc.returncode}"))
    try:
        payload = json.loads(proc.stdout) if proc.stdout.strip() else {}
    except json.JSONDecodeError as exc:
        raise ApiError(502, "graph_export_bad_output",
                       f"rp-graph 返回非 JSON：{exc}") from exc
    payload.pop("ok", None)
    payload.pop("command", None)
    payload["available"] = True
    payload["limit"] = limit
    return payload


GRAPH_WRITE_TIMEOUT_S = int(os.environ.get("RP_GRAPH_WRITE_TIMEOUT_S") or "60")
GRAPH_REVIEWER_RE = re.compile(r"[A-Za-z0-9._@:-]{1,64}\Z")
GRAPH_SOURCE_VERBS = {"approve": "APPROVED", "reject": "REJECTED",
                      "quarantine": "QUARANTINED"}
GRAPH_TRUST_CLASSES = {"UNASSESSED", "OFFICIAL_PRIMARY", "MAINTAINER_PRIMARY",
                       "CURATED_SECONDARY", "COMMUNITY", "UNKNOWN"}
GRAPH_LICENSE_STATUSES = {"UNKNOWN", "DECLARED", "VERIFIED", "RESTRICTED", "UNLICENSED"}
GRAPH_RELATION_TYPES = {
    "SAME_CONTENT", "NEAR_DUPLICATE", "RELATED_TO", "SUPPORTS", "CONTRADICTS",
    "SUPERSEDES", "FIXES", "DETECTS", "DERIVED_FROM", "REFERENCES", "EXPLOITS",
    "AFFECTS", "FIXED_BY", "ANALYZES", "MITIGATED_BY", "USES_TOOL", "USES",
    "SUBTECHNIQUE_OF", "VALIDATES",
}


FEEDBACK_WORKSPACE_RE = re.compile(r"[A-Za-z0-9._:-]{1,200}\Z")
FEEDBACK_STATUSES = {"PENDING_REVIEW", "PROMOTED", "REJECTED", "MERGED"}


def _kc_cli(extra_args: list, timeout_s: int = BATCH_REVIEW_TIMEOUT_S) -> dict:
    """Run rp-kc; the server never writes the platform database itself."""
    if not BATCH_REVIEW_DSN:
        raise ApiError(503, "feedback_unconfigured",
                       "缺 RP_PLATFORM_PG_DSN（正式知识库连接）")
    if not os.path.isfile(KC_BIN):
        raise ApiError(503, "feedback_cli_unavailable", f"rp-kc 未构建：{KC_BIN}")
    env = dict(os.environ)
    env["RP_PG_DSN"] = BATCH_REVIEW_DSN
    try:
        proc = subprocess.run(
            [KC_BIN, *extra_args], capture_output=True, text=True,
            timeout=timeout_s, cwd=REPO_ROOT, env=env,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "feedback_timeout", f"rp-kc 超时：{exc}") from exc
    except OSError as exc:
        raise ApiError(502, "feedback_spawn_failed", f"rp-kc 启动失败：{exc}") from exc
    if proc.returncode != 0:
        # rp-kc 把错误信封写 stdout：{"error":{"code":"invalid","message":"..."}}。
        # 直接 str() 那个 dict 会把 {'code': ...} 的字面量泄进 API 错误体，
        # 所以这里拆开取 message，并保留内层 code 以区分「找不到」。
        message = proc.stderr.strip() or proc.stdout.strip() or (
            f"rp-kc 退出码 {proc.returncode}"
        )
        inner_code = ""
        for line in (proc.stdout + "\n" + proc.stderr).splitlines():
            try:
                parsed = json.loads(line)
            except json.JSONDecodeError:
                continue
            if not isinstance(parsed, dict) or not parsed.get("error"):
                continue
            error = parsed["error"]
            if isinstance(error, dict):
                inner_code = str(error.get("code") or "")
                message = str(error.get("message") or error)
            else:
                message = str(error)
            break
        if "not found" in message or inner_code in ("not_found", "unknown_candidate"):
            raise ApiError(404, "feedback_candidate_not_found", message)
        raise ApiError(422, inner_code or "feedback_failed", message)
    try:
        return json.loads(proc.stdout) if proc.stdout.strip() else {}
    except json.JSONDecodeError as exc:
        raise ApiError(502, "feedback_bad_output", f"rp-kc 返回非 JSON：{exc}") from exc


def _feedback_workspace(params: dict) -> str:
    raw = (params.get("workspace_id") or [""])[0].strip() or "default"
    if not FEEDBACK_WORKSPACE_RE.match(raw):
        raise ApiError(400, "bad_workspace_id", "workspace_id 仅允许 [A-Za-z0-9._:-]{1,200}")
    return raw


def handle_feedback_candidates(_conn, params) -> dict:  # noqa: ARG001
    """GET /api/feedback-candidates：知识反馈候选队列（P6 知识闭环读面）。

    这里是研究报告真正变成知识的入口：`rp-ingest report` 把每条 finding 落成
    一条 PENDING_REVIEW 候选，但在此之前只有 `rp-kc feedback-list` 能看见它们，
    API 与 Web 都没有面。没有这个读面，「知识全链路」在浏览器里就是断的。
    """
    workspace = _feedback_workspace(params)
    status = (params.get("status") or [""])[0].strip().upper()
    if status:
        if status not in FEEDBACK_STATUSES:
            raise ApiError(400, "bad_status",
                           "status 仅支持 " + "/".join(sorted(FEEDBACK_STATUSES)))
    limit = parse_limit(params)
    argv = ["feedback-list", "--workspace", workspace, "--limit", str(limit)]
    if status:
        argv += ["--status", status]
    payload = _kc_cli(argv)
    payload["available"] = True
    payload["source_system"] = "rp-kc"
    return payload


def handle_feedback_candidate_detail(_conn, params, candidate_id: str) -> dict:  # noqa: ARG001
    """GET /api/feedback-candidates/<kfc-id>：单条候选全文（含快照与证据引用）。"""
    if not re.fullmatch(r"kfc-[A-Za-z0-9._:-]{1,64}", candidate_id):
        raise ApiError(400, "bad_feedback_candidate_id", f"candidate_id 非法：{candidate_id!r}")
    workspace = _feedback_workspace(params)
    payload = _kc_cli(["feedback-show", "--candidate-id", candidate_id,
                       "--workspace", workspace])
    payload["available"] = True
    payload["source_system"] = "rp-kc"
    return payload


def _feedback_decision(body: dict) -> tuple[str, str, str]:
    """Reviewer/reason are mandatory; the review log is the audit trail."""
    if not isinstance(body, dict):
        raise ApiError(400, "bad_body", "JSON object body required")
    reviewer = str(body.get("reviewer") or "").strip()
    if not reviewer:
        raise ApiError(400, "reviewer_required",
                       "知识候选审核必须署名 reviewer（审核台账按人可追）")
    if not GRAPH_REVIEWER_RE.match(reviewer):
        raise ApiError(400, "bad_reviewer", "reviewer 仅允许 [A-Za-z0-9._@:-]{1,64}")
    reason = str(body.get("reason") or "").strip()
    if not reason:
        raise ApiError(400, "reason_required", "每次知识候选决策必须给 reason（审核纪律）")
    if len(reason) > 512:
        raise ApiError(400, "bad_reason", "reason 最长 512 字符")
    workspace_raw = str(body.get("workspace_id") or "").strip() or "default"
    if not FEEDBACK_WORKSPACE_RE.match(workspace_raw):
        raise ApiError(400, "bad_workspace_id", "workspace_id 仅允许 [A-Za-z0-9._:-]{1,200}")
    return reviewer, reason, workspace_raw


def feedback_decide(candidate_id: str, verb: str, body: dict) -> dict:
    """POST /api/feedback-candidates/<kfc-id>/{promote,reject}.

    `promote` mints a knowledge card in CANDIDATE state — it does not publish.
    The maintenance layer refuses a promotion whose evidence is missing or whose
    candidate is already decided, and that refusal is surfaced as 422 rather
    than hidden.
    """
    if verb not in ("promote", "reject"):
        raise ApiError(404, "unknown_feedback_route", "Unknown feedback candidate verb")
    if not re.fullmatch(r"kfc-[A-Za-z0-9._:-]{1,64}", candidate_id):
        raise ApiError(400, "bad_feedback_candidate_id", f"candidate_id 非法：{candidate_id!r}")
    reviewer, reason, workspace = _feedback_decision(body)
    argv = [f"feedback-{verb}", "--candidate-id", candidate_id,
            "--workspace", workspace, "--reviewer", reviewer, "--reason", reason]
    payload = _kc_cli(argv)
    payload["available"] = True
    payload["source_system"] = "rp-kc"
    payload["workspace_id"] = workspace
    return payload


CARD_STATUSES = {"DISCOVERED", "PARSED", "CANDIDATE", "APPROVED", "QUARANTINED",
                  "REJECTED", "DEPRECATED"}
CARD_DECISIONS = {"approve": "APPROVED", "reject": "REJECTED",
                  "quarantine": "QUARANTINED", "deprecate": "DEPRECATED",
                  "candidate": "CANDIDATE"}


def handle_knowledge_cards(_conn, params) -> dict:  # noqa: ARG001
    """GET /api/knowledge-cards：知识卡审核队列。

    `knowledge_cards` 同时装着导入抽取的（DISCOVERED）与候选审核产生的
    （CANDIDATE）卡片；没有这个读面，报告闭环铸出的卡就只能靠 `rp-kc list` 看。
    """
    workspace = _feedback_workspace(params)
    status = (params.get("status") or [""])[0].strip().upper()
    if status and status not in CARD_STATUSES:
        raise ApiError(400, "bad_status",
                       "status 仅支持 " + "/".join(sorted(CARD_STATUSES)))
    argv = ["list", "--workspace", workspace]
    if status:
        argv += ["--status", status]
    payload = _kc_cli(argv)
    payload["available"] = True
    payload["source_system"] = "rp-kc"
    payload["workspace_id"] = workspace
    items = payload.get("items")
    payload["count"] = len(items) if isinstance(items, list) else 0
    return payload


def handle_knowledge_card_detail(_conn, params, knowledge_id: str) -> dict:  # noqa: ARG001
    """GET /api/knowledge-cards/<kc-id>：单卡全文（内容、质量、审核态、证据等级）。"""
    if not re.fullmatch(r"kc-[A-Za-z0-9._:-]{1,64}", knowledge_id):
        raise ApiError(400, "bad_knowledge_id", f"knowledge_id 非法：{knowledge_id!r}")
    workspace = _feedback_workspace(params)
    payload = _kc_cli(["show", "--card", knowledge_id, "--workspace", workspace])
    payload["available"] = True
    payload["source_system"] = "rp-kc"
    return payload


def card_decide(knowledge_id: str, verb: str, body: dict) -> dict:
    """POST /api/knowledge-cards/<kc-id>/{approve,reject,quarantine,deprecate}.

    `card_repo::decide` 会拦下不该发生的批准：硬风险标记未清、质量分低于地板、
    状态跃迁非法。这些拒绝原样回 422 —— 审核人需要知道是哪一条挡住了，
    而不是拿到一个笼统的失败。
    """
    if verb not in CARD_DECISIONS:
        raise ApiError(404, "unknown_card_route", "Unknown knowledge card verb")
    if not re.fullmatch(r"kc-[A-Za-z0-9._:-]{1,64}", knowledge_id):
        raise ApiError(400, "bad_knowledge_id", f"knowledge_id 非法：{knowledge_id!r}")
    reviewer, reason, workspace = _feedback_decision(body)
    payload = _kc_cli(["review", "--card", knowledge_id,
                       "--decision", verb, "--workspace", workspace,
                       "--reviewer", reviewer, "--reason", reason])
    payload["available"] = True
    payload["source_system"] = "rp-kc"
    payload["workspace_id"] = workspace
    return payload


def _graph_cli(extra_args: list, timeout_s: int) -> dict:
    """Run a rp-graph-review verb; the server never opens the graph database."""
    if not BATCH_REVIEW_DSN:
        raise ApiError(503, "graph_unconfigured",
                       "缺 RP_PLATFORM_PG_DSN（图谱库连接）；dev_up.sh 会从 "
                       "rip-data/dev/rip-platform-dsn.env 注入")
    if not os.path.isfile(GRAPH_REVIEW_BIN):
        raise ApiError(503, "graph_cli_unavailable",
                       f"rp-graph-review 未构建：{GRAPH_REVIEW_BIN}")
    env = dict(os.environ)
    env["RP_PG_DSN"] = BATCH_REVIEW_DSN
    try:
        proc = subprocess.run(
            [GRAPH_REVIEW_BIN, *extra_args], capture_output=True, text=True,
            timeout=timeout_s, cwd=REPO_ROOT, env=env,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "graph_write_timeout", f"rp-graph-review 超时：{exc}") from exc
    except OSError as exc:
        raise ApiError(502, "graph_write_spawn_failed",
                       f"rp-graph-review 启动失败：{exc}") from exc
    if proc.returncode != 0:
        inner = {}
        for stream in (proc.stdout, proc.stderr):
            try:
                parsed = json.loads(stream) if stream.strip() else {}
            except json.JSONDecodeError:
                parsed = {}
            if isinstance(parsed, dict) and parsed.get("code"):
                inner = parsed
                break
        raise ApiError(422, inner.get("code", "graph_write_failed"),
                       inner.get("message", f"rp-graph-review 退出码 {proc.returncode}"))
    try:
        payload = json.loads(proc.stdout) if proc.stdout.strip() else {}
    except json.JSONDecodeError as exc:
        raise ApiError(502, "graph_write_bad_output",
                       f"rp-graph-review 返回非 JSON：{exc}") from exc
    payload.pop("ok", None)
    payload.pop("command", None)
    return payload


def _graph_review_identity(body: dict) -> tuple[str, str]:
    """A review decision without a named reviewer and a reason is not a decision.

    Both are required here rather than defaulted, because the audit trail is
    the PostgreSQL review log — a row attributed to nobody is worse than no row.
    """
    if not isinstance(body, dict):
        raise ApiError(400, "bad_body", "JSON object body required")
    reviewer = str(body.get("reviewer") or "").strip()
    if not reviewer:
        raise ApiError(400, "reviewer_required",
                       "图谱审核必须署名 reviewer（审核台账按人可追）")
    if not GRAPH_REVIEWER_RE.match(reviewer):
        raise ApiError(400, "bad_reviewer", "reviewer 仅允许 [A-Za-z0-9._@:-]{1,64}")
    reason = str(body.get("reason") or "").strip()
    if not reason:
        raise ApiError(400, "reason_required", "每次图谱决策必须给 reason（审核纪律）")
    if len(reason) > 512:
        raise ApiError(400, "bad_reason", "reason 最长 512 字符")
    return reviewer, reason


def graph_decide_relation(relation_id: str, verb: str, body: dict) -> dict:
    """POST /api/graph/relations/<id>/{approve,reject}.

    Approval is not a rubber stamp: `decide_relation` refuses an approved
    relation that has no confidence value and no current, hashed, URI-backed
    Evidence source whose own assessment is APPROVED. That refusal is surfaced
    verbatim with status 422 — the caller learns *why* the graph will not
    advance, which is the whole point of the two-stage contract.
    """
    if verb not in ("approve", "reject"):
        raise ApiError(404, "unknown_graph_route", "Unknown graph relation verb")
    if not re.fullmatch(r"krel-[A-Za-z0-9._:-]{1,64}", relation_id):
        raise ApiError(400, "bad_relation_id", f"relation_id 非法：{relation_id!r}")
    reviewer, reason = _graph_review_identity(body)
    payload = _graph_cli(
        [f"{verb}-relation", "--relation", relation_id,
         "--reviewer", reviewer, "--reason", reason],
        GRAPH_WRITE_TIMEOUT_S,
    )
    payload["available"] = True
    payload["source_system"] = "rp-graph-review"
    return payload


def graph_decide_source(source_ref_id: str, verb: str, body: dict) -> dict:
    """POST /api/graph/sources/<id>/{approve,reject,quarantine}.

    Approving a source requires a trust class and a license expression: an
    APPROVED provenance assessment with `UNASSESSED` trust is exactly the state
    the graph is supposed to refuse, so the review has to state what it knows.
    """
    if verb not in GRAPH_SOURCE_VERBS:
        raise ApiError(404, "unknown_graph_route", "Unknown graph source verb")
    if not re.fullmatch(r"kesrc-[A-Za-z0-9._:-]{1,64}", source_ref_id):
        raise ApiError(400, "bad_source_ref_id", f"source_ref_id 非法：{source_ref_id!r}")
    reviewer, reason = _graph_review_identity(body)
    argv = [f"{verb}-source", "--source-ref", source_ref_id, "--status", GRAPH_SOURCE_VERBS[verb]]
    trust = str(body.get("trust_class") or "").strip().upper()
    if trust:
        if trust not in GRAPH_TRUST_CLASSES:
            raise ApiError(400, "bad_trust_class",
                           "trust_class 仅支持 " + "/".join(sorted(GRAPH_TRUST_CLASSES)))
        argv += ["--trust-class", trust]
    elif verb == "approve":
        raise ApiError(400, "trust_class_required",
                       "approve-source 必须声明 trust_class（UNASSESSED 不得批准）")
    license_expression = str(body.get("license") or "").strip()
    if license_expression:
        argv += ["--license", license_expression]
    # 许可证状态对每个动词都必填：CLI 的 review_entity_source 会用传入值覆盖
    # 评估行，API 若为了凑参数默认一个 UNKNOWN，就等于把已核过的许可证状态
    # 改写成「未知」——那是伪造，不是批准。
    license_status = str(body.get("license_status") or "").strip().upper()
    if not license_status:
        raise ApiError(400, "license_status_required",
                       "图谱来源决策必须声明 license_status（许可证状态不得由 API 代填）")
    if license_status not in GRAPH_LICENSE_STATUSES:
        raise ApiError(400, "bad_license_status",
                       "license_status 仅支持 " + "/".join(sorted(GRAPH_LICENSE_STATUSES)))
    argv += ["--license-status", license_status]
    argv += ["--reviewer", reviewer, "--reason", reason]
    payload = _graph_cli(argv, GRAPH_WRITE_TIMEOUT_S)
    payload["available"] = True
    payload["source_system"] = "rp-graph-review"
    return payload


def handle_research_evidence_detail(evidence_id: str) -> dict:
    """Unified Evidence detail route: re-* uses rp-verify; ev-* uses main/aux."""
    if not evidence_id or "/" in evidence_id:
        raise ApiError(400, "bad_evidence_id", f"非法 evidence_id：{evidence_id!r}")
    if re.fullmatch(r"re-[A-Za-z0-9._:-]+", evidence_id):
        return _rp_verify_json(["evidence-get", "--id", evidence_id])
    if re.fullmatch(r"ev-[A-Za-z0-9._:-]+", evidence_id):
        conn = connect_ro()
        try:
            return _tool_evidence_detail_from_conn(conn, evidence_id)
        finally:
            conn.close()
    raise ApiError(400, "bad_evidence_id", f"非法 evidence_id：{evidence_id!r}")


def handle_research_coverage(_conn, params) -> dict:  # noqa: ARG001
    """/api/research/coverage：七维覆盖矩阵（P5-9b，rp-verify coverage-show
    子进程；cells 七维五态分计数 + blind_spots 盲区词表直通）。"""
    plan = (params.get("plan") or [""])[0].strip()
    if not plan or not plan.startswith("vp-"):
        raise ApiError(400, "bad_plan_id", f"非法 plan_id：{plan!r}")
    payload = _rp_verify_json(["coverage-show", "--plan", plan])
    return {"plan_id": plan, "cells": payload.get("cells") or [],
            "blind_spots": payload.get("blind_spots") or [],
            "available": True, "source": "rp-verify"}


def handle_retrieval_evaluation(_conn, _params) -> dict:  # noqa: ARG001
    """Read-only automated characterization over a labeled retrieval snapshot."""
    source = Path(QREL_EVAL_FILE).resolve()
    allowed_dir = Path(QREL_EVAL_DIR).resolve()
    if not source.is_relative_to(allowed_dir) or not re.fullmatch(
        r"retrieval-qrel-labeled[^/]*\.jsonl", source.name
    ):
        raise ApiError(
            403,
            "retrieval_evaluation_source_forbidden",
            "Evaluation input must be a labeled retrieval snapshot under docs/knowledge-governance",
        )
    if not source.is_file():
        raise ApiError(503, "retrieval_evaluation_source_missing", "Configured evaluation snapshot is missing")
    if source.stat().st_size > QREL_EVAL_MAX_BYTES:
        raise ApiError(413, "retrieval_evaluation_source_too_large", "Evaluation snapshot exceeds 2 MB")

    try:
        proc = subprocess.run(
            [
                sys.executable,
                QREL_EVALUATOR,
                "--labeled",
                str(source),
                "--label-mode",
                "ai-assisted-characterization",
            ],
            capture_output=True,
            text=True,
            timeout=QREL_EVALUATOR_TIMEOUT_S,
            cwd=REPO_ROOT,
        )
    except subprocess.TimeoutExpired as exc:
        raise ApiError(504, "retrieval_evaluation_timeout", "Retrieval evaluation timed out") from exc
    except OSError as exc:
        raise ApiError(502, "retrieval_evaluator_unavailable", str(exc)) from exc
    try:
        result = json.loads(proc.stdout.strip())
    except json.JSONDecodeError as exc:
        raise ApiError(
            502,
            "retrieval_evaluator_bad_output",
            "Retrieval evaluator returned invalid JSON",
        ) from exc
    if not isinstance(result, dict):
        raise ApiError(502, "retrieval_evaluator_bad_output", "Retrieval evaluator response must be an object")
    if proc.returncode != 0:
        raise ApiError(
            422,
            "retrieval_evaluation_rejected",
            str(result.get("error") or "Evaluation snapshot failed validation"),
        )

    return {
        "available": True,
        "evaluation_mode": result["label_mode"],
        "human_ground_truth_claim": False,
        "source_file": source.name,
        "source_snapshot_sha256": result["labeled_sha256"],
        "labeled_row_count": result["labeled_row_count"],
        "queries_labeled": result["queries_labeled"],
        "metrics": {
            key: result[key]
            for key in (
                "no_result_rate",
                "recall@5",
                "recall@10",
                "precision@5",
                "precision@10",
                "mrr",
                "ndcg@10",
                "candidate_leakage_rate",
                "source_coverage_avg",
            )
        },
    }


RESEARCH_PLAN_CONTROL_ACTIONS = ("pause", "resume", "cancel")


def research_plan_control(action: str, plan_id: str) -> dict:
    """POST /api/research/plans/<id>/{pause,resume,cancel}（P5-6 控制面）。
    经 rp-verify plan-pause/plan-resume/plan-cancel 子进程（本进程零直连
    SQL 写，同 workflow_write 纪律）；守卫拒绝（终态迁移/不存在）按 502
    原样透出 code/message。取消/暂停真实生效：执行中进程在项间检查位读
    plan 状态行（SQLite），暂停恢复续跑走 execute-plan 幂等面。"""
    if not plan_id or "/" in plan_id or not plan_id.startswith("vp-"):
        raise ApiError(400, "bad_plan_id", f"非法 plan_id：{plan_id!r}")
    return _rp_verify_json([f"plan-{action}", "--plan", plan_id])


RESEARCH_PLAN_TEMPLATE_ROOT = (os.environ.get("RP_PLAN_TEMPLATE_DIR")
                              or os.path.join(REPO_ROOT, "rip-data", "plan-templates"))
PLAN_EXECUTE_LOG_DIR = os.environ.get("RP_PLAN_EXECUTE_LOG_DIR",
                                      "/tmp/rp-verify-execute-logs")
PLAN_TEMPLATE_MAX_BYTES = 64 * 1024
PLAN_NETWORK_MODES = ("none", "egress")
# 只测前缀不测余下字符会让 "vp-" 这种空壳 id 走到子进程，然后用 502 报「计划
# 不存在」——把一个明显的调用方拼写错误，包装成后端故障。这里按 rp-verify 的
# 生成形状（vp-<stamp>-<seq>-<hex>）收口，但不锁死分隔符细节。
_PLAN_ID_RE = re.compile(r"vp-[A-Za-z0-9][A-Za-z0-9._-]{0,127}\Z")


def research_plan_execute(plan_id: str, body: dict) -> dict:
    """POST /api/research/plans/<id>/execute：派发 execute-plan（P6 补位）。

    此前 execute-plan 只有 CLI 面：Web 能建计划、能暂停/取消，却没有任何入口
    让计划真的跑起来，用户必须切到终端手敲 rp-verify。这条路由补上那一跳，
    但刻意不改变执行语义——它只是把同一条 CLI 调用搬到一个受鉴权的入口，
    并把子进程放到后台（一个计划可能逐项跑几分钟，同步等待会让 API worker
    挂死，也会让浏览器的 fetch 超时）。

    模板由调用方给正文，服务端落盘到 PLAN_TEMPLATE_ROOT 下：nuclei 模板是
    「检测逻辑」，平台不生成它，也不替调用方选路径——接受一个服务端路径参数
    等于把「读服务器上任意文件」包装成模板，落盘写入反而把攻击面收窄了。
    """
    if not _PLAN_ID_RE.fullmatch(plan_id):
        raise ApiError(400, "bad_plan_id", f"非法 plan_id：{plan_id!r}")
    allowed = {"template", "network"}
    unexpected = sorted(set(body) - allowed)
    if unexpected:
        raise ApiError(400, "bad_execute_fields",
                       f"unsupported execute fields: {unexpected}")
    template = body.get("template")
    if not isinstance(template, str) or not template.strip():
        raise ApiError(400, "bad_template",
                       "template 必须是 nuclei 模板正文（非空字符串）")
    raw = template.encode("utf-8")
    if len(raw) > PLAN_TEMPLATE_MAX_BYTES:
        raise ApiError(400, "template_too_large",
                       f"template 超过 {PLAN_TEMPLATE_MAX_BYTES} 字节")
    # 只做形状检查，不做完整 YAML 解析：模板的正确性由 nuclei 在容器里判定，
    # 而平台在容器外解析它只会把「模板不合规」误报成「请求不合法」。
    for required in ("id:", "info:", "author:", "description:"):
        if required not in template:
            raise ApiError(400, "bad_template_shape",
                           f"template 缺少 {required}（nuclei 3.x 目录装载要求 "
                           "info 含 author 与 description）")
    network = body.get("network", "none")
    if network not in PLAN_NETWORK_MODES:
        raise ApiError(400, "bad_network",
                       f"network 必须是 {list(PLAN_NETWORK_MODES)} 之一")
    # 先同步读一次计划：否则「已完成的计划」和「根本不存在的计划」都会被
    # 202 受理，然后由子进程在后台报 plan_not_ready / not_found。派发端
    # 知道失败却先回 200，是把错误推给日志。
    try:
        plan = _rp_verify_json(["plan-get", "--plan", plan_id])
    except ApiError as exc:
        if exc.status == 502 and "not_found" in str(exc.code):
            raise ApiError(404, "plan_not_found", f"验证计划不存在：{plan_id}") from exc
        raise
    current = str(plan.get("status") or "")
    if current != "ready":
        raise ApiError(409, "plan_not_ready",
                       f"计划当前状态 {current}；execute 只接受 ready"
                       + ("（已完成的计划不重跑：重跑幂等面在 ready/paused 上）"
                          if current in ("completed", "cancelled") else ""))

    verify_bin = VERIFY_BIN if os.path.isabs(VERIFY_BIN) else os.path.join(REPO_ROOT, VERIFY_BIN)
    if not os.path.isfile(verify_bin) or not os.access(verify_bin, os.X_OK):
        raise ApiError(503, "verify_binary_unavailable",
                       f"rp-verify 不可执行：{verify_bin}")

    stamp = datetime.now(timezone.utc).strftime("%Y%m%d-%H%M%S")
    stem = f"{plan_id}-{stamp}"
    os.makedirs(RESEARCH_PLAN_TEMPLATE_ROOT, mode=0o700, exist_ok=True)
    os.makedirs(PLAN_EXECUTE_LOG_DIR, mode=0o700, exist_ok=True)
    template_path = os.path.join(RESEARCH_PLAN_TEMPLATE_ROOT, f"{stem}.yaml")
    ws_root = os.path.join(RESEARCH_PLAN_TEMPLATE_ROOT, f"{stem}-ws")
    with open(template_path, "wb") as handle:
        handle.write(raw)
    os.chmod(template_path, 0o600)

    log_path = os.path.join(PLAN_EXECUTE_LOG_DIR, f"{stem}.jsonl")
    argv = [verify_bin, "execute-plan", "--plan", plan_id,
            "--template", template_path, "--ws-root", ws_root,
            "--network", network]
    # 与 _rp_verify_json 同一套环境：子进程必须落在同一个计划库上，否则
    # 「派发了」和「界面上那条计划」会是两库两回事。
    spawn_env = os.environ.copy()
    spawn_env["RP_DB_PATH"] = DB_PATH
    spawn_env["RP_REPO_ROOT"] = REPO_ROOT
    try:
        with open(log_path, "ab", buffering=0) as log_fh:
            proc = subprocess.Popen(
                argv, stdout=log_fh, stderr=log_fh, env=spawn_env,
                cwd=REPO_ROOT, start_new_session=True,
            )
    except OSError as exc:
        raise ApiError(502, "verify_cmd_spawn_failed",
                       f"rp-verify 启动失败（RP_VERIFY_BIN={verify_bin}）：{exc}") from exc
    return {
        "plan_id": plan_id,
        "pid": proc.pid,
        "network": network,
        "template_path": template_path,
        "template_sha256": hashlib.sha256(raw).hexdigest(),
        "log": log_path,
        "status_query": f"/api/research/plans/{plan_id}",
        # 派发受理不等于执行成功：结论在计划项的五态里，客户端要轮询。
        "note": ("accepted, not completed: poll status_query; each item settles "
                 "to a five-state result and writes its own Evidence frames"),
    }


def handle_documents(_conn, params) -> dict:  # noqa: ARG001
    """/api/documents：传入 limit 或 cursor 时按页读取，保留旧版列表响应。"""
    workspace = (params.get("workspace") or ["default"])[0]
    args = ["list", "--workspace", workspace]
    if (params.get("all") or ["0"])[0] in ("1", "true"):
        args.append("--all")
    paged = "limit" in params or "cursor" in params
    if paged:
        limits = params.get("limit", ["50"])
        if len(limits) != 1 or not re.fullmatch(r"[1-9][0-9]?|100", limits[0]):
            raise ApiError(400, "bad_document_limit", "limit 取值为 1 至 100")
        args.extend(["--limit", limits[0]])
        if "cursor" in params:
            cursors = params["cursor"]
            if len(cursors) != 1 or not re.fullmatch(r"[A-Za-z0-9_-]{1,2048}", cursors[0]):
                raise ApiError(400, "bad_document_cursor", "无效的文档游标")
            args.extend(["--cursor", cursors[0]])
    try:
        payload = _rp_doc_json(args)
    except ApiError as exc:
        if paged and exc.code == "invalid":
            raise ApiError(400, "bad_document_page", exc.message) from exc
        raise
    result = {"items": payload.get("items") or [], "workspace": workspace}
    if paged:
        if not isinstance(payload.get("has_more"), bool) or "next_cursor" not in payload:
            raise ApiError(502, "doc_cmd_bad_output", "请同步更新支持分页的 rp-doc")
        result.update(has_more=payload["has_more"], next_cursor=payload["next_cursor"])
    return result


def handle_document_detail(document_id: str) -> dict:
    """/api/documents/<id>：版本历史（含 SUPERSEDED 行，历史可访问）。"""
    if not document_id or "/" in document_id or not document_id.startswith("doc-"):
        raise ApiError(400, "bad_document_id", f"非法 document_id：{document_id!r}")
    payload = _rp_doc_json(["show", "--document", document_id])
    return {"document_id": document_id, "revisions": payload.get("revisions") or []}


def documents_import_post(body: dict) -> dict:
    """POST /api/documents/import：文档导入（base64 内容经临时文件走
    rp-doc import 子进程：magic bytes 检测 + CAS + 单事务落对象/来源/文档/版本）。
    体帽 RP_DOC_IMPORT_MAX_BYTES（原始字节口径）；临时文件 0600 用完即删。"""
    import base64
    import tempfile

    title = (body.get("title") or "").strip()
    if not title:
        raise ApiError(400, "title_required", "导入需要 title")
    content_b64 = (body.get("content_base64") or "").strip()
    if not content_b64:
        raise ApiError(400, "content_base64_required", "导入需要 content_base64")
    try:
        content = base64.b64decode(content_b64, validate=True)
    except Exception as exc:  # noqa: BLE001：bad base64 归一为 400
        raise ApiError(400, "bad_base64", f"content_base64 非法：{exc}") from exc
    if len(content) > DOC_IMPORT_MAX_BYTES:
        raise ApiError(413, "payload_too_large",
                       f"文档超过导入上限 {DOC_IMPORT_MAX_BYTES} 字节")
    filename = (body.get("filename") or "import.bin").strip() or "import.bin"
    # 临时文件保留原扩展名：rp-doc 的格式推断（类型/magic 面）依赖扩展名。
    ext = os.path.splitext(filename)[1][:16]
    tmp_path = None
    try:
        fd, tmp_path = tempfile.mkstemp(prefix="rp-doc-import-", suffix=ext)
        os.write(fd, content)
        os.close(fd)
        os.chmod(tmp_path, 0o600)
        args = ["import", "--file", tmp_path, "--title", title]
        if body.get("type"):
            args += ["--type", str(body["type"])]
        if body.get("source_type"):
            args += ["--source-type", str(body["source_type"])]
        if body.get("source_url"):
            args += ["--source-url", str(body["source_url"])]
        if body.get("source_commit"):
            args += ["--source-commit", str(body["source_commit"])]
        if body.get("workspace"):
            args += ["--workspace", str(body["workspace"])]
        if body.get("visibility"):
            args += ["--visibility", str(body["visibility"])]
        if body.get("language"):
            args += ["--language", str(body["language"])]
        args += ["--original-filename", filename]
        payload = _rp_doc_json(args, timeout_s=max(DOC_SUBPROCESS_TIMEOUT_S, 300))
        return payload
    finally:
        if tmp_path:
            try:
                os.unlink(tmp_path)
            except OSError:
                pass


# ---------------------------------------------------------------------------
# WSW-2 端点（W2-D8）：GET 只读三项 + POST 显式动作（export/regenerate 必带
# confirm=True；start/stop 为进程编排动作）。禁任何系统代理/信任库写调用
#（DESIGN §4.6：本文件全文无 networksetup/gsettings/注册表写面）。
# ---------------------------------------------------------------------------

def _wsw_status_file() -> dict:
    """listener 状态心跳读取（缺失 = stopped 态投影，不猜运行状态）。"""
    try:
        with open(WSW_STATUS_FILE, "r", encoding="utf-8") as fh:
            return json.load(fh)
    except FileNotFoundError:
        return {"state": "stopped", "listener_id": None, "bind": WSW_LISTENER_BIND,
                "note": "状态文件不存在（listener 未启动或未写心跳）"}
    except (json.JSONDecodeError, OSError) as exc:
        return {"state": "unknown", "error": f"状态文件读取失败：{exc}"}


def handle_wsw_proxy_status(_conn, _params) -> dict:
    return _wsw_status_file()


def _wsw_ca_fingerprint_from_pem(pem_text: str) -> str:
    """PEM → DER（base64 体）→ SHA-256 小写 hex（005 迁移 :86 口径，
    与 Rust WswAuthority sha256(证书 DER) 同值）。"""
    import base64 as _b64
    body = "".join(
        line for line in pem_text.splitlines()
        if line and not line.startswith("-----")
    )
    der = _b64.b64decode(body)
    return hashlib.sha256(der).hexdigest()


def handle_wsw_ca_status(_conn, _params) -> dict:
    cert_path = os.path.join(WSW_CA_DIR, "ca.cert.pem")
    key_path = os.path.join(WSW_CA_DIR, "ca.key.pem")
    if not os.path.isfile(cert_path):
        return {"exists": False, "ca_dir": WSW_CA_DIR,
                "note": "CA 未生成（listener 首次启动时生成；regenerate 为显式动作）"}
    with open(cert_path, "r", encoding="utf-8") as fh:
        pem_text = fh.read()
    meta_path = os.path.join(WSW_CA_DIR, "ca.meta.json")
    meta = {}
    try:
        with open(meta_path, "r", encoding="utf-8") as fh:
            meta = json.load(fh)
    except (OSError, json.JSONDecodeError):
        meta = {"not_before": "unknown", "not_after": "unknown", "cn": "unknown"}
    key_mode = oct(os.stat(key_path).st_mode & 0o777) if os.path.isfile(key_path) else None
    return {
        "exists": True,
        "ca_dir": WSW_CA_DIR,
        "cn": meta.get("cn"),
        "not_before": meta.get("not_before"),
        "not_after": meta.get("not_after"),
        "fingerprint": meta.get("fingerprint") or _wsw_ca_fingerprint_from_pem(pem_text),
        "key_mode": key_mode,
        "trust_install": "用户显式动作（导出 PEM 后手动导入信任库；本服务不静默安装、不改系统代理）",
    }


def handle_wsw_intercept_queue(_conn, _params) -> dict:
    """拦截队列只读摘要（024 三表；库为 WSW_DB_PATH 开发库副本/专用库）。"""
    if not os.path.isfile(WSW_DB_PATH):
        return {"db": WSW_DB_PATH, "exists": False, "rows": [], "counts": {}}
    conn = sqlite3.connect(f"file:{WSW_DB_PATH}?mode=ro", uri=True)
    conn.execute("PRAGMA query_only = ON")
    conn.row_factory = sqlite3.Row
    try:
        names = {r[0] for r in conn.execute(
            "SELECT name FROM sqlite_master WHERE type='table' AND name='wsw_intercept'")}
        if "wsw_intercept" not in names:
            return {"db": WSW_DB_PATH, "exists": True, "rows": [], "counts": {},
                    "note": "024 迁移未应用（user_version<24）"}
        rows = [dict(r) for r in conn.execute(
            "SELECT intercept_id, event_id, direction, state, host, method, path, "
            "queued_at, expires_at, resolved_at, reason FROM wsw_intercept "
            "ORDER BY queued_at DESC LIMIT 50")]
        counts = {r[0]: r[1] for r in conn.execute(
            "SELECT state, COUNT(*) FROM wsw_intercept GROUP BY state")}
        return {"db": WSW_DB_PATH, "exists": True, "rows": rows, "counts": counts}
    finally:
        conn.close()


def _wsw_listener_alive(pid: int) -> bool:
    """pid 存活且非 zombie（Popen 子进程退出后父进程未 wait 时 /proc 呈 Z 态，
    os.kill(pid,0) 会误判为运行中——读 /proc/<pid>/stat 的进程状态字段判定）。"""
    try:
        with open(f"/proc/{pid}/stat", "r", encoding="utf-8") as fh:
            rest = fh.read().rsplit(") ", 1)[1]
        state = rest.split()[0]
        return state not in ("Z", "X")
    except (OSError, IndexError, ValueError):
        return False


def _wsw_confirm_or_400(body: dict, action: str) -> None:
    if body.get("confirm") is not True:
        raise ApiError(400, "confirm_required",
                       f"WSW {action} 为显式用户动作：请求体必须带 confirm=true")


def wsw_write(action: str, body: dict) -> dict:
    if action == "ca/export":
        _wsw_confirm_or_400(body, "CA 导出")
        cert_path = os.path.join(WSW_CA_DIR, "ca.cert.pem")
        if not os.path.isfile(cert_path):
            raise ApiError(404, "ca_missing", "CA 未生成（先启动 listener 或 ca regenerate）")
        with open(cert_path, "r", encoding="utf-8") as fh:
            pem_text = fh.read()
        os.makedirs(WSW_STATE_DIR, exist_ok=True)
        with open(WSW_EXPORT_PEM, "w", encoding="utf-8") as fh:
            fh.write(pem_text)
        os.chmod(WSW_EXPORT_PEM, 0o644)
        return {"exported": True, "path": WSW_EXPORT_PEM,
                "fingerprint": _wsw_ca_fingerprint_from_pem(pem_text),
                "pem": pem_text,
                "note": "信任安装仍为用户显式动作（curl --cacert / 浏览器手动导入）"}
    if action == "ca/regenerate":
        _wsw_confirm_or_400(body, "CA 重生成")
        if not os.path.isfile(RP_WSW_BIN):
            raise ApiError(503, "rp_wsw_bin_missing",
                           f"rp-wsw 二进制不存在：{RP_WSW_BIN}（cargo build -p wsw-runtime --bin rp-wsw）")
        proc = subprocess.run([RP_WSW_BIN, "ca", "regenerate", "--ca-dir", WSW_CA_DIR],
                              capture_output=True, text=True, timeout=60, cwd=REPO_ROOT)
        if proc.returncode != 0:
            raise ApiError(500, "ca_regenerate_failed", proc.stderr.strip() or proc.stdout.strip())
        return {"regenerated": True, "output": proc.stdout.strip()}
    if action == "listener/start":
        _wsw_confirm_or_400(body, "listener 启动")
        if not os.path.isfile(RP_WSW_BIN):
            raise ApiError(503, "rp_wsw_bin_missing",
                           f"rp-wsw 二进制不存在：{RP_WSW_BIN}（cargo build -p wsw-runtime --bin rp-wsw）")
        os.makedirs(WSW_STATE_DIR, exist_ok=True)
        # 已运行防呆：pid 文件存活 → 409（不重复拉起）。
        try:
            with open(WSW_PID_FILE, "r", encoding="utf-8") as fh:
                old_pid = int(fh.read().strip())
            if _wsw_listener_alive(old_pid):
                raise ApiError(409, "listener_already_running",
                               f"listener 已在运行（pid {old_pid}）")
            # 残留 pid 文件（进程已退）清掉再启动。
            try:
                os.unlink(WSW_PID_FILE)
            except OSError:
                pass
        except (FileNotFoundError, ProcessLookupError, ValueError):
            pass
        include = body.get("include") or WSW_DEFAULT_RULES["include"]
        allow_private = bool(body.get("allow_private_targets", WSW_DEFAULT_RULES["allow_private_targets"]))
        rules = {"include": list(include), "allow_private_targets": allow_private}
        db_path = body.get("db") or WSW_DB_PATH
        intercept = bool(body.get("intercept", False))
        queue_ttl = int(body.get("queue_ttl_seconds") or 120)
        upstream_cas = [str(p) for p in (body.get("upstream_ca_paths") or [])]
        with open(WSW_LISTENER_LOG, "ab") as log:
            proc = subprocess.Popen(
                [RP_WSW_BIN, "listener",
                 "--bind", WSW_LISTENER_BIND,
                 "--db", str(db_path),
                 "--ca-dir", WSW_CA_DIR,
                 "--rules-json", json.dumps(rules),
                 "--queue-ttl", str(queue_ttl),
                 "--status-file", WSW_STATUS_FILE,
                 "--pid-file", WSW_PID_FILE]
                + (["--intercept"] if intercept else [])
                + [x for ca in upstream_cas for x in ("--upstream-ca", ca)],
                stdout=log, stderr=log, cwd=REPO_ROOT,
                start_new_session=True)
        return {"started": True, "pid": proc.pid, "bind": WSW_LISTENER_BIND,
                "rules": rules, "db": str(db_path),
                "upstream_ca_paths": upstream_cas,
                "status_file": WSW_STATUS_FILE,
                "note": "scope 闸后端强制（include 空即 default deny）"}
    if action == "listener/stop":
        _wsw_confirm_or_400(body, "listener 停止")
        try:
            with open(WSW_PID_FILE, "r", encoding="utf-8") as fh:
                pid = int(fh.read().strip())
        except (FileNotFoundError, ValueError):
            return {"stopped": True, "note": "pid 文件不存在（未在运行）"}
        try:
            os.kill(pid, signal.SIGTERM)
            for _ in range(50):
                if not _wsw_listener_alive(pid):
                    break
                time.sleep(0.1)
            else:
                os.kill(pid, signal.SIGKILL)
            try:
                os.unlink(WSW_PID_FILE)
            except OSError:
                pass
            return {"stopped": True, "pid": pid,
                    "note": "SIGTERM 优雅停机：拦截队列全 EXPIRED 后退出"}
        except ProcessLookupError:
            try:
                os.unlink(WSW_PID_FILE)
            except OSError:
                pass
            return {"stopped": True, "pid": pid, "note": "进程已不存在"}
    raise ApiError(404, "no_route", f"未知 WSW 写操作：{action}")


def wsw_post_route(path: str, body: dict) -> dict:
    """WSW POST 分发：WSW-3 新写面（send-to-repeater / tabs / send / cancel）
    优先，其余回落 WSW-2 既有 listener/ca 动作（只增量，既有语义不动）。"""
    rest = unquote(path[len("/api/wsw/"):]).strip("/")
    wsw56 = _wsw_post_route_wsw56(rest, body)
    if wsw56 is not None:
        return wsw56
    match = re.fullmatch(r"history/([^/]+)/send-to-repeater", rest)
    if match:
        return _wsw_history_send_to_repeater(unquote(match.group(1)), body)
    if rest == "repeater/tabs":
        return _wsw_repeater_tab_create(body)
    match = re.fullmatch(r"repeater/tabs/([^/]+)/close", rest)
    if match:
        return _wsw_repeater_tab_close(unquote(match.group(1)), body)
    match = re.fullmatch(r"repeater/tabs/([^/]+)/restore", rest)
    if match:
        return _wsw_repeater_tab_restore(unquote(match.group(1)), body)
    if rest == "repeater/send":
        return _wsw_spawn_send(body)
    if rest == "repeater/cancel":
        return _wsw_send_cancel(body)
    # WSW-4 Fuzzer 控制面（D8 最小四端点：create/cancel 写面 + list/detail
    # GET 读面——spec 校验 + spawn + 只读，job/case 行写权 Rust-only W3-D7）。
    if rest == "fuzz/jobs":
        return _wsw_fuzz_job_create(body)
    match = re.fullmatch(r"fuzz/jobs/([^/]+)/cancel", rest)
    if match:
        return _wsw_fuzz_job_cancel(unquote(match.group(1)), body)
    return wsw_write(rest, body)


# ---------------------------------------------------------------------------
# WSW-3 History + Repeater API（W3-D3/D4/D6/D7）：读面全量 mode=ro +
# query_only；写面分治（W3-D7 分治表）——exchange/send 行 Rust-only（listener
# worker + rp-wsw send 子进程），tags/notes/tab/tab_version 小控制行 Python
# 直写（busy_timeout 5s + WAL）。游标分页协议（D3）：排序键
# (started_at DESC, exchange_id DESC)；cursor = base64url(JSON{t,id,f})，
# f = 过滤指纹 sha256 前 16 hex，不匹配 → 400 filter_cursor_mismatch；
# limit 1..500 默认 100（超帽 400）；禁 OFFSET。列表端点零 body 字节、
# 禁选 headers_json/search_text/notes 大列；Body 按需端点单响应帽 8MiB
# 超帽 413 + x-wsw-body-sha256 校验头。
# ---------------------------------------------------------------------------

WSW_HISTORY_BODY_CAP = 8 * 1024 * 1024  # 8MiB（D3 单响应帽）
WSW_LIST_LIMIT_CAP = 500
WSW_LIST_LIMIT_DEFAULT = 100
WSW_ARTIFACTS_ROOT = (os.environ.get("RP_ARTIFACTS_DIR")
                      or os.path.join(REPO_ROOT, "rip-data", "artifacts"))
WSW_EXCHANGE_ROW_CAP = int(os.environ.get("RP_WSW_EXCHANGE_ROW_CAP") or 200_000)  # DESIGN §3.4 行数帽草案

# 列表投影列（禁选 request_headers_json/response_headers_json/search_text/notes
# 大列——PLAN :404 SQL 面落地）。
_WSW_HISTORY_LIST_COLUMNS = (
    "exchange_id, session_id, listener_id, sequence_no, direction, source, protocol, "
    "http_version, method, scheme, authority, path, response_status, "
    "request_body_len, request_mime, request_body_fidelity, "
    "response_body_len, response_mime, response_body_fidelity, "
    "started_at, completed_at, duration_ms, ttfb_ms, remote_ip, scope_decision, "
    "edited, tags_json, capture_fidelity, parse_status, error_code"
)
_WSW_HISTORY_FILTER_KEYS = ("authority", "method", "path", "status", "mime", "source", "q", "tags", "from", "to")


def _wsw_ro_conn() -> sqlite3.Connection:
    """WSW 库只读连接（mode=ro + query_only 双保险；D7 读面）。"""
    if not os.path.isfile(WSW_DB_PATH):
        raise ApiError(503, "wsw_db_missing",
                       f"WSW 库不存在：{WSW_DB_PATH}（启动 rp-wsw listener 或 db migrate）")
    conn = sqlite3.connect(f"file:{WSW_DB_PATH}?mode=ro", uri=True)
    conn.execute("PRAGMA query_only = ON")
    conn.row_factory = sqlite3.Row
    return conn


def _wsw_rw_conn() -> sqlite3.Connection:
    """WSW 库写连接（tags/notes/tab/tab_version 小控制行 Python 直写面；
    busy_timeout 5s——WAL 下与 Rust worker 批量写竞争窗口毫秒级，W3-D7）。"""
    conn = sqlite3.connect(WSW_DB_PATH)
    conn.execute("PRAGMA busy_timeout = 5000")
    conn.row_factory = sqlite3.Row
    return conn


def _wsw_require_025(conn: sqlite3.Connection) -> None:
    """025 水位守卫（wsw_exchange 表在场；缺 → 503 可诊断）。"""
    names = {r[0] for r in conn.execute(
        "SELECT name FROM sqlite_master WHERE type='table' AND name IN "
        "('wsw_exchange','wsw_repeater_tab','wsw_repeater_tab_version','wsw_repeater_send')")}
    need = {"wsw_exchange", "wsw_repeater_tab", "wsw_repeater_tab_version", "wsw_repeater_send"}
    if not need.issubset(names):
        raise ApiError(503, "wsw_025_not_applied",
                       "025 迁移未应用（四表缺失）：rp-wsw listener 启动即迁移，或 rp-wsw db migrate --db <path>")


def _wsw_history_filters(params: dict) -> tuple:
    """过滤参数解析（D3）：返回 (where_sql, sql_args, normalized dict)。
    时间区间 from/to 为 ISO8601 UTC ms 口径（GLOB 同 024）；status 整数；
    tags 精确项 JSON 成员匹配；q 走 search_text LIKE（大小写折叠）。"""
    norm = {}
    conds, args = [], []
    for key in _WSW_HISTORY_FILTER_KEYS:
        raw = params.get(key, [""])[0]
        if raw == "" or raw is None:
            continue
        norm[key] = raw
    if "authority" in norm:
        conds.append("authority = ?"); args.append(norm["authority"])
    if "method" in norm:
        conds.append("UPPER(method) = ?"); args.append(norm["method"].upper())
    if "path" in norm:
        conds.append("path LIKE ? ESCAPE '\\'")
        args.append(norm["path"].replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_") + "%")
    if "status" in norm:
        try:
            status = int(norm["status"])
        except ValueError:
            raise ApiError(400, "bad_filter", f"status 非整数：{norm['status']!r}")
        conds.append("response_status = ?"); args.append(status)
        norm["status"] = str(status)
    if "mime" in norm:
        conds.append("(request_mime LIKE ? OR response_mime LIKE ?)")
        args.extend([f"%{norm['mime']}%", f"%{norm['mime']}%"])
    if "source" in norm:
        if norm["source"] not in ("proxy_capture", "repeater", "fuzzer", "import"):
            raise ApiError(400, "bad_filter", f"source 词表外：{norm['source']!r}")
        conds.append("source = ?"); args.append(norm["source"])
    if "tags" in norm:
        conds.append("tags_json LIKE ? ESCAPE '\\'")
        tag = json.dumps(norm["tags"], ensure_ascii=False)
        args.append("%" + tag.replace("\\", "\\\\").replace("%", "\\%") + "%")
    if "from" in norm:
        conds.append("started_at >= ?"); args.append(norm["from"])
    if "to" in norm:
        conds.append("started_at <= ?"); args.append(norm["to"])
    if "q" in norm:
        if len(norm["q"]) > 256:
            raise ApiError(400, "bad_filter", "q 超 256 字符帽")
        conds.append("search_text LIKE ? ESCAPE '\\'")
        like = norm["q"].replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")
        args.append(f"%{like}%")
    where = (" WHERE " + " AND ".join(conds)) if conds else ""
    return where, args, norm


def _wsw_filter_fingerprint(norm: dict) -> str:
    """过滤指纹（D3）：归一化过滤参数字典序拼接 sha256 前 16 hex。"""
    material = "\n".join(f"{k}={v}" for k, v in sorted(norm.items()))
    return hashlib.sha256(material.encode("utf-8")).hexdigest()[:16]


def _wsw_cursor_decode(cursor: str) -> dict:
    """base64url cursor 解码（{t,id,f}；非法 → 400 invalid_cursor）。"""
    import base64 as _b64
    try:
        pad = "=" * (-len(cursor) % 4)
        payload = json.loads(_b64.urlsafe_b64decode(cursor + pad).decode("utf-8"))
        t = payload["t"]; eid = payload["id"]; f = payload["f"]
        if not isinstance(t, str) or not isinstance(eid, str) or not isinstance(f, str):
            raise ValueError
    except Exception:
        raise ApiError(400, "invalid_cursor",
                       "cursor 非法（应为服务端签发的 base64url 不透明串）")
    return {"t": t, "id": eid, "f": f}


def _wsw_cursor_encode(t: str, eid: str, fingerprint: str) -> str:
    import base64 as _b64
    payload = json.dumps({"t": t, "id": eid, "f": fingerprint}, separators=(",", ":"))
    return _b64.urlsafe_b64encode(payload.encode("utf-8")).decode("ascii").rstrip("=")


def _wsw_history_list(_conn, params) -> dict:
    """GET /api/wsw/history：游标分页 + 过滤 + q 搜索（D3 协议全集）。"""
    conn = _wsw_ro_conn()
    try:
        _wsw_require_025(conn)
        where, args, norm = _wsw_history_filters(params)
        fingerprint = _wsw_filter_fingerprint(norm)
        limit_raw = params.get("limit", [""])[0]
        if limit_raw == "":
            limit = WSW_LIST_LIMIT_DEFAULT
        else:
            try:
                limit = int(limit_raw)
            except ValueError:
                raise ApiError(400, "bad_limit", f"limit 非整数：{limit_raw!r}")
        if not (1 <= limit <= WSW_LIST_LIMIT_CAP):
            raise ApiError(400, "limit_exceeds_cap",
                           f"limit 越界（1..{WSW_LIST_LIMIT_CAP}）：{limit}")
        cursor_raw = params.get("cursor", [""])[0]
        cursor_sql, cursor_args = "", []
        if cursor_raw:
            cur = _wsw_cursor_decode(cursor_raw)
            if cur["f"] != fingerprint:
                raise ApiError(400, "filter_cursor_mismatch",
                               "过滤参数与 cursor 签发时不一致（漏行/重行防线，D3 指纹守卫）")
            cursor_sql = " AND (started_at < ? OR (started_at = ? AND exchange_id < ?))"
            cursor_args = [cur["t"], cur["t"], cur["id"]]
        base_where = where.replace(" WHERE ", " WHERE (", 1) + ")" if where else ""
        # 过滤存在时游标条件并入过滤括号内；无过滤时直接全局游标面。
        if where:
            sql = (f"SELECT {_WSW_HISTORY_LIST_COLUMNS} FROM wsw_exchange"
                   f"{base_where}{cursor_sql} ORDER BY started_at DESC, exchange_id DESC LIMIT ?")
            sql_args = args + cursor_args + [limit + 1]
        else:
            global_where = ("WHERE (started_at < ? OR (started_at = ? AND exchange_id < ?))"
                            if cursor_sql else "")
            sql = (f"SELECT {_WSW_HISTORY_LIST_COLUMNS} FROM wsw_exchange"
                   f" {global_where} ORDER BY started_at DESC, exchange_id DESC LIMIT ?")
            sql_args = cursor_args + [limit + 1]
        rows = [dict(r) for r in conn.execute(sql, sql_args)]
        has_more = len(rows) > limit
        rows = rows[:limit]
        next_cursor = ""
        if has_more and rows:
            last = rows[-1]
            next_cursor = _wsw_cursor_encode(last["started_at"] or "", last["exchange_id"], fingerprint)
        total = conn.execute("SELECT COUNT(*) FROM wsw_exchange").fetchone()[0]
        return {"rows": rows, "next_cursor": next_cursor, "has_more": has_more,
                "total": total, "limit": limit,
                "fingerprint": fingerprint}
    finally:
        conn.close()


def _wsw_display_redact(headers: list) -> tuple:
    """详情展示投影脱敏（W3-D7/红线 10；PLAN :543-545 原始行面与脱敏展示分离）。

    rp-wsw redact-headers 子进程消费 `wsw_message::redact`（redact.rs:55
    唯一挂点——Python/TS 侧零脱敏逻辑复制，实现唯一性经进程边界保持）。
    fail-closed：子进程失败/超时 → 全部头值掩码（凭据绝不以明文进展示层）。
    """
    if not headers:
        return [], []
    try:
        proc = subprocess.run(
            [RP_WSW_BIN, "redact-headers"],
            input=json.dumps({"headers": headers}, ensure_ascii=False).encode("utf-8"),
            capture_output=True, timeout=10, cwd=REPO_ROOT,
        )
        if proc.returncode == 0:
            out = json.loads(proc.stdout.decode("utf-8"))
            return out["headers"], out["redacted_header_names"]
        print(f"[wsw] redact-headers rc={proc.returncode}: "
              f"{proc.stderr.decode('utf-8', 'replace')[:200]}", file=sys.stderr)
    except (OSError, subprocess.TimeoutExpired, json.JSONDecodeError, KeyError) as exc:
        print(f"[wsw] redact projection subprocess failed: {exc}", file=sys.stderr)
    return (
        [{"name": h.get("name", ""), "value": "[REDACTED-UNAVAILABLE]"} for h in headers],
        ["*"],
    )


def _wsw_exchange_row_full(conn, exchange_id: str) -> dict:
    rows = list(conn.execute(
        "SELECT exchange_id, session_id, listener_id, sequence_no, direction, source, protocol, "
        "http_version, tls_version, alpn, method, scheme, authority, path, response_status, "
        "request_headers_json, response_headers_json, "
        "request_body_sha256, request_body_uri, request_body_len, request_mime, request_body_fidelity, "
        "response_body_sha256, response_body_uri, response_body_len, response_mime, response_body_fidelity, "
        "started_at, completed_at, duration_ms, ttfb_ms, remote_ip, scope_decision, "
        "edited, tags_json, notes, trace_id, task_id, tool_run_id, artifact_id, evidence_id, "
        "capture_fidelity, parse_status, error_code "
        "FROM wsw_exchange WHERE exchange_id=?", (exchange_id,)))
    if not rows:
        raise ApiError(404, "exchange_not_found", f"exchange 不存在：{exchange_id}")
    row = dict(rows[0])
    # 详情端点零 body 字节（D3）：只有 sha256/uri/len/mime/fidelity 派生列。
    # 头区走脱敏展示投影（红线 10：原始行面留在 DB，API/UI 只见掩码面）。
    redacted_names: list = []
    for src, dst in (("request_headers_json", "request_headers"),
                     ("response_headers_json", "response_headers")):
        try:
            headers = json.loads(row.pop(src) or "[]")
        except json.JSONDecodeError:
            headers = []
        masked, names = _wsw_display_redact(headers)
        row[dst] = masked
        for n in names:
            if n not in redacted_names:
                redacted_names.append(n)
    row["redacted_header_names"] = redacted_names
    try:
        row["tags"] = json.loads(row.pop("tags_json") or "[]")
    except json.JSONDecodeError:
        row["tags"] = []
    return row


def _wsw_history_detail(_conn, exchange_id: str) -> dict:
    """GET /api/wsw/history/{id}：全元数据 + headers JSON + body 引用列，
    不含 body 字节（D3 按需纪律）。"""
    conn = _wsw_ro_conn()
    try:
        _wsw_require_025(conn)
        return _wsw_exchange_row_full(conn, exchange_id)
    finally:
        conn.close()


def _wsw_cas_read(uri: str) -> bytes:
    """CAS 正文读回（cas.rs read_body 同型路径校验 + sha256 校验 + 8MiB 帽）：
    uri 形如 wsw/<2hex>/<64hex>；拒绝路径穿越/绝对路径/越界文件。"""
    import base64 as _b64
    parts = uri.split("/")
    if (len(parts) != 3 or parts[0] != "wsw"
            or not re.fullmatch(r"[0-9a-f]{2}", parts[1])
            or not re.fullmatch(r"[0-9a-f]{64}", parts[2])):
        raise ApiError(400, "bad_body_uri", f"CAS uri 非法：{uri!r}")
    expected_sha = parts[2]
    path = os.path.join(WSW_ARTIFACTS_ROOT, "wsw", parts[1], parts[2])
    real_root = os.path.realpath(WSW_ARTIFACTS_ROOT)
    real_path = os.path.realpath(path)
    if not real_path.startswith(real_root + os.sep):
        raise ApiError(400, "bad_body_uri", "CAS 路径越界（穿越拒绝）")
    if not os.path.isfile(real_path) or os.path.islink(real_path):
        raise ApiError(404, "body_not_in_cas",
                       "body 未落 CAS（空体/超帽截断/中断捕获如实无字节）")
    data = open(real_path, "rb").read()
    if len(data) > WSW_HISTORY_BODY_CAP:
        raise ApiError(413, "body_too_large",
                       f"CAS body 超单响应帽 8MiB：{len(data)} 字节")
    actual = hashlib.sha256(data).hexdigest()
    if actual != expected_sha:
        raise ApiError(500, "body_integrity_mismatch",
                       f"CAS 完整性校验失败（expected {expected_sha[:12]}… got {actual[:12]}…）")
    return data


def _wsw_history_body(_conn, exchange_id: str, params) -> dict:
    """GET /api/wsw/history/{id}/body?direction=request|response：Body 按需
    （D3）；响应头带 x-wsw-body-sha256 校验头；单响应帽 8MiB 超帽 413。"""
    direction = params.get("direction", ["request"])[0]
    if direction not in ("request", "response"):
        raise ApiError(400, "bad_direction", f"direction 词表外：{direction!r}")
    conn = _wsw_ro_conn()
    try:
        _wsw_require_025(conn)
        row = _wsw_exchange_row_full(conn, exchange_id)
        uri = row.get(f"{direction}_body_uri")
        sha = row.get(f"{direction}_body_sha256")
        length = row.get(f"{direction}_body_len")
        mime = row.get(f"{direction}_mime") or "application/octet-stream"
        fidelity = row.get(f"{direction}_body_fidelity")
        if not uri or not sha:
            raise ApiError(404, "body_not_captured",
                           f"{direction} 体未捕获（fidelity={fidelity!r}，len={length!r}）")
        data = _wsw_cas_read(uri)
        return {
            "exchange_id": exchange_id,
            "direction": direction,
            "mime": mime,
            "len": len(data),
            "fidelity": fidelity,
            "sha256": sha,
            "encoding": "base64",
            "body": base64.b64encode(data).decode("ascii"),
        }, sha
    finally:
        conn.close()


def _wsw_history_patch(exchange_id: str, body: dict) -> dict:
    """PATCH /api/wsw/history/{id}：只接受 tags/notes 两字段（D7 写权面）；
    tags JSON 数组校验；exchange 行本身仍 Rust-only（W3-D7 分治表）。"""
    unknown = set(body.keys()) - {"tags", "notes"}
    if unknown:
        raise ApiError(400, "bad_patch_fields",
                       f"PATCH 只接受 tags/notes，多余字段：{sorted(unknown)}")
    tags = body.get("tags", None)
    notes = body.get("notes", "__unset__")
    tags_json = None
    if tags is not None:
        if not isinstance(tags, list) or not all(isinstance(t, str) for t in tags):
            raise ApiError(400, "bad_tags", "tags 必须为字符串数组")
        if len(tags) > 64 or any(len(t) > 128 for t in tags):
            raise ApiError(400, "bad_tags", "tags 项数/长度超帽（64 项 × 128 字符）")
        tags_json = json.dumps(tags, ensure_ascii=False)
    conn = _wsw_rw_conn()
    try:
        _wsw_require_025(conn)
        cur = conn.execute(
            "UPDATE wsw_exchange SET "
            "tags_json = COALESCE(?1, tags_json), "
            "notes = CASE WHEN ?2 = '__unset__' THEN notes ELSE ?2 END "
            "WHERE exchange_id=?3",
            (tags_json, notes, exchange_id))
        if cur.rowcount != 1:
            raise ApiError(404, "exchange_not_found", f"exchange 不存在：{exchange_id}")
        conn.commit()
    finally:
        conn.close()
    detail = _wsw_history_detail(None, exchange_id)
    return {"patched": True, "exchange": detail}


def _wsw_history_stats(_conn, _params) -> dict:
    """GET /api/wsw/status：retention 行数帽查询面（DESIGN §3.4——本批只落
    查询面，LRU 淘汰执行器留 retention 批，如实登记遗留）。"""
    conn = _wsw_ro_conn()
    try:
        _wsw_require_025(conn)
        exchange_count = conn.execute("SELECT COUNT(*) FROM wsw_exchange").fetchone()[0]
        blob_count = conn.execute("SELECT COUNT(*) FROM wsw_body_blob").fetchone()[0]
        blob_bytes = conn.execute("SELECT COALESCE(SUM(size_bytes),0) FROM wsw_body_blob").fetchone()[0]
        return {
            "exchange_rows": exchange_count,
            "exchange_row_cap": WSW_EXCHANGE_ROW_CAP,
            "exchange_row_cap_ratio": round(exchange_count / WSW_EXCHANGE_ROW_CAP, 4) if WSW_EXCHANGE_ROW_CAP else None,
            "body_blob_rows": blob_count,
            "body_blob_bytes": blob_bytes,
            "retention_executor": "本批未落（DESIGN §3.4 执行器留 retention 批；查询面已暴露）",
            "db": WSW_DB_PATH,
        }
    finally:
        conn.close()


# --- Repeater 面（tab/tab_version Python 直写；send 经 rp-wsw 子进程） ------

def _wsw_outbound_from_history(conn, exchange_id: str) -> dict:
    """History 行 → OutboundRequest 草稿（W3-D6.1 编辑态重建，非逐字节
    Wire 重放；fidelity=degraded_no_wire 头区无原始 wire）。"""
    row = _wsw_exchange_row_full(conn, exchange_id)
    if row["source"] not in ("proxy_capture", "import"):
        raise ApiError(400, "bad_source_for_rebuild",
                       f"source={row['source']} 行不做重建面（repeater 行走 outbound 重发）")
    authority = row.get("authority") or ""
    method = row.get("method") or "GET"
    path = row.get("path") or "/"
    scheme = row.get("scheme") or "http"
    headers = [{"name": h["name"], "value": h["value"]}
               for h in (row.get("request_headers") or [])]
    if not any(h["name"].lower() == "host" for h in headers) and authority:
        headers.insert(0, {"name": "Host", "value": authority})
    body_bytes = b""
    if row.get("request_body_sha256") and row.get("request_body_uri"):
        body_bytes = _wsw_cas_read(row["request_body_uri"])
    return {
        "method": method,
        "target": path,
        "version": "http/1.1",
        "headers": headers,
        "body": base64.b64encode(body_bytes).decode("ascii"),
        "trailers": [],
        "framing": "content_length",
        "_authority": authority,
        "_scheme": scheme,
        "_fidelity": "degraded_no_wire",
    }


def _wsw_tab_touch(conn, tab_id: str) -> None:
    conn.execute("UPDATE wsw_repeater_tab SET updated_at=? WHERE tab_id=?",
                 (wsw_iso_now(), tab_id))


def wsw_iso_now() -> str:
    """ISO8601 UTC 带毫秒（epoch_ms_to_iso 同宽格式；字典序=时间序）。"""
    import datetime as _dt
    return _dt.datetime.now(_dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.") \
        + f"{_dt.datetime.now(_dt.timezone.utc).microsecond // 1000:03d}Z"


def _wsw_next_version_no(conn, tab_id: str) -> int:
    row = conn.execute(
        "SELECT COALESCE(MAX(version_no)+1, 1) FROM wsw_repeater_tab_version WHERE tab_id=?",
        (tab_id,)).fetchone()
    return int(row[0])


def _wsw_append_version(conn, tab_id: str, request_json: str,
                        origin: str, source_exchange_id: str | None) -> int:
    """append-only 版本行落账（UNIQUE(tab_id,version_no) 锚；8MiB 帽）。"""
    if len(request_json) > 8_388_608:
        raise ApiError(413, "request_json_too_large", "request_json 超 8MiB 帽")
    if origin not in ("manual", "from_history", "restore", "send_snapshot"):
        raise ApiError(400, "bad_origin", f"origin 词表外：{origin!r}")
    version_no = _wsw_next_version_no(conn, tab_id)
    conn.execute(
        "INSERT INTO wsw_repeater_tab_version "
        "(tab_id, version_no, request_json, source_exchange_id, origin, created_at) "
        "VALUES (?,?,?,?,?,?)",
        (tab_id, version_no, request_json, source_exchange_id, origin, wsw_iso_now()))
    _wsw_tab_touch(conn, tab_id)
    return version_no


def _wsw_repeater_tab_create(body: dict) -> dict:
    title = (body.get("title") or "").strip() or "Untitled tab"
    session_id = body.get("session_id") or "wsw-ses-cli-0001"
    conn = _wsw_rw_conn()
    try:
        _wsw_require_025(conn)
        sess = conn.execute("SELECT session_id FROM wsw_session WHERE session_id=?",
                            (session_id,)).fetchone()
        if sess is None:
            raise ApiError(404, "session_not_found",
                           f"wsw_session 行不存在：{session_id}（listener 启动登记面）")
        tab_id = "wsw-rpt-{}-{}".format(
            int(time.time() * 1_000_000), os.getpid() % 0xffff)
        conn.execute(
            "INSERT INTO wsw_repeater_tab (tab_id, session_id, title, created_at, updated_at, closed_at) "
            "VALUES (?,?,?,?,?,NULL)", (tab_id, session_id, title, wsw_iso_now(), wsw_iso_now()))
        template = {"method": "GET", "target": "/", "version": "http/1.1",
                    "headers": [{"name": "Host", "value": "127.0.0.1"}],
                    "body": "", "trailers": [], "framing": "content_length"}
        version_no = _wsw_append_version(conn, tab_id,
                                         json.dumps(template, ensure_ascii=False), "manual", None)
        conn.commit()
    finally:
        conn.close()
    return {"tab_id": tab_id, "title": title, "session_id": session_id, "version_no": version_no}


def _wsw_repeater_tabs(_conn, _params) -> dict:
    conn = _wsw_ro_conn()
    try:
        _wsw_require_025(conn)
        rows = [dict(r) for r in conn.execute(
            "SELECT tab_id, session_id, title, created_at, updated_at FROM wsw_repeater_tab "
            "WHERE closed_at IS NULL ORDER BY updated_at DESC LIMIT 200")]
        for r in rows:
            latest = conn.execute(
                "SELECT version_no, origin FROM wsw_repeater_tab_version WHERE tab_id=? "
                "ORDER BY version_no DESC LIMIT 1", (r["tab_id"],)).fetchone()
            r["latest_version_no"] = latest["version_no"] if latest else None
            r["latest_origin"] = latest["origin"] if latest else None
            r["version_count"] = conn.execute(
                "SELECT COUNT(*) FROM wsw_repeater_tab_version WHERE tab_id=?",
                (r["tab_id"],)).fetchone()[0]
        return {"tabs": rows}
    finally:
        conn.close()


def _wsw_repeater_tab_detail(_conn, tab_id: str) -> dict:
    conn = _wsw_ro_conn()
    try:
        _wsw_require_025(conn)
        tab = conn.execute("SELECT tab_id, session_id, title, created_at, updated_at, closed_at "
                           "FROM wsw_repeater_tab WHERE tab_id=?", (tab_id,)).fetchone()
        if tab is None:
            raise ApiError(404, "tab_not_found", f"tab 不存在：{tab_id}")
        versions = [dict(r) for r in conn.execute(
            "SELECT version_no, origin, source_exchange_id, created_at, LENGTH(request_json) AS request_json_len "
            "FROM wsw_repeater_tab_version WHERE tab_id=? ORDER BY version_no DESC LIMIT 200",
            (tab_id,))]
        latest = conn.execute(
            "SELECT version_no, request_json FROM wsw_repeater_tab_version WHERE tab_id=? "
            "ORDER BY version_no DESC LIMIT 1", (tab_id,)).fetchone()
        return {"tab": dict(tab), "versions": versions,
                "latest_request_json": latest["request_json"] if latest else None,
                "latest_version_no": latest["version_no"] if latest else None}
    finally:
        conn.close()


def _wsw_repeater_tab_put_request(tab_id: str, body: dict) -> dict:
    """PUT tab request（W3-D8.3 编辑面）：落新 version 行（append-only，
    禁 UPDATE）——PUT 语义 = 编辑态快照追加，非行内更新。"""
    request_json = body.get("request_json")
    if isinstance(request_json, dict):
        request_json = json.dumps(request_json, ensure_ascii=False)
    if not isinstance(request_json, str) or not request_json.strip():
        raise ApiError(400, "bad_request_json", "request_json 必填（OutboundRequest 形状）")
    try:
        parsed = json.loads(request_json)
        if not isinstance(parsed, dict) or "method" not in parsed or "target" not in parsed:
            raise ValueError
    except (json.JSONDecodeError, ValueError):
        raise ApiError(400, "bad_request_json",
                       "request_json 非法（须含 method/target 的 OutboundRequest JSON）")
    origin = body.get("origin") or "manual"
    conn = _wsw_rw_conn()
    try:
        _wsw_require_025(conn)
        tab = conn.execute("SELECT tab_id, closed_at FROM wsw_repeater_tab WHERE tab_id=?",
                           (tab_id,)).fetchone()
        if tab is None:
            raise ApiError(404, "tab_not_found", f"tab 不存在：{tab_id}")
        if tab["closed_at"] is not None:
            raise ApiError(409, "tab_closed", f"tab 已关闭：{tab_id}")
        version_no = _wsw_append_version(conn, tab_id, request_json, origin, None)
        conn.commit()
    finally:
        conn.close()
    return {"tab_id": tab_id, "version_no": version_no, "origin": origin,
            "append_only": True, "note": "PUT = 新 version 行追加（表上无 UPDATE/DELETE 路径）"}


def _wsw_repeater_tab_patch(tab_id: str, body: dict) -> dict:
    """PATCH tab 控制行（title 重命名——tab 行级控制面，D7 小控制行 Python
    直写；version 行 append-only 不受影响）。"""
    unknown = set(body.keys()) - {"title"}
    if unknown:
        raise ApiError(400, "bad_patch_fields", f"tab PATCH 只接受 title，多余字段：{sorted(unknown)}")
    title = (body.get("title") or "").strip()
    if not title:
        raise ApiError(400, "bad_title", "title 非空必填")
    conn = _wsw_rw_conn()
    try:
        _wsw_require_025(conn)
        cur = conn.execute(
            "UPDATE wsw_repeater_tab SET title=?, updated_at=? WHERE tab_id=? AND closed_at IS NULL",
            (title, wsw_iso_now(), tab_id))
        if cur.rowcount != 1:
            raise ApiError(404, "tab_not_found_or_closed", f"tab 不存在或已关闭：{tab_id}")
        conn.commit()
    finally:
        conn.close()
    return {"patched": True, "tab_id": tab_id, "title": title}


def _wsw_repeater_tab_close(tab_id: str, _body: dict) -> dict:
    conn = _wsw_rw_conn()
    try:
        _wsw_require_025(conn)
        cur = conn.execute(
            "UPDATE wsw_repeater_tab SET closed_at=?, updated_at=? WHERE tab_id=? AND closed_at IS NULL",
            (wsw_iso_now(), wsw_iso_now(), tab_id))
        if cur.rowcount != 1:
            raise ApiError(404, "tab_not_found_or_closed", f"tab 不存在或已关闭：{tab_id}")
        conn.commit()
    finally:
        conn.close()
    return {"closed": True, "tab_id": tab_id}


def _wsw_repeater_tab_restore(tab_id: str, body: dict) -> dict:
    """版本回退 = append 语义（W3-D1）：restore N → 新 origin='restore' 行。"""
    version_no = body.get("version_no")
    if not isinstance(version_no, int) or version_no < 1:
        raise ApiError(400, "bad_version_no", "version_no 必须为正整数")
    conn = _wsw_rw_conn()
    try:
        _wsw_require_025(conn)
        src = conn.execute(
            "SELECT request_json FROM wsw_repeater_tab_version WHERE tab_id=? AND version_no=?",
            (tab_id, version_no)).fetchone()
        if src is None:
            raise ApiError(404, "version_not_found", f"版本不存在：{tab_id} v{version_no}")
        new_no = _wsw_append_version(conn, tab_id, src["request_json"], "restore", None)
        conn.commit()
    finally:
        conn.close()
    return {"tab_id": tab_id, "restored_from": version_no, "new_version_no": new_no}


def _wsw_send_to_repeater(exchange_id: str, body: dict) -> dict:
    """Send to Repeater（W3-D6）：编辑态重建 → tab 版本行 origin='from_history'
    + source_exchange_id 引用；无 tab_id 时新建 tab。UI 保真徽标明示
    degraded_no_wire（禁假成功，PLAN :482）。"""
    conn = _wsw_ro_conn()
    try:
        _wsw_require_025(conn)
        draft = _wsw_outbound_from_history(conn, exchange_id)
    finally:
        conn.close()
    request_json = json.dumps({k: v for k, v in draft.items() if not k.startswith("_")},
                              ensure_ascii=False)
    tab_id = body.get("tab_id")
    conn = _wsw_rw_conn()
    try:
        _wsw_require_025(conn)
        if not tab_id:
            tab = conn.execute("SELECT tab_id, session_id FROM wsw_repeater_tab WHERE closed_at IS NULL "
                               "ORDER BY updated_at DESC LIMIT 1").fetchone()
            if tab is None:
                tab_id = "wsw-rpt-{}-{}".format(int(time.time() * 1_000_000), os.getpid() % 0xffff)
                conn.execute(
                    "INSERT INTO wsw_repeater_tab (tab_id, session_id, title, created_at, updated_at, closed_at) "
                    "VALUES (?,?,?,?,?,NULL)",
                    (tab_id, draft.get("_session") or "wsw-ses-cli-0001",
                     f"History {exchange_id[:24]}", wsw_iso_now(), wsw_iso_now()))
            else:
                tab_id = tab["tab_id"]
        version_no = _wsw_append_version(conn, tab_id, request_json, "from_history", exchange_id)
        conn.commit()
    finally:
        conn.close()
    return {"tab_id": tab_id, "version_no": version_no, "source_exchange_id": exchange_id,
            "origin": "from_history", "rebuild_fidelity": "degraded_no_wire",
            "note": "重建自 History：头序/绝对形式不保证逐字节（W3-D6.2）"}


def _wsw_spawn_send(body: dict) -> dict:
    """POST /api/wsw/repeater/send：版本行 request_json 落盘 → rp-wsw send
    子进程 spawn（Rust-First 发送事实面；W3-D4.6）——send 行 pending/sending/
    终态由子命令自落，本面零直连 send 行写。"""
    tab_id = body.get("tab_id")
    if not tab_id:
        raise ApiError(400, "bad_request", "tab_id 必填")
    if not os.path.isfile(RP_WSW_BIN):
        raise ApiError(503, "rp_wsw_bin_missing",
                       f"rp-wsw 二进制不存在：{RP_WSW_BIN}（cargo build -p wsw-runtime --bin rp-wsw）")
    conn = _wsw_ro_conn()
    try:
        _wsw_require_025(conn)
        if body.get("version_no"):
            ver = conn.execute(
                "SELECT version_no, request_json FROM wsw_repeater_tab_version "
                "WHERE tab_id=? AND version_no=?", (tab_id, body["version_no"])).fetchone()
        else:
            ver = conn.execute(
                "SELECT version_no, request_json FROM wsw_repeater_tab_version "
                "WHERE tab_id=? ORDER BY version_no DESC LIMIT 1", (tab_id,)).fetchone()
        if ver is None:
            raise ApiError(404, "version_not_found", f"tab 无版本行：{tab_id}")
        tab = conn.execute("SELECT session_id FROM wsw_repeater_tab WHERE tab_id=?",
                           (tab_id,)).fetchone()
        session_id = tab["session_id"] if tab else "wsw-ses-cli-0001"
    finally:
        conn.close()
    send_id = "wsw-snd-{}-{}".format(int(time.time() * 1_000_000), os.getpid() % 0xffff)
    os.makedirs(WSW_STATE_DIR, exist_ok=True)
    request_path = os.path.join(WSW_STATE_DIR, f"send-{send_id}.request.json")
    with open(request_path, "w", encoding="utf-8") as fh:
        fh.write(ver["request_json"])
    policy_path = None
    if body.get("policy"):
        policy_path = os.path.join(WSW_STATE_DIR, f"send-{send_id}.policy.json")
        with open(policy_path, "w", encoding="utf-8") as fh:
            fh.write(json.dumps(body["policy"], ensure_ascii=False))
    pid_file = os.path.join(WSW_STATE_DIR, f"send-{send_id}.pid")
    cmd = [RP_WSW_BIN, "send",
           "--db", WSW_DB_PATH,
           "--session-id", session_id,
           "--tab-id", tab_id,
           "--send-id", send_id,
           "--version-no", str(ver["version_no"]),
           "--request-json", request_path,
           "--pid-file", pid_file] + (["--policy", policy_path] if policy_path else [])
    with open(WSW_LISTENER_LOG, "ab") as log:
        proc = subprocess.Popen(cmd, stdout=log, stderr=log, cwd=REPO_ROOT,
                                start_new_session=True)
    return {"send_id": send_id, "pid": proc.pid, "tab_id": tab_id,
            "version_no": ver["version_no"], "session_id": session_id,
            "status_url": f"/api/wsw/repeater/send-status?send_id={send_id}"}


def _wsw_send_status(_conn, params) -> dict:
    """GET /api/wsw/repeater/send-status：send 行只读（六态 + 产出引用）。

    滞留检测（修订批 F3，只读提示不写行——W3-D7 send 行写权 Rust-only）：
    pending/sending 行若子进程已不在（pid 文件可读但进程已死；或 pid 文件缺
    且行龄 > 30s——spawn 后 pid 落盘前的毫秒级窗口不误报），标 stale 提示。
    背景：cancel 的 SIGTERM 5s 等待超时走 SIGKILL 兜底，子进程无机会落
    cancelled，行永久滞留中间态且 advance_send 的写权面（子进程）已死，本端
    点将其显性化；滞留行推进（sweeper/对账）留 retention 批收口（批次报告
    G 节登记）。"""
    send_id = params.get("send_id", [""])[0]
    if not send_id:
        raise ApiError(400, "bad_request", "send_id 必填")
    conn = _wsw_ro_conn()
    try:
        _wsw_require_025(conn)
        row = conn.execute("SELECT * FROM wsw_repeater_send WHERE send_id=?", (send_id,)).fetchone()
        if row is None:
            raise ApiError(404, "send_not_found", f"send 行不存在：{send_id}")
        out = dict(row)
        if out.get("redirect_chain_json"):
            try:
                out["redirect_chain"] = json.loads(out.pop("redirect_chain_json"))
            except json.JSONDecodeError:
                out["redirect_chain"] = []
        else:
            out.pop("redirect_chain_json", None)
            out["redirect_chain"] = []
        if out.get("state") in ("pending", "sending"):
            stale = False
            pid_file = os.path.join(WSW_STATE_DIR, f"send-{send_id}.pid")
            try:
                with open(pid_file, "r", encoding="utf-8") as fh:
                    pid = int(fh.read().strip())
                stale = not _wsw_listener_alive(pid)
            except (FileNotFoundError, ValueError, OSError):
                # pid 文件缺失：要么已终止（cancel unlink / rp-wsw 退出位），
                # 要么 spawn 窗口未落盘——行龄 > 30s 才判滞留（防误报）。
                stale = _wsw_iso_age_seconds(out.get("created_at") or "") > 30.0
            if stale:
                out["stale"] = True
                out["stale_note"] = (
                    "send 行滞留中间态且子进程已不在（SIGTERM 5s 超时 SIGKILL "
                    "兜底路径无落终态机会；行推进收口留 retention 批）"
                )
        return out
    finally:
        conn.close()


def _wsw_iso_age_seconds(iso: str) -> float:
    """ISO8601 UTC 带毫秒（epoch_ms_to_iso 同宽格式）→ 距今秒数；解析失败 0。"""
    import datetime as _dt
    try:
        dt = _dt.datetime.strptime(iso, "%Y-%m-%dT%H:%M:%S.%fZ").replace(
            tzinfo=_dt.timezone.utc)
        return time.time() - dt.timestamp()
    except (ValueError, AttributeError):
        return 0.0


def _wsw_send_cancel(body: dict) -> dict:
    """POST /api/wsw/repeater/cancel：SIGTERM 子进程（graceful → cancelled
    终态；W3-D4.5）。

    已知缺口（修订批 F3）：SIGTERM 后 5s 未死即 SIGKILL——子进程无机会落
    cancelled，send 行永久滞留 sending 态（六态收敛缺口）。滞留态由
    send-status 读面 stale 提示显性化（本面不代写 send 行——W3-D7 写权
    Rust-only）；行推进收口留 retention 批（批次报告 G 节登记）。"""
    send_id = body.get("send_id")
    if not send_id:
        raise ApiError(400, "bad_request", "send_id 必填")
    pid_file = os.path.join(WSW_STATE_DIR, f"send-{send_id}.pid")
    try:
        with open(pid_file, "r", encoding="utf-8") as fh:
            pid = int(fh.read().strip())
    except (FileNotFoundError, ValueError):
        return {"cancelled": False, "note": "pid 文件不存在（发送已结束或未运行）"}
    try:
        os.kill(pid, signal.SIGTERM)
    except ProcessLookupError:
        return {"cancelled": False, "note": "进程已不存在"}
    for _ in range(50):
        if not _wsw_listener_alive(pid):
            break
        time.sleep(0.1)
    else:
        os.kill(pid, signal.SIGKILL)
    try:
        os.unlink(pid_file)
    except OSError:
        pass
    return {"cancelled": True, "send_id": send_id, "pid": pid,
            "note": "SIGTERM graceful：子命令落 cancelled 终态"}


def _wsw_send_list(_conn, params) -> dict:
    tab_id = params.get("tab_id", [""])[0]
    if not tab_id:
        raise ApiError(400, "bad_request", "tab_id 必填")
    conn = _wsw_ro_conn()
    try:
        _wsw_require_025(conn)
        rows = []
        for r in conn.execute(
                "SELECT send_id, tab_id, version_no, exchange_id, state, error_code, "
                "response_status, response_body_len, response_mime, remote_ip, "
                "redirect_chain_json, duration_ms, ttfb_ms, started_at, completed_at, created_at "
                "FROM wsw_repeater_send WHERE tab_id=? ORDER BY created_at DESC LIMIT 200",
                (tab_id,)):
            row = dict(r)
            if row.get("redirect_chain_json"):
                try:
                    row["redirect_chain"] = json.loads(row.pop("redirect_chain_json"))
                except json.JSONDecodeError:
                    row["redirect_chain"] = []
            else:
                row.pop("redirect_chain_json", None)
                row["redirect_chain"] = []
            rows.append(row)
        return {"sends": rows, "tab_id": tab_id}
    finally:
        conn.close()


# ---------------------------------------------------------------------------
# WSW-4 Fuzzer 控制面（D8 最小四端点）：POST /api/wsw/fuzz/jobs（spec 校验
# + spawn rp-wsw fuzz 子进程）/ GET /api/wsw/fuzz/jobs（列表）/ GET
# /api/wsw/fuzz/jobs/{id}（job+case 计数）/ POST /api/wsw/fuzz/jobs/{id}/
# cancel（SIGTERM）。job/case 行写权 = Rust 子进程独占（W3-D7 分治延续）；
# 读面 _wsw_ro_conn（mode=ro + query_only）；web/** 零 diff——端点先行，
# UI 批零后端改动接页。
# ---------------------------------------------------------------------------

def _wsw_require_028(conn: sqlite3.Connection) -> None:
    """028 水位守卫（wsw_fuzz 两表在场；缺 → 503 可诊断）。"""
    names = {r[0] for r in conn.execute(
        "SELECT name FROM sqlite_master WHERE type='table' AND name IN "
        "('wsw_fuzz_job','wsw_fuzz_case')")}
    if not {"wsw_fuzz_job", "wsw_fuzz_case"}.issubset(names):
        raise ApiError(503, "wsw_028_not_applied",
                       "WSW 库未含 028 fuzz 两表（rp-wsw db migrate 至 028）")


def _wsw_fuzz_validate_spec(spec) -> str:
    """spec 最小校验（结构面；逐字段预检权威面在 rp-wsw 子进程 Rust 侧）。
    返回规范化 spec JSON 串；非法 → 400 fuzz_spec_invalid。"""
    if not isinstance(spec, dict):
        raise ApiError(400, "fuzz_spec_invalid", "spec 必须为 JSON 对象")
    req = spec.get("request")
    if not isinstance(req, dict):
        raise ApiError(400, "fuzz_spec_invalid", "spec.request 必填（OutboundRequest JSON）")
    budget = spec.get("budget")
    if not isinstance(budget, dict):
        raise ApiError(400, "fuzz_spec_invalid",
                       "spec.budget 必填（无显式 budget = 拒绝，D5 fail-closed）")
    mr = budget.get("max_requests")
    if not isinstance(mr, int) or isinstance(mr, bool) or mr < 1:
        raise ApiError(400, "fuzz_spec_invalid", "budget.max_requests 必须为 >=1 整数")
    mc = budget.get("max_concurrency", 2)
    if not isinstance(mc, int) or isinstance(mc, bool) or mc < 1:
        raise ApiError(400, "fuzz_spec_invalid", "budget.max_concurrency 必须为 >=1 整数")
    mode = spec.get("mode")
    if mode not in ("single", "cartesian", "zip"):
        raise ApiError(400, "fuzz_spec_invalid",
                       f"spec.mode 必须为 single/cartesian/zip：{mode!r}")
    payloads = spec.get("payloads")
    if not isinstance(payloads, list):
        raise ApiError(400, "fuzz_spec_invalid",
                        "spec.payloads 必须为数组（元素数 = 位置总数——marker+selector；"
                        "零位置 job 允许空数组；逐项预检权威面在 rp-wsw Rust 侧）")
    for p in payloads:
        if not isinstance(p, dict) or "type" not in p:
            raise ApiError(400, "fuzz_spec_invalid", "payloads 项必须为 {type,...} 对象")
    positions = spec.get("positions", [])
    if not isinstance(positions, list):
        raise ApiError(400, "fuzz_spec_invalid", "spec.positions 必须为数组")
    return json.dumps(spec, ensure_ascii=False)


def _wsw_fuzz_job_create(body: dict) -> dict:
    """POST /api/wsw/fuzz/jobs：spec 落盘 → rp-wsw fuzz 子进程 spawn
    （W3-D7 send spawn 先例 rp_server.py:4067 同型；job_id Python 侧生成
    形态 = wsw-fzj-<us>-<pid>，行登记由子进程 Rust 侧完成）。"""
    session_id = body.get("session_id") or "wsw-ses-cli-0001"
    if not os.path.isfile(RP_WSW_BIN):
        raise ApiError(503, "rp_wsw_bin_missing",
                       f"rp-wsw 二进制不存在：{RP_WSW_BIN}（cargo build -p wsw-runtime --bin rp-wsw）")
    spec_json = _wsw_fuzz_validate_spec(body.get("spec"))
    job_id = "wsw-fzj-{}-{}".format(int(time.time() * 1_000_000), os.getpid() % 0xffff)
    os.makedirs(WSW_STATE_DIR, exist_ok=True)
    spec_path = os.path.join(WSW_STATE_DIR, f"fuzz-{job_id}.spec.json")
    with open(spec_path, "w", encoding="utf-8") as fh:
        fh.write(spec_json)
    pid_file = os.path.join(WSW_STATE_DIR, f"fuzz-{job_id}.pid")
    cmd = [RP_WSW_BIN, "fuzz",
           "--db", WSW_DB_PATH,
           "--session-id", session_id,
           "--job-id", job_id,
           "--spec-json", spec_path,
           "--pid-file", pid_file]
    with open(WSW_LISTENER_LOG, "ab") as log:
        proc = subprocess.Popen(cmd, stdout=log, stderr=log, cwd=REPO_ROOT,
                                start_new_session=True)
    return {"job_id": job_id, "pid": proc.pid, "session_id": session_id,
            "status_url": f"/api/wsw/fuzz/jobs/{job_id}"}


_WSW_FUZZ_JOB_COLUMNS = (
    "job_id, session_id, listener_id, state, estimated_requests, max_requests, "
    "max_concurrency, rate_window_ms, rate_max_requests, min_request_interval_ms, "
    "max_duration_ms, baseline_case_id, trace_id, task_id, evidence_id, "
    "started_at, completed_at, duration_ms, error_code, created_at"
)
_WSW_FUZZ_CASE_COLUMNS = (
    "case_id, job_id, ordinal, state, payload_json, payload_sha256, "
    "request_outbound_sha256, exchange_id, response_status, response_len, "
    "response_sha256, response_mime, duration_ms, ttfb_ms, match_hits_json, "
    "diff_class, similarity, error_code, started_at, completed_at, created_at"
)


def _wsw_fuzz_case_counts(conn, job_id: str) -> dict:
    counts = {}
    for r in conn.execute(
            "SELECT state, COUNT(*) FROM wsw_fuzz_case WHERE job_id=? GROUP BY state",
            (job_id,)):
        counts[r[0]] = r[1]
    return counts


def _wsw_fuzz_jobs_list(_conn, params) -> dict:
    """GET /api/wsw/fuzz/jobs：job 列表（只读；session 过滤可选；各态 case
    计数聚合）。"""
    session_id = params.get("session_id", [""])[0]
    limit_raw = params.get("limit", ["100"])[0]
    try:
        limit = int(limit_raw)
    except ValueError:
        raise ApiError(400, "bad_limit", f"limit 非整数：{limit_raw!r}")
    if not (1 <= limit <= 500):
        raise ApiError(400, "limit_exceeds_cap", f"limit 越界（1..500）：{limit}")
    conn = _wsw_ro_conn()
    try:
        _wsw_require_028(conn)
        rows = []
        if session_id:
            cur = conn.execute(
                f"SELECT {_WSW_FUZZ_JOB_COLUMNS} FROM wsw_fuzz_job WHERE session_id=? "
                "ORDER BY created_at DESC, job_id DESC LIMIT ?", (session_id, limit))
        else:
            cur = conn.execute(
                f"SELECT {_WSW_FUZZ_JOB_COLUMNS} FROM wsw_fuzz_job "
                "ORDER BY created_at DESC, job_id DESC LIMIT ?", (limit,))
        for r in cur:
            row = dict(r)
            row["case_counts"] = _wsw_fuzz_case_counts(conn, row["job_id"])
            rows.append(row)
        return {"jobs": rows, "limit": limit}
    finally:
        conn.close()


def _wsw_fuzz_job_detail(job_id: str) -> dict:
    """GET /api/wsw/fuzz/jobs/{id}：job 行 + 各态 case 计数 + case 列表
    （上限 500；禁大列 spec_json——按需另行）。"""
    conn = _wsw_ro_conn()
    try:
        _wsw_require_028(conn)
        job = conn.execute(
            f"SELECT {_WSW_FUZZ_JOB_COLUMNS} FROM wsw_fuzz_job WHERE job_id=?",
            (job_id,)).fetchone()
        if job is None:
            raise ApiError(404, "job_not_found", f"fuzz job 不存在：{job_id}")
        out = dict(job)
        out["case_counts"] = _wsw_fuzz_case_counts(conn, job_id)
        cases = []
        for r in conn.execute(
                f"SELECT {_WSW_FUZZ_CASE_COLUMNS} FROM wsw_fuzz_case WHERE job_id=? "
                "ORDER BY ordinal LIMIT 500", (job_id,)):
            cases.append(dict(r))
        out["cases"] = cases
        return out
    finally:
        conn.close()


def _wsw_fuzz_job_cancel(job_id: str, body: dict) -> dict:
    """POST /api/wsw/fuzz/jobs/{id}/cancel：SIGTERM 子进程（graceful →
    CANCELLING→CANCELLED；在途 case 等终态落行）；5s 未死 SIGKILL 兜底
    （_wsw_send_cancel 先例同型；SIGKILL 路径 job 行滞留终态收敛缺口与
    W3-F3 同源——批次报告如实登记）。"""
    del body  # 预留 confirm 语义位
    pid_file = os.path.join(WSW_STATE_DIR, f"fuzz-{job_id}.pid")
    try:
        with open(pid_file, "r", encoding="utf-8") as fh:
            pid = int(fh.read().strip())
    except (FileNotFoundError, ValueError):
        return {"cancelled": False, "note": "pid 文件不存在（job 已结束或未运行）"}
    try:
        os.kill(pid, signal.SIGTERM)
    except ProcessLookupError:
        return {"cancelled": False, "note": "进程已不存在"}
    for _ in range(50):
        if not _wsw_listener_alive(pid):
            break
        time.sleep(0.1)
    else:
        os.kill(pid, signal.SIGKILL)
    try:
        os.unlink(pid_file)
    except OSError:
        pass
    return {"cancelled": True, "job_id": job_id, "pid": pid,
            "note": "SIGTERM graceful：JobRunner CANCELLING→CANCELLED（在途 case 等终态）"}


def _wsw_history_send_to_repeater(exchange_id: str, body: dict) -> dict:
    return _wsw_send_to_repeater(exchange_id, body)


# ---------------------------------------------------------------------------
# WSW-5/6 独立入口面（D4/D5/D6/D7 七端点）：GET /api/wsw/ws/frames（游标
# 分页 W3-D3 协议复用 + conn/opcode/direction 过滤）/ GET
# /api/wsw/ws/frames/{id}（帧详情含 CAS payload 回读）/ POST
# /api/wsw/ws/replay（帧重放——rp-wsw ws replay 子进程委派）/ POST
# /api/wsw/decode（Decoder 变换链——rp-wsw decode 子进程委派）/ POST
# /api/wsw/compare（Comparer——rp-wsw compare 子进程委派）/ GET
# /api/wsw/passive/hits（命中游标分页）/ GET /api/wsw/passive/rules（规则
# 注册表只读投影）。
#
# 红线（D4/红线 1/3）：全部挂既有 /api/ 分支 + Bearer 鉴权同面（do_POST
# /api/wsw/ 分支既有 require_auth + AUTH_ENABLED 强制），单端口零新端口零
# 第二事件面；读面 _wsw_ro_conn（mode=ro + query_only）；写面 = rp-wsw
# 子进程 Rust-only（零直连 SQL 写——红线 3 subprocess 委派纪律）；SSE 面
# 零改动（D9 语义不重叠裁决）。规则投影 = passive.rs 注册表只读镜像
# （PASSIVE_RULES.py 侧静态词表，selftest_wsw56.sh 与 passive.rs 词表逐条
# 对账钉住漂移——单源 = Rust 注册表，投影变更必须同批随更）。
# ---------------------------------------------------------------------------

_WSW_WS_FRAME_COLUMNS = (
    "frame_id, connection_exchange_id, direction, sequence_no, opcode, payload_len, "
    "payload_body_sha256, payload_body_uri, payload_body_len, payload_body_fidelity, "
    "masked, captured_at, scope_decision"
)
_WSW_WS_FRAME_FILTER_KEYS = ("connection_exchange_id", "opcode", "direction")
_WSW_PASSIVE_HIT_COLUMNS = (
    "hit_id, exchange_id, listener_id, rule_id, rule_version, severity, "
    "match_detail_json, created_at"
)
_WSW_PASSIVE_HIT_FILTER_KEYS = ("exchange_id", "rule_id", "severity")

# 规则注册表只读投影（单源 = crates/wsw-runtime/src/passive.rs PASSIVE_RULES
# 14 规则逐字同源；WSW-7 Provider 接线禁第二注册表——判据 12 词形）。
_WSW_PASSIVE_RULES_PROJECTION = [
    {"rule_id": "missing_header_strict_transport_security", "rule_version": 1, "severity": "low", "class": "missing_security_header", "description": "HTTPS 响应缺失 Strict-Transport-Security 头"},
    {"rule_id": "missing_header_content_security_policy", "rule_version": 1, "severity": "low", "class": "missing_security_header", "description": "响应缺失 Content-Security-Policy 头"},
    {"rule_id": "missing_header_x_content_type_options", "rule_version": 1, "severity": "low", "class": "missing_security_header", "description": "响应缺失 X-Content-Type-Options 头"},
    {"rule_id": "missing_header_x_frame_options", "rule_version": 1, "severity": "info", "class": "missing_security_header", "description": "响应缺失 X-Frame-Options 头"},
    {"rule_id": "cookie_missing_secure", "rule_version": 1, "severity": "medium", "class": "cookie_attribute", "description": "Set-Cookie 缺 Secure 属性"},
    {"rule_id": "cookie_missing_httponly", "rule_version": 1, "severity": "low", "class": "cookie_attribute", "description": "Set-Cookie 缺 HttpOnly 属性"},
    {"rule_id": "cookie_missing_samesite", "rule_version": 1, "severity": "low", "class": "cookie_attribute", "description": "Set-Cookie 缺 SameSite 属性"},
    {"rule_id": "info_leak_server_version", "rule_version": 1, "severity": "info", "class": "info_leak", "description": "Server 头携带版本号迹象（值含 /<digits>）"},
    {"rule_id": "info_leak_x_powered_by", "rule_version": 1, "severity": "info", "class": "info_leak", "description": "X-Powered-By 头在场"},
    {"rule_id": "info_leak_via_header", "rule_version": 1, "severity": "info", "class": "info_leak", "description": "Via 头在场（代理链路暴露）"},
    {"rule_id": "redirect_cross_origin", "rule_version": 1, "severity": "medium", "class": "abnormal_redirect", "description": "3xx Location 跨源（绝对 URL host 与请求 authority 不一致）"},
    {"rule_id": "redirect_scheme_downgrade", "rule_version": 1, "severity": "medium", "class": "abnormal_redirect", "description": "HTTPS 响应 Location 降级 http://"},
    {"rule_id": "config_permissive_cors", "rule_version": 1, "severity": "medium", "class": "common_config", "description": "Access-Control-Allow-Origin: * 全放行"},
    {"rule_id": "config_set_cookie_cacheable", "rule_version": 1, "severity": "low", "class": "common_config", "description": "Set-Cookie 响应缺 Cache-Control: no-store"},
]


def _wsw_require_030(conn: sqlite3.Connection) -> None:
    """030 水位守卫（wsw_ws_frame/wsw_passive_hit 两表在场；缺 → 503 可诊断）。"""
    names = {r[0] for r in conn.execute(
        "SELECT name FROM sqlite_master WHERE type='table' AND name IN "
        "('wsw_ws_frame','wsw_passive_hit')")}
    if not {"wsw_ws_frame", "wsw_passive_hit"}.issubset(names):
        raise ApiError(503, "wsw_030_not_applied",
                       "WSW 库未含 030 帧面两表（rp-wsw db migrate 至 030）")


def _wsw_ws_frame_filters(params: dict) -> tuple:
    """WS 帧列表过滤参数解析（D4）：conn/opcode/direction 三键；返回
    (where_sql, args, normalized)。"""
    norm = {}
    conds, args = [], []
    for key in _WSW_WS_FRAME_FILTER_KEYS:
        raw = params.get(key, [""])[0]
        if raw == "" or raw is None:
            continue
        norm[key] = raw
    if "connection_exchange_id" in norm:
        conds.append("connection_exchange_id = ?")
        args.append(norm["connection_exchange_id"])
    if "opcode" in norm:
        if norm["opcode"] not in ("text", "binary", "ping", "pong", "close"):
            raise ApiError(400, "bad_filter",
                           f"opcode 词表外（text/binary/ping/pong/close）：{norm['opcode']!r}")
        conds.append("opcode = ?")
        args.append(norm["opcode"])
    if "direction" in norm:
        if norm["direction"] not in ("client_to_server", "server_to_client"):
            raise ApiError(400, "bad_filter",
                           f"direction 词表外（client_to_server/server_to_client）：{norm['direction']!r}")
        conds.append("direction = ?")
        args.append(norm["direction"])
    where = (" WHERE " + " AND ".join(conds)) if conds else ""
    return where, args, norm


def _wsw_ws_frames_list(_conn, params) -> dict:
    """GET /api/wsw/ws/frames：游标分页（captured_at DESC, frame_id DESC；
    W3-D3 协议复用——cursor 指纹守卫 filter_cursor_mismatch 400 负例承载）。"""
    conn = _wsw_ro_conn()
    try:
        _wsw_require_030(conn)
        where, args, norm = _wsw_ws_frame_filters(params)
        fingerprint = _wsw_filter_fingerprint(norm)
        limit_raw = params.get("limit", [""])[0]
        if limit_raw == "":
            limit = WSW_LIST_LIMIT_DEFAULT
        else:
            try:
                limit = int(limit_raw)
            except ValueError:
                raise ApiError(400, "bad_limit", f"limit 非整数：{limit_raw!r}")
        if not (1 <= limit <= WSW_LIST_LIMIT_CAP):
            raise ApiError(400, "limit_exceeds_cap",
                           f"limit 越界（1..{WSW_LIST_LIMIT_CAP}）：{limit}")
        cursor_raw = params.get("cursor", [""])[0]
        cursor_sql, cursor_args = "", []
        if cursor_raw:
            cur = _wsw_cursor_decode(cursor_raw)
            if cur["f"] != fingerprint:
                raise ApiError(400, "filter_cursor_mismatch",
                               "过滤参数与 cursor 签发时不一致（漏行/重行防线，D3 指纹守卫）")
            # 无过滤 where="" 时游标条件用 WHERE 起头（history 端点
            # base_where/global_where 分形态同款——500 根因修复）。
            cursor_kw = " AND " if where else " WHERE "
            cursor_sql = (f"{cursor_kw}(captured_at < ? OR (captured_at = ? AND frame_id < ?))")
            cursor_args = [cur["t"], cur["t"], cur["id"]]
        sql = (f"SELECT {_WSW_WS_FRAME_COLUMNS} FROM wsw_ws_frame{where}{cursor_sql} "
               "ORDER BY captured_at DESC, frame_id DESC LIMIT ?")
        sql_args = args + cursor_args + [limit + 1]
        rows = [dict(r) for r in conn.execute(sql, sql_args)]
        has_more = len(rows) > limit
        rows = rows[:limit]
        next_cursor = ""
        if has_more and rows:
            last = rows[-1]
            next_cursor = _wsw_cursor_encode(last["captured_at"] or "", last["frame_id"], fingerprint)
        total = conn.execute("SELECT COUNT(*) FROM wsw_ws_frame").fetchone()[0]
        return {"rows": rows, "next_cursor": next_cursor, "has_more": has_more,
                "total": total, "limit": limit, "fingerprint": fingerprint}
    finally:
        conn.close()


def _wsw_ws_frame_detail(frame_id: str, params: dict) -> dict:
    """GET /api/wsw/ws/frames/{id}：帧详情（CAS payload 按需回读 base64，
    payload=1 查询参数控制——D3 按需纪律与 history body 同型）。"""
    conn = _wsw_ro_conn()
    try:
        _wsw_require_030(conn)
        rows = [dict(r) for r in conn.execute(
            f"SELECT {_WSW_WS_FRAME_COLUMNS} FROM wsw_ws_frame WHERE frame_id=?", (frame_id,))]
        if not rows:
            raise ApiError(404, "frame_not_found", f"帧不存在：{frame_id}")
        row = rows[0]
    finally:
        conn.close()
    if params.get("payload", [""])[0] in ("1", "true") and row.get("payload_body_uri"):
        data = _wsw_cas_read(row["payload_body_uri"])
        row["payload_encoding"] = "base64"
        row["payload"] = base64.b64encode(data).decode("ascii")
    return row


def _wsw_rp_wsw_json(args: list, timeout_s: int = 30) -> dict:
    """rp-wsw 子进程委派（JSON stdout 契约；stderr 进日志面）。零直连 SQL
    写——红线 3 subprocess 纪律（decode/compare/replay 三写面同型）。"""
    if not os.path.isfile(RP_WSW_BIN):
        raise ApiError(503, "rp_wsw_bin_missing",
                       f"rp-wsw 二进制不存在：{RP_WSW_BIN}（cargo build -p wsw-runtime --bin rp-wsw）")
    try:
        proc = subprocess.run([RP_WSW_BIN] + args, capture_output=True,
                              text=True, timeout=timeout_s, cwd=REPO_ROOT)
    except subprocess.TimeoutExpired:
        raise ApiError(504, "rp_wsw_timeout", f"rp-wsw 子进程超时（>{timeout_s}s）")
    if proc.returncode != 0:
        # stderr 末行 = rp-wsw error 面（JSON 摘要已在 stdout——子进程失败
        # 词形回传，不吞不伪装）。
        detail = (proc.stderr.strip().splitlines() or [""])[-1] or proc.stdout.strip()[-300:]
        raise ApiError(400, "rp_wsw_failed", detail or f"rp-wsw exit {proc.returncode}")
    for line in reversed(proc.stdout.strip().splitlines()):
        try:
            return json.loads(line)
        except json.JSONDecodeError:
            continue
    raise ApiError(500, "rp_wsw_bad_output", "rp-wsw stdout 无 JSON 行")


def _wsw_ws_replay(body: dict) -> dict:
    """POST /api/wsw/ws/replay：帧重放（rp-wsw ws replay 子进程；--payload
    编辑态 / 原样两态；scope 闸在子进程内前置——闸外 exit 3 + scope_blocked
    词形回传 403）。"""
    frame_id = body.get("frame_id")
    if not isinstance(frame_id, str) or not frame_id.startswith("wsw-fr-"):
        raise ApiError(400, "bad_frame_id", f"frame_id 必须为 wsw-fr- 前缀：{frame_id!r}")
    args = ["ws", "replay", "--db", WSW_DB_PATH, "--frame-id", frame_id,
            "--artifacts-root", WSW_ARTIFACTS_ROOT, "--echo-timeout", "3"]
    if body.get("payload") is not None:
        if not isinstance(body["payload"], str):
            raise ApiError(400, "bad_payload", "payload 必须为字符串")
        args += ["--payload", body["payload"]]
    if body.get("binary_hex") is not None:
        if not isinstance(body["binary_hex"], str):
            raise ApiError(400, "bad_binary_hex", "binary_hex 必须为 hex 字符串")
        args += ["--binary-hex", body["binary_hex"]]
    if body.get("target") is not None:
        if not isinstance(body["target"], str):
            raise ApiError(400, "bad_target", "target 必须为 ws:// URL 字符串")
        args += ["--target", body["target"]]
    session_id = body.get("session_id") or "wsw-ses-cli-0001"
    args += ["--session-id", session_id]
    try:
        return _wsw_rp_wsw_json(args, timeout_s=30)
    except ApiError as exc:
        if exc.code == "rp_wsw_failed":
            raise ApiError(403, "replay_rejected", exc.message)
        raise


_DECODER_OP_WORDS = (
    "url_encode", "url_decode", "b64_encode", "b64_decode", "b64url_encode",
    "b64url_decode", "hex_encode", "hex_decode", "html_entity_encode",
    "html_entity_decode", "unicode_escape", "unicode_unescape", "json_pretty",
    "json_compact", "json_validate", "jwt_decode", "sha256",
)


def _wsw_decode(body: dict) -> dict:
    """POST /api/wsw/decode：Decoder 变换链（rp-wsw decode 子进程委派；
    词表 = decoder.rs DECODER_OPS 17 op——Gzip/Deflate/Brotli 裁剪面词表外
    400）。"""
    ops = body.get("ops")
    if not isinstance(ops, list) or not ops or not all(isinstance(o, str) for o in ops):
        raise ApiError(400, "bad_ops", "ops 必须为非空字符串数组（词表 decoder.rs DECODER_OPS）")
    for o in ops:
        if o not in _DECODER_OP_WORDS:
            raise ApiError(400, "bad_ops",
                           f"op 词表外：{o!r}（Gzip/Deflate/Brotli 解压面本批裁剪——D5 登记项）")
    if "input" in body:
        if not isinstance(body["input"], str):
            raise ApiError(400, "bad_input", "input 必须为字符串")
        args = ["decode", "--input", body["input"], "--ops", ",".join(ops)]
    elif "input_base64" in body:
        if not isinstance(body["input_base64"], str):
            raise ApiError(400, "bad_input", "input_base64 必须为 base64 字符串")
        args = ["decode", "--input-base64", body["input_base64"], "--ops", ",".join(ops)]
    else:
        raise ApiError(400, "bad_input", "须提供 input 或 input_base64")
    return _wsw_rp_wsw_json(args, timeout_s=15)


def _wsw_compare(body: dict) -> dict:
    """POST /api/wsw/compare：Comparer（rp-wsw compare 子进程委派；四面
    text/json/header/hex + regex 忽略维；比较对象 = 文本 / exchange Body /
    帧 payload——CAS 源由子进程经 WSW_DB_PATH + WSW_ARTIFACTS_ROOT 回读）。"""
    mode = body.get("mode") or "text"
    if mode not in ("text", "json", "header", "hex"):
        raise ApiError(400, "bad_mode", f"mode 词表外（text/json/header/hex）：{mode!r}")

    def side_args(side: str) -> list:
        spec = body.get(side)
        if not isinstance(spec, dict):
            raise ApiError(400, f"bad_{side}", f"{side} 必须为对象（text/exchange_id/frame_id 三形）")
        if "text" in spec:
            if not isinstance(spec["text"], str):
                raise ApiError(400, f"bad_{side}", f"{side}.text 必须为字符串")
            return [f"--{side}", spec["text"]]
        if "exchange_id" in spec:
            if not isinstance(spec["exchange_id"], str) or not spec["exchange_id"].startswith("wsw-"):
                raise ApiError(400, f"bad_{side}", f"{side}.exchange_id 必须为 wsw- 前缀")
            return [f"--{side}-exchange", spec["exchange_id"], "--db", WSW_DB_PATH,
                    "--artifacts-root", WSW_ARTIFACTS_ROOT]
        if "frame_id" in spec:
            if not isinstance(spec["frame_id"], str) or not spec["frame_id"].startswith("wsw-fr-"):
                raise ApiError(400, f"bad_{side}", f"{side}.frame_id 必须为 wsw-fr- 前缀")
            return [f"--{side}-frame", spec["frame_id"], "--db", WSW_DB_PATH,
                    "--artifacts-root", WSW_ARTIFACTS_ROOT]
        raise ApiError(400, f"bad_{side}", f"{side} 须提供 text/exchange_id/frame_id 之一")

    args = ["compare", "--mode", mode] + side_args("left") + side_args("right")
    for key, flag in (("skip_line_regexes", "--skip-line-regex"),
                      ("normalize_key_regexes", "--normalize-key-regex")):
        vals = body.get(key)
        if vals is not None:
            if not isinstance(vals, list) or not all(isinstance(v, str) for v in vals):
                raise ApiError(400, f"bad_{key}", f"{key} 必须为字符串数组")
            if vals:
                args += [flag, ",".join(vals)]
    if body.get("save_artifact"):
        args += ["--db", WSW_DB_PATH, "--artifacts-root", WSW_ARTIFACTS_ROOT, "--save-artifact"]
    return _wsw_rp_wsw_json(args, timeout_s=15)


def _wsw_passive_hits_list(_conn, params) -> dict:
    """GET /api/wsw/passive/hits：命中游标分页（created_at DESC, hit_id DESC；
    exchange_id/rule_id/severity 过滤 + cursor 指纹守卫同面）。"""
    conn = _wsw_ro_conn()
    try:
        _wsw_require_030(conn)
        norm = {}
        conds, args = [], []
        for key in _WSW_PASSIVE_HIT_FILTER_KEYS:
            raw = params.get(key, [""])[0]
            if raw == "" or raw is None:
                continue
            norm[key] = raw
        if "exchange_id" in norm:
            conds.append("exchange_id = ?")
            args.append(norm["exchange_id"])
        if "rule_id" in norm:
            if norm["rule_id"] not in {r["rule_id"] for r in _WSW_PASSIVE_RULES_PROJECTION}:
                raise ApiError(400, "bad_filter", f"rule_id 词表外：{norm['rule_id']!r}")
            conds.append("rule_id = ?")
            args.append(norm["rule_id"])
        if "severity" in norm:
            if norm["severity"] not in ("info", "low", "medium", "high"):
                raise ApiError(400, "bad_filter", f"severity 词表外：{norm['severity']!r}")
            conds.append("severity = ?")
            args.append(norm["severity"])
        where = (" WHERE " + " AND ".join(conds)) if conds else ""
        fingerprint = _wsw_filter_fingerprint(norm)
        limit_raw = params.get("limit", [""])[0]
        if limit_raw == "":
            limit = WSW_LIST_LIMIT_DEFAULT
        else:
            try:
                limit = int(limit_raw)
            except ValueError:
                raise ApiError(400, "bad_limit", f"limit 非整数：{limit_raw!r}")
        if not (1 <= limit <= WSW_LIST_LIMIT_CAP):
            raise ApiError(400, "limit_exceeds_cap",
                           f"limit 越界（1..{WSW_LIST_LIMIT_CAP}）：{limit}")
        cursor_raw = params.get("cursor", [""])[0]
        cursor_sql, cursor_args = "", []
        if cursor_raw:
            cur = _wsw_cursor_decode(cursor_raw)
            if cur["f"] != fingerprint:
                raise ApiError(400, "filter_cursor_mismatch",
                               "过滤参数与 cursor 签发时不一致（漏行/重行防线，D3 指纹守卫）")
            cursor_kw = " AND " if where else " WHERE "
            cursor_sql = (f"{cursor_kw}(created_at < ? OR (created_at = ? AND hit_id < ?))")
            cursor_args = [cur["t"], cur["t"], cur["id"]]
        sql = (f"SELECT {_WSW_PASSIVE_HIT_COLUMNS} FROM wsw_passive_hit{where}{cursor_sql} "
               "ORDER BY created_at DESC, hit_id DESC LIMIT ?")
        sql_args = args + cursor_args + [limit + 1]
        rows = [dict(r) for r in conn.execute(sql, sql_args)]
        has_more = len(rows) > limit
        rows = rows[:limit]
        next_cursor = ""
        if has_more and rows:
            last = rows[-1]
            next_cursor = _wsw_cursor_encode(last["created_at"] or "", last["hit_id"], fingerprint)
        total = conn.execute("SELECT COUNT(*) FROM wsw_passive_hit").fetchone()[0]
        return {"rows": rows, "next_cursor": next_cursor, "has_more": has_more,
                "total": total, "limit": limit, "fingerprint": fingerprint}
    finally:
        conn.close()


def _wsw_passive_rules(_conn, _params) -> dict:
    """GET /api/wsw/passive/rules：规则注册表只读投影（passive.rs
    PASSIVE_RULES 14 规则镜像；WSW-7 统一入口被动侧输入——判据 12）。"""
    return {"rules": _WSW_PASSIVE_RULES_PROJECTION,
            "classes": ["missing_security_header", "cookie_attribute", "info_leak",
                        "abnormal_redirect", "common_config"],
            "severities": ["info", "low", "medium", "high"],
            "count": len(_WSW_PASSIVE_RULES_PROJECTION),
            "note": "只读投影（单源 = wsw-runtime passive.rs 注册表；零 Finding 提升面——候选态）"}


def _wsw_post_route_wsw56(rest: str, body: dict) -> dict:
    """WSW-5/6 POST 分发（wsw_post_route 前置分支；D4 三写面子进程委派）。"""
    if rest == "ws/replay":
        return _wsw_ws_replay(body)
    if rest == "decode":
        return _wsw_decode(body)
    if rest == "compare":
        return _wsw_compare(body)
    if rest == "scan":
        return _wsw_scan(body)
    if rest == "browser/capture":
        return _wsw_browser_capture(body)
    return None


# ---------------------------------------------------------------------------
# WSW-7 Scanner 独立入口面（D7②两端点）：POST /api/wsw/scan（rp-wsw scan
# 子进程委派——:4766 _wsw_rp_wsw_json 先例同型，spawn timeout 透出词形 504）
# / GET /api/wsw/scan/providers（只读投影——rp-wsw scan providers 子进程
# 委派，投影逻辑单源 wsw-runtime scanner.rs providers_projection，Rust-First
# 红线 1：投影/五态判定全 Rust，Python 只承载 API 面）。SSE 面零改动。
# ---------------------------------------------------------------------------

_WSW_SCAN_PROVIDERS = ("nuclei", "zap", "rtis")
_WSW_SCAN_API_TIMEOUT_CAP = 900


def _wsw_scan(body: dict) -> dict:
    """POST /api/wsw/scan：三 provider 扫描委派（rp-wsw scan 子进程同步
    委派；nuclei/zap 真实容器派发——预算双闸/族并发 1 在子进程链内承载；
    timeout_api_s 可调默认 120 帽 900，超时 504 rp_wsw_timeout 透出词形）。"""
    provider = body.get("provider")
    if provider not in _WSW_SCAN_PROVIDERS:
        raise ApiError(400, "bad_provider",
                       f"provider 词表外（nuclei/zap/rtis）：{provider!r}")
    args = ["scan", provider]
    if provider in ("nuclei", "zap"):
        url = body.get("url")
        if not isinstance(url, str) or not url:
            raise ApiError(400, "bad_url",
                           "scan nuclei/zap 需要 url（egress host 派生源——P3-2 契约）")
        args += ["--url", url]
        if provider == "nuclei":
            if body.get("template_ref"):
                args += ["--template-ref", str(body["template_ref"])]
            if body.get("template_file"):
                args += ["--template-file", str(body["template_file"])]
            if body.get("rate") is not None:
                args += ["--rate", str(int(body["rate"]))]
            if body.get("max_requests") is not None:
                args += ["--max-requests", str(int(body["max_requests"]))]
        if provider == "zap" and body.get("alert_budget") is not None:
            args += ["--alert-budget", str(int(body["alert_budget"]))]
        if body.get("timeout_s") is not None:
            args += ["--timeout-s", str(int(body["timeout_s"]))]
    else:  # rtis：poc get/use 两接口委派（零扫描执行面）
        poc_id = body.get("poc_id")
        if not isinstance(poc_id, int) or poc_id <= 0:
            raise ApiError(400, "bad_poc_id", f"scan rtis 需要 poc_id（正整数）：{poc_id!r}")
        target = body.get("target")
        if not isinstance(target, str) or not target:
            raise ApiError(400, "bad_target", "scan rtis 需要 target（回填 used_on）")
        args += ["--poc-id", str(poc_id), "--target", target]
    if body.get("task_id"):
        args += ["--task-id", str(body["task_id"])]
    if body.get("trace_id"):
        args += ["--trace-id", str(body["trace_id"])]
    if body.get("run_id"):
        args += ["--run-id", str(body["run_id"])]
    args += ["--db", WSW_DB_PATH]
    try:
        timeout_api_s = int(body.get("timeout_api_s") or 120)
    except (TypeError, ValueError):
        raise ApiError(400, "bad_timeout", f"timeout_api_s 须为整数秒：{body.get('timeout_api_s')!r}")
    timeout_api_s = max(5, min(timeout_api_s, _WSW_SCAN_API_TIMEOUT_CAP))
    payload = _wsw_rp_wsw_json(args, timeout_s=timeout_api_s)
    return {"provider": provider, "scan": payload}


def _wsw_scan_providers(_conn, _params) -> dict:
    """GET /api/wsw/scan/providers：三 adapter 契约面只读投影（rp-wsw scan
    providers 子进程委派——manifest 直读防漂移 + plugin catalog 只读计数，
    D8 零新插件包；Bearer 同面由 do_GET 顶部既有调用承载）。"""
    projection = _wsw_rp_wsw_json(["scan", "providers"], timeout_s=30)
    return projection


# ---------------------------------------------------------------------------
# WSW-8 Browser Evidence 独立入口面（D8②）：POST /api/wsw/browser/capture
# （rp-wsw browser capture 子进程委派——:4766 _wsw_rp_wsw_json + :4998 scan
# 先例同型；Bearer 同面由 do_POST 顶部既有调用承载；400 校验负例（scheme/
# mode 词表）在 API 面 fail fast，深度校验在子进程 input_schema/词表链；
# 503 bin_missing / 504 timeout 由 _wsw_rp_wsw_json 既有词形透出）。
# 截图仅视觉状态不单独构成漏洞确认（PLAN :330/:766）——本端点零 Finding
# 零五态词形，evidence 行 lifecycle='RAW' 在子进程链内承载。SSE 面零改动。
# ---------------------------------------------------------------------------

_WSW_BROWSER_MODES = ("viewport", "full_page", "element", "region")
_WSW_BROWSER_API_TIMEOUT_CAP = 600


def _wsw_browser_capture(body: dict) -> dict:
    """POST /api/wsw/browser/capture：页面捕获委派（rp-wsw browser capture
    子进程同步委派；mode 词表 + scheme 词表 400 快拒，scope_rules/selector/
    clip 透传——词表/互斥/私网负例在子进程链结构化承载）。"""
    mode = body.get("mode") or "viewport"
    if mode not in _WSW_BROWSER_MODES:
        raise ApiError(400, "bad_mode",
                       f"mode 词表外（viewport/full_page/element/region）：{mode!r}")
    url = body.get("url")
    if not isinstance(url, str) or not url:
        raise ApiError(400, "bad_url", "browser capture 需要 url")
    scheme = url.split("://")[0].lower()
    if scheme not in ("http", "https"):
        raise ApiError(400, "bad_url_scheme",
                       f"url scheme 词表外（http/https）：{scheme!r}")
    if mode == "element" and not body.get("selector"):
        raise ApiError(400, "bad_selector", "mode=element 需要 selector")
    if mode == "region" and not body.get("clip"):
        raise ApiError(400, "bad_clip", "mode=region 需要 clip（{x,y,width,height}）")
    args = ["browser", "capture", "--url", url, "--mode", mode]
    if body.get("selector"):
        args += ["--selector", str(body["selector"])]
    if body.get("clip") is not None:
        clip = body["clip"]
        if not isinstance(clip, dict):
            raise ApiError(400, "bad_clip",
                           f"clip 须为对象 {{x,y,width,height}}：{clip!r}")
        for key in ("x", "y", "width", "height"):
            if not isinstance(clip.get(key), (int, float)):
                raise ApiError(400, "bad_clip", f"clip.{key} 缺失或非数值")
        import json as _json
        args += ["--clip-json", _json.dumps(clip)]
    if body.get("settle_ms") is not None:
        try:
            settle = int(body["settle_ms"])
        except (TypeError, ValueError):
            raise ApiError(400, "bad_settle", f"settle_ms 须为整数毫秒：{body.get('settle_ms')!r}")
        if not 0 <= settle <= 15000:
            raise ApiError(400, "bad_settle", f"settle_ms 超域（0..=15000）：{settle}")
        args += ["--settle-ms", str(settle)]
    if body.get("scope_rules") is not None:
        rules = body["scope_rules"]
        if not isinstance(rules, dict):
            raise ApiError(400, "bad_scope_rules", f"scope_rules 须为对象：{rules!r}")
        import json as _json
        args += ["--scope-rules-json", _json.dumps(rules)]
    if body.get("timeout_s") is not None:
        try:
            ts = int(body["timeout_s"])
        except (TypeError, ValueError):
            raise ApiError(400, "bad_timeout", f"timeout_s 须为整数秒：{body.get('timeout_s')!r}")
        if not 1 <= ts <= 120:
            raise ApiError(400, "bad_timeout", f"timeout_s 超域（1..=120）：{ts}")
        args += ["--timeout-s", str(ts)]
    if body.get("task_id"):
        args += ["--task-id", str(body["task_id"])]
    if body.get("trace_id"):
        args += ["--trace-id", str(body["trace_id"])]
    if body.get("run_id"):
        args += ["--run-id", str(body["run_id"])]
    args += ["--db", WSW_DB_PATH]
    try:
        timeout_api_s = int(body.get("timeout_api_s") or 120)
    except (TypeError, ValueError):
        raise ApiError(400, "bad_timeout",
                       f"timeout_api_s 须为整数秒：{body.get('timeout_api_s')!r}")
    timeout_api_s = max(5, min(timeout_api_s, _WSW_BROWSER_API_TIMEOUT_CAP))
    payload = _wsw_rp_wsw_json(args, timeout_s=timeout_api_s)
    status_word = payload.get("status_word")
    if isinstance(payload, dict) and status_word not in (None, "SUCCEEDED"):
        # 子进程链终态非成功（FAILED/TIMED_OUT/…）：结构化透出词形（不吞
        # 不伪装——stderr 尾行已在 rp_wsw_failed 词形承载，此处为 run 终态
        # 与信封 artifact/evidence 面如实回传 + capture_error 标注）。
        return {"capture": payload, "capture_error": {
            "status_word": status_word,
            "note": "run 终态非 SUCCEEDED（结构化产物/失败面见 capture.artifacts 与 stderr 摘要）",
        }}
    return {"capture": payload}


# ---------------------------------------------------------------------------
# MA-4 SSE 事件推送面（docs/rip3/MA-4-TASK.md D1/D2/D3）
# ---------------------------------------------------------------------------
# 事件源 = 既有表只读 tail 三形态 cursor（零引擎零 hook 零迁移）：
#   ①append-only cursor：audit_event.event_id（001 AUTOINCREMENT）/
#     ma_message・task_claim rowid（029 新行面）；
#   ②updated_at 窗口重查：agent_run / tool_run（主库+aux 双 schema 归并）/
#     task_claim / ma_message（跃迁面；(主键, updated_at, 状态) 元组去重防
#     同刻重发）；
#   ③workflow_run 活跃态快照 diff（017 无 updated_at 列：轮询
#     state IN ('queued','running','paused') 行 + 进程内快照 diff 发跃迁；
#     跃迁出活跃态的 run 直查终态补发）。
# PG knowledge 面不进 SSE（双库分工 029:121 原文「PG = 情报核」）。
# 订阅态纯进程内存（零持久化零迁移）：进程重启 = 客户端 EventSource 自动
# 重连 + Last-Event-ID 重放（回看窗 SSE_REPLAY_MAX）。
# 只读纪律：本面全部经 connect_ro（mode=ro + query_only），零 SQL 写
# （红线 3）；限频长连接只计连接时刻一次（do_GET 顶部既有调用序不变）。

# 事件 kind 词表（additive 数据通道词形，非冻结契约——红线 5）。
SSE_KINDS = ("run_state", "claim_state", "message", "guardrail", "audit")

# audit_event.action 归类（词形 = agent-engine control::actions 实测）：
# run 生命周期/步进跃迁 → run_state；护栏面 → guardrail；其余 → audit。
_SSE_RUN_AUDIT_ACTIONS = (
    "agent.run.accepted", "agent.run.finished", "agent.step.completed",
    "agent.run.cancelled", "agent.run.cancelled_direct",
    "agent.run.paused", "agent.run.resumed",
)
_SSE_GUARDRAIL_ACTION = "agent.run.guardrail"
_SSE_RUN_TABLES = (("agent_run", "state"), ("tool_run", "status"))
_SSE_ACTIVE_RUN_STATES = ("queued", "running", "paused")
_SSE_SCAN_LIMIT = 1000    # 单周期单源扫描行帽（防积压放大）
_SSE_SEEN_CAP = 4096      # 窗口去重映射条目帽（超限清空；窗口 cursor 仍防重扫）

_sse_lock = threading.Lock()
_sse_registry: list[dict] = []      # 订阅记录 {queue: deque, filters, cond, alive}
_sse_tail_thread: threading.Thread | None = None
_sse_cursors: dict = {}             # tail 线程私有 cursor 态（单线程访问）


def _sse_audit_event(row: sqlite3.Row) -> dict:
    """audit_event 行 → SSE 事件（kind 按 action 词形归类；caller 从 detail
    JSON 提取——GUARDRAIL budget 面与协作面 detail 均带 caller 键）。"""
    action = row["action"] or ""
    detail = parse_json_or_none(row["detail"])
    caller_id = None
    if isinstance(detail, dict):
        caller_id = (detail.get("caller_id") or detail.get("to_caller")
                     or detail.get("from_caller"))
    if action in _SSE_RUN_AUDIT_ACTIONS:
        kind = "run_state"
    elif action == _SSE_GUARDRAIL_ACTION:
        kind = "guardrail"
    else:
        kind = "audit"
    return {
        "id": f"audit:{row['event_id']}", "kind": kind, "ts": row["ts"],
        "entity_id": row["entity_id"], "action": action, "caller_id": caller_id,
        "run_id": row["correlation_id"], "detail": detail,
    }


def _sse_claim_event(row: sqlite3.Row, rid: int) -> dict:
    """task_claim 行 → SSE 事件（claim_state；caller = 领取者优先、建队者兜底）。"""
    return {
        "id": f"claim:{rid}", "kind": "claim_state", "ts": row["updated_at"],
        "entity_id": row["claim_id"], "action": f"claim.{row['state']}",
        "caller_id": row["claimed_by"] or row["created_by"],
        "run_id": row["run_id"],
        "detail": {"kind": row["kind"], "attempt": row["attempt"],
                   "claimed_by": row["claimed_by"], "created_by": row["created_by"],
                   "node_id": row["node_id"], "agent_id": row["agent_id"]},
    }


def _sse_message_event(row: sqlite3.Row, rid: int) -> dict:
    """ma_message 行 → SSE 事件（message；caller = 收件方——投递通知语义，
    R2「事件推送面推投递通知」；from/to 在 detail 全量在位）。"""
    if row["read_at"]:
        action = "message.read"
    elif row["delivered_at"]:
        action = "message.delivered"
    else:
        action = "message.sent"
    return {
        "id": f"message:{rid}", "kind": "message",
        "ts": row["updated_at"] or row["created_at"],
        "entity_id": row["message_id"], "action": action,
        "caller_id": row["to_caller"], "run_id": row["run_id"],
        "detail": {"from_caller": row["from_caller"], "to_caller": row["to_caller"],
                   "claim_id": row["claim_id"], "delivered_at": row["delivered_at"],
                   "read_at": row["read_at"],
                   "payload": parse_json_or_none(row["payload_json"])},
    }


def _sse_match(filters: dict, ev: dict) -> bool:
    """订阅过滤（?caller= 等值 + ?kinds= 词表；空过滤 = 全收）。"""
    caller = filters.get("caller")
    if caller and ev.get("caller_id") != caller:
        return False
    kinds = filters.get("kinds")
    if kinds and ev.get("kind") not in kinds:
        return False
    return True


def _sse_frame(ev: dict) -> str:
    """SSE 帧格式化（D3）：id/event/data 三行 + 空行终止。"""
    data = json.dumps({
        "ts": ev["ts"], "kind": ev["kind"], "entity_id": ev["entity_id"],
        "action": ev["action"], "caller_id": ev["caller_id"],
        "run_id": ev["run_id"], "detail": ev["detail"],
    }, ensure_ascii=False)
    return f"id: {ev['id']}\nevent: {ev['kind']}\ndata: {data}\n\n"


def _sse_sig(ev: dict) -> str:
    """重放去重签名（id + 帧要素全文）：重放窗口与 live 队列重叠区不重发。"""
    return (f"{ev['id']}|{ev['kind']}|{ev['ts']}|{ev['entity_id']}|{ev['action']}"
            f"|{json.dumps(ev.get('detail'), ensure_ascii=False, sort_keys=True)}")


def _sse_seed_cursors(conn: sqlite3.Connection) -> None:
    """tail 启动 cursor 播种（不回放历史：历史经 Last-Event-ID 显式重放；
    updated_at 窗口边界行同步进去重映射防首周波伪事件）。"""
    cur = _sse_cursors
    cur.setdefault("run_windows", {})
    cur.setdefault("run_seen", {})
    cur.setdefault("wf_snap", {})
    cur.setdefault("wf_fin_windows", {})
    cur.setdefault("wf_fin_seen", {})
    cur.setdefault("claim_rowid", {})
    cur.setdefault("claim_windows", {})
    cur.setdefault("claim_seen", {})
    cur.setdefault("message_rowid", {})
    cur.setdefault("message_windows", {})
    cur.setdefault("message_seen", {})
    if schemas_with_table(conn, "audit_event"):
        cur["audit"] = int(conn.execute(
            "SELECT COALESCE(MAX(event_id), 0) FROM audit_event").fetchone()[0])
    else:
        cur["audit"] = 0
    for table, state_col in _SSE_RUN_TABLES:
        for src in schemas_with_table(conn, table):
            key = f"{src}.{table}"
            mx = conn.execute(f"SELECT MAX(updated_at) FROM {src}.{table}").fetchone()[0] or ""
            cur["run_windows"][key] = mx
            seen: dict = {}
            if mx:
                for row in conn.execute(
                    f"SELECT run_id, {state_col} AS run_state FROM {src}.{table}"
                    f" WHERE updated_at = ?", (mx,),
                ):
                    seen[row["run_id"]] = (mx, row["run_state"])
            cur["run_seen"][key] = seen
    for src in schemas_with_table(conn, "workflow_run"):
        snap = {row["run_id"]: row["state"] for row in conn.execute(
            f"SELECT run_id, state FROM {src}.workflow_run"
            f" WHERE state IN ('queued','running','paused')")}
        cur["wf_snap"][f"{src}.workflow_run"] = snap
        # 终态补扫 cursor 播种（③b）：finished_at 窗口取当前 MAX，边界行
        # 同步进去重集合（不回放历史——历史经 Last-Event-ID 显式重放）。
        mx_fin = conn.execute(
            f"SELECT MAX(finished_at) FROM {src}.workflow_run").fetchone()[0] or ""
        cur["wf_fin_windows"][f"{src}.workflow_run"] = mx_fin
        fin_seen: set = set()
        if mx_fin:
            for row in conn.execute(
                f"SELECT run_id FROM {src}.workflow_run WHERE finished_at = ?", (mx_fin,),
            ):
                fin_seen.add(row["run_id"])
        cur["wf_fin_seen"][f"{src}.workflow_run"] = fin_seen
    for src in schemas_with_table(conn, "task_claim"):
        cur["claim_rowid"][src] = int(conn.execute(
            f"SELECT COALESCE(MAX(rowid), 0) FROM {src}.task_claim").fetchone()[0])
        mx = conn.execute(f"SELECT MAX(updated_at) FROM {src}.task_claim").fetchone()[0] or ""
        cur["claim_windows"][src] = mx
        seen: dict = {}
        if mx:
            for row in conn.execute(
                f"SELECT claim_id, state FROM {src}.task_claim WHERE updated_at = ?", (mx,),
            ):
                seen[row["claim_id"]] = (mx, row["state"])
        cur["claim_seen"][src] = seen
    for src in schemas_with_table(conn, "ma_message"):
        cur["message_rowid"][src] = int(conn.execute(
            f"SELECT COALESCE(MAX(rowid), 0) FROM {src}.ma_message").fetchone()[0])
        mx = conn.execute(f"SELECT MAX(updated_at) FROM {src}.ma_message").fetchone()[0] or ""
        cur["message_windows"][src] = mx
        seen: dict = {}
        if mx:
            for row in conn.execute(
                f"SELECT message_id, delivered_at, read_at FROM {src}.ma_message"
                f" WHERE updated_at = ?", (mx,),
            ):
                seen[row["message_id"]] = (mx, row["delivered_at"], row["read_at"])
        cur["message_seen"][src] = seen


def _sse_scan_cycle(conn: sqlite3.Connection) -> list[dict]:
    """一个轮询周期（tail 线程调用，单线程）：按三形态 cursor 扫既有表。
    源扫描顺序固定（audit → run 窗口 → workflow diff → claim → message），
    各订阅者队列追加序一致 = N 订阅者同序。只读 SELECT。"""
    cur = _sse_cursors
    events: list[dict] = []

    # ① append-only：audit_event（event_id 单调；kind 按 action 归类）
    if schemas_with_table(conn, "audit_event"):
        rows = conn.execute(
            "SELECT event_id, ts, action, entity_type, entity_id, correlation_id, detail"
            " FROM audit_event WHERE event_id > ? ORDER BY event_id ASC LIMIT ?",
            (cur["audit"], _SSE_SCAN_LIMIT),
        ).fetchall()
        for row in rows:
            cur["audit"] = int(row["event_id"])
            events.append(_sse_audit_event(row))

    # ② updated_at 窗口重查：agent_run / tool_run（双 schema 归并；状态列
    # 词形按表取——agent_run.state / tool_run.status）
    for table, state_col in _SSE_RUN_TABLES:
        for src in schemas_with_table(conn, table):
            key = f"{src}.{table}"
            window = cur["run_windows"].get(key, "")
            seen = cur["run_seen"].setdefault(key, {})
            caller_sql = "caller_id" if has_column(conn, src, table, "caller_id") else "NULL"
            rows = conn.execute(
                f"SELECT run_id, {state_col} AS run_state, updated_at,"
                f" {caller_sql} AS caller_id FROM {src}.{table}"
                f" WHERE updated_at >= ? ORDER BY updated_at ASC LIMIT ?",
                (window, _SSE_SCAN_LIMIT),
            ).fetchall()
            for row in rows:
                uat = row["updated_at"]
                if uat > window:
                    window = uat
                if seen.get(row["run_id"]) == (uat, row["run_state"]):
                    continue
                seen[row["run_id"]] = (uat, row["run_state"])
                events.append({
                    "id": f"run:{row['run_id']}", "kind": "run_state", "ts": uat,
                    "entity_id": row["run_id"],
                    "action": f"{table}.{row['run_state']}",
                    "caller_id": row["caller_id"], "run_id": row["run_id"],
                    "detail": {"table": table, "state": row["run_state"]},
                })
            if len(seen) > _SSE_SEEN_CAP:
                seen.clear()
            cur["run_windows"][key] = window

    # ③ workflow_run 活跃态快照 diff（017 无 updated_at；跃迁出活跃态的
    # run 直查终态补发）+ ③b 终态补扫：存活期短于轮询周期的 run（整段
    # queued→running→终态落在两扫之间，快照从未见过其活跃态）由 finished_at
    # 窗口补发终态事件——017 仅 created/started/finished 三时间列，终态行
    # 唯一单调可用列 = finished_at；已发终态 run_id 集合（wf_fin_seen）由
    # 快照 diff 与补扫共享，一 run 终态恰好一发。
    for src in schemas_with_table(conn, "workflow_run"):
        snap = cur["wf_snap"].setdefault(f"{src}.workflow_run", {})
        fin_window = cur["wf_fin_windows"].setdefault(f"{src}.workflow_run", "")
        fin_seen = cur["wf_fin_seen"].setdefault(f"{src}.workflow_run", set())
        caller_sql = "caller_id" if has_column(conn, src, "workflow_run", "caller_id") else "NULL"
        active: dict[str, tuple[str, str | None, str]] = {}
        for row in conn.execute(
            f"SELECT run_id, state, {caller_sql} AS caller_id,"
            f" created_at, started_at, finished_at FROM {src}.workflow_run"
            f" WHERE state IN ('queued','running','paused')"
        ).fetchall():
            ts = row["started_at"] or row["created_at"]
            active[row["run_id"]] = (row["state"], row["caller_id"], ts)
        for run_id in sorted(active):
            state, caller_id, ts = active[run_id]
            if snap.get(run_id) != state:
                snap[run_id] = state
                events.append({
                    "id": f"wf:{run_id}", "kind": "run_state", "ts": ts,
                    "entity_id": run_id, "action": f"workflow.{state}",
                    "caller_id": caller_id, "run_id": run_id,
                    "detail": {"state": state},
                })
        for run_id in sorted(k for k in snap if k not in active):
            fin = conn.execute(
                f"SELECT state, {caller_sql} AS caller_id,"
                f" created_at, started_at, finished_at FROM {src}.workflow_run"
                f" WHERE run_id = ?", (run_id,),
            ).fetchone()
            snap.pop(run_id, None)
            if fin is not None:
                fin_seen.add(run_id)
                events.append({
                    "id": f"wf:{run_id}", "kind": "run_state",
                    "ts": fin["finished_at"] or fin["started_at"] or fin["created_at"],
                    "entity_id": run_id, "action": f"workflow.{fin['state']}",
                    "caller_id": fin["caller_id"], "run_id": run_id,
                    "detail": {"state": fin["state"]},
                })
        # ③b 终态补扫（finished_at 窗口；快照 diff 已发的终态由 fin_seen 去重）
        fin_rows = conn.execute(
            f"SELECT run_id, state, {caller_sql} AS caller_id,"
            f" created_at, started_at, finished_at FROM {src}.workflow_run"
            f" WHERE state NOT IN ('queued','running','paused') AND finished_at >= ?"
            f" ORDER BY finished_at ASC LIMIT ?",
            (fin_window, _SSE_SCAN_LIMIT),
        ).fetchall()
        for row in fin_rows:
            fat = row["finished_at"]
            if fat > fin_window:
                fin_window = fat
            if row["run_id"] in fin_seen:
                continue
            fin_seen.add(row["run_id"])
            events.append({
                "id": f"wf:{row['run_id']}", "kind": "run_state", "ts": fat,
                "entity_id": row["run_id"], "action": f"workflow.{row['state']}",
                "caller_id": row["caller_id"], "run_id": row["run_id"],
                "detail": {"state": row["state"]},
            })
        if len(fin_seen) > _SSE_SEEN_CAP:
            fin_seen.clear()
        cur["wf_fin_windows"][f"{src}.workflow_run"] = fin_window

    # ④ task_claim：rowid 新行面 + updated_at 跃迁面（共享去重映射，一态一发）
    for src in schemas_with_table(conn, "task_claim"):
        rowid_cur = cur["claim_rowid"].setdefault(src, 0)
        window = cur["claim_windows"].setdefault(src, "")
        seen = cur["claim_seen"].setdefault(src, {})
        claim_cols = ("rowid AS rid, claim_id, kind, state, attempt, claimed_by,"
                      " created_by, run_id, node_id, agent_id, updated_at")
        for row in conn.execute(
            f"SELECT {claim_cols} FROM {src}.task_claim"
            f" WHERE rowid > ? ORDER BY rowid ASC LIMIT ?",
            (rowid_cur, _SSE_SCAN_LIMIT),
        ).fetchall():
            rowid_cur = int(row["rid"])
            if seen.get(row["claim_id"]) == (row["updated_at"], row["state"]):
                continue
            seen[row["claim_id"]] = (row["updated_at"], row["state"])
            events.append(_sse_claim_event(row, row["rid"]))
        cur["claim_rowid"][src] = rowid_cur
        for row in conn.execute(
            f"SELECT {claim_cols} FROM {src}.task_claim"
            f" WHERE updated_at >= ? ORDER BY updated_at ASC LIMIT ?",
            (window, _SSE_SCAN_LIMIT),
        ).fetchall():
            uat = row["updated_at"]
            if uat > window:
                window = uat
            if seen.get(row["claim_id"]) == (uat, row["state"]):
                continue
            seen[row["claim_id"]] = (uat, row["state"])
            events.append(_sse_claim_event(row, row["rid"]))
        if len(seen) > _SSE_SEEN_CAP:
            seen.clear()
        cur["claim_windows"][src] = window

    # ⑤ ma_message：rowid 新行面 + updated_at 投递/已读跃迁面（029 delivered_at
    # /read_at 分记 = 事件去重键——MA-3 移交①原文）
    for src in schemas_with_table(conn, "ma_message"):
        rowid_cur = cur["message_rowid"].setdefault(src, 0)
        window = cur["message_windows"].setdefault(src, "")
        seen = cur["message_seen"].setdefault(src, {})
        msg_cols = ("rowid AS rid, message_id, from_caller, to_caller, claim_id,"
                    " run_id, payload_json, delivered_at, read_at, created_at, updated_at")
        for row in conn.execute(
            f"SELECT {msg_cols} FROM {src}.ma_message"
            f" WHERE rowid > ? ORDER BY rowid ASC LIMIT ?",
            (rowid_cur, _SSE_SCAN_LIMIT),
        ).fetchall():
            rowid_cur = int(row["rid"])
            key_seen = (row["updated_at"], row["delivered_at"], row["read_at"])
            if seen.get(row["message_id"]) == key_seen:
                continue
            seen[row["message_id"]] = key_seen
            events.append(_sse_message_event(row, row["rid"]))
        cur["message_rowid"][src] = rowid_cur
        for row in conn.execute(
            f"SELECT {msg_cols} FROM {src}.ma_message"
            f" WHERE updated_at >= ? ORDER BY updated_at ASC LIMIT ?",
            (window, _SSE_SCAN_LIMIT),
        ).fetchall():
            uat = row["updated_at"]
            if uat > window:
                window = uat
            key_seen = (uat, row["delivered_at"], row["read_at"])
            if seen.get(row["message_id"]) == key_seen:
                continue
            seen[row["message_id"]] = key_seen
            events.append(_sse_message_event(row, row["rid"]))
        if len(seen) > _SSE_SEEN_CAP:
            seen.clear()
        cur["message_windows"][src] = window

    # 同事实跨 schema 去重（RP_AUX_DB 与主库同文件挂载的测试形态下同 rowid
    # 双扫 → 一事实一发；sig 全等 = 同一库事实，非同事实跨库行各自保留）。
    seen_sigs: set[str] = set()
    unique: list[dict] = []
    for ev in events:
        sig = _sse_sig(ev)
        if sig in seen_sigs:
            continue
        seen_sigs.add(sig)
        unique.append(ev)
    return unique


def _sse_replay_events(last_event_id: str) -> list[dict]:
    """Last-Event-ID 起始 cursor 重放（D3）：append-only 面（audit:<id> /
    message:<rowid> / claim:<rowid>）回看窗内从库直读补发；run:/wf: 快照面
    不可重放（快照语义，忽略）；未知词形忽略（首连从当前水位起）。"""
    source, sep, cursor_raw = last_event_id.partition(":")
    if not sep:
        return []
    try:
        cursor = int(cursor_raw)
    except ValueError:
        return []
    events: list[dict] = []
    conn = connect_ro()
    try:
        if source == "audit" and schemas_with_table(conn, "audit_event"):
            rows = conn.execute(
                "SELECT event_id, ts, action, entity_type, entity_id, correlation_id, detail"
                " FROM audit_event WHERE event_id > ? ORDER BY event_id ASC LIMIT ?",
                (cursor, SSE_REPLAY_MAX),
            ).fetchall()
            events = [_sse_audit_event(row) for row in rows]
        elif source == "message":
            for src in schemas_with_table(conn, "ma_message"):
                rows = conn.execute(
                    f"SELECT rowid AS rid, message_id, from_caller, to_caller, claim_id,"
                    f" run_id, payload_json, delivered_at, read_at, created_at, updated_at"
                    f" FROM {src}.ma_message WHERE rowid > ? ORDER BY rowid ASC LIMIT ?",
                    (cursor, SSE_REPLAY_MAX),
                ).fetchall()
                events += [_sse_message_event(row, row["rid"]) for row in rows]
        elif source == "claim":
            for src in schemas_with_table(conn, "task_claim"):
                rows = conn.execute(
                    f"SELECT rowid AS rid, claim_id, kind, state, attempt, claimed_by,"
                    f" created_by, run_id, node_id, agent_id, updated_at"
                    f" FROM {src}.task_claim WHERE rowid > ? ORDER BY rowid ASC LIMIT ?",
                    (cursor, SSE_REPLAY_MAX),
                ).fetchall()
                events += [_sse_claim_event(row, row["rid"]) for row in rows]
    finally:
        conn.close()
    # 同事实跨 schema 去重（RP_AUX_DB 与主库同文件挂载的测试形态下同 rowid
    # 双扫 → 一事实一发；与 _sse_scan_cycle 尾部去重同纪律）。
    seen_sigs: set[str] = set()
    unique: list[dict] = []
    for ev in events:
        sig = _sse_sig(ev)
        if sig in seen_sigs:
            continue
        seen_sigs.add(sig)
        unique.append(ev)
    return unique[:SSE_REPLAY_MAX]


def _sse_ensure_tail_locked() -> None:
    """首个订阅者惰性启动单 tail daemon（调用方持 _sse_lock；无订阅者由
    循环自退，下一订阅者再启）。"""
    global _sse_tail_thread
    if _sse_tail_thread is not None and _sse_tail_thread.is_alive():
        return
    thread = threading.Thread(target=_sse_tail_loop, name="rp-sse-tail", daemon=True)
    _sse_tail_thread = thread
    thread.start()


def _sse_tail_loop() -> None:
    """单 tail 轮询 daemon（D3）：每周期扫三形态 cursor 并按订阅过滤扇出；
    无订阅者自动退出；事件源连续失败有界重试后退出（订阅者重连触发再启）。"""
    try:
        _sse_seed_cursors(connect_ro())
    except Exception as exc:  # noqa: BLE001 —— 事件源不可读：订阅者保持心跳空流
        print(f"[rp-server] SSE tail cursor 播种失败（事件源不可读）：{exc}", file=sys.stderr)
        with _sse_lock:
            if _sse_tail_thread is threading.current_thread():
                _sse_tail_thread = None
        return
    fail_streak = 0
    try:
        while True:
            with _sse_lock:
                if not _sse_registry:
                    return
            try:
                conn = connect_ro()
            except Exception as exc:  # noqa: BLE001
                fail_streak += 1
                if fail_streak >= 600:  # ~5 分钟连续失败后退出（重连触发再启）
                    print(f"[rp-server] SSE tail 退出（事件源连续不可读 x{fail_streak}）：{exc}",
                          file=sys.stderr)
                    return
                time.sleep(max(SSE_POLL_MS, 200) / 1000.0)
                continue
            try:
                events = _sse_scan_cycle(conn)
                fail_streak = 0
            except Exception as exc:  # noqa: BLE001 —— 下周期重试
                fail_streak += 1
                if fail_streak == 1 or fail_streak % 120 == 0:
                    print(f"[rp-server] SSE tail 周期失败 x{fail_streak}（继续重试）：{exc}",
                          file=sys.stderr)
                if fail_streak >= 600:
                    print(f"[rp-server] SSE tail 退出（连续失败 x{fail_streak}）", file=sys.stderr)
                    return
            else:
                if events:
                    with _sse_lock:
                        for sub in _sse_registry:
                            if not sub["alive"]:
                                continue
                            matched = [ev for ev in events if _sse_match(sub["filters"], ev)]
                            if matched:
                                with sub["cond"]:
                                    sub["queue"].extend(matched)
                                    sub["cond"].notify_all()
            finally:
                conn.close()
            time.sleep(SSE_POLL_MS / 1000.0)
    finally:
        with _sse_lock:
            if _sse_tail_thread is threading.current_thread():
                _sse_tail_thread = None


API_ROUTES = {
    "/api/wsw/proxy-status": handle_wsw_proxy_status,
    "/api/wsw/ca-status": handle_wsw_ca_status,
    "/api/wsw/intercept-queue": handle_wsw_intercept_queue,
    # WSW-3 History/Repeater 读面（W3-D3/D7：mode=ro；游标分页 + 过滤 +
    # q 搜索 / tab 列表 / retention 行数帽查询面）。
    "/api/wsw/history": _wsw_history_list,
    "/api/wsw/repeater/tabs": _wsw_repeater_tabs,
    "/api/wsw/repeater/sends": _wsw_send_list,
    "/api/wsw/repeater/send-status": _wsw_send_status,
    "/api/wsw/fuzz/jobs": _wsw_fuzz_jobs_list,
    "/api/wsw/ws/frames": _wsw_ws_frames_list,
    "/api/wsw/passive/hits": _wsw_passive_hits_list,
    "/api/wsw/passive/rules": _wsw_passive_rules,
    # WSW-7 Scanner 独立入口面（D7②）：providers 只读投影（Bearer 同面）。
    "/api/wsw/scan/providers": _wsw_scan_providers,
    "/api/wsw/status": _wsw_history_stats,
    "/api/plugins": handle_plugins_list,
    "/api/plugins/trust-policy": handle_plugin_trust_policy,
    "/api/knowledge_sources": handle_knowledge_sources,
    "/api/stats": lambda conn, params: handle_stats(conn),
    "/api/metrics": handle_api_metrics,
    "/api/resources": handle_resources,
    "/api/reviews": handle_reviews,
    "/api/graph": handle_knowledge_graph,
    "/api/skills/graph": handle_skill_tool_graph,
    "/api/graph/export": handle_graph_export,
    "/api/feedback-candidates": handle_feedback_candidates,
    "/api/knowledge-cards": handle_knowledge_cards,
    "/api/review-batches": handle_review_batches,
    "/api/review-batches/detail": handle_review_batch_detail,
    "/api/review-batches/export": handle_review_batch_export,
    "/api/tasks": handle_tasks,
    "/api/overview": handle_overview,
    "/api/knowledge": handle_knowledge,
    "/api/curated-pocs/search": handle_curated_poc_search,
    "/api/search": handle_unified_search,
    "/api/curated-pocs/summary": handle_curated_poc_summary,
    "/api/curated-pocs/governance": handle_curated_poc_governance,
    "/api/tools": handle_tools,
    "/api/skills": handle_skills,
    "/api/mcp-catalog": handle_mcp_catalog,
    "/api/runs": handle_runs,
    "/api/runtime": handle_runtime,
    "/api/traces": handle_traces,
    "/api/agents": handle_agents,
    "/api/agent-runs": handle_agent_runs,
    "/api/workflows": handle_workflows,
    "/api/workflow-runs": handle_workflow_runs,
    "/api/documents": handle_documents,
    "/api/projects": handle_projects,
    "/api/research/assets": handle_research_assets,
    "/api/research/plans": handle_research_plans,
    "/api/research/reports": handle_research_reports,
    "/api/research/report-tasks": handle_research_report_tasks,
    "/api/research/evidence": handle_research_evidence,
    "/api/research/coverage": handle_research_coverage,
    "/api/retrieval-evaluation": handle_retrieval_evaluation,
}


# ---------------------------------------------------------------------------
# HTTP layer
# ---------------------------------------------------------------------------


class RpHandler(BaseHTTPRequestHandler):
    server_version = "rp-server/0.4.0-phase6"

    def log_message(self, fmt: str, *args) -> None:  # noqa: A002
        sys.stdout.write("%s - %s\n" % (self.address_string(), fmt % args))
        sys.stdout.flush()

    # -- helpers -----------------------------------------------------------

    def _audit_note(self, status: int, payload: dict | None = None,
                    rate_limited: bool = False) -> None:
        """记录本请求的审计要素（status/trace 锚/限频旗），do_* 收尾落 JSONL。"""
        self._audit_status = status
        self._audit_rate_limited = rate_limited
        if payload:
            headers = trace_response_headers(payload)
            self._audit_trace_id = headers.get("X-Trace-Id")
            self._audit_correlation_id = headers.get("X-Correlation-Id")

    def send_json(self, payload: dict, status: int = 200,
                  extra_headers: dict | None = None) -> None:
        body = json.dumps(payload, ensure_ascii=False, indent=2).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("X-Frame-Options", "DENY")
        self.send_header("Referrer-Policy", "strict-origin-when-cross-origin")
        self.send_header("Permissions-Policy", "camera=(), microphone=(), geolocation=()")
        self.send_header("Cross-Origin-Resource-Policy", "same-origin")
        for name, value in (extra_headers or {}).items():
            self.send_header(name, value)
        for name, value in trace_response_headers(payload).items():
            self.send_header(name, value)
        self._audit_note(status, payload)
        self.end_headers()
        self.wfile.write(body)

    def send_api_error(self, exc: ApiError) -> None:
        body = json.dumps({"error": {"code": exc.code, "message": exc.message}}, ensure_ascii=False, indent=2).encode("utf-8")
        self.send_response(exc.status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("X-Frame-Options", "DENY")
        self.send_header("Referrer-Policy", "strict-origin-when-cross-origin")
        self.send_header("Permissions-Policy", "camera=(), microphone=(), geolocation=()")
        self.send_header("Cross-Origin-Resource-Policy", "same-origin")
        if exc.status == 401:
            self.send_header("WWW-Authenticate", "Bearer")
        if exc.status == 429:
            self.send_header("Retry-After", str(RATE_LIMIT_WINDOW_S))
        self._audit_note(exc.status, rate_limited=(exc.code == "rate_limited"))
        self.end_headers()
        self.wfile.write(body)

    def require_same_origin(self) -> None:
        """Browser write CSRF guard: reject cross-site Fetch Metadata and mismatched Origin.

        Non-browser CLI clients may omit Origin; if supplied, it must match the
        request Host and use HTTP(S). This server emits no permissive CORS headers.
        """
        fetch_site = (self.headers.get("Sec-Fetch-Site") or "").strip().lower()
        if fetch_site == "cross-site":
            raise ApiError(403, "cross_site_write_blocked", "跨站写请求已拒绝")
        origin = (self.headers.get("Origin") or "").strip()
        if not origin:
            return
        parsed_origin = urlparse(origin)
        host = (self.headers.get("Host") or "").strip()
        if (
            parsed_origin.scheme not in ("http", "https")
            or not parsed_origin.netloc
            or parsed_origin.username
            or parsed_origin.password
            or parsed_origin.netloc.lower() != host.lower()
            or parsed_origin.path not in ("", "/")
            or parsed_origin.params
            or parsed_origin.query
            or parsed_origin.fragment
        ):
            raise ApiError(403, "origin_mismatch", "Origin 与当前请求来源不一致")

    def require_auth(self) -> None:
        """Bearer Token 校验：constant-time 比较，失败统一 401 + 节流。
        MA-1（D3/D4/D5）：legacy 单令牌分支在最前且行为不变；其后并存多 key
        直查分支（sha256→api_key 主键查询→compare_digest 二道比对→caller
        解析），任一命中即通过。审计 caller 三态在此登记：legacy 命中记
        "default"，多 key 命中记 caller_id，未过鉴权（含鉴权关闭模式）保持
        None → _finish_audit 记 "-"。"""
        self._audit_caller = None
        if not AUTH_ENABLED:
            return
        supplied = self.headers.get("Authorization", "").strip()
        expected = f"Bearer {AUTH_TOKEN}"
        if supplied.startswith("Bearer ") and hmac.compare_digest(
            supplied.encode("utf-8"), expected.encode("utf-8")
        ):
            self._audit_caller = "default"
            return
        caller_id = _resolve_caller_key(supplied)
        if caller_id is not None:
            self._audit_caller = caller_id
            return
        time.sleep(AUTH_FAIL_DELAY)
        raise ApiError(401, "unauthorized", "缺少或无效的访问令牌")

    def resolve_static(self, url_path: str) -> str | None:
        """把 URL 路径安全映射到 static 目录内文件，越界返回 None。"""
        rel = posixpath.normpath(unquote(url_path).lstrip("/"))
        if rel in ("", "."):
            rel = "index.html"
        if rel.startswith("..") or os.path.isabs(rel) or "\x00" in rel:
            return None
        candidate = os.path.realpath(os.path.join(STATIC_DIR, rel))
        root = os.path.realpath(STATIC_DIR)
        if candidate != root and not candidate.startswith(root + os.sep):
            return None
        if not os.path.isfile(candidate):
            return None
        return candidate

    def send_static_file(self, path: str) -> None:
        with open(path, "rb") as fh:
            body = fh.read()
        ext = os.path.splitext(path)[1].lower()
        self.send_response(200)
        self.send_header("Content-Type", CONTENT_TYPES.get(ext, "application/octet-stream"))
        self.send_header("Content-Length", str(len(body)))
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("X-Frame-Options", "DENY")
        self.send_header("Referrer-Policy", "strict-origin-when-cross-origin")
        self.send_header("Permissions-Policy", "camera=(), microphone=(), geolocation=()")
        self.send_header("Cross-Origin-Resource-Policy", "same-origin")
        self.send_header(
            "Content-Security-Policy",
            "default-src 'self'; script-src 'self' 'sha256-bCGf+2x3SGtiR7jTFx4Abmpdv2F5IX83N1F+KitZMUo='; style-src 'self' 'unsafe-inline'; "
            "img-src 'self' data: blob: https:; font-src 'self' data:; "
            "connect-src 'self' ws: wss:; media-src 'self' data: blob:; "
            "worker-src 'self' blob:; object-src 'none'; base-uri 'self'; "
            "form-action 'self'; frame-ancestors 'none'",
        )
        if os.path.basename(path) == "index.html":
            self.send_header("Cache-Control", "no-store")
        elif f"{os.sep}assets{os.sep}" in path:
            self.send_header("Cache-Control", "public, max-age=31536000, immutable")
        else:
            self.send_header("Cache-Control", "public, max-age=3600")
        self.end_headers()
        self.wfile.write(body)

    # -- verbs --------------------------------------------------------------

    def _finish_audit(self, method: str, parsed_path: str, t0: float) -> None:
        """P9-3 对外访问审计收尾：/api/* 请求落一行 JSONL（缺省关闭）。
        MA-1（D5）：行追加 caller 字段三态——"default"（legacy 单令牌）/
        caller_id（多 key 命中）/"-"（匿名未过鉴权，含鉴权关闭模式）；
        external_api_audit 表（019）零 ALTER，JSONL 行形状超集（装载侧
        兼容：019 对应前缀列序不变，caller 为追加列）。"""
        if not parsed_path.startswith("/api/"):
            return
        duration_ms = int((time.monotonic() - t0) * 1000)
        status = int(getattr(self, "_audit_status", 0) or 0)
        record_api_metric(status or 200, duration_ms)
        if not API_AUDIT_LOG:
            return
        audit_api_access({
            "ts": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "event": "api_access",
            "method": method,
            "path": parsed_path,
            "remote": self.address_string(),
            "status": int(getattr(self, "_audit_status", 0) or 0),
            "duration_ms": duration_ms,
            "trace_id": getattr(self, "_audit_trace_id", None),
            "correlation_id": getattr(self, "_audit_correlation_id", None),
            "rate_limited": 1 if getattr(self, "_audit_rate_limited", False) else 0,
            "auth_enabled": 1 if AUTH_ENABLED else 0,
            "caller": getattr(self, "_audit_caller", None) or "-",  # MA-1 D5 三态
        })
        # 消费即清（keep-alive 同连接串行多请求防串：429 等未过 require_auth
        # 的请求也记 "-" 而非残留上一请求身份）。
        self._audit_caller = None

    def do_GET(self) -> None:  # noqa: N802
        parsed = urlparse(self.path)
        params = parse_qs(parsed.query, keep_blank_values=True)
        t0 = time.monotonic()
        try:
            if parsed.path.startswith("/api/"):
                check_rate_limit()
                self.require_auth()
                # MA-4（D1）：SSE 专用分支在字典分发之前——裸 wfile 流
                # （零 Content-Length close-delimited）不进 send_json。
                if parsed.path == "/api/events":
                    self._handle_sse_events(params)
                    return
                if parsed.path == "/api/qrel-review":
                    batch_id = (params.get("batch_id") or [""])[0].strip()
                    self.send_json(
                        qrel_review_get(batch_id or None, getattr(self, "_audit_caller", None))
                    )
                    return
                qrel_batch_match = re.fullmatch(r"/api/qrel-review/batches/([^/]+)", parsed.path)
                if qrel_batch_match:
                    self.send_json(
                        qrel_review_get(
                            unquote(qrel_batch_match.group(1)),
                            getattr(self, "_audit_caller", None),
                        )
                    )
                    return
                handler = API_ROUTES.get(parsed.path)
                if handler is not None:
                    conn = connect_ro()
                    try:
                        self.send_json(handler(conn, params))
                    finally:
                        conn.close()
                    return
                ingestion_match = re.fullmatch(
                    r"/api/knowledge-ingestions/([^/]+)", parsed.path
                )
                ingestion_candidate_match = re.fullmatch(
                    r"/api/knowledge-ingestions/([^/]+)/candidates/([^/]+)",
                    parsed.path,
                )
                if ingestion_candidate_match:
                    workspace = (params.get("workspace_id") or [""])[0].strip()
                    self.send_json(knowledge_ingestion_candidate(
                        unquote(ingestion_candidate_match.group(1)),
                        unquote(ingestion_candidate_match.group(2)),
                        workspace,
                    ))
                    return
                if ingestion_match:
                    workspace = (params.get("workspace_id") or [""])[0].strip()
                    self.send_json(knowledge_ingestion_status(
                        unquote(ingestion_match.group(1)), workspace
                    ))
                    return
                # P6 ToolRun 状态面：/api/tool-runs/<run_id>（只读，委托
                # rp-tool status → rp-mcp rip.get_run_status，与创建同一条
                # 受治理通道；状态里带终态 Artifact/Evidence 引用）。
                if parsed.path.startswith("/api/tool-runs/"):
                    rest = unquote(parsed.path[len("/api/tool-runs/"):]).strip("/")
                    if rest and "/" not in rest:
                        self.send_json(tool_run_status(rest))
                        return
                # P6 知识卡审核详情：/api/knowledge-cards/<kc-id>
                if parsed.path.startswith("/api/knowledge-cards/"):
                    card = unquote(
                        parsed.path[len("/api/knowledge-cards/"):]
                    ).strip("/")
                    if card and "/" not in card:
                        self.send_json(handle_knowledge_card_detail(None, params, card))
                        return
                # P6 知识反馈候选详情：/api/feedback-candidates/<kfc-id>
                if parsed.path.startswith("/api/feedback-candidates/"):
                    candidate = unquote(
                        parsed.path[len("/api/feedback-candidates/"):]
                    ).strip("/")
                    if candidate and "/" not in candidate:
                        self.send_json(handle_feedback_candidate_detail(
                            None, params, candidate
                        ))
                        return
                # P6-8 插件详情动态路径：/api/plugins/<id>?level=1|2|3
                if parsed.path.startswith("/api/plugins/"):
                    plugin_id = unquote(parsed.path[len("/api/plugins/"):]).strip("/")
                    if plugin_id and "/" not in plugin_id:
                        self.send_json(handle_plugin_detail(None, params, plugin_id))
                        return
                # RIP3 P1-2 文档详情动态路径：/api/documents/<doc_id>（版本历史）。
                if parsed.path.startswith("/api/documents/"):
                    document_id = unquote(parsed.path[len("/api/documents/"):]).strip("/")
                    if document_id and "/" not in document_id:
                        self.send_json(handle_document_detail(document_id))
                        return
                if parsed.path.startswith("/api/projects/"):
                    project_id = unquote(parsed.path[len("/api/projects/"):]).strip("/")
                    if project_id and "/" not in project_id:
                        project_params = parse_qs(parsed.query)
                        workspace = (project_params.get("workspace_id") or ["default"])[0]
                        self.send_json(handle_project_detail(project_id, workspace))
                        return
                if parsed.path.startswith("/api/research/assets/"):
                    asset_id = unquote(parsed.path[len("/api/research/assets/"):]).strip("/")
                    if asset_id and "/" not in asset_id:
                        asset_params = parse_qs(parsed.query)
                        workspace = (asset_params.get("workspace_id") or ["default"])[0]
                        self.send_json(handle_research_asset_detail(asset_id, workspace))
                        return
                # RIP3 P5-2 验证编排动态路径：计划详情（plan+items+events 聚合）
                # 与计划项详情（五态与依据面）。
                if parsed.path.startswith("/api/research/plans/"):
                    plan_id = unquote(parsed.path[len("/api/research/plans/"):]).strip("/")
                    if plan_id and "/" not in plan_id:
                        self.send_json(handle_research_plan_detail(plan_id))
                        return
                # P6 研究报告评估路径必须先于详情路径，以免把 /evaluation 当 report_id。
                if parsed.path.startswith("/api/research/reports/"):
                    suffix = unquote(parsed.path[len("/api/research/reports/"):]).strip("/")
                    if suffix.endswith("/evaluation"):
                        report_id = suffix.removesuffix("/evaluation")
                        if report_id and "/" not in report_id:
                            self.send_json(handle_research_report_evaluation(report_id))
                            return
                    elif suffix and "/" not in suffix:
                        report_id = suffix
                        self.send_json(handle_research_report_detail(report_id))
                        return
                if parsed.path.startswith("/api/research/items/"):
                    item_id = unquote(parsed.path[len("/api/research/items/"):]).strip("/")
                    if item_id and "/" not in item_id:
                        self.send_json(handle_research_item_detail(item_id))
                        return
                # Skill 正文动态路径：/api/skills/<id>/body（正文单独回读，
                # 列表只给元数据）。必须先于任何 /api/skills/ 的 id 分支。
                if parsed.path.startswith("/api/skills/"):
                    rest = unquote(parsed.path[len("/api/skills/"):]).strip("/")
                    if rest.endswith("/body"):
                        self.send_json(get_skill_body(rest[: -len("/body")]))
                        return
                    if rest and "/" not in rest:
                        detail_conn = connect_ro()
                        try:
                            self.send_json(handle_skills(detail_conn, {"skill_id": [rest]}))
                        finally:
                            detail_conn.close()
                        return
                # RIP3 P5-9b 证据档动态路径：/api/research/evidence/<id>（单条详情）。
                if parsed.path.startswith("/api/research/evidence/"):
                    evidence_id = unquote(parsed.path[len("/api/research/evidence/"):]).strip("/")
                    # Payload 分支必须先于纯详情匹配：/<id>/payload 含斜杠，
                    # 旧分支的 "/" not in id 判定会让它静默落空。
                    if evidence_id.endswith("/payload"):
                        self.send_json(get_evidence_payload(evidence_id[: -len("/payload")]))
                        return
                    if evidence_id and "/" not in evidence_id:
                        self.send_json(handle_research_evidence_detail(evidence_id))
                        return
                # WSW-3 History/Repeater 动态路径（W3-D3/D8）：详情 / Body 按需
                #（单响应帽 8MiB 超帽 413 + x-wsw-body-sha256 校验头）/ tab 详情。
                if parsed.path.startswith("/api/wsw/history/"):
                    rest = unquote(parsed.path[len("/api/wsw/history/"):]).strip("/")
                    if rest.endswith("/body"):
                        exchange_id = rest[: -len("/body")]
                        payload, sha = _wsw_history_body(None, exchange_id, params)
                        self.send_json(payload, extra_headers={"x-wsw-body-sha256": sha})
                        return
                    if rest and "/" not in rest:
                        self.send_json(_wsw_history_detail(None, rest))
                        return
                # WSW-5/6 帧详情动态路径（D4）：/api/wsw/ws/frames/{id}
                #（?payload=1 按需 CAS 回读）。
                if parsed.path.startswith("/api/wsw/ws/frames/"):
                    rest = unquote(parsed.path[len("/api/wsw/ws/frames/"):]).strip("/")
                    if rest and "/" not in rest:
                        self.send_json(_wsw_ws_frame_detail(rest, params))
                        return
                # WSW-4 Fuzzer 动态路径（D8）：/api/wsw/fuzz/jobs/{id}（job
                # + case 计数详情）。
                if parsed.path.startswith("/api/wsw/fuzz/jobs/"):
                    rest = unquote(parsed.path[len("/api/wsw/fuzz/jobs/"):]).strip("/")
                    if rest and "/" not in rest:
                        self.send_json(_wsw_fuzz_job_detail(rest))
                        return
                if parsed.path.startswith("/api/wsw/repeater/tabs/"):
                    rest = unquote(parsed.path[len("/api/wsw/repeater/tabs/"):]).strip("/")
                    if rest and "/" not in rest:
                        self.send_json(_wsw_repeater_tab_detail(None, rest))
                        return
                raise ApiError(404, "no_route", f"未知 API：{parsed.path}")
            file_path = self.resolve_static(parsed.path)
            if (
                file_path is None
                and SPA_FALLBACK
                and "text/html" in (self.headers.get("Accept") or "")
                and "." not in parsed.path.rstrip("/").rsplit("/", 1)[-1]
            ):
                # SPA deep-link fallback only for HTML navigation. Missing JS/CSS,
                # arbitrary assets, and all /api/* paths remain real 404 responses.
                file_path = self.resolve_static("/index.html")
            if file_path is None:
                raise ApiError(404, "not_found", f"路径不存在或越界：{parsed.path}")
            self.send_static_file(file_path)
        except ApiError as exc:
            self.send_api_error(exc)
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            # A browser may cancel a fetch while navigating. This is a client
            # disconnect, not a server-side 5xx.
            self._audit_note(499)
        except Exception as exc:  # 兜底：不泄露堆栈给客户端
            self.send_json({"error": {"code": "internal", "message": f"内部错误：{exc}"}}, status=500)
        finally:
            self._finish_audit("GET", parsed.path, t0)

    def _handle_sse_events(self, params: dict) -> None:
        """GET /api/events（MA-4 D1/D3）：SSE close-delimited 流。形状 =
        200 + text/event-stream + Cache-Control: no-store + 零 Content-Length
        （protocol_version 缺省 HTTP/1.0 → 连接关闭即流终；EventSource /
        curl -N / fetch 均可消费）。零 SQL 写：事件源与重放全经 connect_ro
        只读 tail（D2/D3）；限频只计本连接时刻一次（do_GET 顶部既有调用序）。
        断连清理：finally 摘除注册条目（连接数回落——判据 5）。"""
        caller_filter = clean_str(params, "caller")
        kinds_raw = clean_str(params, "kinds") or ""
        kinds: list[str] = []
        for word in (w.strip() for w in kinds_raw.split(",")):
            if not word:
                continue
            if word not in SSE_KINDS:
                raise ApiError(400, "invalid_param",
                               f"未知事件 kind：{word}（词表 {', '.join(SSE_KINDS)}）")
            kinds.append(word)
        with _sse_lock:
            if len(_sse_registry) >= SSE_MAX_CLIENTS:
                raise ApiError(503, "sse_capacity",
                               f"SSE 订阅连接数超帽（RP_SSE_MAX_CLIENTS={SSE_MAX_CLIENTS}）")
            sub = {
                "queue": deque(),
                "filters": {"caller": caller_filter, "kinds": frozenset(kinds)},
                "cond": threading.Condition(),
                "alive": True,
            }
            _sse_registry.append(sub)
            _sse_ensure_tail_locked()
        try:
            replay: list[dict] = []
            last_id = (self.headers.get("Last-Event-ID") or "").strip()
            if last_id:
                # 流头之前：回看窗查询失败可安全回 JSON 错误（未入流态）。
                replay = _sse_replay_events(last_id)
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream; charset=utf-8")
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self._audit_note(200)
            self.wfile.flush()
            dedup: set[str] = set()
            for ev in replay:
                dedup.add(_sse_sig(ev))
                self.wfile.write(_sse_frame(ev).encode("utf-8"))
            self.wfile.flush()
            try:
                self._sse_stream_loop(sub, dedup)
            except (BrokenPipeError, ConnectionResetError, OSError):
                pass  # 客户端断连：finally 清注册（连接数回落）
        finally:
            with _sse_lock:
                sub["alive"] = False
                try:
                    _sse_registry.remove(sub)
                except ValueError:
                    pass

    def _sse_stream_loop(self, sub: dict, dedup: set[str]) -> None:
        """逐帧写队列事件；空等心跳 `: ping` 注释行（RP_SSE_HEARTBEAT_S）；
        重放去重：重叠区（重放窗口 ∩ live 队列）不重发，首个非重叠事件后
        停止去重。写失败（断连）向上抛由调用方清理。"""
        heartbeat_deadline = time.monotonic() + SSE_HEARTBEAT_S
        draining = bool(dedup)
        while True:
            ev = None
            with sub["cond"]:
                while not sub["queue"]:
                    remaining = heartbeat_deadline - time.monotonic()
                    if remaining <= 0:
                        break
                    sub["cond"].wait(remaining)
                if sub["queue"]:
                    ev = sub["queue"].popleft()
            if ev is None:
                self.wfile.write(b": ping\n\n")
                self.wfile.flush()
                heartbeat_deadline = time.monotonic() + SSE_HEARTBEAT_S
                continue
            if draining:
                if _sse_sig(ev) in dedup:
                    continue
                draining = False
                dedup.clear()
            self.wfile.write(_sse_frame(ev).encode("utf-8"))
            self.wfile.flush()
            heartbeat_deadline = time.monotonic() + SSE_HEARTBEAT_S

    def _reject_write(self) -> None:
        self.send_json(
            {"error": {"code": "readonly", "message": "只读工作台：该路径不提供写端点"}},
            status=405,
        )

    def do_PATCH(self) -> None:  # noqa: N802
        """WSW-3 写面：PATCH /api/wsw/history/{id} tags/notes（D7 小控制行
        Python 直写；exchange 行本身 Rust-only）。其余路径保持只读 405。"""
        parsed = urlparse(self.path)
        t0 = time.monotonic()
        try:
            self.require_same_origin()
            project_match = re.fullmatch(r"/api/projects/([^/]+)", parsed.path)
            if project_match:
                check_rate_limit()
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write", "Projects 写端点要求启用鉴权")
                body = self._read_json_body()
                project_params = parse_qs(parsed.query)
                workspace = (project_params.get("workspace_id") or ["default"])[0]
                payload = _rp_verify_json(["project-update", "--project", unquote(project_match.group(1)),
                                           "--workspace", workspace, "--json", json.dumps(body, ensure_ascii=False)])
                self.send_json(payload)
                return
            if parsed.path.startswith("/api/wsw/history/"):
                check_rate_limit()
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "WSW 写端点要求启用鉴权（配置 RP_AUTH_TOKEN 或令牌文件）")
                exchange_id = unquote(parsed.path[len("/api/wsw/history/"):]).strip("/")
                if not exchange_id or "/" in exchange_id:
                    raise ApiError(404, "not_found", f"路径不存在：{parsed.path}")
                body = self._read_json_body()
                self.send_json(_wsw_history_patch(exchange_id, body))
                return
            tab_match = re.fullmatch(r"/api/wsw/repeater/tabs/([^/]+)", parsed.path)
            if tab_match:
                check_rate_limit()
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "WSW 写端点要求启用鉴权（配置 RP_AUTH_TOKEN 或令牌文件）")
                body = self._read_json_body()
                self.send_json(_wsw_repeater_tab_patch(unquote(tab_match.group(1)), body))
                return
            self._reject_write()
        except ApiError as exc:
            self.send_api_error(exc)
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            self._audit_note(499)
        except Exception as exc:  # 兜底：不泄露堆栈给客户端
            self.send_json({"error": {"code": "internal", "message": f"内部错误：{exc}"}}, status=500)
        finally:
            self._finish_audit("PATCH", parsed.path, t0)

    def do_PUT(self) -> None:  # noqa: N802
        """WSW-3 写面：PUT tab request = 新 version 行追加（append-only，
        表上无 UPDATE/DELETE 路径，W3-D1/D8.3）。其余路径保持只读 405。"""
        parsed = urlparse(self.path)
        t0 = time.monotonic()
        try:
            match = re.fullmatch(r"/api/wsw/repeater/tabs/([^/]+)/request", parsed.path)
            if match:
                check_rate_limit()
                self.require_same_origin()
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "WSW 写端点要求启用鉴权（配置 RP_AUTH_TOKEN 或令牌文件）")
                body = self._read_json_body()
                self.send_json(_wsw_repeater_tab_put_request(unquote(match.group(1)), body))
                return
            self._reject_write()
        except ApiError as exc:
            self.send_api_error(exc)
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            self._audit_note(499)
        except Exception as exc:
            self.send_json({"error": {"code": "internal", "message": f"内部错误：{exc}"}}, status=500)
        finally:
            self._finish_audit("PUT", parsed.path, t0)

    do_DELETE = _reject_write

    def do_POST(self) -> None:  # noqa: N802
        """写面白名单（本文件对数据面零直连 SQL 写）：
        - /api/plugins/*（P6-8）：经 rp-plugin 子进程走 plugin-runtime 状态机
          与 audit-engine；
        - /api/workflow-runs（P8-3）：action=run 受理新 run；
        - /api/workflow-runs/<run_id>/{pause,resume,retry}（P8-3）：经
          rp-workflow 子进程走 workflow-engine 控制面与执行器；
        - /api/workflows（P8-4）：put 画布保存（definition-v1 经 rp-workflow
          put 子进程落库，版本存储侧递增）；
        - /api/research/plans/<plan_id>/report：completed P5 plan 经 rp-report
          生成经校验的 Report IR v1 并落库；
        - /api/tool-runs（P6）：仅 T0 + network:none + no-secrets 本地工具，
          经 rp-tool → rp-mcp → Tool Engine 派发，运行记录只写独立 ToolRun DB。
        其余路径保持只读 405。写端点强制 Bearer（鉴权关闭时明确拒绝写），
        鉴权四件套（require_auth / constant-time 比较 / 失败节流 / 写面
        强制鉴权）保持不变。P9-3 增量：全局限频先行（429 rate_limited +
        Retry-After），对外访问审计收尾落 JSONL。"""
        parsed = urlparse(self.path)
        t0 = time.monotonic()
        try:
            check_rate_limit()
            self.require_same_origin()
            if parsed.path.startswith("/api/qrel-review"):
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(
                        403,
                        "auth_required_for_write",
                        "qrel review writes require Bearer authentication",
                    )
                body = self._read_json_body(32_768)
                if parsed.path == "/api/qrel-review/batches":
                    self.send_json(qrel_review_create(body), status=201)
                    return
                judgment_match = re.fullmatch(
                    r"/api/qrel-review/batches/([^/]+)/judgments", parsed.path
                )
                if judgment_match:
                    payload = qrel_review_judge(
                        unquote(judgment_match.group(1)),
                        body,
                        getattr(self, "_audit_caller", None),
                    )
                    self.send_json(payload, status=201)
                    return
                raise ApiError(404, "unknown_qrel_review_route", "Unknown qrel review write route")
            # RIP3 WSW-2 写面：CA 导出/重生成（confirm）+ listener start/stop。
            if parsed.path.startswith("/api/wsw/"):
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "WSW 写端点要求启用鉴权（配置 RP_AUTH_TOKEN 或令牌文件）")
                body = self._read_json_body()
                payload = wsw_post_route(parsed.path, body)
                self.send_json(payload)
                return
            # RIP3 P1-2 文档导入写面：base64 内容经 rp-doc 子进程
            # （magic bytes + CAS + 单事务落对象/来源/文档/版本），本进程零直连 PG。
            if parsed.path == "/api/documents/import":
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "文档导入写端点要求启用鉴权（配置 RP_AUTH_TOKEN 或令牌文件）")
                body = self._read_json_body(DOC_IMPORT_MAX_BYTES * 2)
                self.send_json(documents_import_post(body))
                return
            if parsed.path == "/api/knowledge-ingestions":
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "知识摄入写端点要求启用鉴权")
                body = self._read_json_body()
                if not isinstance(body, dict):
                    raise ApiError(400, "bad_body", "JSON object body required")
                header_key = self.headers.get("Idempotency-Key", "").strip()
                if header_key:
                    body_key = str(body.get("idempotency_key") or "").strip()
                    if body_key and body_key != header_key:
                        raise ApiError(400, "idempotency_key_mismatch",
                                       "body idempotency_key 与 Idempotency-Key 不一致")
                    body["idempotency_key"] = header_key
                caller = getattr(self, "_audit_caller", None) or "authenticated-api"
                self.send_json(knowledge_ingestion_post(body, caller))
                return
            ingestion_retry_match = re.fullmatch(
                r"/api/knowledge-ingestions/([^/]+)/retry", parsed.path
            )
            if ingestion_retry_match:
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "知识摄入 retry 端点要求启用鉴权")
                body = self._read_json_body()
                workspace = str(body.get("workspace_id") or "").strip()
                self.send_json(knowledge_ingestion_retry(
                    unquote(ingestion_retry_match.group(1)), workspace
                ))
                return
            # M10 批次审核写面：decide/undo/apply（dry-run 默认）+ import。
            if parsed.path.startswith("/api/review-batches/"):
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "批次审核写端点要求启用鉴权（配置 RP_AUTH_TOKEN 或令牌文件）")
                body = self._read_json_body()
                action = parsed.path[len("/api/review-batches/"):].strip("/")
                self.send_json(review_batches_post(action, body))
                return
            if parsed.path == "/api/projects":
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write", "Projects 写端点要求启用鉴权")
                body = self._read_json_body()
                payload = _rp_verify_json(["project-create", "--json", json.dumps(body, ensure_ascii=False)])
                self.send_json(payload, status=201)
                return
            if parsed.path == "/api/tasks":
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write", "Research Task 写端点要求启用鉴权")
                body = self._read_json_body()
                if not isinstance(body, dict):
                    raise ApiError(400, "bad_body", "JSON object body required")
                self.send_json(research_task_create(body), status=201)
                return
            if parsed.path == "/api/research/plans":
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write", "Research Plan 写端点要求启用鉴权")
                body = self._read_json_body()
                if not isinstance(body, dict):
                    raise ApiError(400, "bad_body", "JSON object body required")
                self.send_json(research_plan_create(body), status=201)
                return
            if parsed.path == "/api/tool-runs":
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "ToolRun 写端点要求启用 Bearer 鉴权")
                body = self._read_json_body(65_536 + 4096)
                if not isinstance(body, dict):
                    raise ApiError(400, "bad_body", "JSON object body required")
                authorization = self.headers.get("Authorization", "")
                caller_token = (
                    authorization[7:].strip()
                    if authorization.startswith("Bearer ") else None
                )
                # Preserve the legacy API audit branch, but resolve the mapped
                # key again for the ToolRun's own caller attribution (rp-mcp
                # resolves the same token before Engine.submit_for_caller).
                run_caller = _resolve_caller_key(authorization.strip()) or getattr(
                    self, "_audit_caller", None
                )
                self.send_json(tool_run_create(
                    body, run_caller, caller_token
                ), status=201)
                return
            # P6 ToolRun 取消面：协作式取消请求（仅 RUNNING /
            # WAITING_FOR_RUNNER 受理，其余状态由引擎回 accepted=false，
            # 不伪造终态）。写权在 Tool Engine，本进程零直连。
            tool_run_cancel_match = re.fullmatch(r"/api/tool-runs/([^/]+)/cancel", parsed.path)
            if tool_run_cancel_match:
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "ToolRun 取消端点要求启用 Bearer 鉴权")
                self._read_json_body(4096)
                self.send_json(
                    tool_run_cancel(unquote(tool_run_cancel_match.group(1)))
                )
                return
            # P6 图谱审核写面：经 rp-graph-review 子进程走
            # intel_db::knowledge_graph 的两阶段审核（源先于关系），本进程
            # 零直连 PG。批准动作会被引擎以「无置信度 / 无当前带哈希 Evidence
            # 源」拒绝，该拒绝原样回 422。
            if parsed.path.startswith("/api/graph/"):
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "图谱审核写端点要求启用鉴权")
                relation_match = re.fullmatch(
                    r"/api/graph/relations/([^/]+)/(approve|reject)", parsed.path
                )
                source_match = re.fullmatch(
                    r"/api/graph/sources/([^/]+)/(approve|reject|quarantine)", parsed.path
                )
                if relation_match or source_match:
                    body = self._read_json_body(4_096)
                    if relation_match:
                        self.send_json(graph_decide_relation(
                            unquote(relation_match.group(1)), relation_match.group(2), body
                        ))
                        return
                    self.send_json(graph_decide_source(
                        unquote(source_match.group(1)), source_match.group(2), body
                    ))
                    return
                raise ApiError(404, "unknown_graph_route", "Unknown graph write route")
            # P6 知识卡审核决策：批准即进正式研究上下文，引擎侧双闸照常生效。
            if parsed.path.startswith("/api/knowledge-cards/"):
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "知识卡审核写端点要求启用鉴权")
                decision = re.fullmatch(
                    r"/api/knowledge-cards/([^/]+)/(approve|reject|quarantine|deprecate)",
                    parsed.path,
                )
                if decision:
                    body = self._read_json_body(4_096)
                    self.send_json(card_decide(
                        unquote(decision.group(1)), decision.group(2), body
                    ))
                    return
                raise ApiError(404, "unknown_card_route", "Unknown knowledge card route")
            # P6 知识反馈候选决策：Promote 只铸出 CANDIDATE 态知识卡，不发布。
            if parsed.path.startswith("/api/feedback-candidates/"):
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "知识候选审核写端点要求启用鉴权")
                decision = re.fullmatch(
                    r"/api/feedback-candidates/([^/]+)/(promote|reject)", parsed.path
                )
                if decision:
                    body = self._read_json_body(4_096)
                    self.send_json(feedback_decide(
                        unquote(decision.group(1)), decision.group(2), body
                    ))
                    return
                raise ApiError(404, "unknown_feedback_route", "Unknown feedback candidate route")
            if parsed.path == "/api/research/assets":
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write", "Research Assets 写端点要求启用鉴权")
                body = self._read_json_body()
                payload = _rp_verify_json(["asset-create", "--json", json.dumps(body, ensure_ascii=False)])
                self.send_json(payload, status=201)
                return
            asset_write_match = re.fullmatch(r"/api/research/assets/([^/]+)/(endpoints|observations|technology)", parsed.path)
            if asset_write_match:
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write", "Research Asset 写端点要求启用鉴权")
                asset_id, resource = unquote(asset_write_match.group(1)), asset_write_match.group(2)
                command = {"endpoints":"asset-endpoint-add", "observations":"asset-observation-add",
                           "technology":"asset-technology-add"}[resource]
                body = self._read_json_body()
                payload = _rp_verify_json([command, "--asset", asset_id, "--json",
                                           json.dumps(body, ensure_ascii=False)])
                self.send_json(payload, status=201)
                return
            project_asset_match = re.fullmatch(r"/api/projects/([^/]+)/assets", parsed.path)
            if project_asset_match:
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write", "Project asset relation 写端点要求启用鉴权")
                body = self._read_json_body()
                asset_id = str(body.get("asset_id") or "").strip()
                role = str(body.get("role") or "in_scope")
                if not asset_id:
                    raise ApiError(400, "missing_asset_id", "asset_id 为必填字段")
                payload = _rp_verify_json(["project-link-asset", "--project", unquote(project_asset_match.group(1)),
                                           "--asset", asset_id, "--role", role])
                self.send_json(payload, status=201)
                return
            project_task_match = re.fullmatch(r"/api/projects/([^/]+)/tasks", parsed.path)
            if project_task_match:
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write", "Project task relation 写端点要求启用鉴权")
                body = self._read_json_body()
                task_id = str(body.get("task_id") or "").strip()
                role = str(body.get("role") or "research")
                if not task_id:
                    raise ApiError(400, "missing_task_id", "task_id 为必填字段")
                payload = _rp_verify_json(["project-link-task", "--project", unquote(project_task_match.group(1)),
                                           "--task", task_id, "--role", role])
                self.send_json(payload, status=201)
                return
            # P8-4 workflow 定义保存（画布图转 definition JSON 走版本递增）。
            if parsed.path == "/api/workflows":
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "workflow 写端点要求启用鉴权（配置 RP_AUTH_TOKEN 或令牌文件）")
                body = self._read_json_body()
                self.send_json(workflow_put(body))
                return
            # MA-3（D4②）REST 派发面：POST /api/subtasks（多 key 命中的
            # caller 才可派发；legacy/鉴权关闭 403 fail-closed）。
            if parsed.path == "/api/subtasks":
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "子任务派发端点要求启用鉴权（多 key 署名面）")
                body = self._read_json_body()
                self.send_json(subtask_dispatch(body, self._audit_caller))
                return
            # P8-3 workflow 写面（run 走集合路径，pause/resume/retry 走动态路径）。
            if parsed.path == "/api/workflow-runs":
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "workflow 写端点要求启用鉴权（配置 RP_AUTH_TOKEN 或令牌文件）")
                body = self._read_json_body()
                # MA-3（D4③）：run 级 caller 恒取鉴权面（多 key 命中的
                # caller_id；legacy default / 鉴权关闭 = None 零回归）。
                run_caller = (self._audit_caller
                              if self._audit_caller and self._audit_caller != "default"
                              else None)
                self.send_json(workflow_write("run", None, body, run_caller))
                return
            parts = parsed.path.strip("/").split("/")
            # 形状一：/api/workflow-runs/<action>（run_id 在 body）。
            if len(parts) == 3 and parts[0] == "api" and parts[1] == "workflow-runs" \
                    and parts[2] in WORKFLOW_WRITE_ACTIONS:
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "workflow 写端点要求启用鉴权（配置 RP_AUTH_TOKEN 或令牌文件）")
                body = self._read_json_body()
                self.send_json(workflow_write(parts[2], body.get("run_id") or None, body))
                return
            # 形状二：/api/workflow-runs/<run_id>/<action>（REST 动态路径）。
            if len(parts) == 4 and parts[0] == "api" and parts[1] == "workflow-runs" \
                    and parts[3] in WORKFLOW_WRITE_ACTIONS:
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "workflow 写端点要求启用鉴权（配置 RP_AUTH_TOKEN 或令牌文件）")
                body = self._read_json_body()
                self.send_json(workflow_write(parts[3], unquote(parts[2]), body))
                return
            # P5-6 验证计划控制面：/api/research/plans/<plan_id>/<action>。
            if len(parts) == 5 and parts[0] == "api" and parts[1] == "research" \
                    and parts[2] == "plans" and parts[4] in RESEARCH_PLAN_CONTROL_ACTIONS:
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "验证计划控制端点要求启用鉴权（配置 RP_AUTH_TOKEN 或令牌文件）")
                self.send_json(research_plan_control(parts[4], unquote(parts[3])))
                return
            # P6 执行派发面：/api/research/plans/<plan_id>/execute（异步受理）。
            if len(parts) == 5 and parts[0] == "api" and parts[1] == "research" \
                    and parts[2] == "plans" and parts[4] == "execute":
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(403, "auth_required_for_write",
                                   "验证计划执行端点要求启用鉴权（配置 RP_AUTH_TOKEN 或令牌文件）")
                body = self._read_json_body(65536)
                self.send_json(research_plan_execute(unquote(parts[3]), body))
                return
            if len(parts) == 5 and parts[0] == "api" and parts[1] == "research" \
                    and parts[2] == "plans" and parts[4] == "report":
                self.require_auth()
                if not AUTH_ENABLED:
                    raise ApiError(
                        403,
                        "auth_required_for_write",
                        "报告生成端点要求启用鉴权（配置 RP_AUTH_TOKEN 或令牌文件）",
                    )
                self.send_json(handle_research_plan_report(unquote(parts[3])))
                return
            if not parsed.path.startswith("/api/plugins/"):
                raise ApiError(405, "readonly", "只读工作台：该路径不提供写端点")
            self.require_auth()
            if not AUTH_ENABLED:
                raise ApiError(403, "auth_required_for_write",
                               "插件写端点要求启用鉴权（配置 RP_AUTH_TOKEN 或令牌文件）")
            body = self._read_json_body()
            parts = parsed.path.strip("/").split("/")
            if len(parts) == 3 and parts[2] == "install":
                self.send_json(plugin_write("install", body.get("plugin_id") or "", body))
                return
            # P10-2：Manifest 只读预检（安装确认对话框的预览面，零写入）。
            if len(parts) == 3 and parts[2] == "manifest-inspect":
                self.send_json(plugin_manifest_inspect(body))
                return
            if len(parts) == 4:
                plugin_id, action = unquote(parts[2]), parts[3]
                if action not in PLUGIN_WRITE_ACTIONS and action != "upgrade":
                    raise ApiError(404, "no_route", f"未知插件写操作：{action}")
                self.send_json(plugin_write(action, plugin_id, body))
                return
            raise ApiError(404, "no_route", f"未知写端点：{parsed.path}")
        except ApiError as exc:
            self.send_api_error(exc)
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            self._audit_note(499)
        except Exception as exc:  # 兜底：不泄露堆栈
            self.send_json({"error": {"code": "internal", "message": f"内部错误：{exc}"}}, status=500)
        finally:
            self._finish_audit("POST", parsed.path, t0)

    def _read_json_body(self, max_bytes: int = 1_048_576) -> dict:
        """读 POST JSON 请求体（缺省 1 MiB；文档导入面按
        RP_DOC_IMPORT_MAX_BYTES*2 放宽，base64 膨胀系数 4/3 余量）。"""
        length = int(self.headers.get("Content-Length") or 0)
        if length > max_bytes:
            raise ApiError(413, "payload_too_large", f"请求体超过 {max_bytes} 字节上限")
        raw = self.rfile.read(length).decode("utf-8") if length else "{}"
        try:
            return json.loads(raw) if raw else {}
        except json.JSONDecodeError:
            raise ApiError(400, "bad_json", "请求体不是合法 JSON")


def main() -> int:
    if not os.path.isdir(STATIC_DIR):
        print(f"[rp-server] 静态目录缺失：{STATIC_DIR}", file=sys.stderr)
        return 1
    server = ThreadingHTTPServer((HOST, PORT), RpHandler)
    print(f"[rp-server] listening http://{HOST}:{PORT}  (db: {DB_PATH}, mode=ro)")
    print(f"[rp-server] plugin db (P6-8 插件数据面, ro): {PLUGIN_DB_PATH}"
          f" | rp-plugin: {PLUGIN_BIN} {' '.join(PLUGIN_BIN_ARGS)}")
    if AUX_DB_PATH:
        print(f"[rp-server] aux db (Phase 1-4 数据面, ro attach): {AUX_DB_PATH}")
    else:
        print("[rp-server] aux db: 未配置（/api/tools|runs|runtime 按守卫降级为空态说明）")
    print(f"[rp-server] static dir: {STATIC_DIR}")
    if AUTH_ENABLED:
        print("[rp-server] 鉴权：已启用（Bearer Token）")
    else:
        print(
            "[rp-server] 警告：鉴权未启用（本地开发模式）。任何能访问该端口的人都可读取全部 API 数据；"
            "对外或非常规环境使用请先配置 RP_AUTH_TOKEN 或令牌文件（apps/server/rp_service.sh gen-token）",
            file=sys.stderr,
        )
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("[rp-server] shutting down")
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
