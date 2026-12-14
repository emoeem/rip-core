# RTIS Kit: 自包含红队知识栈（任何智能体即插即用）

2026-11-09 从 `~/.dsh/redteam` 解耦迁入。此后 **RIP 仓库就是唯一活体**：
`~/.dsh/redteam` 原样冻结不动，全量备份在 `~/backups/dsh-redteam-20261109-094341.tar.zst`
（sha256 `998f3b6d...c0406`，权限 600）。

## 里面有什么

| 文件/目录 | 作用 |
|---|---|
| `rt` | 知识库 CLI + 写入唯一实现（poc search/get/add/use/update，FTS5），**Rust**：`crates/rtis-kit/src/poc.rs` |
| `rtis-task` | 编排层（任务状态机 / 站型画像 / 知识门禁 / 路由 / 交接 / AAR），**Rust**：`crates/rtis-kit/src/task.rs` |
| `rtis-eri` / `rtis-shadow` | ERI 外部资源复查网关 / 影子对照，**Rust**：`eri.rs` / `shadow.rs` |
| `rtis-curate` | curation 五脚本（skills 灌库 / 关系连边 / overlay 校验与检索 / overlay 迁移），**Rust**：`curation.rs` |
| `rtis-search` | 检索内核（jieba 分词 + FTS5 bm25 相关性），**Rust**：`crates/rtis-search` |
| `rtis-bridge.js` | 检索引擎的 node 门面（调 `rtis-search`，负责 k_meta 投影与事件），node 22+ |
| `rtis_kb.mjs` | 引擎的 stdin/stdout 调用器（search / get / related / archetype / stats / event） |
| `rtis_mcp.mjs` | MCP server（stdio JSON-RPC 2.0），任何 MCP 宿主可挂 |
| `skills/` | 125 个红队技能 .md（带 YAML frontmatter） |
| `pocs/` | POC 正文落盘目录（kit 版 `poc.path` 已迁到本目录前缀） |
| `knowledge.db` | 知识库（14,864 POC + 反知识/关系/站型/事件表）。**不入 git**，用 `bootstrap.sh` 重建 |

> 2026-12-03：`rt.py` / `rtis.py` / `eri_adapter.py` / `shadow_compare.py` / `curation/*.py`
> / `tests/*.py` 已整体移植为 Rust（`crates/rtis-kit`），上述 Python 文件**已删除**。
> 二进制从仓库 `target/{release,debug}/` 取；部署时拷到 kit 目录命名为 `rt` 亦可
> （解析顺序 `RTIS_*_BIN` → kit 目录 → 上溯 `target/`）。参数口径与 Python 版逐字一致。

## 任何智能体 30 秒上手

```bash
cd integrations/rtis && ./bootstrap.sh                       # 首次：重建 knowledge.db
echo '{"cmd":"search","q":"泛微 任意文件上传","limit":5}' | node rtis_kb.mjs
target/debug/rt poc search --q kingdee                        # CLI 检索
target/debug/rtis-task task new --objective "..." --target example.com   # 任务状态机+知识门禁
```

## 挂成 MCP（zcode / Claude Code / 任何 stdio MCP 宿主）

```json
{ "mcpServers": { "rtis": {
    "command": "node",
    "args": ["/绝对路径/research-platform/integrations/rtis/rtis_mcp.mjs"],
    "cwd":   "/绝对路径/research-platform/integrations/rtis"
} } }
```

工具面（14 个）：`redteam_poc_search` / `redteam_poc_get` / `redteam_poc_add` /
`redteam_poc_delete` / `redteam_poc_merge` / `redteam_poc_add_negative` / `redteam_poc_use` /
`redteam_poc_update` / `redteam_kb_stats` / `redteam_skill_list` / `redteam_skill_get` /
`rtis_knowledge` / `rtis_governance` / `rtis_task`。

### 写入纪律与清洗工具（2026-12-14 起）

`poc` 表只有 `UNIQUE(code)`，而 `code` 缺省是 `slugify(title)` —— 同一套知识换个标题就是新行。
所以写入口现在**先查重**：

| 场景 | 行为 |
|---|---|
| `redteam_poc_add` 命中相似条目 | 返回 `{written:false, needs_confirm:true, similar:[{id,score,title}]}`，**不写库**；确认是新知识再带 `force:true` |
| `redteam_poc_add_negative` 命中近义结论 | 同上（`warning:"similar_negative"`）；同一条反知识就复用既有条目 |
| 已确认重复 | `redteam_poc_merge`（`id`/`code` 是保留侧，`drop` 是并掉侧）：k_negative/k_version/k_event 改挂、k_relation 复制、hit_count 相加、verified 取或、tags 取并集、重建索引 |
| 写错/过期 | `redteam_poc_delete`：连带清 k_negative/k_relation/k_meta/两个 FTS，写 `k_version` 墓碑；正文文件保留 |

相似度用的是 `component + 技术标识 + 中文 bigram` 组合分（阈值 0.25，共享 ≥2 个技术标识再加 0.10）；
换说法的中文同义条目能抓到（实测 900487/900498/900540 三条 X-Enc-Key 知识互为候选 0.81/0.46/0.36），
纯语义改写抓不到 —— 那部分靠人用 `poc merge` 收。CLI 同名子命令：`rt poc delete|merge|negative`。

### 检索分层（为什么不再平铺 14k 条）

全库 14928 条里 K0（未验证）占 14291、已验证只有 341 —— 平铺返回时噪音把手工条目挤走。
`redteam_poc_search` 现在**分层返回**：`verified=1` 或证据等级 K2+ 进 `items`（主榜），
其余折进 `alternatives`（最多 5 条，`alternatives_count` 是全量数）；主榜为空时才退为未验证结果，
并在 `tier_note` 里写明。同层内用 `hit_count` 做微调（`+0.02*ln(1+hits)`），不颠覆相关性。
想回到平铺：`include_unverified:true`。

### 上游数据源刷新（P1-2）

`scripts/rtis_source_refresh.py`（仓库根）负责「上游快照 → 知识包 → k_source_sync 账本」：
`refresh`（默认全跑，`--only` 裁剪）/ `check`（看新鲜度表，`--fail-on-stale` 可当门禁）/
`record`（手动记一次同步）。定时单元是 `containerfiles/systemd/rp-rtis-refresh.{service,timer}`
（每天 04:20；部署见 `docs/operations/SYSTEMD-DEPLOY.md` §7），写账本走
`rtis-search` 的 `source-sync` 命令。查新鲜度：`rtis-search sources`（或 MCP `redteam_kb_stats`
的 `stale_sources`）；超过 `--stale-after-days`（默认 30）返回 `stale: true`。

## 环境变量（全部可选，默认即自包含）

| 变量 | 默认 | 说明 |
|---|---|---|
| `RTIS_HOME` / `RT_HOME` / `REDTEAM_HOME` | 脚本所在目录 | 根目录（DB/skills/pocs 都在根下） |
| `RTIS_DB` / `RTIS_KB` | `<根>/knowledge.db` | 知识库路径 |
| `RTIS_BRIDGE` | `<根>/rtis-bridge.js` | 引擎文件 |
| `RTIS_SKILLS` / `RTIS_ENGAGEMENTS` | `<根>/skills`、`<根>/engagements` | 技能库 / 靶标目录 |
| `RTIS_RESOLVER_MODE` | `rp` | ERI 外部资源复查：rp=本仓库 adapter，off=关 |
| `RTIS_STORE_CORE` | `<根>/store-core.js`（缺省不存在） | dsh 角色模板；不设则 sync-roles 安静降级 |

要临时指回旧 dsh 布局：`RTIS_HOME=~/.dsh/redteam`（mcp 层）或
`RTIS_ROOT=~/.dsh/redteam/rtis RTIS_KB=~/.dsh/redteam/knowledge.db`（编排层）。

## 纪律（继承自 dsh 时代，继续生效）

- 动手前先 `redteam_poc_search`（或 `rt poc search`）；命中即取全文照做。
- 开工先 `rtis_task new`（任务状态机），每个攻击面收口时补一条记录 —— 别把状态只留在对话里，
  压缩一次就没了（实测 71 条漏洞、4 次误判、3 段封死结论都是对话里丢的）。
- 封死的面立刻写反知识：`redteam_poc_add_negative`（目标 / 结论 / 实测回显 / 停止条件）。
  负知识不写，下一个人（或下一次自己）会把同一个面重打一遍。
- 写入只走 `rt`（或 MCP 工具转调）；`k_event` 是 append-only 遥测。
- 写入前查重是**工具**的事（见上），但 `force:true` 是你的责任：只在你确认「这确实是新知识」时用。
- 任何 key/凭据不进仓库：FOFA_KEY 等一律环境变量；`knowledge.db` 不入 git。
- `engagements/<slug>/assets.db` 是每靶标事实库（运行时生成，gitignore）。

## 本次迁移做了什么（相对 dsh 原版的差异）

1. 四个运行时脚本的默认路径从 `~/.dsh/...` 改为脚本所在目录（自包含；环境变量仍可覆盖）。
2. kit 版 `knowledge.db` 中 133 条 `poc.path` 绝对前缀从 `~/.dsh/redteam/pocs/` 改写为本目录 `pocs/`；
   其余约 14k 条为系统 nuclei 模板路径（`/usr/share/nuclei-templates`，与 dsh 无关）。
3. `rtis-task` 的 ERI resolver 走 `crates/rtis-kit/src/eri.rs`（`rtis-eri`），M8 后默认 rp 模式。
4. `sync-roles` 的 store-core.js 模板缺省不存在则安静降级；需要时用 `RTIS_STORE_CORE` 指回。
