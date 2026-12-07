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
/// 0006 标签 schema：两条索引。列由下方守卫 ALTER，不写进 SQL 文件。
pub const MIGRATION_0006: &str = include_str!("../../migrations/0006_tag_schema.sql");
/// 0007 主色：回填状态表/索引/初始行。photos 三列由下方守卫 ALTER。
pub const MIGRATION_0007: &str = include_str!("../../migrations/0007_dominant_color.sql");
/// 0008 去重操作：dedupe_actions / dedupe_action_targets 两表 + 索引。
/// files / photos 的 dedupe_removed 两列由下方守卫 ALTER。
pub const MIGRATION_0008: &str = include_str!("../../migrations/0008_dedupe_actions.sql");
/// 0009 XMP sidecar：photos.xmp_synced_at 一列（守卫 ALTER）。
pub const MIGRATION_0009: &str = include_str!("../../migrations/0009_xmp_synced_at.sql");
/// 0010 规则归档：archive_rules / archive_actions / archive_action_targets 三表 + 两索引。
pub const MIGRATION_0010: &str = include_str!("../../migrations/0010_archive_rules.sql");
/// 0011 索引：入队闸门的「已放弃任务」探测走 (kind, photo_id, attempts) 部分索引。
pub const MIGRATION_0011: &str = include_str!("../../migrations/0011_jobs_abandoned_index.sql");
pub const SCHEMA_VERSION: u32 = 11;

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
    if current < 6 {
        // 0006 自身原子：索引、三列、user_version 同一事务。
        // 0001 含 journal_mode=WAL，不能把 v0→v6 整链包进一个事务。
        // 失败时 Transaction 丢弃即回滚；rusqlite::Error 由启动层归为迁移失败。
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_0006)?;
        add_column_if_missing(&tx, "tags", "color", "TEXT")?;
        add_column_if_missing(&tx, "tags", "created_at", "TEXT NOT NULL DEFAULT ''")?;
        add_column_if_missing(
            &tx,
            "photo_tags",
            "created_at",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        tx.pragma_update(None, "user_version", 6)?;
        tx.commit()?;
    }
    if current < 7 {
        // 0007 自身原子：状态表、索引、初始行、三列、user_version 同一事务。
        // 失败时 Transaction 丢弃即回滚（I1 的失败注入用同名表制造索引冲突）。
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_0007)?;
        add_column_if_missing(&tx, "photos", "dominant_color", "TEXT")?;
        add_column_if_missing(&tx, "photos", "color_bucket", "TEXT")?;
        add_column_if_missing(&tx, "photos", "color_version", "TEXT")?;
        tx.pragma_update(None, "user_version", 7)?;
        tx.commit()?;
    }
    if current < 8 {
        // 0008 自身原子：两表、两索引、两列、user_version 同一事务。
        // 失败时 Transaction 丢弃即回滚（L2 失败注入用同名表制造索引冲突）。
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_0008)?;
        add_column_if_missing(&tx, "files", "dedupe_removed", "INTEGER NOT NULL DEFAULT 0")?;
        add_column_if_missing(&tx, "photos", "dedupe_removed", "INTEGER NOT NULL DEFAULT 0")?;
        tx.pragma_update(None, "user_version", 8)?;
        tx.commit()?;
    }
    if current < 9 {
        // 0009 自身原子：迁移体 + 单列守卫 + user_version 同一事务。
        // 失败时 Transaction 丢弃即回滚（P1-8 用列名冲突注入验证）。
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_0009)?;
        add_column_if_missing(&tx, "photos", "xmp_synced_at", "TEXT")?;
        tx.pragma_update(None, "user_version", 9)?;
        tx.commit()?;
    }
    if current < 10 {
        // 0010 自身原子：三表 + 两索引 + user_version 同一事务（全部 IF NOT EXISTS，
        // 重复执行安全）。无既有表加列，不涉及守卫 ALTER。
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_0010)?;
        tx.pragma_update(None, "user_version", 10)?;
        tx.commit()?;
    }
    if current < 11 {
        // 0011 自身原子：一条部分索引 + user_version 同一事务（CONVENTIONS §5.4-2）。
        // IF NOT EXISTS 天然幂等；无加列，不涉及守卫 ALTER。
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_0011)?;
        tx.pragma_update(None, "user_version", 11)?;
        tx.commit()?;
    }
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

/// 列不存在才 ALTER。SQLite 的 ADD COLUMN 没有 IF NOT EXISTS。
fn add_column_if_missing(conn: &Connection, table: &str, column: &str, decl: &str) -> Result<()> {
    if !table_has_column(conn, table, column)? {
        conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"), [])?;
    }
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

    fn open_v5() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATION_0001).unwrap();
        conn.execute_batch(MIGRATION_0002).unwrap();
        conn.execute_batch(MIGRATION_0003).unwrap();
        conn.execute_batch(MIGRATION_0004).unwrap();
        conn.execute_batch(MIGRATION_0005).unwrap();
        conn.pragma_update(None, "user_version", 5u32).unwrap();
        conn
    }

    /// 真实 v6 状态：批次 1–6 + 0006 的三列守卫 ALTER（复刻 run_migrations 的 v6 分支）。
    fn open_v6() -> Connection {
        let conn = open_v5();
        conn.execute_batch(MIGRATION_0006).unwrap();
        add_column_if_missing(&conn, "tags", "color", "TEXT").unwrap();
        add_column_if_missing(&conn, "tags", "created_at", "TEXT NOT NULL DEFAULT ''").unwrap();
        add_column_if_missing(&conn, "photo_tags", "created_at", "TEXT NOT NULL DEFAULT ''").unwrap();
        conn.pragma_update(None, "user_version", 6u32).unwrap();
        conn
    }

    fn insert_photo(conn: &Connection, id: &str, hash: &str) {
        conn.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES (?1, ?2, 't', 't')",
            rusqlite::params![id, hash],
        )
        .unwrap();
    }

    /// 真实 v7 状态：批次 1–7 + 0006/0007 的守卫 ALTER（复刻 run_migrations 的 v7 分支）。
    fn open_v7() -> Connection {
        let conn = open_v6();
        conn.execute_batch(MIGRATION_0007).unwrap();
        add_column_if_missing(&conn, "photos", "dominant_color", "TEXT").unwrap();
        add_column_if_missing(&conn, "photos", "color_bucket", "TEXT").unwrap();
        add_column_if_missing(&conn, "photos", "color_version", "TEXT").unwrap();
        conn.pragma_update(None, "user_version", 7u32).unwrap();
        conn
    }

    /// 真实 v8 状态：批次 1–8 + 0006–0008 的守卫 ALTER（复刻 run_migrations 的 v8 分支）。
    fn open_v8() -> Connection {
        let conn = open_v7();
        conn.execute_batch(MIGRATION_0008).unwrap();
        add_column_if_missing(&conn, "files", "dedupe_removed", "INTEGER NOT NULL DEFAULT 0").unwrap();
        add_column_if_missing(&conn, "photos", "dedupe_removed", "INTEGER NOT NULL DEFAULT 0").unwrap();
        conn.pragma_update(None, "user_version", 8u32).unwrap();
        conn
    }

    /// 真实 v9 状态：批次 1–9 + 0009 的守卫 ALTER（复刻 run_migrations 的 v9 分支）。
    fn open_v9() -> Connection {
        let conn = open_v8();
        conn.execute_batch(MIGRATION_0009).unwrap();
        add_column_if_missing(&conn, "photos", "xmp_synced_at", "TEXT").unwrap();
        conn.pragma_update(None, "user_version", 9u32).unwrap();
        conn
    }

    fn column_def(conn: &Connection, table: &str, column: &str) -> (String, i64, Option<String>) {
        conn.query_row(
            &format!(
                "SELECT type, \"notnull\", dflt_value FROM pragma_table_info('{table}') WHERE name='{column}'"
            ),
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    }

    /// G1/G3：v5 → v6 补 3 列、2 索引，版本号为 6，且不重建既有表。
    #[test]
    fn migration_0006_from_v5_extends_tag_schema() {
        let conn = open_v5();
        run_migrations(&conn).unwrap();

        let tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('tags','photo_tags')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 2, "不得重建或漏掉 tags / photo_tags");

        let (ty, notnull, dflt) = column_def(&conn, "tags", "color");
        assert_eq!(ty, "TEXT");
        assert_eq!(notnull, 0, "tags.color 可空");
        assert!(dflt.is_none(), "tags.color 无默认值");

        let (ty, notnull, dflt) = column_def(&conn, "tags", "created_at");
        assert_eq!(ty, "TEXT");
        assert_eq!(notnull, 1);
        assert_eq!(dflt.as_deref(), Some("''"), "历史行用空串，不伪造时间");

        let (ty, notnull, dflt) = column_def(&conn, "photo_tags", "created_at");
        assert_eq!(ty, "TEXT");
        assert_eq!(notnull, 1);
        assert_eq!(dflt.as_deref(), Some("''"));

        for name in ["idx_tags_name", "idx_photo_tags_tag"] {
            let n: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name=?1",
                    rusqlite::params![name],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 1, "应建立索引 {name}");
        }

        let fk_sql: String = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type='table' AND name='photo_tags'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            fk_sql.matches("ON DELETE CASCADE").count() >= 2,
            "加列不得改掉 photo_tags 外键级联: {fk_sql}"
        );

        let v: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION);
    }

    /// G6：0006 事务中途失败 → 索引 / 三列 / user_version 全部回滚（故障注入）。
    ///
    /// 注入方式：v5 库里预建与**第二条**索引同名的表 `idx_photo_tags_tag`。
    /// `CREATE INDEX IF NOT EXISTS` 只跳过同名索引、不识别同名表，于是第二条
    /// 索引创建报错。此时第一条索引 `idx_tags_name` 已写入事务，它必须随回滚
    /// 一并消失 —— 这才是「事务回滚」的真实证据（而非仅断言未执行到的步骤）。
    #[test]
    fn migration_0006_rolls_back_on_failure() {
        let conn = open_v5();
        conn.execute_batch("CREATE TABLE idx_photo_tags_tag(x)").unwrap();

        let err = run_migrations(&conn).unwrap_err();
        assert!(
            err.to_string().contains("idx_photo_tags_tag"),
            "错误应指向冲突对象，实际: {err}"
        );

        // 1. 版本不得推进（失败前未 commit）
        let v: u32 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(v, 5, "失败后 user_version 不应从 5 推进");

        // 2. 两条索引都不存在：第一条已成功执行，必须随事务回滚
        for name in ["idx_tags_name", "idx_photo_tags_tag"] {
            let n: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name=?1",
                    rusqlite::params![name],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 0, "索引 {name} 应回滚（占位的是同名 table，故按 index 查）");
        }

        // 3. 三个新列都没加上
        for (table, col) in [
            ("tags", "color"),
            ("tags", "created_at"),
            ("photo_tags", "created_at"),
        ] {
            assert!(
                !table_has_column(&conn, table, col).unwrap(),
                "{table}.{col} 不应在失败后存在"
            );
        }

        // 4. 既有表与既有数据不受影响
        let tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('tags','photo_tags')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 2, "tags / photo_tags 必须完好");
        let tags_rows: i64 = conn.query_row("SELECT COUNT(*) FROM tags", [], |r| r.get(0)).unwrap();
        let pt_rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM photo_tags", [], |r| r.get(0))
            .unwrap();
        assert!(tags_rows >= 0 && pt_rows >= 0, "既有数据可读");

        // 5. 清除故障条件后能正常升到最新版（回滚不留不可恢复状态）
        conn.execute_batch("DROP TABLE idx_photo_tags_tag").unwrap();
        run_migrations(&conn).unwrap();
        let v2: u32 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(v2, SCHEMA_VERSION, "移除故障条件后应能正常迁移到最新版");
        assert!(
            table_has_column(&conn, "tags", "color").unwrap(),
            "正常迁移后应有 tags.color"
        );
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_photo_tags_tag'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "移除故障后索引应建成");
    }

    /// G2：迁移跑两遍（含把版本打回 5 再进 0006 事务）后，行与字段不变。
    #[test]
    fn migration_0006_is_idempotent_and_keeps_data() {
        let conn = open_v5();
        insert_photo(&conn, "p1", "h1");
        conn.execute(
            "INSERT INTO tags (id, name, kind, source, confidence) VALUES ('t1','风景','auto','model',0.5)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO photo_tags (photo_id, tag_id, confidence, source) VALUES ('p1','t1',1.0,'user')",
            [],
        )
        .unwrap();

        run_migrations(&conn).unwrap();
        run_migrations(&conn).unwrap();

        // 版本已是 6 时第二次是空操作。打回 5 再跑，才会重入加列守卫。
        conn.pragma_update(None, "user_version", 5u32).unwrap();
        run_migrations(&conn).unwrap();

        let (name, kind, source, confidence, created_at): (String, String, String, f64, String) = conn
            .query_row(
                "SELECT name, kind, source, confidence, created_at FROM tags WHERE id='t1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(name, "风景");
        assert_eq!(kind, "auto");
        assert_eq!(source, "model");
        assert_eq!(confidence, 0.5);
        assert_eq!(created_at, "");

        let (confidence, source, created_at): (f64, String, String) = conn
            .query_row(
                "SELECT confidence, source, created_at FROM photo_tags WHERE photo_id='p1' AND tag_id='t1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(confidence, 1.0);
        assert_eq!(source, "user");
        assert_eq!(created_at, "");

        let tags: i64 = conn.query_row("SELECT COUNT(*) FROM tags", [], |r| r.get(0)).unwrap();
        let links: i64 = conn
            .query_row("SELECT COUNT(*) FROM photo_tags", [], |r| r.get(0))
            .unwrap();
        assert_eq!(tags, 1);
        assert_eq!(links, 1);
        let v: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION);
    }

    /// G5：3 张照片、2 个标签、2 条关联，迁移前后原字段逐字一致。
    #[test]
    fn migration_0006_preserves_existing_tags() {
        let conn = open_v5();
        insert_photo(&conn, "p1", "h1");
        insert_photo(&conn, "p2", "h2");
        insert_photo(&conn, "p3", "h3");
        conn.execute(
            "INSERT INTO tags (id, name, kind, source, confidence) VALUES \
             ('t1','风景','auto','model',0.5), ('t2','旅行','manual','user',1.0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO photo_tags (photo_id, tag_id, confidence, source) VALUES \
             ('p1','t1',0.5,'auto'), ('p2','t2',1.0,'user')",
            [],
        )
        .unwrap();

        let before_tags: Vec<(String, String, String, String, f64)> = {
            let mut stmt = conn
                .prepare("SELECT id, name, kind, source, confidence FROM tags ORDER BY id")
                .unwrap();
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
                .unwrap()
                .collect::<Result<Vec<_>>>()
                .unwrap()
        };
        let before_links: Vec<(String, String, f64, String)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT photo_id, tag_id, confidence, source FROM photo_tags ORDER BY photo_id, tag_id",
                )
                .unwrap();
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .unwrap()
                .collect::<Result<Vec<_>>>()
                .unwrap()
        };

        run_migrations(&conn).unwrap();

        let after_tags: Vec<(String, String, String, String, f64)> = {
            let mut stmt = conn
                .prepare("SELECT id, name, kind, source, confidence FROM tags ORDER BY id")
                .unwrap();
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
                .unwrap()
                .collect::<Result<Vec<_>>>()
                .unwrap()
        };
        let after_links: Vec<(String, String, f64, String)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT photo_id, tag_id, confidence, source FROM photo_tags ORDER BY photo_id, tag_id",
                )
                .unwrap();
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .unwrap()
                .collect::<Result<Vec<_>>>()
                .unwrap()
        };
        assert_eq!(before_tags, after_tags);
        assert_eq!(before_links, after_links);
        assert_eq!(before_tags.len(), 2);
        assert_eq!(before_links.len(), 2);

        let photos: i64 = conn.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap();
        assert_eq!(photos, 3);
        let unknown: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM tags WHERE created_at=''",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(unknown, 2, "升级前的标签创建时间必须留空");
    }

    /// I1：v6 → v7 加 photos 三列 + 2 张状态表，幂等且数据不丢；
    /// 故障注入（同名占位表撞索引名）时整体回滚、版本不推进。
    #[test]
    fn migration_0007_from_v6_adds_color_schema() {
        let conn = open_v6();
        insert_photo(&conn, "p1", "h1");
        conn.execute(
            "INSERT INTO tags (id, name, kind, source, confidence) VALUES ('t1','风景','auto','model',0.5)",
            [],
        )
        .unwrap();

        // 1. 正常迁移：3 列 + 2 表 + 索引 + 初始行 + 版本推进到最新
        run_migrations(&conn).unwrap();
        for col in ["dominant_color", "color_bucket", "color_version"] {
            let (ty, notnull, dflt) = column_def(&conn, "photos", col);
            assert_eq!(ty, "TEXT", "photos.{col} 应为 TEXT");
            assert_eq!(notnull, 0, "photos.{col} 可空（历史行留 NULL）");
            assert!(dflt.is_none(), "photos.{col} 无默认值");
        }
        let tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' \
                 AND name IN ('color_backfill_state','color_backfill_items')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 2, "两张回填状态表必须建成");
        let idx: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_color_backfill_status'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(idx, 1, "状态索引必须建成");
        let (sid, cancelled): (i64, i64) = conn
            .query_row("SELECT id, cancelled FROM color_backfill_state", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((sid, cancelled), (1, 0), "初始状态行 id=1 cancelled=0");
        let v: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION);

        // 2. 幂等 + 数据不丢：跑两遍，行数与字段不变
        run_migrations(&conn).unwrap();
        let photos: i64 = conn.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap();
        let tags: i64 = conn.query_row("SELECT COUNT(*) FROM tags", [], |r| r.get(0)).unwrap();
        assert_eq!((photos, tags), (1, 1), "重复迁移不得丢数据");
        let color_cols: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('photos') \
                 WHERE name IN ('dominant_color','color_bucket','color_version')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(color_cols, 3, "重复迁移不得重复加列");

        // 3. 故障注入（独立 fresh v6 连接）：占位表撞索引名 → 0007 事务整体回滚
        let f = open_v6();
        f.execute_batch("CREATE TABLE idx_color_backfill_status(x)").unwrap();
        let err = run_migrations(&f).unwrap_err();
        assert!(
            err.to_string().contains("idx_color_backfill_status"),
            "错误应指向冲突对象，实际: {err}"
        );
        let v: u32 = f.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, 6, "失败后版本不得推进");
        let tables: i64 = f
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' \
                 AND name IN ('color_backfill_state','color_backfill_items')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 0, "回滚不得留下 0007 的半成品表");
        let color_cols: i64 = f
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('photos') \
                 WHERE name IN ('dominant_color','color_bucket','color_version')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(color_cols, 0, "回滚不得留下 0007 的半成品列");

        // 4. 清除故障 → 正常升到最新，数据完好
        f.execute_batch("DROP TABLE idx_color_backfill_status").unwrap();
        run_migrations(&f).unwrap();
        let v: u32 = f.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION, "清除故障后应升到最新版");
        let tags: i64 = f.query_row("SELECT COUNT(*) FROM tags", [], |r| r.get(0)).unwrap();
        assert_eq!(tags, 0, "恢复后 fresh 库可正常迁移");
    }

    /// L2：v7 → v8 加两表 + 两列，幂等且数据不丢；
    /// 故障注入（同名占位表撞索引名）时整体回滚、版本不推进。
    #[test]
    fn migration_0008_from_v7_adds_dedupe_schema() {
        let conn = open_v7();
        insert_photo(&conn, "p1", "h1");
        conn.execute(
            "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type) \
             VALUES ('f1','p1','/a.png',1,'t','image/png')",
            [],
        )
        .unwrap();

        // 1. 正常迁移：2 表 + 2 索引 + 2 列 + 版本 8
        run_migrations(&conn).unwrap();
        let tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' \
                 AND name IN ('dedupe_actions','dedupe_action_targets')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 2, "两张操作表必须建成");
        for name in ["idx_dedupe_actions_undone", "idx_dedupe_targets_active_target"] {
            let idx: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name=?1",
                    rusqlite::params![name],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(idx, 1, "应建立索引 {name}");
        }
        for (table, col) in [("files", "dedupe_removed"), ("photos", "dedupe_removed")] {
            let (ty, notnull, dflt) = column_def(&conn, table, col);
            assert_eq!(ty, "INTEGER", "{table}.{col} 应为 INTEGER");
            assert_eq!(notnull, 1, "{table}.{col} NOT NULL");
            assert_eq!(dflt.as_deref(), Some("0"), "{table}.{col} 默认 0（历史行全部可见）");
        }
        let v: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION, "0007 后全链继续跑到当前版本");

        // 2. 幂等 + 数据不丢：跑两遍，行数与列数不变
        run_migrations(&conn).unwrap();
        let photos: i64 = conn.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap();
        let files: i64 = conn.query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0)).unwrap();
        assert_eq!((photos, files), (1, 1), "重复迁移不得丢数据");
        let cols: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('files') WHERE name='dedupe_removed'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cols, 1, "重复迁移不得重复加列");

        // 3. 故障注入（独立 fresh v7 连接）：占位表撞索引名 → 0008 事务整体回滚
        let f = open_v7();
        f.execute_batch("CREATE TABLE idx_dedupe_targets_active_target(x)").unwrap();
        let err = run_migrations(&f).unwrap_err();
        assert!(
            err.to_string().contains("idx_dedupe_targets_active_target"),
            "错误应指向冲突对象，实际: {err}"
        );
        let v: u32 = f.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, 7, "失败后版本不得推进");
        let tables: i64 = f
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' \
                 AND name IN ('dedupe_actions','dedupe_action_targets')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 0, "回滚不得留下 0008 的半成品表");
        let cols: i64 = f
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('files') WHERE name='dedupe_removed'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cols, 0, "回滚不得留下 0008 的半成品列");

        // 4. 清除故障 → 正常升到最新版，数据完好
        f.execute_batch("DROP TABLE idx_dedupe_targets_active_target").unwrap();
        run_migrations(&f).unwrap();
        let v: u32 = f.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION, "清除故障后应升到当前版本");
        let photos: i64 = f.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap();
        assert_eq!(photos, 0, "恢复后 fresh 库可正常迁移");
    }

    /// N1：v8 → v9 加 photos.xmp_synced_at 单列，幂等且数据不丢、列已存在时守卫跳过。
    #[test]
    fn migration_0009_upgrade_from_v8_keeps_data() {
        let conn = open_v8();
        insert_photo(&conn, "p1", "h1");

        // 1. 正常迁移：单列 + 版本 9
        run_migrations(&conn).unwrap();
        let (ty, notnull, dflt) = column_def(&conn, "photos", "xmp_synced_at");
        assert_eq!(ty, "TEXT", "photos.xmp_synced_at 应为 TEXT");
        assert_eq!(notnull, 0, "可空（NULL=从未写回）");
        assert!(dflt.is_none(), "不得伪造默认时间");
        let v: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION, "0009 列建成后继续升到当前版本");

        // 2. 幂等 + 数据不丢：跑两遍，行数与列数不变
        run_migrations(&conn).unwrap();
        let photos: i64 = conn.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap();
        assert_eq!(photos, 1, "重复迁移不得丢数据");
        let cols: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('photos') WHERE name='xmp_synced_at'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cols, 1, "重复迁移不得重复加列");

        // 3. 写回时间可正常 UPSERT（0009 的实际用途）
        conn.execute("UPDATE photos SET xmp_synced_at='2026-12-04T00:00:00Z' WHERE id='p1'", [])
            .unwrap();
        let synced: Option<String> = conn
            .query_row("SELECT xmp_synced_at FROM photos WHERE id='p1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(synced.as_deref(), Some("2026-12-04T00:00:00Z"));

        // 4. 列已存在的幂等路径（独立 fresh v8 连接）：守卫跳过 ALTER、版本照常推进。
        //    0009 迁移体仅 SELECT 1，无可注入的失败点；事务回滚语义由 0006–0008
        //    同构分支的故障注入统一覆盖。
        let f = open_v8();
        f.execute_batch("ALTER TABLE photos ADD COLUMN xmp_synced_at TEXT").unwrap();
        run_migrations(&f).unwrap();
        let v: u32 = f.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION, "列已存在时守卫跳过并继续升到当前版本");
        let photos: i64 = f.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap();
        assert_eq!(photos, 0, "fresh 库迁移后数据完好");
    }

    /// O10：v9 → v10 建归档三表，幂等且数据不丢。
    #[test]
    fn migration_0010_upgrade_from_v9_keeps_data() {
        let conn = open_v9();
        insert_photo(&conn, "p1", "h1");

        // 1. 正常迁移：三表建成 + 版本 10
        run_migrations(&conn).unwrap();
        let v: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION, "0010 三表建成后为当前版本");
        for t in ["archive_rules", "archive_actions", "archive_action_targets"] {
            let n: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                    [t],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 1, "表 {} 应已建成", t);
        }
        // 关键列结构（archive.rs INSERT 依赖）
        for (t, col) in [
            ("archive_actions", "rule_name"),
            ("archive_actions", "undone_at"),
            ("archive_action_targets", "dst_path"),
            ("archive_rules", "target_root"),
        ] {
            let mut info = conn
                .prepare(&format!("PRAGMA table_info({})", t))
                .unwrap();
            let names: Vec<String> = info
                .query_map([], |r| r.get::<_, String>(1))
                .unwrap()
                .filter_map(|r| r.ok())
                .collect();
            assert!(names.contains(&col.to_string()), "{} 应含列 {}，实际 {:?}", t, col, names);
        }

        // 2. 幂等 + 数据不丢：跑两遍，照片行数不变、表数不增
        run_migrations(&conn).unwrap();
        let photos: i64 = conn.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap();
        assert_eq!(photos, 1, "重复迁移不得丢数据");
        let tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name LIKE 'archive%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 3, "重复迁移不得重复建表");

        // 3. 规则可正常写读（0010 的实际用途）
        conn.execute(
            "INSERT INTO archive_rules (id,name,target_root,created_at,updated_at)
             VALUES ('r1','旧照','C:/out','t','t')",
            [],
        )
        .unwrap();
        let name: String = conn
            .query_row("SELECT name FROM archive_rules WHERE id='r1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "旧照");

        // 4. 索引已建成
        let idx: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index'
                 AND name IN ('idx_archive_rules_target','idx_archive_action_targets_action')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(idx, 2, "两个索引应已建成");
    }

    /// O11：入队闸门的「已放弃任务」部分索引——建成、幂等、且查询计划真的走它。
    /// 不加最后一条断言的话，索引等于白建（0005 就是被 EXPLAIN 判为多余才空转的）。
    #[test]
    fn migration_0011_adds_abandoned_index_used_by_enqueue_probe() {
        let conn = Connection::open_in_memory().unwrap();
        run_migrations(&conn).unwrap();
        let v: u32 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(v, SCHEMA_VERSION, "0011 后应到当前版本");

        let count_idx = |c: &Connection| -> i64 {
            c.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_jobs_abandoned'",
                [],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(count_idx(&conn), 1, "部分索引应已建成");

        // 幂等：重复执行迁移体不报错、索引不翻倍
        conn.execute_batch(MIGRATION_0011).unwrap();
        assert_eq!(count_idx(&conn), 1, "重复迁移不得重复建索引");

        insert_photo(&conn, "p1", "h1");
        for (id, status) in [("j1", "failed"), ("j2", "done"), ("j3", "cancelled")] {
            conn.execute(
                "INSERT INTO jobs (id,kind,photo_id,status,attempts,created_at)
                 VALUES (?1,'embed','p1',?2,3,'t')",
                rusqlite::params![id, status],
            )
            .unwrap();
        }

        let mut stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN SELECT 1 FROM jobs j
                 WHERE j.kind='embed' AND j.photo_id='p1'
                   AND j.status='failed' AND j.attempts >= 3",
            )
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(3))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        assert!(
            plan.iter().any(|s| s.contains("idx_jobs_abandoned")),
            "入队探测应命中 idx_jobs_abandoned，实际计划 {:?}",
            plan
        );
    }

    /// G4：加列之后，删标签清关联但留照片；删照片清关联但留标签。
    #[test]
    fn photo_tags_cascade_both_directions() {
        let conn = open_v5();
        insert_photo(&conn, "pa", "ha");
        insert_photo(&conn, "pb", "hb");
        conn.execute(
            "INSERT INTO tags (id, name) VALUES ('ta','甲'), ('tb','乙')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO photo_tags (photo_id, tag_id) VALUES ('pa','ta'), ('pb','tb')",
            [],
        )
        .unwrap();
        run_migrations(&conn).unwrap();

        let fk: i64 = conn.pragma_query_value(None, "foreign_keys", |r| r.get(0)).unwrap();
        assert_eq!(fk, 1, "级联依赖外键开关");

        conn.execute("DELETE FROM tags WHERE id='ta'", []).unwrap();
        let gone: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM photo_tags WHERE tag_id='ta'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(gone, 0, "删标签应级联清掉关联");
        let photo_kept: i64 = conn
            .query_row("SELECT COUNT(*) FROM photos WHERE id='pa'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(photo_kept, 1, "删标签不得删照片");
        let other: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM photo_tags WHERE photo_id='pb' AND tag_id='tb'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(other, 1, "另一条关联应保留");

        conn.execute("DELETE FROM photos WHERE id='pb'", []).unwrap();
        let gone: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM photo_tags WHERE photo_id='pb'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(gone, 0, "删照片应级联清掉关联");
        let tag_kept: i64 = conn
            .query_row("SELECT COUNT(*) FROM tags WHERE id='tb'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(tag_kept, 1, "删照片不得删标签");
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
