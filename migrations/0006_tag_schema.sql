-- 0006 标签 schema：只补索引，不建表、不重建表。
--
-- tags / photo_tags 已由 0001 创建。color / created_at 由 db.rs
-- 用 PRAGMA table_info 守卫后 ALTER TABLE ADD COLUMN（SQLite 不支持
-- ADD COLUMN IF NOT EXISTS）。本文件只放可重复执行的索引语句。
-- 来源：specs/tag-schema/SPEC.md §5.1

CREATE INDEX IF NOT EXISTS idx_tags_name ON tags(name);
CREATE INDEX IF NOT EXISTS idx_photo_tags_tag ON photo_tags(tag_id);
