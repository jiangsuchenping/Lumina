-- 0011 增量迁移：入队闸门「已放弃任务」探测的部分索引
--
-- 背景：enqueue_missing 的 embed/ocr 谓词新增了一条 NOT EXISTS —— 同一 (kind, photo_id)
-- 若已有 attempts >= 3 的 failed 行，就不再自动入队。这是死循环的终止条件：真机曾因
-- 3 个已删除的 .crdownload 刷出 12 万行垃圾任务（见 STATUS.md 2026-12-07）。
--
-- 为什么要索引：该子查询按 (kind, photo_id) 探历史失败行，而现有两条索引都用不上——
--   idx_jobs_status_priority(status, priority, created_at) 不含 photo_id；
--   idx_jobs_active 是 pending/running 的部分唯一索引，不含 failed。
-- 10 万张照片 × 每批 200 条的 INSERT...SELECT，会让这条相关子查询退化成大表扫。
--
-- 为什么只覆盖 status='failed'：闸门只认 failed（SPEC §10「忽略可逆」，cancelled 不拦），
-- 部分索引跟着谓词走，不给写多读少的 jobs 表添无用的键。
--
-- 幂等：CREATE INDEX IF NOT EXISTS，无表结构变更，旧库可直接原地执行。
-- 已在真实库副本（user_version=10，jobs 121,049 行）实测：建索引成功、重复执行安全，
-- EXPLAIN QUERY PLAN 输出 SEARCH j USING INDEX idx_jobs_abandoned (kind=? AND photo_id=? AND attempts>?)。

CREATE INDEX IF NOT EXISTS idx_jobs_abandoned
    ON jobs(kind, photo_id, attempts)
    WHERE status = 'failed';
