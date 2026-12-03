-- 0007 主色提取：photos 三列 + 回填状态表。
--
-- 三列（dominant_color / color_bucket / color_version）由 db.rs 用
-- PRAGMA table_info 守卫后 ALTER TABLE ADD COLUMN（SQLite 不支持
-- ADD COLUMN IF NOT EXISTS）。本文件只放可重复执行的语句：
-- 建表 / 建索引 / 初始行全部 IF NOT EXISTS 或 OR IGNORE。
-- 来源：specs/dominant-color/SPEC.md §5.1

CREATE TABLE IF NOT EXISTS color_backfill_state (
  id INTEGER PRIMARY KEY CHECK(id=1),
  cancelled INTEGER NOT NULL DEFAULT 0,
  last_run_at TEXT
);

CREATE TABLE IF NOT EXISTS color_backfill_items (
  photo_id TEXT PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
  status TEXT NOT NULL,              -- pending|done|skipped|failed
  attempts INTEGER NOT NULL DEFAULT 0,
  error_msg TEXT,
  updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_color_backfill_status ON color_backfill_items(status,photo_id);

INSERT OR IGNORE INTO color_backfill_state(id,cancelled) VALUES(1,0);
