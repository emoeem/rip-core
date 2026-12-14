#!/usr/bin/env node
/**
 * RTIS MCP 启动器（vc3，2026-12-14）。
 *
 * 协议层已迁到 Rust `rtis-mcp`（crates/rtis-kit/src/mcp.rs，rmcp 3.10.0）：
 * initialize 生命周期、协议版本协商、通知静默、tools/list/tools/call 的
 * JSON-RPC 信封全部由 rmcp 承载。本文件只负责找到二进制并把 stdio 交给它，
 * 不再自己解析 JSON-RPC（旧手写循环已退役）。
 *
 * 保留的约定：
 *   · RTIS_HOME  -- kit 根目录（默认 = 本文件所在目录）
 *   · RTIS_DB    -- 知识库路径（默认 $RTIS_HOME/knowledge.db）
 *   · RTIS_RUN_ID -- 本次会话的 run 标识（默认由 Rust 侧生成）
 *   · RTIS_MCP_BIN -- 显式指定 rtis-mcp 二进制路径（最高优先级）
 *   · stdout 只由子进程写 MCP 协议消息；本启动器日志一律走 stderr。
 */
import { existsSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { spawn } from 'node:child_process'

const ROOT = process.env.RTIS_HOME || dirname(fileURLToPath(import.meta.url))

function findBin() {
  const cands = []
  if (process.env.RTIS_MCP_BIN) cands.push(process.env.RTIS_MCP_BIN)
  let d = ROOT
  for (let i = 0; i < 10; i += 1) {
    cands.push(join(d, 'target', 'release', 'rtis-mcp'))
    cands.push(join(d, 'target', 'debug', 'rtis-mcp'))
    const parent = dirname(d)
    if (parent === d) break
    d = parent
  }
  const cwd = process.cwd()
  cands.push(join(cwd, 'target', 'release', 'rtis-mcp'))
  cands.push(join(cwd, 'target', 'debug', 'rtis-mcp'))
  for (const c of cands) {
    try {
      if (existsSync(c)) return c
    } catch { /* noop */ }
  }
  return ''
}

function fail(msg) {
  try { process.stderr.write('[rtis-mcp] ' + msg + '\n') } catch { /* noop */ }
  process.exit(1)
}

const bin = findBin()
if (!bin) {
  fail(
    '未找到 rtis-mcp 二进制。先构建：cargo build --offline -p rtis-kit --bin rtis-mcp，' +
    '或设置 RTIS_MCP_BIN 指到二进制。'
  )
}

const env = {
  ...process.env,
  RTIS_HOME: ROOT,
}
if (!env.RTIS_DB) env.RTIS_DB = join(ROOT, 'knowledge.db')

try {
  process.stderr.write(`[rtis-mcp] launching ${bin}\n`)
} catch { /* noop */ }

const child = spawn(bin, [], { stdio: 'inherit', env })
child.on('error', (e) => fail(`启动失败: ${e.message}`))
child.on('exit', (code, signal) => {
  if (signal) process.exit(0)
  process.exit(code ?? 0)
})
for (const sig of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
  process.on(sig, () => {
    try { child.kill(sig) } catch { /* noop */ }
  })
}
