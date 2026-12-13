//! tool / tool_version 读写面（§2.5 第 9 条落库语义）。
//!
//! 列沿用（001_init.sql:278-315，不新增列）：
//! - tool：tool_id / name / kind / lifecycle / governance / permission_level /
//!   input_schema / output_schema / timeout_s / binary_ref / source_system /
//!   source_pk / created_at / updated_at / schema_version；
//! - tool_version：tool_id / version / provenance_json / content_hash /
//!   validated_at / status（current|superseded）/ created_at / updated_at。
//!
//! tool_id 列取 Manifest id 原文（如 `rip.doc.parse`），与 §4.1
//! ToolCallRequest.tool_id 及 §3.3 run.tool_id 同值，全链一致。
//! 同 id 旧 current 版本在新版本登记事务内置 superseded（§6.2：单工具至多
//! 一个 current）；并发重复登记由 UNIQUE(tool_id, version) 兜底（§6.2 原文）。

use crate::error::RegistryError;
use crate::validate::ValidatedManifest;
use database::Pool;
use domain::time::now_iso;
use serde_json::Value;

/// 登记结果。
#[derive(Debug, Clone, PartialEq)]
pub struct Registered {
    /// 工具 id。
    pub tool_id: String,
    /// 登记版本。
    pub version: String,
    /// 规范化 Manifest JSON 的 sha256（tool_version.content_hash）。
    pub content_hash: String,
    /// 本次登记是否将旧 current 置为 superseded。
    pub superseded_previous: bool,
}

/// 在事务内落库一个已通过静态校验与第 2 条检查的 Manifest（第 9 条）。
/// 任一步失败整体回滚，不产生半登记状态。
pub fn register(pool: &Pool, vm: &ValidatedManifest) -> Result<Registered, RegistryError> {
    let now = now_iso();
    let input_schema = normalize_field(vm.manifest.get("input_schema"));
    let output_schema = normalize_field(vm.manifest.get("output_schema"));
    let provenance = normalize_field(vm.manifest.get("provenance"));
    let permission = vm
        .manifest
        .get("permission_level")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let timeout_s = vm
        .manifest
        .pointer("/resources/timeout_seconds")
        .and_then(Value::as_i64);
    let binary_ref = vm
        .manifest
        .pointer("/runtime/binary")
        .and_then(Value::as_str)
        .map(str::to_string);
    let name = vm
        .manifest
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    pool.with_tx(|c| {
        let prior_current: i64 = c.query_row(
            "SELECT COUNT(*) FROM tool_version WHERE tool_id = ?1 AND status = 'current'",
            [&vm.id],
            |r| r.get(0),
        )?;
        if prior_current > 0 {
            c.execute(
                "UPDATE tool_version SET status = 'superseded', updated_at = ?2
                 WHERE tool_id = ?1 AND status = 'current'",
                database::rusqlite::params![vm.id, now],
            )?;
        }

        let tool_exists: bool = {
            let mut stmt = c.prepare("SELECT 1 FROM tool WHERE tool_id = ?1")?;
            stmt.exists([&vm.id])?
        };
        if tool_exists {
            c.execute(
                "UPDATE tool SET name = ?2, kind = 'tool', lifecycle = 'VALIDATED',
                 permission_level = ?3, input_schema = ?4, output_schema = ?5,
                 timeout_s = ?6, binary_ref = ?7, updated_at = ?8
                 WHERE tool_id = ?1",
                database::rusqlite::params![
                    vm.id,
                    name,
                    permission,
                    input_schema,
                    output_schema,
                    timeout_s,
                    binary_ref,
                    now
                ],
            )?;
        } else {
            c.execute(
                "INSERT INTO tool (tool_id, name, kind, lifecycle, governance, install_state,
                 health_state, permission_level, input_schema, output_schema, timeout_s,
                 binary_ref, source_system, source_pk, created_at, updated_at, schema_version)
                 VALUES (?1, ?2, 'tool', 'VALIDATED', 'ACTIVE', NULL, NULL, ?3, ?4, ?5, ?6, ?7,
                 'tool-registry', ?1, ?8, ?8, 1)",
                database::rusqlite::params![
                    vm.id,
                    name,
                    permission,
                    input_schema,
                    output_schema,
                    timeout_s,
                    binary_ref,
                    now
                ],
            )?;
        }

        c.execute(
            "INSERT INTO tool_version (tool_id, version, provenance_json, content_hash,
             validated_at, status, created_at, updated_at, schema_version)
             VALUES (?1, ?2, ?3, ?4, ?5, 'current', ?5, ?5, 1)",
            database::rusqlite::params![vm.id, vm.version, provenance, vm.content_hash, now],
        )?;

        Ok::<Registered, database::rusqlite::Error>(Registered {
            tool_id: vm.id.clone(),
            version: vm.version.clone(),
            content_hash: vm.content_hash.clone(),
            superseded_previous: prior_current > 0,
        })
    })
    .map_err(RegistryError::from)
}

/// 写回健康探针结果（P1-3）。
///
/// 语义（`RIP-修复计划-2026-12-02.md` P1-3 改法 1）：探针不成立的工具不能停在
/// ACTIVE —— 那会让它照样出现在 tools/list 里、调用方按「可用」处理。这里的
/// 处置分三档，全部只动 `health_state` / `lifecycle` / `governance` 三列：
///
/// - `healthy`   → `health_state='healthy'`，lifecycle 保持 `VALIDATED`；
/// - `unknown`   → `health_state='unknown'`，**仍 ACTIVE**（通道不在注册面判定，
///   不能因为探不了就误判它坏）；
/// - `not_applicable` → `health_state='not_applicable'`，**lifecycle 保持不变**。
///   注意：`probe.type=none` 有两种东西 —— 真正的元数据条目（`worker-runtime`），
///   和「manifest 图省事没写 probe」的可派发工具（`rip.net.nmap`、
///   `rip.web.sqlmap` 一共 25 个）。后者的正确性由 armory 冒烟验，不由探针判；
///   把它们一并 DISABLED 等于用「没写探针」当「不可用」，会把整条执行链打掉。
///   探针的沉默不是证据 —— 这一档只能记状态，不能改判决。
/// - `unhealthy` → `health_state='unhealthy'`，`lifecycle='DISABLED'`。
///
/// 注意：**不碰 governance** —— ARCHIVED 是治理面的人为决定，探针无权替人归档。
pub fn apply_health(
    pool: &Pool,
    tool_id: &str,
    outcome: &crate::health::ProbeOutcome,
) -> Result<(), RegistryError> {
    let now = now_iso();
    pool.with_conn(|c| {
        if outcome.state == crate::health::UNHEALTHY {
            // 只有「探到了、且不成立」才降级 lifeccyle。
            c.execute(
                "UPDATE tool SET health_state = ?2, lifecycle = 'DISABLED', updated_at = ?3
                 WHERE tool_id = ?1",
                database::rusqlite::params![tool_id, outcome.state, now],
            )
        } else {
            // healthy / unknown / not_applicable：只记状态，不动 lifecycle。
            c.execute(
                "UPDATE tool SET health_state = ?2, updated_at = ?3 WHERE tool_id = ?1",
                database::rusqlite::params![tool_id, outcome.state, now],
            )
        }
    })
    .map_err(RegistryError::from)?;
    Ok(())
}

/// 对账结果（dry-run 与 apply 同形）。
///
/// `applied=false` 时三个 id 列表是「**如果 apply 会动这些行**」；
/// `applied=true` 时是「**这次真的动了这些行**」（写语句 affected=0 的不计入，
/// 所以并发对账两次不会把同一行报两遍）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReconcileOutcome {
    /// 本次是否真的落库。
    pub applied: bool,
    /// 扫了几个 manifest 目录（调用方日志用，与目录内容无关）。
    pub manifest_dirs: usize,
    /// 孤儿行：DB 有行、磁盘无 manifest → `install_state='ORPHANED'` +
    /// `lifecycle='DISABLED'`。
    pub orphaned: Vec<String>,
    /// 复原行：manifest 回到磁盘 → 只清 `install_state`（lifecycle 留给
    /// 显式 `rp-tool register`）。
    pub restored: Vec<String>,
    /// 只在磁盘上出现、`tool` 表无行的 manifest id（**不自动注册**，只报）。
    pub unregistered: Vec<String>,
}

/// 一致性校验（P1-3 改法 2）：把 `tool` 表与磁盘 manifest 目录对账。
///
/// 两个方向都查，但只对「DB 有行、磁盘无 manifest」采取写动作；
/// 「磁盘有文件、DB 无行」只报 warn —— 自动注册会让一份刚写好、还没评审的
/// manifest 直接进可调用面。
///
/// 孤儿必须连 lifecycle 一起禁：只写 `install_state='ORPHANED'` 时该行仍是
/// `lifecycle='VALIDATED'`，而 `discover` / `tools/list` 都按 lifecycle 呈现
/// 可运行面 —— 目录就会把「manifest 已删」的工具当 VALIDATED 卖出去。
/// `rip.web.httpx` 正是这样在 manifest 删除后继续以 ACTIVE 身份挂在目录里
/// （health_state 还空着，连「坏」都看不出来）。
///
/// 派发面另有兜底（`rp-mcp` 的 run_tool 先按磁盘解析 manifest，manifest 缺失
/// 即 VALIDATION 拒，实测 `rip.web.httpx` 报 `manifest for ... not found`），
/// 所以这里的写不是为了拦派发，而是**让目录状态与磁盘一致**。
///
/// 因此：孤儿 → `install_state='ORPHANED'` + `lifecycle='DISABLED'`。
///   - `DEPRECATED` 是终态，不被对账覆盖；
///   - manifest 回到磁盘时只清 `install_state`，`lifecycle` 留在 `DISABLED`，
///     要显式 rp-tool register 才回 `VALIDATED`。故意不自动恢复：健康探针也会
///     把探不通的工具打成 `DISABLED`（见 [`apply_health`]），两者在 schema 上
///     同值、无法区分是谁禁的；自动恢复会顺手解除健康探针的封禁，那是把
///     fail-closed 变成 fail-open。
///
/// **不把 lifecycle 接进派发闸**（这是刻意的决定，不是遗漏）：`apply_health`
/// 会把一次探不通的工具写成 `DISABLED`，若派发按 lifecycle 硬拦，一次探针抖动
/// 就能把本可运行的工具砖掉，且没有任何自动解封路径。健康态应当影响「目录怎么
/// 呈现给人」，不该影响「已登记的调用能不能跑」——后者由 manifest 解析、预算帽、
/// schema 校验三层管。
///
/// **默认 dry-run**（`apply=false`）：对账会做什么就报什么，一行不写。
/// 这是 BL-01 的口径 —— 启动期对账以前直接写库，于是「起一次服务」或
/// 「跑一次 e2e」就把生产 `tool` 表改一遍（实测库指纹 3dbd60da → 42266f36）。
/// 现在启动期只出报告，写动作下沉到显式命令 `rp-tool reconcile --apply`。
///
/// dry-run 的每一格都必须有对应的写路径：`orphaned` 对应孤儿禁用、
/// `restored` 对应孤儿标记清除。少报一格就等于「报告说没事、apply 却动了
/// 两处」—— 那比不做 dry-run 更难查。
///
/// 返回 [`ReconcileOutcome`]（dry-run 与 apply 同形，`applied` 区分）。
pub fn reconcile_manifests(
    pool: &Pool,
    manifest_dirs: &[std::path::PathBuf],
    apply: bool,
) -> Result<ReconcileOutcome, RegistryError> {
    // 磁盘侧：扫 *.json / *.yaml / *.yml，取 manifest 的 id 字段。
    let mut on_disk: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for dir in manifest_dirs {
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            if !matches!(ext, "json" | "yaml" | "yml") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let parsed: Option<Value> = if text.trim_start().starts_with('{') {
                serde_json::from_str(&text).ok()
            } else {
                serde_yaml_ng::from_str(&text).ok()
            };
            if let Some(id) = parsed
                .as_ref()
                .and_then(|v| v.get("id"))
                .and_then(Value::as_str)
            {
                on_disk.insert(id.to_string());
            }
        }
    }

    // DB 侧：tool_id + 两列状态（dry-run 与 apply 走同一份判定，差别只在
    // 要不要把判定结果落库）。
    let db_rows: Vec<(String, Option<String>, Option<String>)> = pool
        .with_conn(|c| {
            let mut stmt =
                c.prepare("SELECT tool_id, install_state, lifecycle FROM tool ORDER BY tool_id")?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            })?;
            let mut out = Vec::new();
            for r in rows {
                out.push(r?);
            }
            Ok::<Vec<(String, Option<String>, Option<String>)>, database::rusqlite::Error>(out)
        })
        .map_err(RegistryError::from)?;
    let db_ids: Vec<String> = db_rows.iter().map(|(id, _, _)| id.clone()).collect();

    let now = now_iso();
    let mut outcome = ReconcileOutcome {
        applied: apply,
        manifest_dirs: manifest_dirs.len(),
        ..ReconcileOutcome::default()
    };
    for (id, install_state, lifecycle) in &db_rows {
        if !on_disk.contains(id) {
            // 孤儿判定（与写路径 WHERE 逐字对应）：DEPRECATED 是终态不覆盖；
            // 已经是 ORPHANED + DISABLED 的行不重复计。
            let is_deprecated = lifecycle.as_deref() == Some("DEPRECATED");
            let already_orphaned = install_state.as_deref() == Some("ORPHANED")
                && lifecycle.as_deref() == Some("DISABLED");
            if is_deprecated || already_orphaned {
                continue;
            }
            if apply {
                // 孤儿：连 lifecycle 一起禁，否则派发面照旧放行。
                let changed = pool
                    .with_conn(|c| {
                        c.execute(
                            "UPDATE tool SET install_state = 'ORPHANED', lifecycle = 'DISABLED',
                             updated_at = ?2
                             WHERE tool_id = ?1
                               AND lifecycle <> 'DEPRECATED'
                               AND (install_state IS NULL OR install_state <> 'ORPHANED'
                                    OR lifecycle <> 'DISABLED')",
                            database::rusqlite::params![id, now],
                        )
                    })
                    .map_err(RegistryError::from)?;
                if changed > 0 {
                    outcome.orphaned.push(id.clone());
                }
            } else {
                outcome.orphaned.push(id.clone());
            }
        } else if install_state.as_deref() == Some("ORPHANED") {
            // manifest 回来了：只清孤儿标记，lifecycle 留给显式 register
            // （不能替健康探针解封，理由见函数文档）。
            if apply {
                let changed = pool
                    .with_conn(|c| {
                        c.execute(
                            "UPDATE tool SET install_state = NULL, updated_at = ?2
                             WHERE tool_id = ?1 AND install_state = 'ORPHANED'",
                            database::rusqlite::params![id, now],
                        )
                    })
                    .map_err(RegistryError::from)?;
                if changed > 0 {
                    outcome.restored.push(id.clone());
                }
            } else {
                outcome.restored.push(id.clone());
            }
        }
    }
    outcome.unregistered = on_disk
        .iter()
        .filter(|id| !db_ids.contains(id))
        .cloned()
        .collect();
    Ok(outcome)
}

fn normalize_field(v: Option<&Value>) -> Option<String> {
    v.map(crate::validate::normalize_json)
}

/// 按 id 取 tool 行投影。
pub fn get_tool_row(pool: &Pool, tool_id: &str) -> Result<Option<ToolRow>, RegistryError> {
    pool.with_conn(|c| {
        let mut stmt = c.prepare(
            "SELECT tool_id, name, kind, lifecycle, governance, permission_level,
             input_schema, output_schema, timeout_s, source_system, created_at, updated_at
             FROM tool WHERE tool_id = ?1",
        )?;
        let mut rows = stmt.query_map([tool_id], |r| {
            Ok(ToolRow {
                tool_id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
                lifecycle: r.get(3)?,
                governance: r.get(4)?,
                permission_level: r.get(5)?,
                input_schema: r.get(6)?,
                output_schema: r.get(7)?,
                timeout_s: r.get(8)?,
                source_system: r.get(9)?,
                created_at: r.get(10)?,
                updated_at: r.get(11)?,
            })
        })?;
        match rows.next() {
            Some(row) => Ok::<Option<ToolRow>, database::rusqlite::Error>(Some(row?)),
            None => Ok(None),
        }
    })
    .map_err(RegistryError::from)
}

/// tool 行投影（既有列子集）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ToolRow {
    /// 工具 id。
    pub tool_id: String,
    /// 名称。
    pub name: String,
    /// kind（恒 tool）。
    pub kind: String,
    /// lifecycle 五态（REGISTERED/VALIDATED/ENABLED/DISABLED/DEPRECATED）。
    pub lifecycle: String,
    /// governance 四态。
    pub governance: String,
    /// T0/T1/T2。
    pub permission_level: Option<String>,
    /// input_schema 列原文（JSON 文本）。
    pub input_schema: Option<String>,
    /// output_schema 列原文（JSON 文本）。
    pub output_schema: Option<String>,
    /// resources.timeout_s。
    pub timeout_s: Option<i64>,
    /// 来源系统（本 crate 固定 tool-registry）。
    pub source_system: String,
    /// 创建时间。
    pub created_at: String,
    /// 更新时间。
    pub updated_at: String,
}

/// 某工具的全部版本行（按登记顺序）。
pub fn list_versions(pool: &Pool, tool_id: &str) -> Result<Vec<VersionRow>, RegistryError> {
    pool.with_conn(|c| {
        let mut stmt = c.prepare(
            "SELECT version, status, content_hash, validated_at, provenance_json
             FROM tool_version WHERE tool_id = ?1 ORDER BY tv_id",
        )?;
        let rows = stmt.query_map([tool_id], |r| {
            Ok(VersionRow {
                version: r.get(0)?,
                status: r.get(1)?,
                content_hash: r.get(2)?,
                validated_at: r.get(3)?,
                provenance_json: r.get(4)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, database::rusqlite::Error>>()
    })
    .map_err(RegistryError::from)
}

/// tool_version 行投影。
#[derive(Debug, Clone, serde::Serialize)]
pub struct VersionRow {
    /// 版本字符串。
    pub version: String,
    /// current | superseded。
    pub status: String,
    /// 规范化 Manifest JSON 的 sha256。
    pub content_hash: String,
    /// 校验时间。
    pub validated_at: Option<String>,
    /// provenance JSON 原文。
    pub provenance_json: Option<String>,
}
