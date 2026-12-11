//! run 级租约（R9：多 Runner 同时 resume 同一个 run 的互斥）。
//!
//! 为什么锁在 run 上而不是节点上：`RunStore::node_start` 的乐观守卫
//! （`WHERE state='pending'`）只能挡住「两个 Runner 在同一波里抢同一个
//! pending 节点」。真实竞态是 run 级的——Runner A 推进到 `b=running` 后
//! 死亡，Runner B/C 同时 resume，各自读到 `b` 复位后的 pending，各
//! `node_start` 一次，外部副作用执行两次。所以要有一把覆盖整个
//! `drive_run` 的锁。
//!
//! 锁必须自带失效条件，否则 R9 已交付的「kill -9 后 resume」会被自己锁死
//! （持锁者死了，锁永远非空）。四条放行条件见 [`LeaseStore::try_acquire`]。
//!
//! 粗粒度取舍：一把 run 级排他锁 = 同一 run 任一时刻只有一个推进者。这不
//! 妨碍并行（不同 run 各持各的锁，Parallel 分支仍在同一进程内并发）。

use crate::error::WorkflowError;
use database::{rusqlite, Pool};
use std::time::{SystemTime, UNIX_EPOCH};

/// 默认租约时长（秒）。与节点默认超时 600s 同量级：一个节点最多跑 600s，
/// 持锁者存活时每波都会续租，因此 TTL 只需要覆盖「一次续租间隔」而不是
/// 整次 run。
pub const DEFAULT_LEASE_TTL_SECS: i64 = 900;

/// 租约行投影。
#[derive(Debug, Clone, PartialEq)]
pub struct LeaseRow {
    /// run id。
    pub run_id: String,
    /// 持锁者标识（每次 resume 生成一个，进程内唯一）。
    pub owner: String,
    /// 持锁进程 pid（崩溃判活用）。
    pub pid: i64,
    /// 获取时刻（epoch 秒）。
    pub acquired_at: i64,
    /// 失效时刻（epoch 秒）。
    pub expires_at: i64,
}

/// 租约存储（043 workflow_run_lease）。
#[derive(Clone)]
pub struct LeaseStore {
    pool: Pool,
}

fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 进程是否还活着（Linux 走 /proc；其它平台无从判断，保守返回 true，
/// 退化成「只靠 TTL 过期」——语义更严格，不会误抢）。
fn pid_alive(pid: i64) -> bool {
    #[cfg(target_os = "linux")]
    {
        if pid <= 0 {
            return false;
        }
        std::path::Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        true
    }
}

impl LeaseStore {
    /// 构造（调用方先行 database::migrate 保证 043 表存在）。
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// 抢租约。四条放行条件（任一成立即抢到，走一条 UPSERT）：
    ///
    /// 1. 无行——首次获取；
    /// 2. `expires_at <= now`——持锁者卡死或机器断电，租约自然过期；
    /// 3. `owner` 相同——同一 Runner 续租；
    /// 4. 持锁 `pid` 已不在——进程被 SIGKILL，立即抢到（不等 TTL）。
    ///
    /// 返回 `Ok(true)` 抢到（含续租），`Ok(false)` 被别人持有。
    pub fn try_acquire(
        &self,
        run_id: &str,
        owner: &str,
        pid: i64,
        ttl_secs: i64,
    ) -> Result<bool, WorkflowError> {
        let now = now_epoch_secs();
        let ttl = ttl_secs.max(1);
        let expires_at = now.saturating_add(ttl);
        // 判活（/proc）必须在同一事务内做：先 SELECT 看持锁者、再条件 UPDATE
        // 若跨两次连接就是 TOCTOU——两个进程都判「持锁者已死」，都写成功，
        // 于是同一 run 有两个推进者。BEGIN IMMEDIATE 拿写锁把这一对读写串行化。
        let changed = self
            .pool
            .with_tx(|c| {
                use database::rusqlite::OptionalExtension;
                let holder: Option<(String, i64)> = c
                    .query_row(
                        "SELECT owner, pid FROM workflow_run_lease WHERE run_id = ?1",
                        [run_id],
                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
                    )
                    .optional()
                    .map_err(database::DbError::Sqlite)?;
                let holder_dead = match &holder {
                    Some((o, p)) => o != owner && !pid_alive(*p),
                    None => false,
                };
                c.execute(
                    "INSERT INTO workflow_run_lease (run_id, owner, pid, acquired_at, expires_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(run_id) DO UPDATE SET
                         owner = excluded.owner,
                         pid = excluded.pid,
                         acquired_at = CASE WHEN workflow_run_lease.owner = excluded.owner
                                            THEN workflow_run_lease.acquired_at
                                            ELSE excluded.acquired_at END,
                         expires_at = excluded.expires_at
                     WHERE workflow_run_lease.owner = excluded.owner
                        OR workflow_run_lease.expires_at <= ?4
                        OR ?6 = 1",
                    rusqlite::params![run_id, owner, pid, now, expires_at, holder_dead as i64],
                )
                .map_err(database::DbError::Sqlite)
            })
            .map_err(WorkflowError::from)?;
        Ok(changed == 1)
    }

    /// 释放租约（仅持锁者可释放；返回是否真的删掉了一行）。
    pub fn release(&self, run_id: &str, owner: &str) -> Result<bool, WorkflowError> {
        let changed = self
            .pool
            .with_conn(|c| {
                c.execute(
                    "DELETE FROM workflow_run_lease WHERE run_id = ?1 AND owner = ?2",
                    rusqlite::params![run_id, owner],
                )
                .map_err(database::DbError::Sqlite)
            })
            .map_err(WorkflowError::from)?;
        Ok(changed == 1)
    }

    /// 读当前租约行（无 = None）。
    pub fn holder(&self, run_id: &str) -> Result<Option<LeaseRow>, WorkflowError> {
        let row = self
            .pool
            .with_conn(|c| {
                use database::rusqlite::OptionalExtension;
                c.query_row(
                    "SELECT run_id, owner, pid, acquired_at, expires_at
                     FROM workflow_run_lease WHERE run_id = ?1",
                    [run_id],
                    |r| {
                        Ok(LeaseRow {
                            run_id: r.get(0)?,
                            owner: r.get(1)?,
                            pid: r.get(2)?,
                            acquired_at: r.get(3)?,
                            expires_at: r.get(4)?,
                        })
                    },
                )
                .optional()
                .map_err(database::DbError::Sqlite)
            })
            .map_err(WorkflowError::from)?;
        Ok(row)
    }
}

/// 一把已持有的租约（Drop 时尽力释放；抢占的失败不改变调用方结果，
/// 因为过期条件会兜住——租约不是正确性的唯一依据，只是互斥优化）。
pub struct HeldLease {
    store: LeaseStore,
    run_id: String,
    owner: String,
}

impl HeldLease {
    /// 抢租约并持有；抢不到返回错误（fail-closed，不排队不重试）。
    pub fn acquire(
        pool: Pool,
        run_id: &str,
        owner: &str,
        ttl_secs: i64,
    ) -> Result<Self, WorkflowError> {
        let store = LeaseStore::new(pool);
        let pid = std::process::id() as i64;
        if !store.try_acquire(run_id, owner, pid, ttl_secs)? {
            let holder = store
                .holder(run_id)?
                .map(|r| format!("{} (pid {})", r.owner, r.pid))
                .unwrap_or_else(|| "<unknown>".to_string());
            return Err(WorkflowError::RunLeased {
                run_id: run_id.to_string(),
                owner: holder,
            });
        }
        Ok(Self {
            store,
            run_id: run_id.to_string(),
            owner: owner.to_string(),
        })
    }

    /// 续租（长 run 的每一波调用；失败即视为已失去锁）。
    pub fn renew(&self, ttl_secs: i64) -> Result<bool, WorkflowError> {
        let pid = std::process::id() as i64;
        self.store
            .try_acquire(&self.run_id, &self.owner, pid, ttl_secs)
    }

    /// 显式释放。
    pub fn release(self) -> Result<bool, WorkflowError> {
        let released = self.store.release(&self.run_id, &self.owner);
        // Drop 会再删一次（第二次必然 0 行，无害），但为了返回值语义干净
        // 这里直接跳过 Drop。
        std::mem::forget(self);
        released
    }
}

impl Drop for HeldLease {
    fn drop(&mut self) {
        let _ = self.store.release(&self.run_id, &self.owner);
    }
}
