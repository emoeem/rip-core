-- ============================================================================
-- 043: workflow run 级租约（R9「多 Runner 同时争抢同一 run」缺口）
-- ============================================================================
-- 为什么需要这张表：
--   workflow_run_node.node_start 的乐观守卫（WHERE state='pending'）只挡住
--   「两个 Runner 都在 pending 上抢同一个节点」这一种竞态。真实的重复执行
--   长这样：Runner A 把节点 a 推进到 succeeded、节点 b 推进到 running 之后
--   死亡；Runner B 与 Runner C 同时 resume 同一个 run。B、C 各自读到 b 的
--   pending 复位态、各自 node_start 一次，attempt 从 2 跳到 3 —— 节点 b 的
--   外部副作用（真调一次工具）发生了两次。守卫是节点级的，竞态是 run 级的，
--   所以要把互斥放在 run 上。
--
-- 为什么不用「一个布尔列 running_by 加在 workflow_run 上」：
--   持锁者崩溃后这一列永远是非空，谁也不敢接手——那等于把 R9 已交付的
--   「kill -9 后 resume 续跑」直接废掉。锁必须自带失效条件，见下面三条。
--
-- 失效/抢占语义（try_acquire_lease 的唯一依据）：
--   1. 无行                      —— 抢到；
--   2. expires_at <= now(epoch)  —— 租约过期，抢到（持锁者卡死/机器断电）；
--   3. owner 相同                —— 续租（同一 Runner 反复 resume 不互斥）；
--   4. pid 不在 /proc 里          —— 持锁进程已死，立即抢到（本机 SIGKILL
--                                   后不必等满 TTL，崩溃续跑演练零等待）。
--   其余情况失败，调用方 fail-closed 返回 RunLeased，不做排队、不做重试。
--
-- 时间用 epoch 秒（INTEGER）而不是 ISO 文本：domain::time::now_iso() 是秒级
-- 文本，同秒内两次写无法判先后；租约判活要的是可比较的整数值，字符串比较
-- 在跨格式（带/不带毫秒）时会给出错误结论。

CREATE TABLE IF NOT EXISTS workflow_run_lease (
    run_id      TEXT PRIMARY KEY,
    owner       TEXT NOT NULL,
    pid         INTEGER NOT NULL,
    acquired_at INTEGER NOT NULL,
    expires_at  INTEGER NOT NULL
);

-- 过期租约的清理扫描（运维/巡检按 expires_at 走索引）。
CREATE INDEX IF NOT EXISTS ix_workflow_run_lease_expires
    ON workflow_run_lease(expires_at);

INSERT OR IGNORE INTO schema_version (version, name, description, applied_at, applied_by) VALUES
  (43, 'V43 workflow run lease',
   'E10 R9：workflow_run_lease 单行租约表（跨进程推进互斥；pid 判活 + TTL 兜底；resume 抢锁必须先于任何写）',
   strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '043_workflow_run_lease.sql');

PRAGMA user_version = 43;
