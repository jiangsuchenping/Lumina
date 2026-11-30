-- 0002 增量迁移：扫描排除目录（全局生效，对任意扫描根目录下的路径均可排除）
-- 设计：与 scan_roots 平行，独立表；删除只删配置，不动任何原图或已索引记录（可抛弃原则）
CREATE TABLE IF NOT EXISTS scan_excludes (
    id          TEXT PRIMARY KEY,
    path        TEXT NOT NULL UNIQUE,
    created_at  TEXT NOT NULL
);

-- 索引路径查询加速（排除规则在扫描时按路径前缀匹配）
CREATE INDEX IF NOT EXISTS idx_scan_excludes_path ON scan_excludes(path);
