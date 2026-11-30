//! 数据库层：SQLite 连接、WAL 模式、版本化迁移。
//! 索引是纯衍生数据，删库后可从原图完整重建（ADR / SKILL.md 红线 2）。

use rusqlite::{Connection, Result};
use std::path::Path;

/// 0001 初始迁移：25 张业务表 + FTS5 影子表（与 migrations/0001_init.sql 同源）
pub const MIGRATION_0001: &str = include_str!("../../migrations/0001_init.sql");
const SCHEMA_VERSION: u32 = 1;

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
    conn.execute_batch(MIGRATION_0001)?;
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(())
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
