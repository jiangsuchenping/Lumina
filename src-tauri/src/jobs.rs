//! 任务队列：把长任务（向量化 / OCR / 人脸识别）表达为 `jobs` 表的行。
//!
//! 本模块**不持有模型、不做推理**——只管"谁该做、做到哪了"。
//! 推理由 commands.rs 的 `process_one` 提供，runner 在下一阶段实现。
//! 这样设计是为了能用内存库 + mock 处理器做单测，不必加载任何 ONNX 模型。
//!
//! 契约见 specs/task-queue-and-resume/CONTRACT.md。

use crate::model_registry::{CLIP_MODEL_VERSION, FACE_ENGINE_VERSION, OCR_ENGINE_VERSION};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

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
    /// P1-5：人脸聚类夜间补漏（空闲补挂，不加载人脸模型）。
    FaceBackfill,
}

impl JobKind {
    pub fn as_str(self) -> &'static str {
        match self {
            JobKind::Embed => "embed",
            JobKind::Ocr => "ocr",
            JobKind::Face => "face",
            JobKind::FaceBackfill => "face_backfill",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "embed" => Ok(JobKind::Embed),
            "ocr" => Ok(JobKind::Ocr),
            "face" => Ok(JobKind::Face),
            "face_backfill" => Ok(JobKind::FaceBackfill),
            _ => Err(format!("未知任务类型: {}", s)),
        }
    }

    /// 优先级（K1c）：普通任务 5、补漏 1——`ORDER BY priority DESC` 下普通任务先被 claim。
    pub fn priority(self) -> i64 {
        match self {
            JobKind::Embed | JobKind::Ocr | JobKind::Face => 5,
            JobKind::FaceBackfill => 1,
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

/// 失败清单一行（P0-2 契约 §2.1）。`error_kind`/`error_hint` 查询时现算，不入库。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailureRow {
    pub job_id: String,
    pub kind: String,
    pub photo_id: Option<String>,
    /// 照片已删时为空串（前端显示"(照片已删除)"）
    pub file_name: String,
    pub file_path: String,
    /// 取值见 CONVENTIONS §4.2：decode/missing/permission/unsupported/busy/unknown
    pub error_kind: String,
    /// 中文提示，由 ErrorKind::hint_zh() 提供；不含原始错误
    pub error_hint: String,
    /// 原始错误，未翻译，供「详情」折叠展开
    pub error_msg: String,
    pub attempts: i64,
    pub finished_at: String,
}

/// 状态栏徽标计数（契约 §2.1）。`total` 必须等于各 kind 之和。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailureCounts {
    pub embed: i64,
    pub ocr: i64,
    pub face: i64,
    /// P1-5：人脸补漏失败计数（P0-2 契约扩展）。
    pub face_backfill: i64,
    pub total: i64,
}

fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn backfill_task_default() -> String {
    "face_backfill".to_string()
}
fn backfill_version_default() -> i64 {
    1
}

/// P1-5 补漏任务负载：`{"task","version","faceEngineVersion","cursor"}`
/// （SPEC §5.1 的 task/version/cursor + DESIGN §3.2 的引擎版本，二者取并集）。
/// 引擎版本不符时丢弃 cursor 从 0 重算（换模型必须重对齐）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillPayload {
    #[serde(default = "backfill_task_default")]
    pub task: String,
    #[serde(default = "backfill_version_default")]
    pub version: i64,
    #[serde(default)]
    pub face_engine_version: String,
    #[serde(default)]
    pub cursor: i64,
}

impl BackfillPayload {
    pub fn new_default() -> Self {
        Self {
            task: backfill_task_default(),
            version: backfill_version_default(),
            face_engine_version: FACE_ENGINE_VERSION.to_string(),
            cursor: 0,
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

/// 解析补漏负载；损坏时返回契约错误文案（CONTRACT §3）。
pub fn parse_backfill_payload(payload: &str) -> Result<BackfillPayload, String> {
    serde_json::from_str(payload).map_err(|e| format!("任务负载损坏: {}", e))
}

/// P1-5 取消/中断语义（SPEC §5.4）：running 的补漏任务回 pending 并保存 cursor，
/// `attempts` 不变、`priority` 不变；其余 pending 补漏任务不动。
pub fn reschedule_interrupted(
    conn: &Connection,
    id: &str,
    payload: &BackfillPayload,
) -> Result<(), String> {
    retry(|| {
        conn.execute(
            "UPDATE jobs SET status='pending', started_at=NULL, finished_at=NULL,
                    payload_json=?2, error_msg=NULL
             WHERE id=?1 AND status='running'",
            params![id, payload.to_json()],
        )
    })?;
    Ok(())
}

/// 队列写操作的统一重试入口（P0-3）。闭包会被多次调用，只做单条 SQL，
/// 不在这里累加外部状态。
fn retry<T>(f: impl FnMut() -> rusqlite::Result<T>) -> Result<T, String> {
    crate::db::with_retry(f).map_err(|e| e.to_string())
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

/// 按"缺什么补什么"入队（**自动路径专用**）；已存在活跃任务的照片跳过。返回新增条数。
/// 分批 INSERT...SELECT，不把结果集读进内存。
///
/// `status='failed' AND attempts >= MAX_ATTEMPTS` 是**终止条件**，缺了它这套谓词会死循环：
/// 文件永久缺失/图片损坏 → 任务永远失败 → 上一批转 failed 后不再算活跃 → 下一轮又插一条。
/// 真机实测：3 个已删除的 `.crdownload` 刷出 12 万行垃圾任务（见 STATUS.md 2026-12-07）。
/// runner 队列排空时会回调本函数补一批（commands.rs 的低水位补水），补不到才退出线程。
/// 范式对齐 `enqueue_face_batch`（注释里记的是同一个坑）与 `dominant_color::next_item`。
///
/// 用户显式触发的补队走 [`enqueue_missing_reviving`]，别在这里放开闸门。
pub fn enqueue_missing(conn: &Connection, kind: JobKind) -> Result<usize, String> {
    enqueue_impl(conn, kind, false)
}

/// 显式补队（面板/命令由人触发）：允许为已放弃的照片另起一条 pending，原 `failed`
/// 行与 `error_msg` 保持不变（P1-16 TC-A3、P1-15 SPEC §10 的定稿口径）。
///
/// ⚠️ 自动路径（runner 低水位补水、watcher 对账、旧命令的补队循环）必须用
/// [`enqueue_missing`]。这两条路径的区别就是本次死循环的成因：`enqueue_missing`
/// 被 runner 当成"补水"反复调用，却带着"显式补队"的语义。
pub fn enqueue_missing_reviving(conn: &Connection, kind: JobKind) -> Result<usize, String> {
    enqueue_impl(conn, kind, true)
}

fn enqueue_impl(conn: &Connection, kind: JobKind, revive_failed: bool) -> Result<usize, String> {
    let mut total = 0usize;
    loop {
        let n = match kind {
            JobKind::Embed => enqueue_embed_batch(conn, revive_failed)?,
            JobKind::Ocr => enqueue_ocr_batch(conn, revive_failed)?,
            // 人脸的"存在过任务即不再自动入队"是 P0-1 红线，显式补队也不放开。
            JobKind::Face => enqueue_face_batch(conn)?,
            // P1-5（K1b）：补漏任务绝不自动补齐——只允许手动 run_face_backfill 入队，
            // 否则启动/增量对账会静默触发补漏（设计红线）。
            JobKind::FaceBackfill => return Ok(0),
        };
        total += n;
        if n < BATCH_SIZE || total >= MAX_PER_CALL {
            break;
        }
    }
    Ok(total)
}

/// `?4=1` 时为显式补队，闸门短路放行；`?4=0` 时跳过已放弃（failed 且 attempts 达上限）的照片。
/// 用同一条静态 SQL 而不是拼字符串，是为了让两条路径的参数序号保持一致。
fn enqueue_embed_batch(conn: &Connection, revive_failed: bool) -> Result<usize, String> {
    let now = now_iso();
    retry(|| {
        conn.execute(
            "INSERT INTO jobs (id, kind, photo_id, priority, status, attempts, created_at)
             SELECT lower(hex(randomblob(16))), 'embed', p.id, 5, 'pending', 0, ?1
             FROM photos p
             LEFT JOIN embeddings e ON e.photo_id = p.id AND e.model_version = ?2
             WHERE e.photo_id IS NULL
               AND (NOT EXISTS (SELECT 1 FROM files f WHERE f.photo_id = p.id)
                    OR EXISTS (SELECT 1 FROM files f WHERE f.photo_id = p.id AND f.is_missing = 0))
               AND NOT EXISTS (SELECT 1 FROM jobs j
                               WHERE j.kind='embed' AND j.photo_id=p.id
                                 AND j.status IN ('pending','running'))
               AND (?4 = 1 OR NOT EXISTS (SELECT 1 FROM jobs j2
                                          WHERE j2.kind='embed' AND j2.photo_id=p.id
                                            AND j2.status='failed' AND j2.attempts >= ?5))
             LIMIT ?3",
            params![now, CLIP_MODEL_VERSION, BATCH_SIZE as i64, revive_failed as i64, MAX_ATTEMPTS],
        )
    })
}

fn enqueue_ocr_batch(conn: &Connection, revive_failed: bool) -> Result<usize, String> {
    let now = now_iso();
    retry(|| {
        conn.execute(
            "INSERT INTO jobs (id, kind, photo_id, priority, status, attempts, created_at)
             SELECT lower(hex(randomblob(16))), 'ocr', p.id, 5, 'pending', 0, ?1
             FROM photos p
             LEFT JOIN ocr_docs d ON d.photo_id = p.id AND d.engine_version = ?2
             WHERE d.photo_id IS NULL
               AND (NOT EXISTS (SELECT 1 FROM files f WHERE f.photo_id = p.id)
                    OR EXISTS (SELECT 1 FROM files f WHERE f.photo_id = p.id AND f.is_missing = 0))
               AND NOT EXISTS (SELECT 1 FROM jobs j
                               WHERE j.kind='ocr' AND j.photo_id=p.id
                                 AND j.status IN ('pending','running'))
               AND (?4 = 1 OR NOT EXISTS (SELECT 1 FROM jobs j2
                                          WHERE j2.kind='ocr' AND j2.photo_id=p.id
                                            AND j2.status='failed' AND j2.attempts >= ?5))
             LIMIT ?3",
            params![now, OCR_ENGINE_VERSION, BATCH_SIZE as i64, revive_failed as i64, MAX_ATTEMPTS],
        )
    })
}

fn enqueue_face_batch(conn: &Connection) -> Result<usize, String> {
    let now = now_iso();
    // 人脸的"已完成"判定不能用 faces 表是否有行：0 张脸的照片永远没有行，
    // 会被无限重复入队。改用 jobs 自身：只要存在过 face 任务就不再自动入队。
    // 代价：想重跑人脸必须走 P0-5 的显式重建入口（与人脸重建需谨慎的红线一致）。
    retry(|| {
        conn.execute(
            "INSERT INTO jobs (id, kind, photo_id, priority, status, attempts, created_at)
             SELECT lower(hex(randomblob(16))), 'face', p.id, 5, 'pending', 0, ?1
             FROM photos p
             WHERE (NOT EXISTS (SELECT 1 FROM files f WHERE f.photo_id = p.id)
                    OR EXISTS (SELECT 1 FROM files f WHERE f.photo_id = p.id AND f.is_missing = 0))
               AND NOT EXISTS (SELECT 1 FROM jobs j
                               WHERE j.kind='face' AND j.photo_id=p.id)
             LIMIT ?2",
            params![now, BATCH_SIZE as i64],
        )
    })
}

/// P1-5：手动补漏入队（K1）。
///
/// 条件（SPEC §3.1）：存在当前人脸引擎版本的候选脸、尚未有任何归属、
/// 不属于 P1-6 去重隐藏照片。`NOT EXISTS active 补漏任务` + `(kind, photo_id)`
/// 唯一键共同防重复——同一张照片连入两次只有 1 条活跃任务（K1b）。
/// 返回本次新入队照片数（= 命中数，SPEC §5.4 手动触发返回值）。
pub fn enqueue_backfill(conn: &Connection, limit: i64) -> Result<usize, String> {
    let now = now_iso();
    let n = retry(|| {
        conn.execute(
            "INSERT INTO jobs (id, kind, photo_id, priority, status, attempts, created_at, payload_json)
             SELECT lower(hex(randomblob(16))), 'face_backfill', p.id, 1, 'pending', 0, ?1, ?2
             FROM photos p
             WHERE p.dedupe_removed = 0
               AND EXISTS (SELECT 1 FROM faces f
                           WHERE f.photo_id = p.id AND f.model_version = ?3
                             AND f.quality_rejected = 0
                             AND COALESCE(f.is_excluded, 0) = 0
                             AND NOT EXISTS (SELECT 1 FROM face_person fp WHERE fp.face_id = f.id))
               AND NOT EXISTS (SELECT 1 FROM jobs j
                               WHERE j.kind='face_backfill' AND j.photo_id=p.id
                                 AND j.status IN ('pending','running'))
             LIMIT ?4",
            params![now, BackfillPayload::new_default().to_json(), FACE_ENGINE_VERSION, limit],
        )
    })
    .map_err(|e| format!("补漏入队失败: {}", e))?;
    Ok(n)
}

/// P1-5（CONTRACT §2 BackfillStatus.candidateFaces）：候选**脸**总数。
/// 谓词与 `enqueue_backfill` 完全一致（当前引擎版本、非低质、未排除、无归属、
/// 非去重隐藏照片），只 COUNT 不写库——供 run 返回值与状态查询。
pub fn count_backfill_candidates(conn: &Connection) -> Result<i64, String> {
    conn.query_row(
        "SELECT COUNT(*) FROM faces f
         JOIN photos p ON p.id = f.photo_id
         WHERE p.dedupe_removed = 0
           AND f.model_version = ?1
           AND f.quality_rejected = 0
           AND COALESCE(f.is_excluded, 0) = 0
           AND NOT EXISTS (SELECT 1 FROM face_person fp WHERE fp.face_id = f.id)",
        params![FACE_ENGINE_VERSION],
        |r| r.get::<_, i64>(0),
    )
    .map_err(|e| format!("统计候选脸失败: {}", e))
}

// ---------------------------------------------------------------------------
// 取任务 / 结算
// ---------------------------------------------------------------------------

/// 原子取一条 pending（按 priority DESC, created_at ASC），置为 running。
/// `UPDATE ... RETURNING` 保证同一条不会被两个 runner 同时拿到。
pub fn claim_next(conn: &Connection, kind: JobKind) -> Result<Option<JobRow>, String> {
    let now = now_iso();
    crate::db::with_retry(|| {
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
    })
    .optional()
    .map_err(|e| e.to_string())
}

/// 结算一条任务：ok → done；err → attempts+1，未达上限回 pending 且 priority-1，
/// 否则 failed。`error_msg` 截断 500 字符。
pub fn settle(conn: &Connection, id: &str, result: Result<(), String>) -> Result<(), String> {
    let now = now_iso();
    match result {
        Ok(()) => {
            retry(|| {
                conn.execute(
                    "UPDATE jobs SET status='done', finished_at=?2, error_msg=NULL
                     WHERE id=?1 AND status='running'",
                    params![id, now],
                )
            })?;
        }
        Err(err) => {
            let msg = truncate_error(&err, 500);
            retry(|| {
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
            })?;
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

/// 失败清单（P0-2）。`kind=None` 返回全部三种类型；按 `finished_at DESC` 排序；
/// 分页 `limit`/`offset`。`error_kind`/`error_hint` 在锁外逐行现算（调用方负责）——
/// 本函数只负责 SQL，分类放这里会和持锁时间纠缠。
pub fn list_failures(
    conn: &Connection,
    kind: Option<JobKind>,
    limit: i64,
    offset: i64,
) -> Result<Vec<FailureRow>, String> {
    let kind_str = kind.map(|k| k.as_str().to_string());
    let mut stmt = conn
        .prepare(
            "SELECT j.id, j.kind, j.photo_id, j.error_msg, j.attempts, j.finished_at,
                    COALESCE(p.display_name, '') AS file_name,
                    COALESCE(f.path, '')         AS file_path
             FROM jobs j
             LEFT JOIN photos p ON p.id = j.photo_id
             LEFT JOIN files  f ON f.photo_id = j.photo_id AND f.role = 'primary'
             WHERE j.status = 'failed'
               AND (?1 IS NULL OR j.kind = ?1)
             ORDER BY j.finished_at DESC
             LIMIT ?2 OFFSET ?3",
        )
        .map_err(|e| format!("读取失败清单失败: {}", e))?;
    let rows = stmt
        .query_map(params![kind_str, limit, offset], |r| {
            let raw: Option<String> = r.get(3)?;
            let raw = raw.unwrap_or_default();
            let ek = crate::job_errors::classify(&raw);
            Ok(FailureRow {
                job_id: r.get(0)?,
                kind: r.get(1)?,
                photo_id: r.get(2)?,
                file_name: r.get(6)?,
                file_path: r.get(7)?,
                error_kind: ek.as_str().to_string(),
                error_hint: ek.hint_zh().to_string(),
                error_msg: raw,
                attempts: r.get(4)?,
                finished_at: r.get(5)?,
            })
        })
        .map_err(|e| format!("读取失败清单失败: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取失败清单失败: {}", e))
}

/// 按 kind 计数失败项（状态栏徽标）。单条 GROUP BY，亚毫秒。
pub fn counts_by_kind(conn: &Connection) -> Result<FailureCounts, String> {
    let mut stmt = conn
        .prepare("SELECT kind, COUNT(*) AS n FROM jobs WHERE status='failed' GROUP BY kind")
        .map_err(|e| e.to_string())?;
    let mut counts = FailureCounts {
        embed: 0,
        ocr: 0,
        face: 0,
        face_backfill: 0,
        total: 0,
    };
    let it = stmt
        .query_map([], |r| {
            let kind: String = r.get(0)?;
            let n: i64 = r.get(1)?;
            Ok((kind, n))
        })
        .map_err(|e| e.to_string())?;
    for (kind, n) in it.filter_map(|r| r.ok()) {
        match kind.as_str() {
            "embed" => counts.embed = n,
            "ocr" => counts.ocr = n,
            "face" => counts.face = n,
            "face_backfill" => counts.face_backfill = n,
            _ => {}
        }
        counts.total += n;
    }
    Ok(counts)
}

/// 取消该 kind 的所有 pending；正在 running 的那条由 runner 检查取消标志后停止。
pub fn cancel_pending(conn: &Connection, kind: JobKind) -> Result<usize, String> {
    let now = now_iso();
    retry(|| {
        conn.execute(
            "UPDATE jobs SET status='cancelled', finished_at=?2
             WHERE kind=?1 AND status='pending'",
            params![kind.as_str(), now],
        )
    })
}

/// 文件重新出现时解除入队闸门（由 scanner::index_one 调用）。
/// 只把 `attempts` 清零、保留 failed 行与 `error_msg` 作为历史——
/// 活跃唯一索引允许 failed 与 pending 并存，下一轮 `enqueue_missing` 会另插一条新任务。
/// 不做这件事的话，损坏一次就永久不再索引，违反红线 2（索引必须能从原图重建）。
pub fn reset_abandoned_jobs(conn: &Connection, photo_id: &str) -> Result<usize, String> {
    retry(|| {
        conn.execute(
            "UPDATE jobs SET attempts = 0
             WHERE photo_id = ?1 AND status='failed' AND attempts >= ?2",
            params![photo_id, MAX_ATTEMPTS],
        )
    })
}

/// 批量重试失败项：重置 attempts / priority，回到 pending。
/// `kind=None` = 全部类型（P0-2 契约 `retry_failed_jobs(kind?)`）。
pub fn retry_failed(conn: &Connection, kind: Option<JobKind>) -> Result<usize, String> {
    let kind_str = kind.map(|k| k.as_str().to_string());
    retry(|| {
        conn.execute(
            "UPDATE jobs SET status='pending', attempts=0, priority=5,
                             error_msg=NULL, started_at=NULL, finished_at=NULL
             WHERE status='failed' AND (?1 IS NULL OR kind=?1)",
            params![kind_str],
        )
    })
}

/// 忽略失败项：failed → cancelled（不再提示，不影响原图与已建索引）。
/// `kind=None` = 全部类型。可逆：重新 enqueue 会重新入队（face 除外，见 P0-1）。
pub fn dismiss_failed(conn: &Connection, kind: Option<JobKind>) -> Result<usize, String> {
    let kind_str = kind.map(|k| k.as_str().to_string());
    retry(|| {
        conn.execute(
            "UPDATE jobs SET status='cancelled', finished_at=?2
             WHERE status='failed' AND (?1 IS NULL OR kind=?1)",
            params![kind_str, now_iso()],
        )
    })
}

/// 单条重试。区分"任务不存在"与"不在失败状态"，供 P0-2 的失败面板决定提示方式。
/// 成功时返回该任务的 kind——命令层用它决定自动拉起哪个 runner（DESIGN §3.3）。
pub fn retry_job(conn: &Connection, id: &str) -> Result<JobKind, String> {
    let n = match retry(|| {
        conn.execute(
            "UPDATE jobs SET status='pending', attempts=0, priority=5,
                             error_msg=NULL, started_at=NULL, finished_at=NULL
             WHERE id=?1 AND status='failed'",
            params![id],
        )
    }) {
        Ok(n) => n,
        // idx_jobs_active(kind, photo_id) 部分唯一索引：同照片已有排队/运行中的任务时，
        // 这条失败行是冗余的——直接删掉（界面效果一致=移行），让排队行去干活。
        // 不删的话用户会看到内部约束错误 UNIQUE constraint failed 泄漏到面板
        // （真机 TC-B3，2026-12-09）。
        Err(e) if e.contains("UNIQUE constraint failed") => {
            let kind_str: String = conn
                .query_row("SELECT kind FROM jobs WHERE id=?1", params![id], |r| r.get(0))
                .map_err(|e2| e2.to_string())?;
            let deleted = retry(|| {
                conn.execute("DELETE FROM jobs WHERE id=?1 AND status='failed'", params![id])
            })?;
            if deleted == 0 {
                return Err("该任务不在失败状态".to_string());
            }
            return JobKind::parse(&kind_str);
        }
        Err(e) => return Err(e),
    };
    if n > 0 {
        let kind_str: String = conn
            .query_row("SELECT kind FROM jobs WHERE id=?1", params![id], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        return JobKind::parse(&kind_str);
    }
    let exists: Option<i64> = retry(|| {
        conn.query_row("SELECT 1 FROM jobs WHERE id=?1", params![id], |r| r.get::<_, i64>(0))
            .optional()
    })?;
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
    let a = retry(|| {
        conn.execute(
            "UPDATE jobs SET status='pending', started_at=NULL
             WHERE status='running' AND attempts < ?1",
            params![MAX_ATTEMPTS],
        )
    })?;
    let b = retry(|| {
        conn.execute(
            "UPDATE jobs SET status='failed', finished_at=?2
             WHERE status='running' AND attempts >= ?1",
            params![MAX_ATTEMPTS, now],
        )
    })?;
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

    /// 回归：真机曾因此死循环刷出 11.8 万行垃圾任务（3 个已删除的 .crdownload）。
    /// 任务重试到上限转 failed 后，照片仍然"缺向量"，若入队谓词只看活跃任务就会无限重插，
    /// runner 的低水位补水也就永远补得到 → 线程不退出。
    #[test]
    fn enqueue_does_not_resurrect_giveup_photo() {
        for kind in ["embed", "ocr"] {
            let conn = setup_db();
            add_photos(&conn, 1);
            assert_eq!(enqueue_missing(&conn, JobKind::parse(kind).unwrap()).unwrap(), 1);
            conn.execute(
                "UPDATE jobs SET status='failed', attempts=?1",
                params![MAX_ATTEMPTS],
            )
            .unwrap();
            for _ in 0..3 {
                assert_eq!(
                    enqueue_missing(&conn, JobKind::parse(kind).unwrap()).unwrap(),
                    0,
                    "{kind} 已达重试上限的照片不得再自动入队"
                );
            }
        }
    }

    /// 回归（2026-12-10）：文件已删除（is_missing=1）的照片不得入队。
    /// 真机曾因此刷出 51 条失败 job（测试图被清理删掉、照片行还在）→
    /// 界面「失败 N」徽标 + 「索引状态 · N 项异常」两处红色提示。
    /// 口径与 dedupe 可见性一致：有 files 行但无任何 is_missing=0 副本 → 跳过；
    /// 多副本照片只要还有一份存在 → 仍入队（不能因一份缺失就漏索引）。
    #[test]
    fn enqueue_skips_photos_with_all_files_missing() {
        for kind in ["embed", "ocr", "face"] {
            let conn = setup_db();
            add_photos(&conn, 3);
            // p0: 单副本已删（跳过）  p1: 双副本一存一删（保留）  p2: 无 files 行（历史桩，保留）
            for (id, path, missing) in [("f0", "p0.jpg", 1), ("f1", "p1.jpg", 1), ("f2", "p1b.jpg", 0)] {
                conn.execute(
                    "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type, is_missing)
                     VALUES (?1, ?2, ?3, 1, 't', 'jpg', ?4)",
                    params![id, match id { "f0" => "p0", _ => "p1" }, path, missing],
                )
                .unwrap();
            }
            let got = enqueue_missing(&conn, JobKind::parse(kind).unwrap()).unwrap();
            let queued: Vec<String> = conn
                .prepare("SELECT photo_id FROM jobs ORDER BY photo_id")
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            assert_eq!(got, 2, "{kind}: 只给有存活副本/无 files 行的照片入队");
            assert!(!queued.iter().any(|p| p == "p0"), "{kind}: 全部副本已删的照片不得入队");
            assert!(queued.iter().any(|p| p == "p1"), "{kind}: 双副本仍有一份存在必须入队");
            assert!(queued.iter().any(|p| p == "p2"), "{kind}: 无 files 行的历史照片保持兼容");
        }
    }

    /// 显式补队（P1-16 TC-A3 口径）：同一个照片，自动路径给 0、显式路径给 1，
    /// 且原 failed 行保持不变（只新增一条 pending），再点一次显式补队 inserted=0。
    #[test]
    fn explicit_enqueue_revives_but_keeps_history() {
        let conn = setup_db();
        add_photos(&conn, 1);
        enqueue_missing(&conn, JobKind::Embed).unwrap();
        conn.execute(
            "UPDATE jobs SET status='failed', attempts=?1, error_msg='boom'",
            params![MAX_ATTEMPTS],
        )
        .unwrap();
        assert_eq!(enqueue_missing(&conn, JobKind::Embed).unwrap(), 0);

        assert_eq!(enqueue_missing_reviving(&conn, JobKind::Embed).unwrap(), 1);
        let rows: Vec<(String, i64)> = conn
            .prepare("SELECT status, attempts FROM jobs WHERE kind='embed' ORDER BY rowid")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(rows, vec![("failed".into(), MAX_ATTEMPTS), ("pending".into(), 0)]);
        // 已存在活跃任务 → 幂等，不会重复插
        assert_eq!(enqueue_missing_reviving(&conn, JobKind::Embed).unwrap(), 0);
    }

    #[test]
    fn enqueue_skips_photo_still_retryable() {
        // 未达上限的 failed（历史脏数据 / 旧版本遗留）仍应被补上，闸门不能一刀切
        let conn = setup_db();
        add_photos(&conn, 1);
        enqueue_missing(&conn, JobKind::Embed).unwrap();
        conn.execute("UPDATE jobs SET status='failed', attempts=1", [])
            .unwrap();
        assert_eq!(enqueue_missing(&conn, JobKind::Embed).unwrap(), 1);
    }

    /// SPEC §10「忽略可逆」不能被终止性修复顺手改掉，但忽略也不该把死循环放回来：
    /// 复活只换来再跑 3 次，然后又停回 failed 被闸门兜住。
    #[test]
    fn dismiss_is_reversible_but_still_terminates() {
        let conn = setup_db();
        add_photos(&conn, 1);
        enqueue_missing(&conn, JobKind::Embed).unwrap();
        conn.execute(
            "UPDATE jobs SET status='failed', attempts=?1",
            params![MAX_ATTEMPTS],
        )
        .unwrap();
        assert_eq!(dismiss_failed(&conn, Some(JobKind::Embed)).unwrap(), 1);
        assert_eq!(
            enqueue_missing(&conn, JobKind::Embed).unwrap(),
            1,
            "SPEC §10：忽略是可逆的，下一轮对账要能把它补回来"
        );

        let id: String = conn
            .query_row("SELECT id FROM jobs WHERE status='pending'", [], |r| r.get(0))
            .unwrap();
        for _ in 0..MAX_ATTEMPTS {
            conn.execute("UPDATE jobs SET status='running' WHERE id=?1", params![&id])
                .unwrap();
            settle(&conn, &id, Err("打开失败".to_string())).unwrap();
        }
        for _ in 0..3 {
            assert_eq!(
                enqueue_missing(&conn, JobKind::Embed).unwrap(),
                0,
                "复活一轮之后必须重新收敛，不能回到无限增长"
            );
        }
        assert_eq!(
            conn.query_row(
                "SELECT COUNT(*) FROM jobs WHERE kind='embed'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            2,
            "一次忽略只多出一条任务行"
        );
    }

    /// 「取消队列」（attempts=0 的 pending→cancelled）只是暂停，后续仍要能自动补。
    #[test]
    fn cancel_pending_still_allows_requeue() {
        let conn = setup_db();
        add_photos(&conn, 1);
        enqueue_missing(&conn, JobKind::Embed).unwrap();
        assert_eq!(cancel_pending(&conn, JobKind::Embed).unwrap(), 1);
        assert_eq!(enqueue_missing(&conn, JobKind::Embed).unwrap(), 1);
    }

    /// 文件重新出现 → 闸门解除，照片回到可索引状态。
    #[test]
    fn reset_abandoned_jobs_reenables_enqueue() {
        let conn = setup_db();
        add_photos(&conn, 1);
        enqueue_missing(&conn, JobKind::Embed).unwrap();
        conn.execute(
            "UPDATE jobs SET status='failed', attempts=?1, error_msg='boom'",
            params![MAX_ATTEMPTS],
        )
        .unwrap();
        assert_eq!(enqueue_missing(&conn, JobKind::Embed).unwrap(), 0);

        assert_eq!(reset_abandoned_jobs(&conn, "p0").unwrap(), 1);
        assert_eq!(
            conn.query_row("SELECT status, error_msg FROM jobs WHERE photo_id='p0'", [], |r| {
                Ok((r.get::<_, String>(0).unwrap(), r.get::<_, String>(1).unwrap()))
            })
            .unwrap(),
            ("failed".to_string(), "boom".to_string()),
            "只清 attempts，failed 行与错误原文要留作历史"
        );
        assert_eq!(enqueue_missing(&conn, JobKind::Embed).unwrap(), 1);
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
        assert_eq!(retry_failed(&conn, Some(JobKind::Embed)).unwrap(), 1);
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
        let kind = retry_job(&conn, "j1").unwrap();
        assert_eq!(kind, JobKind::Embed, "重试成功必须返回 kind 供命令层拉起 runner");
    }

    /// 重试撞上 idx_jobs_active（同照片已有排队行）→ 删冗余失败行并返回 Ok，
    /// 不把 UNIQUE 约束错误泄漏到失败面板（真机 TC-B3，2026-12-09）。
    #[test]
    fn retry_job_drops_redundant_row_when_active_exists() {
        let conn = setup_db();
        add_photos(&conn, 1);
        add_job(&conn, "j-failed", "embed", "p0", "failed", 3, 2);
        add_job(&conn, "j-active", "embed", "p0", "pending", 0, 5);

        let kind = retry_job(&conn, "j-failed").unwrap();
        assert_eq!(kind, JobKind::Embed, "应返回 kind 供命令层拉起 runner");

        let failed_left: i64 = conn
            .query_row("SELECT COUNT(*) FROM jobs WHERE id='j-failed'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(failed_left, 0, "冗余失败行应被删除（界面移行）");
        let (status,): (String,) = conn
            .query_row("SELECT status FROM jobs WHERE id='j-active'", [], |r| Ok((r.get(0)?,)))
            .unwrap();
        assert_eq!(status, "pending", "排队行必须原样保留继续干活");
    }

    #[test]
    fn list_failures_orders_and_classifies() {
        let conn = setup_db();
        add_photos(&conn, 2);
        conn.execute(
            "UPDATE photos SET display_name='猫.png' WHERE id='p0'", [],
        ).unwrap();
        conn.execute(
            "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type, role)
             VALUES ('f0','p0','D:\\cat.png',1,'t','image','primary')", [],
        ).unwrap();
        add_job(&conn, "j-old", "embed", "p0", "failed", 3, 5);
        add_job(&conn, "j-new", "ocr", "p1", "failed", 3, 5);
        conn.execute("UPDATE jobs SET error_msg='Format error decoding Jpeg: Illegal start bytes', finished_at='2026-12-01T10:00:00Z' WHERE id='j-old'", []).unwrap();
        conn.execute("UPDATE jobs SET error_msg='No such file or directory (os error 2)', finished_at='2026-12-02T10:00:00Z' WHERE id='j-new'", []).unwrap();

        let all = list_failures(&conn, None, 50, 0).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].job_id, "j-new", "必须按 finished_at DESC 排序");
        assert_eq!(all[0].error_kind, "missing");
        assert!(all[0].error_hint.contains("重新扫描"), "hint 必须是中文");
        assert!(all[0].error_msg.contains("No such file"), "errorMsg 保留原文");
        assert_eq!(all[1].error_kind, "decode");
        assert_eq!(all[1].file_name, "猫.png");
        assert_eq!(all[1].file_path, "D:\\cat.png");

        let only_ocr = list_failures(&conn, Some(JobKind::Ocr), 50, 0).unwrap();
        assert_eq!(only_ocr.len(), 1, "kind 过滤");
        assert_eq!(only_ocr[0].kind, "ocr");

        let page = list_failures(&conn, None, 1, 0).unwrap();
        assert_eq!(page.len(), 1, "分页 limit 生效");
    }

    #[test]
    fn list_failures_survives_deleted_photo_and_null_error() {
        let conn = setup_db();
        // jobs.photo_id 是 FK(ON DELETE CASCADE)：照片被删时任务行也会被 CASCADE 删掉，
        // 所以"无照片"的常态是 photo_id 为 NULL（如旧数据/异常行）。LEFT JOIN + COALESCE
        // 对 NULL photo_id 与"照片丢失的脏数据"行为完全一致，用 NULL 路径覆盖。
        add_photos(&conn, 1);
        add_job(&conn, "j1", "face", "p0", "failed", 3, 5);
        conn.execute("UPDATE jobs SET photo_id=NULL, error_msg=NULL, finished_at='t' WHERE id='j1'", []).unwrap();
        let rows = list_failures(&conn, None, 50, 0).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].file_name, "", "照片已删时 file_name 兜空串");
        assert_eq!(rows[0].file_path, "");
        assert_eq!(rows[0].error_kind, "unknown", "NULL error_msg → unknown");
    }

    #[test]
    fn dismiss_moves_to_cancelled_and_counts_drop() {
        let conn = setup_db();
        add_photos(&conn, 4);
        add_job(&conn, "j1", "embed", "p0", "failed", 3, 5);
        add_job(&conn, "j2", "ocr", "p1", "failed", 3, 5);
        add_job(&conn, "j3", "face", "p2", "failed", 3, 5);
        // P1-5（P0-2 CONTRACT v2）：第 4 类 face_backfill 独立计数
        add_job(&conn, "j4", "face_backfill", "p3", "failed", 3, 5);
        conn.execute("UPDATE jobs SET finished_at='t'", []).unwrap();

        let before = counts_by_kind(&conn).unwrap();
        assert_eq!(
            (before.embed, before.ocr, before.face, before.face_backfill, before.total),
            (1, 1, 1, 1, 4)
        );
        assert_eq!(
            before.total,
            before.embed + before.ocr + before.face + before.face_backfill,
            "契约自检：total = 四类之和（P0-2 CONTRACT v2）"
        );

        // 只忽略 embed
        assert_eq!(dismiss_failed(&conn, Some(JobKind::Embed)).unwrap(), 1);
        let mid = counts_by_kind(&conn).unwrap();
        assert_eq!((mid.embed, mid.total), (0, 3));
        assert_eq!(mid.face_backfill, 1, "其他 kind 计数不受影响");
        let status: String = conn.query_row("SELECT status FROM jobs WHERE id='j1'", [], |r| r.get(0)).unwrap();
        assert_eq!(status, "cancelled", "忽略 = failed → cancelled，不删行");

        // 忽略全部（含 face_backfill）
        assert_eq!(dismiss_failed(&conn, None).unwrap(), 3);
        let after = counts_by_kind(&conn).unwrap();
        assert_eq!(after.total, 0, "全部忽略后计数归零");
        // 忽略幂等：再忽略一次影响 0 行
        assert_eq!(dismiss_failed(&conn, None).unwrap(), 0);
    }

    #[test]
    fn retry_failed_all_kinds_when_none() {
        let conn = setup_db();
        add_photos(&conn, 2);
        add_job(&conn, "j1", "embed", "p0", "failed", 3, 5);
        add_job(&conn, "j2", "face", "p1", "failed", 3, 5);
        assert_eq!(retry_failed(&conn, None).unwrap(), 2, "kind=None 必须重试全部类型");
        let s1 = stats(&conn, JobKind::Embed).unwrap();
        let s2 = stats(&conn, JobKind::Face).unwrap();
        assert_eq!((s1.pending, s2.pending), (1, 1));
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

    // —— P1-5 人脸聚类夜间补漏（K1 / T1.2 / T1.3）——

    /// 全量迁移内存库：补漏 SQL 依赖 0003 的 `quality_rejected` 与 0008 的 `dedupe_removed`。
    fn setup_full_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::run_migrations(&conn).unwrap();
        conn
    }

    fn add_candidate_face(conn: &Connection, face_id: &str, photo_id: &str, rejected: bool) {
        conn.execute(
            "INSERT INTO faces (id, photo_id, bbox_x, bbox_y, bbox_w, bbox_h,
                 quality_rejected, model_version, vector, created_at)
             VALUES (?1, ?2, 0, 0, 1, 1, ?3, ?4, ?5, 't')",
            params![
                face_id,
                photo_id,
                if rejected { 1 } else { 0 },
                FACE_ENGINE_VERSION,
                crate::vector_store::vector_to_blob(&vec![0.5f32; 128])
            ],
        )
        .unwrap();
    }

    /// TC-K1a：候选 / 已分配 / 低质三张照片，只有候选照片入队。
    #[test]
    fn backfill_enqueues_only_eligible_photos() {
        let conn = setup_full_db();
        add_photos(&conn, 5);
        // p0：候选脸（4 张候选脸 → 仍只 1 条任务，K1b）
        add_candidate_face(&conn, "f0a", "p0", false);
        add_candidate_face(&conn, "f0b", "p0", false);
        add_candidate_face(&conn, "f0c", "p0", false);
        add_candidate_face(&conn, "f0d", "p0", false);
        // p1：已有 user 归属 → 不入
        add_candidate_face(&conn, "f1", "p1", false);
        conn.execute(
            "INSERT INTO persons (id, created_at, updated_at) VALUES ('pe1','t','t')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO face_person (face_id, person_id, source, assigned_at)
             VALUES ('f1','pe1','user','t')",
            [],
        )
        .unwrap();
        // p2：只有低质脸 → 不入
        add_candidate_face(&conn, "f2", "p2", true);
        // p3：P1-6 去重隐藏 → 不入
        add_candidate_face(&conn, "f3", "p3", false);
        conn.execute("UPDATE photos SET dedupe_removed = 1 WHERE id = 'p3'", []).unwrap();
        // p4：无脸 → 不入

        assert_eq!(enqueue_backfill(&conn, 100).unwrap(), 1, "仅候选照片入队");

        let (kind, priority, status): (String, i64, String) = conn
            .query_row(
                "SELECT kind, priority, status FROM jobs WHERE photo_id='p0'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(kind, "face_backfill");
        assert_eq!(priority, 1, "补漏任务 priority=1");
        assert_eq!(status, "pending");

        let payload: String = conn
            .query_row(
                "SELECT payload_json FROM jobs WHERE photo_id='p0'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let p = parse_backfill_payload(&payload).unwrap();
        assert_eq!(p.cursor, 0, "新任务从 cursor 0 开始");
        assert_eq!(p.face_engine_version, FACE_ENGINE_VERSION);

        // K1b：连入两次只有 1 条活跃任务
        assert_eq!(enqueue_backfill(&conn, 100).unwrap(), 0, "第二次入队 0 条");
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM jobs WHERE kind='face_backfill' AND status IN ('pending','running')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "活跃补漏任务只有 1 条");

        // 设计红线：enqueue_missing 绝不自动补漏（启动/增量对账静默触发）
        assert_eq!(
            enqueue_missing(&conn, JobKind::FaceBackfill).unwrap(),
            0,
            "enqueue_missing(face_backfill) 必须恒为 0"
        );
    }

    /// TC-K1c：普通任务 priority 5 > 补漏 1，claim 排序普通任务先执行。
    #[test]
    fn backfill_priority_lower_than_normal_tasks() {
        let conn = setup_full_db();
        add_photos(&conn, 2);
        add_job(&conn, "j-bf", "face_backfill", "p1", "pending", 0, JobKind::FaceBackfill.priority());
        add_job(&conn, "j-face", "face", "p0", "pending", 0, JobKind::Face.priority());

        assert!(JobKind::Face.priority() > JobKind::FaceBackfill.priority());

        // 统一 claim 排序规则（priority DESC, created_at ASC）：普通任务先被 claim
        let first: String = conn
            .query_row(
                "SELECT id FROM jobs WHERE status='pending'
                 ORDER BY priority DESC, created_at ASC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(first, "j-face", "普通任务先执行");
        // 各自 kind 的 claim 语义不变
        assert_eq!(
            claim_next(&conn, JobKind::Face).unwrap().unwrap().id,
            "j-face"
        );
        assert_eq!(
            claim_next(&conn, JobKind::FaceBackfill).unwrap().unwrap().id,
            "j-bf"
        );
    }

    /// T1.3：取消/中断 → 回 pending 保存 cursor，attempts 与 priority 不动；损坏负载可诊断。
    #[test]
    fn backfill_cancel_resumes_from_cursor() {
        let conn = setup_full_db();
        add_photos(&conn, 2);
        add_job(&conn, "j1", "face_backfill", "p0", "running", 1, 1);
        add_job(&conn, "j2", "face_backfill", "p1", "done", 0, 1);

        let payload = BackfillPayload {
            cursor: 40,
            ..BackfillPayload::new_default()
        };
        reschedule_interrupted(&conn, "j1", &payload).unwrap();

        let (status, attempts, priority, pjson): (String, i64, i64, String) = conn
            .query_row(
                "SELECT status, attempts, priority, payload_json FROM jobs WHERE id='j1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(status, "pending", "中断任务回 pending");
        assert_eq!(attempts, 1, "取消不得消耗 attempts");
        assert_eq!(priority, 1, "priority 不变");
        assert_eq!(parse_backfill_payload(&pjson).unwrap().cursor, 40, "cursor 已保存");

        // 只作用于 running：done 行不动
        let j2: String = conn
            .query_row("SELECT status FROM jobs WHERE id='j2'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(j2, "done");

        // 损坏负载 → 契约错误文案（CONTRACT §3）
        let err = parse_backfill_payload("not-json").unwrap_err();
        assert!(err.starts_with("任务负载损坏"), "实际: {}", err);
    }
}
