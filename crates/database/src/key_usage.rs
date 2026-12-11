//! key 使用情况汇总（E10 R5 剩余项：`轮换后旧 key 使用情况报表`）。
//!
//! `key-list` 给的是**逐行**明细（谁、何时建、何时用过）。轮换之后运维真正要回答
//! 的是另一类问题：**这个 caller 名下还有几把能用的 key？旧的那把还有人用吗？
//! 宽限期什么时候到？** 逐行看几十条 key_hash 答不出这个。
//!
//! 本模块只做两件确定性的事：
//!
//! 1. 把每把 key 归到**一个**状态：`active`（在用且未过期）/ `grace`（在用但将在
//!    宽限期内过期）/ `expired`（有 `expires_at` 且已过）/ `revoked`（有
//!    `revoked_at`）。状态判定顺序是 revoked → expired → grace → active：一把
//!    已吊销的 key 不再因为"还没到过期时刻"被算成在用。
//! 2. 按 caller 聚合，并给出**旧 key 的最后使用时刻**——这是"轮换是否落地"的唯一
//!    可视化证据：轮换后旧 key 的 `last_used_at` 若还在往前走，说明还有客户端拿着
//!    旧凭据。
//!
//! 时间比较用**字符串**：`api_key` 的时刻列被 CHECK 钉成 `YYYY-MM-DDTHH:MM:SS.sssZ`
//! （见 `migrations/001_init.sql` 与 042），定长 UTC 文本的字典序等于时间序，因此
//! 不需要引入时间库，也不受时区影响。**比较双方必须是同一形态**——调用方传进来的
//! `now` / `grace_until` 也要带毫秒（`strftime('%f')`），否则 `…55.123Z < …55Z` 会让
//! 边界那一秒判错。

use crate::error::DbResult;
use crate::pool::Pool;

/// 一把 key 的状态。四种互斥，判定顺序见模块文档。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyState {
    /// 在用，无过期时刻或距过期还有超过宽限阈值的时间。
    Active,
    /// 在用，但将在 `grace_hours` 内过期。
    Grace,
    /// 有 `expires_at` 且已过。
    Expired,
    /// 有 `revoked_at`。
    Revoked,
}

impl KeyState {
    /// 稳定的 machine token（JSON / 表格 / 断言共用，改名即破坏消费方）。
    pub fn as_str(self) -> &'static str {
        match self {
            KeyState::Active => "active",
            KeyState::Grace => "grace",
            KeyState::Expired => "expired",
            KeyState::Revoked => "revoked",
        }
    }
}

/// 一把 key 的报表行（不含明文，也不含任何可反推明文的东西）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyUsageRow {
    /// sha256(明文)，64 位小写 hex（与 `key-list` 同一形状，可直接喂 `key-revoke`）。
    pub key_hash: String,
    /// 归属 caller。
    pub caller_id: String,
    /// 人给的标签。
    pub label: String,
    /// 状态。
    pub state: KeyState,
    /// 创建时刻。
    pub created_at: String,
    /// 最后使用时刻（从未用过为 `None`）。
    pub last_used_at: Option<String>,
    /// 过期时刻。
    pub expires_at: Option<String>,
    /// 吊销时刻。
    pub revoked_at: Option<String>,
}

/// 一个 caller 的聚合。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallerUsage {
    /// caller。
    pub caller_id: String,
    /// 各种状态的计数（四项之和 = 该 caller 名下 key 总数）。
    pub active: usize,
    /// 宽限期内。
    pub grace: usize,
    /// 已过期。
    pub expired: usize,
    /// 已吊销。
    pub revoked: usize,
    /// 未吊销的 key 里最晚的一次使用（含宽限期内的旧 key）。
    pub last_active_use: Option<String>,
    /// 已吊销 key 里最晚的一次使用——**轮换落地**的判据：它若在轮换之后还在更新，
    /// 说明还有客户端在用旧凭据。
    pub last_revoked_use: Option<String>,
}

impl CallerUsage {
    /// 名下 key 总数。
    pub fn total(&self) -> usize {
        self.active + self.grace + self.expired + self.revoked
    }
}

/// 汇总一行原始记录（供 bin 与测试共用，避免两处各写一遍判定）。
///
/// `now` 与 `grace_until` 都是同格式的 UTC 文本（`YYYY-MM-DDTHH:MM:SSZ`）：
/// `now` 用来判过期，`grace_until` 是"宽限窗口的右边界"，早于它就进 `grace`。
pub fn classify(
    revoked_at: Option<&str>,
    expires_at: Option<&str>,
    now: &str,
    grace_until: &str,
) -> KeyState {
    if revoked_at.is_some() {
        return KeyState::Revoked;
    }
    if let Some(exp) = expires_at {
        if exp <= now {
            return KeyState::Expired;
        }
        if exp <= grace_until {
            return KeyState::Grace;
        }
    }
    KeyState::Active
}

/// 读全表并聚合（`caller` 为 `Some` 时只算这一个）。
///
/// 不过滤吊销行：报表的意义就在于看见"旧的还在不在"。排序按 caller 字典序，
/// 同 caller 内 `created_at` 倒序——与 `key-list` 的直觉一致。
pub fn usage_report(
    pool: &Pool,
    caller: Option<&str>,
    now: &str,
    grace_until: &str,
) -> DbResult<Vec<CallerUsage>> {
    let rows = pool.with_conn(|c| -> rusqlite::Result<Vec<KeyUsageRow>> {
        let sql = if caller.is_some() {
            "SELECT key_hash, caller_id, label, created_at, last_used_at, expires_at, revoked_at \
             FROM api_key WHERE caller_id = ?1 ORDER BY caller_id, created_at DESC, key_hash"
        } else {
            "SELECT key_hash, caller_id, label, created_at, last_used_at, expires_at, revoked_at \
             FROM api_key ORDER BY caller_id, created_at DESC, key_hash"
        };
        let mut stmt = c.prepare(sql)?;
        let map = |r: &rusqlite::Row<'_>| -> rusqlite::Result<KeyUsageRow> {
            let expires: Option<String> = r.get(5)?;
            let revoked: Option<String> = r.get(6)?;
            Ok(KeyUsageRow {
                key_hash: r.get(0)?,
                caller_id: r.get(1)?,
                // label 可空（`key-gen --label` 可省）：NULL 不该让整条报表失败。
                label: r
                    .get::<_, Option<String>>(2)?
                    .filter(|v| !v.trim().is_empty())
                    .unwrap_or_else(|| "-".to_string()),
                state: classify(revoked.as_deref(), expires.as_deref(), now, grace_until),
                created_at: r.get(3)?,
                last_used_at: r.get(4)?,
                expires_at: expires,
                revoked_at: revoked,
            })
        };
        match caller {
            Some(id) => stmt.query_map([id], map)?.collect(),
            None => stmt.query_map([], map)?.collect(),
        }
    })?;

    let mut out: Vec<CallerUsage> = Vec::new();
    for row in rows {
        if out.last().map(|c| c.caller_id.as_str()) != Some(row.caller_id.as_str()) {
            out.push(CallerUsage {
                caller_id: row.caller_id.clone(),
                active: 0,
                grace: 0,
                expired: 0,
                revoked: 0,
                last_active_use: None,
                last_revoked_use: None,
            });
        }
        let cur = out.last_mut().expect("刚 push 过");
        match row.state {
            KeyState::Active => cur.active += 1,
            KeyState::Grace => cur.grace += 1,
            KeyState::Expired => cur.expired += 1,
            KeyState::Revoked => cur.revoked += 1,
        }
        let used = row.last_used_at.clone();
        if row.revoked_at.is_some() {
            bump_max(&mut cur.last_revoked_use, used);
        } else {
            bump_max(&mut cur.last_active_use, used);
        }
    }
    Ok(out)
}

fn bump_max(slot: &mut Option<String>, candidate: Option<String>) {
    let Some(value) = candidate else { return };
    match slot {
        Some(current) if *current >= value => {}
        _ => *slot = Some(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::{DbPath, Pool, PoolConfig};

    const NOW: &str = "2026-12-11T00:00:00Z";
    const GRACE: &str = "2026-12-12T00:00:00Z";

    #[test]
    fn revoked_wins_over_unexpired() {
        // 一把已吊销、但 expires_at 还在未来的 key 必须算 revoked——否则"轮换后
        // 旧 key 还在用"这件事会被 active 计数盖掉。
        let state = classify(
            Some("2026-12-10T00:00:00Z"),
            Some("2027-01-01T00:00:00Z"),
            NOW,
            GRACE,
        );
        assert_eq!(state, KeyState::Revoked);
    }

    #[test]
    fn expiry_boundaries() {
        assert_eq!(
            classify(None, Some("2026-12-10T23:59:59Z"), NOW, GRACE),
            KeyState::Expired
        );
        // 恰好等于 now 视为已过期（<= 语义：到点即失效，不留一秒钟的口子）
        assert_eq!(classify(None, Some(NOW), NOW, GRACE), KeyState::Expired);
        assert_eq!(classify(None, Some(GRACE), NOW, GRACE), KeyState::Grace);
        assert_eq!(
            classify(None, Some("2026-12-13T00:00:00Z"), NOW, GRACE),
            KeyState::Active
        );
        assert_eq!(classify(None, None, NOW, GRACE), KeyState::Active);
    }

    fn memory_config() -> PoolConfig {
        PoolConfig {
            path: DbPath::Memory,
            readonly: false,
            max_connections: 1,
            busy_timeout: std::time::Duration::from_secs(5),
        }
    }

    fn seed(pool: &Pool) {
        pool.with_conn(|c| {
            c.execute_batch(
                "CREATE TABLE api_key (
                     key_hash TEXT PRIMARY KEY,
                     caller_id TEXT NOT NULL,
                     label TEXT,
                     created_at TEXT NOT NULL,
                     last_used_at TEXT,
                     revoked_at TEXT,
                     expires_at TEXT
                 );",
            )
        })
        .expect("schema");
        let rows = [
            // caller-a：一把在用、一把宽限、一把已吊销且吊销后还在用
            (
                "h1",
                "caller-a",
                "2026-12-01T00:00:00Z",
                Some("2026-12-10T00:00:00Z"),
                None,
                Some("2027-01-01T00:00:00Z"),
            ),
            (
                "h2",
                "caller-a",
                "2026-12-01T00:00:00Z",
                Some("2026-12-09T00:00:00Z"),
                None,
                Some("2026-12-11T12:00:00Z"),
            ),
            (
                "h3",
                "caller-a",
                "2026-11-01T00:00:00Z",
                Some("2026-12-10T06:00:00Z"),
                Some("2026-12-05T00:00:00Z"),
                None,
            ),
            // caller-b：只有一把已过期
            (
                "h4",
                "caller-b",
                "2026-11-01T00:00:00Z",
                None,
                None,
                Some("2026-12-01T00:00:00Z"),
            ),
        ];
        for (hash, caller, created, used, revoked, expires) in rows {
            pool.with_conn(|c| {
                c.execute(
                    "INSERT INTO api_key (key_hash, caller_id, label, created_at, last_used_at, revoked_at, expires_at) \
                     VALUES (?1, ?2, NULL, ?3, ?4, ?5, ?6)",
                    rusqlite::params![hash, caller, created, used, revoked, expires],
                )
            })
            .expect("insert");
        }
    }

    #[test]
    fn report_buckets_and_tracks_revoked_use() {
        let pool = Pool::open(memory_config()).expect("pool");
        seed(&pool);
        let report = usage_report(&pool, None, NOW, GRACE).expect("report");
        assert_eq!(report.len(), 2, "两个 caller");

        let a = &report[0];
        assert_eq!(a.caller_id, "caller-a");
        assert_eq!((a.active, a.grace, a.expired, a.revoked), (1, 1, 0, 1));
        assert_eq!(a.total(), 3);
        // 未吊销侧最晚使用 = h1/h2 里较晚的那个
        assert_eq!(a.last_active_use.as_deref(), Some("2026-12-10T00:00:00Z"));
        // 吊销侧最晚使用 = h3（这正是"轮换是否落地"的判据）
        assert_eq!(a.last_revoked_use.as_deref(), Some("2026-12-10T06:00:00Z"));

        let b = &report[1];
        assert_eq!((b.active, b.grace, b.expired, b.revoked), (0, 0, 1, 0));
        assert_eq!(b.last_active_use, None, "从未用过就是 None，不编时间");
    }

    #[test]
    fn caller_filter_narrows_to_one() {
        let pool = Pool::open(memory_config()).expect("pool");
        seed(&pool);
        let report = usage_report(&pool, Some("caller-b"), NOW, GRACE).expect("report");
        assert_eq!(report.len(), 1);
        assert_eq!(report[0].caller_id, "caller-b");
    }
}
