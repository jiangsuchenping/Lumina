-- 0004 增量迁移：任务队列的活跃任务唯一索引
--
-- 目的：同一 (kind, photo_id) 同时只能有一个"活跃"任务，防止重复入队导致重复推理。
-- 为什么是部分索引：已完成/失败/取消的历史行必须允许共存（一张照片可能失败多次后重试），
-- 只有 pending/running 需要唯一。
--
-- ⚠️ 执行顺序：必须先清理历史重复行，再建索引，否则 CREATE UNIQUE INDEX 会直接失败。
-- 现有库 jobs 表为 0 行，所以本次无风险；但迁移脚本仍需能处理脏数据。
--
-- 来源：specs/task-queue-and-resume/DESIGN.md §2.2（P0-1）

-- 1. 清理重复活跃行：每个 (kind, photo_id) 只保留 rowid 最大的一条
--    （rowid 近似等于插入顺序，保留最新的一条最符合直觉）
UPDATE jobs
SET status = 'cancelled',
    finished_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
WHERE status IN ('pending', 'running')
  AND rowid NOT IN (
      SELECT MAX(rowid)
      FROM jobs
      WHERE status IN ('pending', 'running')
      GROUP BY kind, photo_id
  );

-- 2. 建立部分唯一索引
CREATE UNIQUE INDEX IF NOT EXISTS idx_jobs_active
    ON jobs(kind, photo_id)
    WHERE status IN ('pending', 'running');
