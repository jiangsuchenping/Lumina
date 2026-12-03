-- 0008 去重决策与撤销：两张操作表 + 索引。
--
-- files.dedupe_removed / photos.dedupe_removed 两列由 db.rs 用
-- PRAGMA table_info 守卫后 ALTER TABLE ADD COLUMN（SQLite 不支持
-- ADD COLUMN IF NOT EXISTS）。本文件只放可重复执行的语句：
-- 建表 / 建索引全部 IF NOT EXISTS。
-- 来源：specs/dedupe-operations/SPEC.md §5.1

CREATE TABLE IF NOT EXISTS dedupe_actions (
  id           TEXT PRIMARY KEY,
  group_key    TEXT NOT NULL,
  kind         TEXT NOT NULL,          -- exact | similar
  keep_kind    TEXT NOT NULL,          -- file | photo
  keep_id      TEXT NOT NULL,
  created_at   TEXT NOT NULL,
  undone_at    TEXT
);
CREATE INDEX IF NOT EXISTS idx_dedupe_actions_undone ON dedupe_actions(undone_at);

CREATE TABLE IF NOT EXISTS dedupe_action_targets (
  action_id   TEXT NOT NULL REFERENCES dedupe_actions(id) ON DELETE CASCADE,
  target_kind TEXT NOT NULL,           -- file | photo
  target_id   TEXT NOT NULL,
  PRIMARY KEY (action_id, target_kind, target_id)
);
CREATE INDEX IF NOT EXISTS idx_dedupe_targets_active_target
  ON dedupe_action_targets(target_kind, target_id);
