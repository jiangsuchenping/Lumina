//! 任务队列：把长任务（向量化 / OCR / 人脸识别）表达为 `jobs` 表的行。
//!
//! 本模块**不持有模型、不做推理**——只管"谁该做、做到哪了"。
//! 推理由 commands.rs 的 `process_one` 提供，runner 在下一阶段实现。
//! 这样设计是为了能用内存库 + mock 处理器做单测，不必加载任何 ONNX 模型。
//!
//! 契约见 specs/task-queue-and-resume/CONTRACT.md。

use crate::model_registry::{CLIP_MODEL_VERSION, OCR_ENGINE_VERSION};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

/// 单次入队分批大小：避免 10 万行一次性插入产生长事务与大 WAL。
const BATCH_SIZE: usize = 200;
/// 单次调用的总上限，防止入队循环占用过长。
const MAX_PER_CALL: usize = 2000;
/// 失败重试上限：`attempts >= 3` 后进入 failed 终态。
pub const MAX_ATTEMPTS: i64 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Embed,
    Ocr,
    Face,
}

impl JobKind {
    pub fn as_str(self) -> &'static str {
        match self {
            JobKind::Embed => "embed",
            JobKind::Ocr => "ocr",
            JobKind::Face => "face",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "embed" => Ok(JobKind::Embed),
            "ocr" => Ok(JobKind::Ocr),
            "face" => Ok(JobKind::Face),
            _ => Err(format!("未知任务类型: {}", s)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct JobRow {
    pub id: String,
    pub photo_id: Option<String>,
    pub attempts: i64,
    pub payload_json: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStats {
    pub kind: String,
    pub pending: i64,
    pub running: i64,
    pub done: i64,
    pub failed: i64,
    pub cancelled: i64,
    pub total: i64,
}

fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// 截断错误串到 max_bytes 字节，且不切断 UTF-8 字符。
fn truncate_error(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

// ---------------------------------------------------------------------------
// 入队
// ---------------------------------------------------------------------------

/// 按"缺什么补什么"入队；已存在活跃任务的照片跳过。返回新增条数。
/// 分批 INSERT...SELECT，不把结果集读进内存。
pub fn enqueue_missing(conn: &Connection, kind: JobKind) -> Result<usize, String> {
    let mut total = 0usize;
    loop {
        let n = match kind {
            JobKind::Embed => enqueue_embed_batch(conn)?,
            JobKind::Ocr => enqueue_ocr_batch(conn)?,
            JobKind::Face => enqueue_face_batch(conn)?,
        };
        total += n;
        if n < BATCH_SIZE || total >= MAX_PER_CALL {
            break;
        }
    }
    Ok(total)
}

fn enqueue_embed_batch(conn: &Connection) -> Result<usize, String> {
    let now = now_iso();
    conn.execute(
        "INSERT INTO jobs (id, kind, photo_id, priority, status, attempts, created_at)
         SELECT lower(hex(randomblob(16))), 'embed', p.id, 5, 'pending', 0, ?1
         FROM photos p
         LEFT JOIN embeddings e ON e.photo_id = p.id AND e.model_version = ?2
         WHERE e.photo_id IS NULL
           AND NOT EXISTS (SELECT 1 FROM jobs j
                           WHERE j.kind='embed' AND j.photo_id=p.id
                             AND j.status IN ('pending','running'))
         LIMIT ?3",
        params![now, CLIP_MODEL_VERSION, BATCH_SIZE as i64],
    )
    .map_err(|e| e.to_string())
}

fn enqueue_ocr_batch(conn: &Connection) -> Result<usize, String> {
    let now = now_iso();
    conn.execute(
        "INSERT INTO jobs (id, kind, photo_id, priority, status, attempts, created_at)
         SELECT lower(hex(randomblob(16))), 'ocr', p.id, 5, 'pending', 0, ?1
         FROM photos p
         LEFT JOIN ocr_docs d ON d.photo_id = p.id AND d.engine_version = ?2
         WHERE d.photo_id IS NULL
           AND NOT EXISTS (SELECT 1 FROM jobs j
                           WHERE j.kind='ocr' AND j.photo_id=p.id
                             AND j.status IN ('pending','running'))
         LIMIT ?3",
        params![now, OCR_ENGINE_VERSION, BATCH_SIZE as i64],
    )
    .map_err(|e| e.to_string())
}

fn enqueue_face_batch(conn: &Connection) -> Result<usize, String> {
    let now = now_iso();
    // 人脸的"已完成"判定不能用 faces 表是否有行：0 张脸的照片永远没有行，
    // 会被无限重复入队。改用 jobs 自身：只要存在过 face 任务就不再自动入队。
    // 代价：想重跑人脸必须走 P0-5 的显式重建入口（与人脸重建需谨慎的红线一致）。
    conn.execute(
        "INSERT INTO jobs (id, kind, photo_id, priority, status, attempts, created_at)
         SELECT lower(hex(randomblob(16))), 'face', p.id, 5, 'pending', 0, ?1
         FROM photos p
         WHERE NOT EXISTS (SELECT 1 FROM jobs j
                           WHERE j.kind='face' AND j.photo_id=p.id)
         LIMIT ?2",
        params![now, BATCH_SIZE as i64],
    )
    .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// 取任务 / 结算
// ---------------------------------------------------------------------------

/// 原子取一条 pending（按 priority DESC, created_at ASC），置为 running。
/// `UPDATE ... RETURNING` 保证同一条不会被两个 runner 同时拿到。
pub fn claim_next(conn: &Connection, kind: JobKind) -> Result<Option<JobRow>, String> {
    let now = now_iso();
    conn.query_row(
        "UPDATE jobs
         SET status='running', started_at=?2
         WHERE id = (
             SELECT id FROM jobs
             WHERE kind=?1 AND status='pending'
             ORDER BY priority DESC, created_at ASC
             LIMIT 1
         )
         AND status='pending'
         RETURNING id, photo_id, attempts, payload_json",
        params![kind.as_str(), now],
        |row| {
            Ok(JobRow {
                id: row.get(0)?,
                photo_id: row.get(1)?,
                attempts: row.get(2)?,
                payload_json: row.get(3)?,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// 结算一条任务：ok → done；err → attempts+1，未达上限回 pending 且 priority-1，
/// 否则 failed。`error_msg` 截断 500 字符。
pub fn settle(conn: &Connection, id: &str, result: Result<(), String>) -> Result<(), String> {
    let now = now_iso();
    match result {
        Ok(()) => {
            conn.execute(
                "UPDATE jobs SET status='done', finished_at=?2, error_msg=NULL
                 WHERE id=?1 AND status='running'",
                params![id, now],
            )
            .map_err(|e| e.to_string())?;
        }
        Err(err) => {
            let msg = truncate_error(&err, 500);
            conn.execute(
                "UPDATE jobs SET
                    attempts = attempts + 1,
                    status = CASE WHEN attempts + 1 >= ?2 THEN 'failed' ELSE 'pending' END,
                    priority = CASE WHEN attempts + 1 >= ?2 THEN priority ELSE priority - 1 END,
                    error_msg = ?3,
                    started_at = CASE WHEN attempts + 1 >= ?2 THEN started_at ELSE NULL END,
                    finished_at = CASE WHEN attempts + 1 >= ?2 THEN ?4 ELSE NULL END
                 WHERE id=?1 AND status='running'",
                params![id, MAX_ATTEMPTS, msg, now],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 统计与控制
// ---------------------------------------------------------------------------

pub fn stats(conn: &Connection, kind: JobKind) -> Result<JobStats, String> {
    conn.query_row(
        "SELECT
            COALESCE(SUM(status='pending'),0),
            COALESCE(SUM(status='running'),0),
            COALESCE(SUM(status='done'),0),
            COALESCE(SUM(status='failed'),0),
            COALESCE(SUM(status='cancelled'),0),
            COUNT(*)
         FROM jobs WHERE kind=?1",
        params![kind.as_str()],
        |r| {
            Ok(JobStats {
                kind: kind.as_str().to_string(),
                pending: r.get(0)?,
                running: r.get(1)?,
                done: r.get(2)?,
                failed: r.get(3)?,
                cancelled: r.get(4)?,
                total: r.get(5)?,
            })
        },
    )
    .map_err(|e| e.to_string())
}

/// 取消该 kind 的所有 pending；正在 running 的那条由 runner 检查取消标志后停止。
pub fn cancel_pending(conn: &Connection, kind: JobKind) -> Result<usize, String> {
    let now = now_iso();
    conn.execute(
        "UPDATE jobs SET status='cancelled', finished_at=?2
         WHERE kind=?1 AND status='pending'",
        params![kind.as_str(), now],
    )
    .map_err(|e| e.to_string())
}

/// 批量重试失败项：重置 attempts / priority，回到 pending。
pub fn retry_failed(conn: &Connection, kind: JobKind) -> Result<usize, String> {
    conn.execute(
        "UPDATE jobs SET status='pending', attempts=0, priority=5,
                         error_msg=NULL, started_at=NULL, finished_at=NULL
         WHERE kind=?1 AND status='failed'",
        params![kind.as_str()],
    )
    .map_err(|e| e.to_string())
}

/// 单条重试。区分"任务不存在"与"不在失败状态"，供 P0-2 的失败面板决定提示方式。
pub fn retry_job(conn: &Connection, id: &str) -> Result<(), String> {
    let n = conn
        .execute(
            "UPDATE jobs SET status='pending', attempts=0, priority=5,
                             error_msg=NULL, started_at=NULL, finished_at=NULL
             WHERE id=?1 AND status='failed'",
            params![id],
        )
        .map_err(|e| e.to_string())?;
    if n > 0 {
        return Ok(());
    }
    let exists: Option<i64> = conn
        .query_row("SELECT 1 FROM jobs WHERE id=?1", params![id], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    if exists.is_none() {
        Err("该任务已不存在".to_string())
    } else {
        Err("该任务不在失败状态".to_string())
    }
}

/// 启动复位：单进程模型下不可能有活跃 worker，running 一律回 pending；
/// 已达重试上限的转 failed，避免无限重启循环。
pub fn reset_stale_running(conn: &Connection) -> Result<usize, String> {
    let now = now_iso();
    let a = conn
        .execute(
            "UPDATE jobs SET status='pending', started_at=NULL
             WHERE status='running' AND attempts < ?1",
            params![MAX_ATTEMPTS],
        )
        .map_err(|e| e.to_string())?;
    let b = conn
        .execute(
            "UPDATE jobs SET status='failed', finished_at=?2
             WHERE status='running' AND attempts >= ?1",
            params![MAX_ATTEMPTS, now],
        )
        .map_err(|e| e.to_string())?;
    Ok(a + b)
}

/// 该 kind 是否还有未完成任务（runner 判断是否退出用）。
pub fn has_pending(conn: &Connection, kind: JobKind) -> Result<bool, String> {
    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM jobs WHERE kind=?1 AND status IN ('pending','running')",
            params![kind.as_str()],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok(n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(crate::db::MIGRATION_0001).unwrap();
        conn.execute_batch(crate::db::MIGRATION_0002).unwrap();
        conn.execute_batch(crate::db::MIGRATION_0003).unwrap();
        conn.execute_batch(crate::db::MIGRATION_0004).unwrap();
        conn
    }

    fn add_photos(conn: &Connection, n: usize) {
        for i in 0..n {
            conn.execute(
                "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES (?1,?2,'t','t')",
                params![format!("p{}", i), format!("h{}", i)],
            )
            .unwrap();
        }
    }

    fn add_job(conn: &Connection, id: &str, kind: &str, photo: &str, status: &str, attempts: i64, priority: i64) {
        conn.execute(
            "INSERT INTO jobs (id, kind, photo_id, status, attempts, priority, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,'t')",
            params![id, kind, photo, status, attempts, priority],
        )
        .unwrap();
    }

    #[test]
    fn enqueue_is_idempotent() {
        let conn = setup_db();
        add_photos(&conn, 3);
        assert_eq!(enqueue_missing(&conn, JobKind::Embed).unwrap(), 3);
        assert_eq!(enqueue_missing(&conn, JobKind::Embed).unwrap(), 0, "第二次入队应返回 0");
    }

    #[test]
    fn enqueue_respects_active_unique() {
        let conn = setup_db();
        add_photos(&conn, 1);
        enqueue_missing(&conn, JobKind::Embed).unwrap();
        // 先结束任务，再重新入队（done 行不占唯一约束）
        conn.execute("UPDATE jobs SET status='done'", []).unwrap();
        assert_eq!(enqueue_missing(&conn, JobKind::Embed).unwrap(), 1, "done 行应允许重新入队");
    }

    #[test]
    fn claim_is_atomic() {
        let conn = setup_db();
        add_photos(&conn, 5);
        enqueue_missing(&conn, JobKind::Embed).unwrap();
        let mut ids = Vec::new();
        for _ in 0..5 {
            ids.push(claim_next(&conn, JobKind::Embed).unwrap().unwrap().id);
        }
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 5, "5 次 claim 应拿到 5 个不同 id");
        assert!(claim_next(&conn, JobKind::Embed).unwrap().is_none());
    }

    #[test]
    fn concurrent_claim_yields_one() {
        // 两个独立连接指向同一个文件库，模拟两个 runner 抢同一条任务
        let dir = std::env::temp_dir().join(format!("lumina-claim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.db");
        let _ = std::fs::remove_file(&path);
        let c1 = Connection::open(&path).unwrap();
        c1.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;").unwrap();
        c1.execute_batch(crate::db::MIGRATION_0001).unwrap();
        c1.execute_batch(crate::db::MIGRATION_0004).unwrap();
        c1.execute("INSERT INTO photos (id,content_hash,created_at,updated_at) VALUES ('p1','h1','t','t')", []).unwrap();
        enqueue_missing(&c1, JobKind::Embed).unwrap();

        let p2 = path.clone();
        let h = std::thread::spawn(move || {
            let c2 = Connection::open(&p2).unwrap();
            c2.execute_batch("PRAGMA busy_timeout=5000;").unwrap();
            claim_next(&c2, JobKind::Embed).unwrap()
        });
        let mine = claim_next(&c1, JobKind::Embed).unwrap();
        let other = h.join().unwrap();
        assert!(mine.is_some() ^ other.is_some(), "两个 runner 只能有一个拿到任务");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn claim_order_is_priority_desc() {
        let conn = setup_db();
        add_photos(&conn, 2);
        add_job(&conn, "j-low", "embed", "p0", "pending", 0, 3);
        add_job(&conn, "j-high", "embed", "p1", "pending", 0, 7);
        assert_eq!(claim_next(&conn, JobKind::Embed).unwrap().unwrap().id, "j-high");
    }

    #[test]
    fn settle_ok_marks_done() {
        let conn = setup_db();
        add_photos(&conn, 1);
        add_job(&conn, "j1", "embed", "p0", "running", 0, 5);
        settle(&conn, "j1", Ok(())).unwrap();
        let (status, err): (String, Option<String>) = conn
            .query_row("SELECT status, error_msg FROM jobs WHERE id='j1'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(status, "done");
        assert!(err.is_none());
    }

    #[test]
    fn settle_retry_demotes_priority() {
        let conn = setup_db();
        add_photos(&conn, 1);
        add_job(&conn, "j1", "embed", "p0", "running", 0, 5);
        settle(&conn, "j1", Err("boom".to_string())).unwrap();
        let (status, attempts, priority): (String, i64, i64) = conn
            .query_row("SELECT status, attempts, priority FROM jobs WHERE id='j1'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(status, "pending");
        assert_eq!(attempts, 1);
        assert_eq!(priority, 4, "失败必须降优先级（DESC 下数值小=靠后）");
    }

    #[test]
    fn settle_fails_after_three_attempts() {
        let conn = setup_db();
        add_photos(&conn, 1);
        add_job(&conn, "j1", "embed", "p0", "running", 2, 3);
        settle(&conn, "j1", Err("bad image".to_string())).unwrap();
        let (status, attempts): (String, i64) = conn
            .query_row("SELECT status, attempts FROM jobs WHERE id='j1'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(status, "failed");
        assert_eq!(attempts, 3);
    }

    #[test]
    fn settle_truncates_error_msg() {
        let conn = setup_db();
        add_photos(&conn, 1);
        add_job(&conn, "j1", "embed", "p0", "running", 0, 5);
        let long = "错".repeat(1000); // 每字 3 字节，共 3000 字节
        settle(&conn, "j1", Err(long)).unwrap();
        let msg: String = conn.query_row("SELECT error_msg FROM jobs WHERE id='j1'", [], |r| r.get(0)).unwrap();
        assert!(msg.len() <= 500, "error_msg 应截断到 500 字节，实际 {}", msg.len());
        assert!(msg.is_char_boundary(msg.len()));
    }

    #[test]
    fn cancel_moves_pending_to_cancelled() {
        let conn = setup_db();
        add_photos(&conn, 10);
        enqueue_missing(&conn, JobKind::Embed).unwrap();
        assert_eq!(cancel_pending(&conn, JobKind::Embed).unwrap(), 10);
        let s = stats(&conn, JobKind::Embed).unwrap();
        assert_eq!(s.pending, 0);
        assert_eq!(s.cancelled, 10);
    }

    #[test]
    fn retry_failed_resets_attempts_and_priority() {
        let conn = setup_db();
        add_photos(&conn, 1);
        add_job(&conn, "j1", "embed", "p0", "failed", 3, 2);
        assert_eq!(retry_failed(&conn, JobKind::Embed).unwrap(), 1);
        let (status, attempts, priority): (String, i64, i64) = conn
            .query_row("SELECT status, attempts, priority FROM jobs WHERE id='j1'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(status, "pending");
        assert_eq!(attempts, 0);
        assert_eq!(priority, 5);
    }

    #[test]
    fn retry_job_distinguishes_missing_and_wrong_status() {
        let conn = setup_db();
        add_photos(&conn, 1);
        add_job(&conn, "j1", "embed", "p0", "failed", 3, 2);
        add_job(&conn, "j2", "embed", "p0", "done", 0, 5);
        assert_eq!(retry_job(&conn, "nope").unwrap_err(), "该任务已不存在");
        assert_eq!(retry_job(&conn, "j2").unwrap_err(), "该任务不在失败状态");
        assert!(retry_job(&conn, "j1").is_ok());
    }

    #[test]
    fn reset_stale_running_below_limit() {
        let conn = setup_db();
        add_photos(&conn, 1);
        add_job(&conn, "j1", "embed", "p0", "running", 1, 5);
        assert_eq!(reset_stale_running(&conn).unwrap(), 1);
        let (status, started): (String, Option<String>) = conn
            .query_row("SELECT status, started_at FROM jobs WHERE id='j1'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(status, "pending");
        assert!(started.is_none());
    }

    #[test]
    fn reset_stale_running_at_limit() {
        let conn = setup_db();
        add_photos(&conn, 1);
        add_job(&conn, "j1", "embed", "p0", "running", 3, 5);
        reset_stale_running(&conn).unwrap();
        let status: String = conn.query_row("SELECT status FROM jobs WHERE id='j1'", [], |r| r.get(0)).unwrap();
        assert_eq!(status, "failed", "已达重试上限的 running 应转 failed，不回 pending");
    }

    #[test]
    fn stats_sums_all_statuses() {
        let conn = setup_db();
        add_photos(&conn, 5);
        add_job(&conn, "j1", "ocr", "p0", "pending", 0, 5);
        add_job(&conn, "j2", "ocr", "p1", "running", 0, 5);
        add_job(&conn, "j3", "ocr", "p2", "done", 0, 5);
        add_job(&conn, "j4", "ocr", "p3", "failed", 3, 5);
        add_job(&conn, "j5", "ocr", "p4", "cancelled", 0, 5);
        let s = stats(&conn, JobKind::Ocr).unwrap();
        assert_eq!((s.pending, s.running, s.done, s.failed, s.cancelled, s.total), (1, 1, 1, 1, 1, 5));
    }

    #[test]
    fn job_kind_parse_rejects_unknown() {
        assert_eq!(JobKind::parse("embed").unwrap(), JobKind::Embed);
        assert_eq!(JobKind::parse("face").unwrap(), JobKind::Face);
        assert!(JobKind::parse("Face").is_err());
    }
}
