//! 数据库层：SQLite 连接、WAL 模式、版本化迁移。
//! 索引是纯衍生数据，删库后可从原图完整重建（ADR / SKILL.md 红线 2）。

use rusqlite::{Connection, Result};
use std::path::Path;

/// 0001 初始迁移：25 张业务表 + FTS5 影子表（与 migrations/0001_init.sql 同源）
pub const MIGRATION_0001: &str = include_str!("../../migrations/0001_init.sql");
/// 0002 增量迁移：扫描排除目录表
pub const MIGRATION_0002: &str = include_str!("../../migrations/0002_scan_excludes.sql");
/// 0003 增量迁移：faces 表记录 FIQA 低质量判定
pub const MIGRATION_0003: &str = include_str!("../../migrations/0003_face_quality_rejected.sql");
const SCHEMA_VERSION: u32 = 3;

/// 打开（或创建）索引库。data_dir 由 Tauri app_data_dir 提供，不碰原图。
pub fn open_database(data_dir: &Path) -> Result<Connection> {
    std::fs::create_dir_all(data_dir).map_err(|e| {
        rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("无法创建数据目录 {}: {}", data_dir.display(), e),
        )))
    })?;

    let conn = Connection::open(data_dir.join("lumina.db"))?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA synchronous = NORMAL;",
    )?;
    Ok(conn)
}

/// 幂等迁移：仅在 user_version 低于目标版本时执行。旧库原地升级，不破坏已有数据。
pub fn run_migrations(conn: &Connection) -> Result<()> {
    let current: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if current >= SCHEMA_VERSION {
        return Ok(());
    }
    // 递进式迁移：老库(user_version=1)只补 0002，新库两张都跑。
    // 每张 SQL 都幂等（IF NOT EXISTS / INSERT OR IGNORE），中断后重跑安全。
    if current < 1 {
        conn.execute_batch(MIGRATION_0001)?;
    }
    if current < 2 {
        conn.execute_batch(MIGRATION_0002)?;
    }
    if current < 3 {
        // 幂等：SQLite 的 ALTER TABLE ADD COLUMN 不支持 IF NOT EXISTS，
        // 迁移中断后重跑会报「duplicate column name」，故先查列是否存在。
        if !table_has_column(conn, "faces", "quality_rejected")? {
            conn.execute_batch(MIGRATION_0003)?;
        }
    }
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(())
}

/// 表是否含指定列（用于幂等迁移的列存在性检查）。
fn table_has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", table))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        if name == column {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_creates_schema_idempotently() {
        let conn = Connection::open_in_memory().unwrap();
        run_migrations(&conn).unwrap();
        run_migrations(&conn).unwrap(); // 幂等：第二次不应重复建表

        let tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(tables >= 25, "应建至少 25 张业务表，实际 {}", tables);

        let version: u32 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
    }

    #[test]
    fn migration_0002_upgrade_from_v1_keeps_data() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.pragma_update(None, "user_version", 1u32).unwrap();
        conn.execute(
            "INSERT INTO scan_roots (id, path, created_at) VALUES ('r1','/photos','t')",
            [],
        )
        .unwrap();

        run_migrations(&conn).unwrap(); // v1 → v2 增量升级

        let path: String = conn
            .query_row("SELECT path FROM scan_roots WHERE id='r1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(path, "/photos", "升级不得破坏已有数据");
        let has_excludes: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='scan_excludes'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(has_excludes, 1, "应补建 scan_excludes 表");
        let v: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION);
    }

    #[test]
    fn migration_0003_upgrade_from_v2_adds_quality_rejected_column() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(MIGRATION_0002).unwrap();
        conn.pragma_update(None, "user_version", 2u32).unwrap();

        // 旧库里已有人脸记录，升级不得破坏它
        conn.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) \
             VALUES ('p1','h1','t','t')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO faces (id, photo_id, bbox_x, bbox_y, bbox_w, bbox_h, \
                 model_version, vector, created_at) \
             VALUES ('f1','p1',0,0,10,10,'v1',X'00000000','t')",
            [],
        )
        .unwrap();

        run_migrations(&conn).unwrap(); // v2 → v3

        // 新列存在，默认 0（历史数据不误判为低质量）
        let rejected: i64 = conn
            .query_row("SELECT quality_rejected FROM faces WHERE id='f1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(rejected, 0, "历史人脸记录应保持 quality_rejected=0");

        // 迁移幂等：重复执行不报错
        run_migrations(&conn).unwrap();
        let v: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION);
    }

    #[test]
    fn scan_roots_insert_and_query() {
        let conn = Connection::open_in_memory().unwrap();
        run_migrations(&conn).unwrap();
        conn.execute(
            "INSERT INTO scan_roots (id, path, created_at) VALUES (?1, ?2, ?3)",
            rusqlite::params!["r1", "/photos", "2026-01-01T00:00:00Z"],
        )
        .unwrap();
        let path: String = conn
            .query_row("SELECT path FROM scan_roots WHERE id='r1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(path, "/photos");
    }
}
