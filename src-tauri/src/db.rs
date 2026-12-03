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
/// 0004 增量迁移：任务队列活跃任务唯一索引（先清重复活跃行）
pub const MIGRATION_0004: &str = include_str!("../../migrations/0004_jobs_active_index.sql");
/// 0005 占位迁移：files (path,mtime) 索引经 EXPLAIN 判定当前不需要，故为空迁移
/// （详见 0005 文件头注释；保留 user_version=5 供 P0-6 接 notify 的 V 单元做统一 schema 基线）
pub const MIGRATION_0005: &str = include_str!("../../migrations/0005_files_path_mtime_index.sql");
const SCHEMA_VERSION: u32 = 5;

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
    if current < 4 {
        // 0004 是「先 UPDATE 清理重复活跃行，再 CREATE UNIQUE INDEX」，
        // 两条语句都可重复执行：UPDATE 有 status IN (...) 条件，索引有 IF NOT EXISTS。
        conn.execute_batch(MIGRATION_0004)?;
    }
    if current < 5 {
        // 0005 是占位迁移（EXPLAIN 判定 (path,mtime) 索引当前无需建立），
        // 迁移体只有一条无害的 `SELECT 1`，天然幂等，可安全重跑。
        // 保留它让 user_version=5 成为 P0-6 接 notify 各单元的统一 schema 基线。
        conn.execute_batch(MIGRATION_0005)?;
    }
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(())
}

/// 写操作统一重试封装：只在 SQLITE_BUSY / SQLITE_LOCKED 时退避重试。
/// 退避 50 / 150 / 400ms，共 4 次尝试（最坏 600ms 等待）；其它错误立即透传。
///
/// ⚠️ 闭包会被多次调用，只做幂等的单次 SQL 执行，不要在里面累加外部状态
/// （单测里用 Cell 计数是有意为之）。
pub fn with_retry<T>(mut f: impl FnMut() -> Result<T>) -> Result<T> {
    const BACKOFF_MS: [u64; 3] = [50, 150, 400];
    let mut last = match f() {
        Ok(v) => return Ok(v),
        Err(e) => e,
    };
    for delay in BACKOFF_MS {
        if !is_busy(&last) {
            return Err(last);
        }
        std::thread::sleep(std::time::Duration::from_millis(delay));
        match f() {
            Ok(v) => return Ok(v),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn is_busy(e: &rusqlite::Error) -> bool {
    matches!(
        e,
        rusqlite::Error::SqliteFailure(err, _)
            if err.code == rusqlite::ErrorCode::DatabaseBusy
                || err.code == rusqlite::ErrorCode::DatabaseLocked
    )
}

/// PRAGMA quick_check(1)：库正常返回 true；返回错误描述或无行都视为损坏。
/// 用 `quick_check(1)` 而不是全量 `quick_check`，大库只查前 1 页错误即返回。
pub fn quick_check(conn: &Connection) -> Result<bool> {
    let mut stmt = conn.prepare("PRAGMA quick_check(1)")?;
    let mut rows = stmt.query([])?;
    match rows.next()? {
        Some(row) => {
            let result: String = row.get(0)?;
            Ok(result.eq_ignore_ascii_case("ok"))
        }
        None => Ok(false),
    }
}

/// 把 WAL 内容回写主库并截断 `-wal` 为 0 字节。启动时与队列结束后各调用一次。
pub fn wal_checkpoint(conn: &Connection) -> Result<()> {
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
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
    fn migration_0004_dedupes_active_jobs_and_creates_unique_index() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(MIGRATION_0002).unwrap();
        conn.execute_batch(MIGRATION_0003).unwrap();
        conn.pragma_update(None, "user_version", 3u32).unwrap();

        // 已有照片与一条历史 done 任务，升级不得破坏
        conn.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES ('p1','h1','t','t')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO jobs (id, kind, photo_id, status, created_at) VALUES ('j-done','embed','p1','done','t')",
            [],
        )
        .unwrap();
        // 同一 (kind, photo_id) 有两条活跃行 —— 迁移必须清理掉旧的
        conn.execute(
            "INSERT INTO jobs (id, kind, photo_id, status, created_at) VALUES ('j-old','ocr','p1','pending','t1')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO jobs (id, kind, photo_id, status, created_at) VALUES ('j-new','ocr','p1','running','t2')",
            [],
        )
        .unwrap();

        run_migrations(&conn).unwrap(); // v3 → v4

        let cancelled: i64 = conn
            .query_row("SELECT COUNT(*) FROM jobs WHERE id='j-old' AND status='cancelled'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cancelled, 1, "重复的旧活跃行应置 cancelled");
        let kept: i64 = conn
            .query_row("SELECT COUNT(*) FROM jobs WHERE id='j-new' AND status='running'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, 1, "最新的活跃行应保留");
        let done: i64 = conn
            .query_row("SELECT COUNT(*) FROM jobs WHERE id='j-done' AND status='done'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(done, 1, "历史 done 任务不得被改动");

        let idx: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_jobs_active'",
                [], |r| r.get(0),
            )
            .unwrap();
        assert_eq!(idx, 1, "应建立 idx_jobs_active");

        // 索引生效：再插一条同 (kind, photo_id) 的活跃任务必须失败
        let dup = conn.execute(
            "INSERT INTO jobs (id, kind, photo_id, status, created_at) VALUES ('j-dup','ocr','p1','pending','t3')",
            [],
        );
        assert!(dup.is_err(), "活跃任务唯一索引应拒绝重复入队");

        // 幂等：重复迁移不报错，且 cancelled 行可重新入队（部分索引只约束活跃行）
        run_migrations(&conn).unwrap();
        // 先把唯一一条活跃行结束掉，再复活 cancelled 行；若索引错误地约束了
        // 非活跃行，下面 UPDATE 就会失败。
        conn.execute("UPDATE jobs SET status='done' WHERE id='j-new'", []).unwrap();
        conn.execute("UPDATE jobs SET status='pending' WHERE id='j-old'", []).unwrap();
        let revived: i64 = conn
            .query_row("SELECT COUNT(*) FROM jobs WHERE id='j-old' AND status='pending'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(revived, 1, "cancelled 行应可重新入队");
        let v: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION);
    }

    /// T0.4 / 迁移 0005：占位迁移（EXPLAIN 判定 (path,mtime) 索引当前无需建）。
    /// 断言三件事：① v4→v5 升级跑通；② user_version 落到 5；
    /// ③ 没有真正建出 idx_files_path_mtime（占位语义），且 files 数据不受影响。
    #[test]
    fn migration_0005_placeholder_keeps_schema_and_bumps_version() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(MIGRATION_0002).unwrap();
        conn.execute_batch(MIGRATION_0003).unwrap();
        conn.execute_batch(MIGRATION_0004).unwrap();
        conn.pragma_update(None, "user_version", 4u32).unwrap();

        // 既有 files 数据，升级不得破坏
        conn.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES ('p1','h1','t','t')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type) \
             VALUES ('f1','p1','C:\\pics\\a.jpg',100,'t','jpg')",
            [],
        )
        .unwrap();

        run_migrations(&conn).unwrap(); // v4 → v5（跑 0005 占位迁移）

        // 数据完好
        let kept: i64 = conn
            .query_row("SELECT COUNT(*) FROM files WHERE path='C:\\pics\\a.jpg'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, 1, "占位迁移不得改动既有 files 数据");

        // 占位语义：没有真正建出 idx_files_path_mtime（避免白付写放大）
        let idx: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_files_path_mtime'",
                [], |r| r.get(0),
            )
            .unwrap();
        assert_eq!(idx, 0, "0005 是占位迁移，不应创建 idx_files_path_mtime");

        // user_version 已升到 5
        let v: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION);

        // 幂等：重跑不报错、版本号不变
        run_migrations(&conn).unwrap();
        let v2: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v2, SCHEMA_VERSION);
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

    fn sqlite_error(code: i32) -> rusqlite::Error {
        // SQLite 稳定返回码：5=SQLITE_BUSY，19=SQLITE_CONSTRAINT。
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None)
    }

    fn temp_db_path(tag: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "lumina-p03-{}-{}-{}.db",
            tag,
            std::process::id(),
            nanos
        ))
    }

    #[test]
    fn with_retry_succeeds_after_busy() {
        let calls = std::cell::Cell::new(0);
        let r = with_retry(|| {
            calls.set(calls.get() + 1);
            if calls.get() < 3 {
                Err(sqlite_error(5))
            } else {
                Ok(42)
            }
        });
        assert_eq!(r.unwrap(), 42);
        assert_eq!(calls.get(), 3, "前两次 BUSY，第三次成功");
    }

    #[test]
    fn with_retry_gives_up_after_backoff() {
        let calls = std::cell::Cell::new(0);
        let r: rusqlite::Result<()> = with_retry(|| {
            calls.set(calls.get() + 1);
            Err(sqlite_error(5))
        });
        assert!(r.is_err());
        assert_eq!(calls.get(), 4, "1 次首次 + 3 次退避重试");
    }

    #[test]
    fn with_retry_does_not_retry_other_errors() {
        let calls = std::cell::Cell::new(0);
        let r: rusqlite::Result<()> = with_retry(|| {
            calls.set(calls.get() + 1);
            Err(sqlite_error(19))
        });
        assert!(r.is_err());
        assert_eq!(calls.get(), 1, "非 BUSY 错误必须立即透传");
    }

    #[test]
    fn quick_check_ok_on_fresh_db() {
        let conn = Connection::open_in_memory().unwrap();
        run_migrations(&conn).unwrap();
        assert!(quick_check(&conn).unwrap(), "正常库应返回 ok");
    }

    #[test]
    fn quick_check_fails_on_truncated_db() {
        let path = temp_db_path("trunc");
        std::fs::write(&path, vec![0u8; 100]).unwrap();
        let conn = Connection::open(&path).unwrap();
        assert!(
            !quick_check(&conn).unwrap_or(false),
            "截断库必须判为损坏（Err 也算不通过）"
        );
        drop(conn);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn wal_checkpoint_truncates() {
        let path = temp_db_path("wal");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t (v INTEGER);")
                .unwrap();
            let tx = conn.unchecked_transaction().unwrap();
            {
                let mut stmt = tx.prepare("INSERT INTO t (v) VALUES (?1)").unwrap();
                for i in 0..1000 {
                    stmt.execute([i]).unwrap();
                }
            }
            tx.commit().unwrap();

            let wal = path.with_extension("db-wal");
            let before = std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0);
            assert!(before > 0, "写入后 -wal 应有内容");
            wal_checkpoint(&conn).unwrap();
            let after = std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0);
            assert_eq!(after, 0, "TRUNCATE 后 -wal 必须归零");
        }
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
    }
}
