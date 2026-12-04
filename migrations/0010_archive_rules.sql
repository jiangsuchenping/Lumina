-- P2-1 规则归档（0010）：规则定义 + 执行记录 + 逐文件明细（ADR-006 要求操作前后路径）。
--
-- ⚠️ 0001_init.sql 曾预留过旧结构的 archive_rules（rule_json 行）与 archive_actions
-- （行级 photo_id/from_path/to_path）。归档功能从未实现，两表在任何库里都无代码
-- 引用、无数据写入（已 grep 全仓确认）。ADR-006 定稿后的批级结构与旧表不兼容，
-- 故本迁移先 DROP 旧表再建新表；DROP + CREATE 同一事务（db.rs），失败整体回滚。
-- archive_action_targets 是全新表，无旧版。

DROP TABLE IF EXISTS archive_action_targets;
DROP TABLE IF EXISTS archive_actions;
DROP TABLE IF EXISTS archive_rules;

CREATE TABLE archive_rules (
  id           TEXT PRIMARY KEY,
  name         TEXT NOT NULL,
  taken_from   TEXT,                -- YYYY-MM-DD，NULL=不限
  taken_to     TEXT,                -- YYYY-MM-DD，NULL=不限
  min_rating   INTEGER NOT NULL DEFAULT 0,   -- 0=不限，1..5=下限
  tag_ids      TEXT NOT NULL DEFAULT '[]',   -- JSON string[]，标签内 OR
  target_root  TEXT NOT NULL,       -- 归档目标根目录（绝对路径）
  by_month     INTEGER NOT NULL DEFAULT 1,   -- 1=YYYY/MM 分层 0=平铺
  created_at   TEXT NOT NULL,
  updated_at   TEXT NOT NULL
);

CREATE TABLE archive_actions (
  id         TEXT PRIMARY KEY,
  rule_id    TEXT,                  -- 规则可删，仅参考
  rule_name  TEXT NOT NULL,         -- 冗余快照，删规则后历史仍可读
  created_at TEXT NOT NULL,
  undone_at  TEXT                   -- NULL=活跃；非 NULL=已整批撤销
);

CREATE TABLE archive_action_targets (
  action_id  TEXT NOT NULL,
  file_id    TEXT NOT NULL,
  photo_id   TEXT NOT NULL,
  src_path   TEXT NOT NULL,
  dst_path   TEXT NOT NULL,
  status     TEXT NOT NULL,         -- moved | skipped | failed
  error_msg  TEXT,
  PRIMARY KEY (action_id, file_id)
);

CREATE INDEX IF NOT EXISTS idx_archive_rules_target ON archive_rules(target_root);
CREATE INDEX IF NOT EXISTS idx_archive_action_targets_action ON archive_action_targets(action_id);
