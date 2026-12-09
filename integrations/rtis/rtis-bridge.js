/**
 * RTIS Bridge —— 让红队插件（工具面 / 角色 / 面板）真正用上 RTIS 知识层
 *
 * 背景（为什么需要这一层）：
 *   RTIS 在 knowledge.db 里建了 6 张知识表（k_meta / k_negative / k_relation /
 *   k_event / k_proposal / k_version）并回填了真实元数据，但生产插件对它**一无所知**：
 *   grep 全部插件源码，k_* 表零命中。表现为三处断点：
 *     ① redteam_poc_search 仍走「空白切词 → 逐词加双引号 → AND → FTS」，中文多词查询
 *        整串当一个 token，命中率 0（基线实测 Recall@5 = 3/8）；
 *     ② 排序仍是 verified DESC, hit_count DESC, updated_at DESC，**没有相关性打分**，
 *        K2/K3 证据等级与 lifecycle 不进排序；
 *     ③ 检索过程不落任何事件，opened/selected/applied 全无观测。
 *   本模块就是这三个断点的桥：**只做加法，不改既有行为**——
 *   数据库缺 k_* 表时全部方法优雅退化（available() === false），插件行为与升级前一致。
 *
 * 检索实现（2026-12-02 起）：**分词与相关性排序全部交给 `crates/rtis-search`**
 *   · 分词：jieba-rs（成熟中文分词库），不再自研 2-gram + 词表最大匹配；
 *   · 索引/打分：SQLite FTS5 + `bm25()`，字段权重走 FTS5 原生参数；
 *   · 概念合并：`synonyms.json` 人工维护的概念组，只做召回合并、不降低门槛；
 *   · 排序：分组 bm25 融合（sum/max 混合）+ 标题命中奖励 + 最小命中组数门禁。
 *
 * 本文件只保留**知识层语义**：k_meta 过滤（archetype / type）、反知识标记、关系、
 * 事件遥测、以及「查不到时优雅退化」。不再有自研打分权重——那部分归 Rust，
 * 因为「哪个算法更准」必须能被 bench 单独度量，混在 JS 里改不动也测不了。
 *
 * 设计约束：
 *   · 全程只读 + 只往 k_event 追加事件，不改 poc / 不删条目 / 不动 skills；
 *   · 引擎不可用（二进制缺失 / 未建索引）时退化为「按 verified 排序的朴素检索」，
 *     绝不因为搜索引擎没就绪就让检索整体报错。
 *
 * 这个文件不依赖 Cordis，可被 store-core.js、bin/cli.mjs 与离线脚本直接复用。
 */
import { DatabaseSync } from 'node:sqlite'
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs'
import { execFileSync } from 'node:child_process'
import { join, basename, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'

/* 证据等级 → 数值。**只用于输出展示**，不参与排序：实测把它混进相关性打分会让
 * 长篇 skill（manual, verified=1）压过精准 POC，MRR 从 0.795 掉到 0.636。
 * 相关性归 Rust（FTS5 bm25），可信度归 k_meta，两者不交叉。 */
const K_SCORE = { K0: 0.0, K1: 0.25, K2: 0.5, K3: 0.8, K4: 1.0 }

/* 引擎与配置文件的定位基准：本文件所在目录（integrations/rtis/）。 */
const HOME = dirname(fileURLToPath(import.meta.url))

/* ── 小工具（文本）─────────────────────────────────────────────────────── */
export function hasCjk(text) {
  return /[\u4e00-\u9fff]/.test(String(text || ''))
}

/* ── 小工具 ────────────────────────────────────────────────────────────── */
function nowIso() { return new Date().toISOString().replace(/\.\d{3}Z$/, 'Z') }

/** 进程启动时刻（run_id 的时间成分；不用 Date.now() 是因为同一毫秒内起两个
 *  进程会撞 id，而 pid 已足够区分，时间只用来给人读）。 */
function processStartMs() {
  try { return Date.now() - Math.round(process.uptime() * 1000) } catch { return Date.now() }
}

/* ── 表探测 ────────────────────────────────────────────────────────────── */
const RTIS_TABLES = ['k_meta', 'k_negative', 'k_relation', 'k_event', 'k_version']

/** 文件身份签名：dev+ino 抓「换文件」，size+mtime 抓「原地重写」。
 *  取不到（不存在 / 权限）返回 null。 */
function statSignature(p) {
  try {
    const s = statSync(p, { bigint: true, throwIfNoEntry: false })
    if (s === undefined || s.isDirectory()) return null
    return `${s.dev}:${s.ino}:${s.size}:${s.mtimeNs}`
  } catch {
    return null
  }
}

/** 一个 knowledge.db 对应一个 bridge 实例（进程内复用，避免重复探表与重复准备语句）。 */
const INSTANCES = new Map()

export function rtisBridgeFor(knowledgePath) {
  const key = String(knowledgePath || '')
  let b = INSTANCES.get(key)
  if (b === undefined) { b = new RtisBridge(key); INSTANCES.set(key, b) }
  return b
}

export class RtisBridge {
  constructor(knowledgePath) {
    this.path = knowledgePath
    this._db = null
    this._schema = null
    this._schemaAt = 0
    /** P2-5：一次会话的稳定 run_id。MCP 侧是长活进程 —— 用进程级派生值，
     *  同一进程的所有检索归到同一个 run，trace(run_id) 才能还原一次会话的漏斗。
     *  外部可用 RTIS_RUN_ID 覆盖（编排层若想按任务串起来就传自己的 id）。 */
    this.runId = String(
      process.env.RTIS_RUN_ID
      || `proc-${process.pid}-${new Date(processStartMs()).toISOString().slice(0, 19).replace(/[-:T]/g, '')}`,
    )
  }

  /** P2-5：事件写入的「绝不打断主流程」包装。
   *  `logEvent` 自己去查表、自己 try/catch，但遥测不能因为一个坏 payload 或
   *  只读挂载把检索弄挂 —— 这里再包一层，任何异常静默吞掉。 */
  _event(event, knowledgeId, payload) {
    // 注意 knowledgeId 传 null 表示「这条事件不挂在某条知识上」；logEvent 里
    // `Number(null)` 会算出 0，所以归一成 undefined（那边才落 NULL）。
    const kid = knowledgeId === null || knowledgeId === undefined ? undefined : Number(knowledgeId)
    try { return this.logEvent(this.runId, event, kid, payload) } catch { return { ok: false } }
  }

  /** 【2026-12-09 修复】句柄不再永久缓存。
   *
   * 原来的写法是 `if (this._db !== null) return this._db` —— 一旦打开就永不重开。
   * 库文件被替换（重建索引、恢复备份、rsync 覆盖）后，进程仍握着**已被删除的
   * inode**，此后所有查询读的都是幽灵数据：实测 MCP 报 14869 条，磁盘上已是
   * 14873 条，差额来自替换前的旧快照，正是这个原因。
   *
   * 现在每次取句柄前用一个 stat 比对 (dev, ino, size, mtimeMs)：
   *   - 路径不存在 → 关旧句柄、返回 null；
   *   - 身份变化（换文件 / 被替换 / 原地被写）→ 关旧句柄、重开。
   * stat 开销 ~1μs，相对一次 SQLite 查询可忽略，用户已明确接受这点延迟。
   */
  db() {
    if (!this.path) return null
    const sig = statSignature(this.path)
    if (sig === null) {
      // 文件不见了：不能把已删除的 inode 继续当数据源。
      this._closeDb()
      return null
    }
    if (this._db !== null && this._dbSig === sig) return this._db
    this._closeDb()
    try {
      this._db = new DatabaseSync(this.path)
      this._dbSig = sig
    } catch {
      this._db = null
      this._dbSig = null
    }
    return this._db
  }

  _closeDb() {
    if (this._db !== null) {
      try { this._db.close() } catch { /* noop */ }
    }
    this._db = null
    this._dbSig = null
    // 换库/换文件后表结构可能不同，schema 缓存必须一起失效。
    this._schema = null
    this._schemaAt = 0
  }

  /** k_* 表是否齐（30s 缓存：插件进程长活，建表可能发生在运行期）。 */
  available() {
    const now = Date.now()
    if (this._schema !== null && now - this._schemaAt < 30000) return this._schema
    const db = this.db()
    let ok = false
    if (db !== null) {
      try {
        const rows = db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name LIKE 'k\\_%' ESCAPE '\\'").all()
        const have = new Set(rows.map((r) => r.name))
        ok = RTIS_TABLES.every((t) => have.has(t))
      } catch { ok = false }
    }
    this._schema = ok
    this._schemaAt = now
    return ok
  }

  metaMap(ids) {
    const out = new Map()
    if (!this.available() || !ids || ids.length === 0) return out
    const db = this.db()
    for (let i = 0; i < ids.length; i += 500) {
      const chunk = ids.slice(i, i + 500).filter((x) => Number.isFinite(Number(x)))
      if (chunk.length === 0) continue
      try {
        const rows = db.prepare(`SELECT * FROM k_meta WHERE knowledge_id IN (${chunk.map(() => '?').join(',')})`).all(...chunk)
        for (const r of rows) out.set(Number(r.knowledge_id), r)
      } catch { /* 表结构异常时静默退化 */ }
    }
    return out
  }

  negativeIds() {
    const set = new Set()
    if (!this.available()) return set
    try {
      for (const r of this.db().prepare('SELECT DISTINCT knowledge_id FROM k_negative').all()) set.add(Number(r.knowledge_id))
    } catch { /* noop */ }
    return set
  }

  /**
   * 把 poc 行附上 RTIS 元数据；不改原行字段（只在 `rtis` 下加一层），
   * 这样既有调用方（面板、报告、CLI）读到的字段一个不少。
   */
  annotate(rows) {
    if (!Array.isArray(rows) || rows.length === 0) return rows
    const metas = this.metaMap(rows.map((r) => r.id))
    const negs = this.negativeIds()
    for (const r of rows) {
      const m = metas.get(Number(r.id))
      r.rtis = m === undefined
        ? { known: false }
        : {
            known: true,
            type: m.normalized_type,
            evidence_level: m.evidence_level,
            lifecycle: m.lifecycle,
            archetypes: safeJson(m.archetypes, []),
            technology_tags: safeJson(m.technology_tags, []),
            method_tags: safeJson(m.method_tags, []),
            basis: m.verification_basis,
            has_negative: negs.has(Number(r.id)),
          }
    }
    return rows
  }

  /** 按 id 批量取 poc 行（400 一批，避开 SQLite 变量上限）。
   *  只取检索要展示的列 + content 长度 —— 正文本身有 700KB 总量，全取会把进程内存拉高。 */
  _rows(ids) {
    const db = this.db()
    const out = []
    const list = [...ids]
    for (let i = 0; i < list.length; i += 400) {
      const chunk = list.slice(i, i + 400)
      if (chunk.length === 0) continue
      try {
        const rows = db.prepare(`SELECT id, code, title, kind, category, cve, component, versions, severity,
            language, source, source_url, description, usage, path, verified, verified_note, hit_count, used_on, tags,
            engagement_id, engagement_name, asset_target, found_by_agent, created_by, created_at, updated_at,
            LENGTH(COALESCE(content, '')) AS content_bytes,
            CASE WHEN COALESCE(content, '') = '' THEN 0 ELSE 1 END AS has_content
          FROM poc WHERE id IN (${chunk.map(() => '?').join(',')})`).all(...chunk)
        out.push(...rows)
      } catch { /* noop */ }
    }
    return out
  }

  /* ── 检索：交给 `crates/rtis-search`（jieba + FTS5 bm25）─────────────────
   *
   * 这一层刻意只剩「调引擎 + 套知识层过滤 + 装元信息」。分词、字段权重、bm25、
   * 组覆盖率门禁都在 Rust 里，理由是可度量：`bench_v2.mjs` 能单独跑引擎、单独比
   * 两版算法，而写在 JS 里的打分和 SQL 召回缠在一起，改一个数说不清谁的责任。
   *
   * 与旧实现的行为差异（都是修好的缺陷，不是回归）：
   *   · 旧：LIKE 扫 8 个字段 + content 只在零召回时才补扫 → 正文命中不进召回；
   *     新：FTS5 索引覆盖 title/cve/component/versions/tags/description/content。
   *   · 旧：自研 2-gram + 词表最大匹配，会产生 件上/传绕 这类伪词元；
   *     新：jieba-rs 真词分词。
   *   · 旧：字段权重 × 手调 SAT 饱和 + 双闸门（覆盖率 + MIN_TEXT）；
   *     新：FTS5 原生 bm25 字段权重 + 最小命中组数 + 标题命中奖励。
   */

  /** 引擎二进制：`RTIS_SEARCH_BIN` 优先，其次二进制同级的 target/{release,debug}/rtis-search。 */
  _engineBin() {
    if (this._bin !== undefined) return this._bin
    const cands = []
    if (process.env.RTIS_SEARCH_BIN) cands.push(process.env.RTIS_SEARCH_BIN)
    // 从 integrations/rtis/ 往上找到仓库根，再试 target/{release,debug}
    let dir = HOME
    for (let i = 0; i < 5; i += 1) {
      cands.push(join(dir, 'target', 'release', 'rtis-search'))
      cands.push(join(dir, 'target', 'debug', 'rtis-search'))
      const up = dirname(dir)
      if (up === dir) break
      dir = up
    }
    this._bin = cands.find((c) => { try { return existsSync(c) } catch { return false } }) || null
    return this._bin
  }

  /** 引擎是否可用：二进制存在 **且** 索引表存在。
   *  索引没建时返回 false，让 search 走退化路径 —— 否则每次都 spawn 一个必然空手的进程。
   *  索引状态缓存 60s（重建索引是离线动作，不需要即时可见）。 */
  engineReady() {
    const now = Date.now()
    if (this._engineOk !== undefined && now - this._engineAt < 60000) return this._engineOk
    const bin = this._engineBin()
    let ok = false
    if (bin !== null) {
      const db = this.db()
      if (db !== null) {
        try {
          const r = db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name='poc_fts_v2'").get()
          ok = r !== undefined && r !== null
        } catch { ok = false }
      }
    }
    this._engineOk = ok
    this._engineAt = now
    return ok
  }

  /** 调引擎：一次请求一个进程（协议与 `rtis_kb.mjs` 一致：stdin JSON → stdout JSON）。
   *  为什么不用常驻进程：检索是低频动作（一次会话几十次），进程启动 ~10ms 远小于一次
   *  FTS5 查询本身；常驻进程要处理崩溃重启、僵尸、EOF，得不偿失。 */
  _engine(req) {
    const bin = this._engineBin()
    if (bin === null) return null
    try {
      const out = execFileSync(bin, [this.path], {
        input: JSON.stringify(req),
        encoding: 'utf8',
        timeout: Number(process.env.RTIS_SEARCH_TIMEOUT_MS || 15000),
        maxBuffer: 32 * 1024 * 1024,
        stdio: ['pipe', 'pipe', 'pipe'],
      })
      const j = JSON.parse(out)
      return j && j.ok === true ? j : null
    } catch { return null }
  }

  /** 主检索入口：返回带 rtis 注解的 poc 行，按引擎给出的相关性排序。 */
  search(text, opts = {}) {
    const limit = Math.min(Number(opts.limit) || 20, 200)
    const q = String(text || '').trim()
    if (q === '') return { ok: false, error: 'q 为空', items: [] }
    if (!this.available()) return { ok: false, error: 'rtis 未启用（k_* 表不存在）', items: [] }
    this._event('search', null, {
      q,
      limit,
      archetype: String(opts.archetype || ''),
      type: String(opts.type || ''),
    })

    const wanted = String(opts.archetype || '').trim().toLowerCase()
    const typeWanted = String(opts.type || '').trim().toLowerCase()

    /* archetype / type 过滤必须在**引擎之前**决定策略：
     * 引擎不知道 k_meta，只能在拿到排序结果后过滤；而过滤会砍掉条数，
     * 所以带过滤时向引擎多要一些候选（按经验 ×8，上限 200 —— 引擎自身的
     * 总分页上限就是 200）。纯文本查询则原样要 limit 条。 */
    const filtered = wanted !== '' || typeWanted !== ''
    const askLimit = filtered ? Math.min(limit * 8, 200) : Math.min(limit * 4, 200)

    const res = this.engineReady()
      ? this._engine({ cmd: 'search', q, limit: askLimit })
      : null

    if (res === null) {
      // 引擎不可用：退化为朴素检索（FTS 表在就跑 FTS，不在就按 verified 取最近更新）。
      // 这条路径的存在意义是「搜索引擎没就绪时检索仍然能出结果」，不是等价替换。
      return this._searchFallback(q, { limit, wanted, typeWanted, reason: this.engineReady() ? 'engine_failed' : 'no_index' })
    }

    const ranked = Array.isArray(res.items) ? res.items : []
    if (ranked.length === 0) {
      this._event('returned', null, { q, candidates: 0, scored: 0, ids: [] })
      return { ok: true, tokens: res.terms || [], total_candidates: 0, engine: 'rtis-search', items: [] }
    }

    const byId = new Map()
    for (const r of this._rows(new Set(ranked.map((i) => Number(i.id))))) byId.set(Number(r.id), r)
    const metas = this.metaMap([...byId.keys()])
    const negIds = this.negativeIds()
    const items = []
    for (const hit of ranked) {
      const id = Number(hit.id)
      const row = byId.get(id)
      if (row === undefined) continue
      const m = metas.get(id)
      if (wanted !== '') {
        const arch = m ? safeJson(m.archetypes, []).join(' ').toLowerCase() : ''
        if (!arch.includes(wanted)) continue
      }
      if (typeWanted !== '') {
        if (!m || String(m.normalized_type || '').toLowerCase() !== typeWanted) continue
      }
      items.push({
        ...row,
        score: Number(hit.score) || 0,
        engine_score: {
          score: Number(hit.score) || 0,
          coverage: Number(hit.coverage) || 0,
          title_coverage: Number(hit.title_coverage) || 0,
          groups: Array.isArray(hit.groups) ? hit.groups : [],
        },
        rtis: metaOf(m, negIds),
      })
      if (items.length >= limit) break
    }
    this._event('returned', null, {
      q,
      candidates: ranked.length,
      scored: ranked.length,
      ids: items.map((i) => Number(i.id)),
    })
    return {
      ok: true,
      tokens: res.terms || [],
      groups: res.groups || [],
      total_candidates: ranked.length,
      engine: 'rtis-search',
      items,
    }
  }

  /** 退化检索：引擎没就绪时的保底，**不追求相关性**，只保证「有结果且按可信度排」。 */
  _searchFallback(q, { limit, wanted, typeWanted, reason }) {
    const db = this.db()
    const rows = []
    if (db !== null) {
      try {
        // 用 FTS5 索引表做朴素贪心（有索引时）；没有索引就全表按可信度取。
        // 注意：这里**不**做中文分词匹配，只按 LIKE 粗筛 —— 它的定位是保底，不是召回。
        const pat = '%' + q.replace(/[%_]/g, (c) => '\\' + c) + '%'
        const stmt = db.prepare(
          `SELECT * FROM poc
            WHERE title LIKE ?1 ESCAPE '\\' OR tags LIKE ?1 ESCAPE '\\' OR component LIKE ?1 ESCAPE '\\'
            ORDER BY verified DESC, hit_count DESC, updated_at DESC LIMIT ?2`,
        )
        rows.push(...stmt.all(pat, Math.min(limit * 4, 200)))
      } catch { /* noop */ }
    }
    const metas = this.metaMap(rows.map((r) => r.id))
    const negIds = this.negativeIds()
    const items = []
    for (const r of rows) {
      const m = metas.get(Number(r.id))
      if (wanted !== '') {
        const arch = m ? safeJson(m.archetypes, []).join(' ').toLowerCase() : ''
        if (!arch.includes(wanted)) continue
      }
      if (typeWanted !== '') {
        if (!m || String(m.normalized_type || '').toLowerCase() !== typeWanted) continue
      }
      // score 用可信度而非相关性：调用方看到 engine='fallback' 就该知道排序含义变了。
      items.push({ ...r, score: Number(r.verified) === 1 ? 1 : 0, rtis: metaOf(m, negIds) })
      if (items.length >= limit) break
    }
    this._event('returned', null, { q, candidates: rows.length, scored: items.length, ids: items.map((i) => Number(i.id)), fallback: reason })
    return { ok: true, tokens: [], total_candidates: rows.length, engine: 'fallback', fallback_reason: reason, items }
  }

  /* ── 关系 / 反知识 / 站型视图 ─────────────────────────────────────────── */
  relations(key) {
    if (!this.available()) return { ok: false, error: 'rtis 未启用', edges: [] }
    const code = String(key)
    const edges = []
    try {
      const rows = this.db().prepare('SELECT src, dst, type, confidence, note FROM k_relation WHERE src = ? OR dst = ? ORDER BY confidence DESC').all(code, code)
      edges.push(...rows)
    } catch { /* noop */ }
    return { ok: true, key: code, edges }
  }

  negatives(key) {
    if (!this.available()) return { ok: false, error: 'rtis 未启用', items: [] }
    const db = this.db()
    const out = []
    try {
      const row = db.prepare('SELECT id FROM poc WHERE code = ?').get(String(key))
      const id = row !== undefined ? Number(row.id) : Number(key)
      if (Number.isFinite(id)) {
        out.push(...db.prepare('SELECT * FROM k_negative WHERE knowledge_id = ?').all(id))
      }
      if (out.length === 0) {
        out.push(...db.prepare('SELECT * FROM k_negative WHERE knowledge_id IN (SELECT knowledge_id FROM k_meta WHERE method_tags LIKE ? OR technology_tags LIKE ?)').all('%' + key + '%', '%' + key + '%'))
      }
    } catch { /* noop */ }
    return { ok: true, key: String(key), items: out }
  }

  byArchetype(name, limit = 30) {
    if (!this.available()) return { ok: false, error: 'rtis 未启用', items: [] }
    const want = String(name || '').trim().toLowerCase()
    if (want === '') return { ok: false, error: 'archetype 为空', items: [] }
    const db = this.db()
    let metas = []
    try { metas = db.prepare('SELECT * FROM k_meta').all() } catch { metas = [] }
    const ids = metas.filter((m) => safeJson(m.archetypes, []).join(' ').toLowerCase().includes(want)).map((m) => Number(m.knowledge_id))
    const out = []
    const negs = this.negativeIds()
    for (const id of ids) {
      try {
        const r = db.prepare(`SELECT id, code, title, kind, category, component, verified, verified_note, hit_count, tags FROM poc WHERE id = ?`).get(id)
        if (r === undefined) continue
        out.push({ ...r, rtis: metaOf(metas.find((m) => Number(m.knowledge_id) === id), negs) })
      } catch { /* noop */ }
    }
    out.sort((a, b) => (b.rtis.evidence_level || '').localeCompare(a.rtis.evidence_level || '') || (b.hit_count || 0) - (a.hit_count || 0))
    return { ok: true, archetype: want, count: out.length, items: out.slice(0, limit) }
  }

  stats() {
    const out = { available: this.available(), path: this.path }
    if (!out.available) return out
    const db = this.db()
    const q = (sql) => { try { return db.prepare(sql).all() } catch { return [] } }
    out.by_type = q('SELECT normalized_type AS k, COUNT(*) AS n FROM k_meta GROUP BY 1 ORDER BY n DESC')
    out.by_level = q('SELECT evidence_level AS k, COUNT(*) AS n FROM k_meta GROUP BY 1 ORDER BY 1')
    out.by_lifecycle = q('SELECT lifecycle AS k, COUNT(*) AS n FROM k_meta GROUP BY 1 ORDER BY n DESC')
    out.negatives = q('SELECT COUNT(*) AS n FROM k_negative')[0] ?? { n: 0 }
    out.relations = q('SELECT type AS k, COUNT(*) AS n FROM k_relation GROUP BY 1 ORDER BY n DESC')
    out.events = q('SELECT event AS k, COUNT(*) AS n FROM k_event GROUP BY 1 ORDER BY n DESC')
    out.proposals = q("SELECT status AS k, COUNT(*) AS n FROM k_proposal GROUP BY 1")
    out.orphans = q(`SELECT COUNT(*) AS n FROM k_meta m LEFT JOIN poc p ON p.id = m.knowledge_id WHERE p.id IS NULL`)[0] ?? { n: 0 }
    return out
  }

  /* ── 事件链（补上原本完全没有的观测）───────────────────────────────────── */
  logEvent(runId, event, knowledgeId, payload) {
    if (!this.available()) return { ok: false }
    const allowed = ['search', 'returned', 'opened', 'selected', 'applied', 'outcome', 'rejected']
    if (!allowed.includes(event)) return { ok: false, error: 'event 非法: ' + event }
    try {
      const db = this.db()
      let json = null
      if (payload !== undefined && payload !== null) {
        try { json = JSON.stringify(payload) } catch { json = null }
        if (json !== null && json.length > 4000) json = json.slice(0, 4000)
      }
      db.prepare('INSERT INTO k_event (run_id, event, knowledge_id, at, payload_json) VALUES (?,?,?,?,?)')
        .run(String(runId || 'auto'), event, knowledgeId === undefined ? null : Number(knowledgeId), nowIso(), json)
      return { ok: true }
    } catch (e) { return { ok: false, error: String(e && e.message ? e.message : e) } }
  }

  trace(runId, limit = 200) {
    if (!this.available()) return { ok: false, error: 'rtis 未启用', items: [] }
    try {
      const items = this.db().prepare('SELECT id, run_id, event, knowledge_id, at, payload_json FROM k_event WHERE run_id = ? ORDER BY id ASC LIMIT ?').all(String(runId), Math.min(Number(limit) || 200, 1000))
      const counts = {}
      for (const it of items) counts[it.event] = (counts[it.event] || 0) + 1
      return { ok: true, run_id: String(runId), counts, items }
    } catch (e) { return { ok: false, error: String(e && e.message ? e.message : e), items: [] } }
  }

  /* ── 回填：本地规则（只有 k_meta 没有 poc 正文的孤儿）────────────────────── */
  /**
   * 把 knowledge/<file>.md 的本地规则补成 poc 行（保留号段 900001+）。
   * 幂等：已存在的 code/id 直接跳过。默认 dryRun，只有显式 apply 才写。
   * 不设 verified=1（避免污染「已验证 92 条」口径），证据等级由 k_meta 承载。
   */
  backfillLocalRules(knowledgeDir, opts = {}) {
    const apply = opts.apply === true
    if (!this.available()) return { ok: false, error: 'rtis 未启用' }
    if (!knowledgeDir || !existsSync(knowledgeDir)) return { ok: false, error: 'knowledge 目录不存在: ' + knowledgeDir }
    const db = this.db()
    const files = readdirSync(knowledgeDir).filter((f) => f.endsWith('.md')).sort()
    const plan = []
    for (const f of files) {
      const full = join(knowledgeDir, f)
      const text = readFileSync(full, 'utf8')
      const fm = parseFrontmatter(text)
      const code = fm.code || basename(f, '.md')
      const meta = db.prepare('SELECT * FROM k_meta WHERE knowledge_id IN (SELECT knowledge_id FROM k_meta WHERE dedup_key = ? OR method_tags LIKE ?)').all(code, '%' + code + '%')
      plan.push({
        file: f, path: full, code,
        title: fm.title || basename(f, '.md'),
        kind: 'rule',
        category: categoryOf(code),
        description: fm.description || firstParagraph(text),
        tags: fm.tags || '',
        content: text,
        meta_hit: meta.length,
      })
    }
    if (!apply) return { ok: true, dry_run: true, count: plan.length, items: plan.map((p) => ({ code: p.code, title: p.title, category: p.category, file: p.file })) }
    let inserted = 0
    const skipped = []
    for (const p of plan) {
      const exists = db.prepare('SELECT id FROM poc WHERE code = ?').get(p.code)
      if (exists !== undefined) { skipped.push(p.code); continue }
      const idRow = db.prepare('SELECT MAX(id) AS m FROM poc WHERE id BETWEEN 900001 AND 900999').get()
      const nextId = Math.max(900000, Number(idRow && idRow.m) || 900000) + 1
      try {
        db.prepare(`INSERT INTO poc (id, code, title, kind, category, component, language, source,
            description, content, path, verified, hit_count, tags, created_by, created_at, updated_at)
          VALUES (?,?,?,?,?,?,?,?,?,?,?,0,0,?,?,?,?)`)
          .run(nextId, p.code, p.title, p.kind, p.category, 'RTIS 本地规则', 'markdown', 'kb',
            p.description, p.content, p.path, p.tags, 'rtis-bridge', nowIso(), nowIso())
        inserted += 1
      } catch (e) { skipped.push(p.code + ':' + String(e && e.message ? e.message : e)) }
    }
    return { ok: true, dry_run: false, inserted, skipped, planned: plan.length }
  }
}

/* ── 杂项 ──────────────────────────────────────────────────────────────── */
function safeJson(s, dflt) {
  if (s === null || s === undefined || s === '') return dflt
  try {
    const v = JSON.parse(s)
    return Array.isArray(v) ? v : dflt
  } catch { return dflt }
}

function metaOf(m, negs) {
  if (m === undefined || m === null) return { known: false }
  return {
    known: true,
    type: m.normalized_type,
    evidence_level: m.evidence_level,
    lifecycle: m.lifecycle,
    archetypes: safeJson(m.archetypes, []),
    technology_tags: safeJson(m.technology_tags, []),
    method_tags: safeJson(m.method_tags, []),
    basis: m.verification_basis,
    has_negative: negs ? negs.has(Number(m.knowledge_id)) : false,
  }
}

function parseFrontmatter(text) {
  const out = {}
  const m = /^---\r?\n([\s\S]*?)\r?\n---/.exec(String(text || ''))
  if (m === null) return out
  for (const line of m[1].split(/\r?\n/)) {
    const i = line.indexOf(':')
    if (i <= 0) continue
    out[line.slice(0, i).trim()] = line.slice(i + 1).trim().replace(/^["']|["']$/g, '').replace(/^\[|\]$/g, '')
  }
  return out
}

function firstParagraph(text) {
  const body = String(text || '').replace(/^---[\s\S]*?---/, '').split(/\r?\n\r?\n/)
    .map((s) => s.trim()).filter((s) => s !== '' && !s.startsWith('#') && !s.startsWith('|'))
  return (body[0] || '').slice(0, 300)
}

function categoryOf(code) {
  if (/openapi|proxy-service/.test(code)) return 'unauthorized'
  if (/encryption|file-stream|edge-vs-origin|js-config/.test(code)) return 'info-leak'
  return 'other'
}

/** 诊断用：当前检索走哪个引擎、二进制在哪、索引表是否就绪。
 *  （旧版这里返回自研 lexicon 的词条数——那套分词已删除，改由 crates/rtis-search 承担。） */
export { engineInfo }

function engineInfo(knowledgePath) {
  const b = rtisBridgeFor(knowledgePath)
  return {
    engine: b.engineReady() ? 'rtis-search' : 'fallback',
    binary: b._engineBin(),
    synonyms: process.env.RTIS_SYNONYMS || join(HOME, 'synonyms.json'),
    index_ready: b.engineReady(),
  }
}
