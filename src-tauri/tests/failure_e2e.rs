//! P1-15：P0-2 真机用例 B1/B3/B5 的判定自动化（TESTPLAN §2.3）。
//!
//! 不启动真实进程、不碰 %APPDATA%：用内存库 + 临时坏图文件驱动真实的
//! 解码错误、失败分类、重试与忽略链路。B6 的面板遮挡/耗时仍留真机。

use std::path::PathBuf;

use lumina_lib::{db, jobs, job_errors, model_registry, thumbnail, vector_store};
use rusqlite::params;

struct BadImage(PathBuf);
impl BadImage {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "lumina-failure-e2e-bad-{}.png",
            ulid::Ulid::new()
        ));
        // PNG 魔数 + 非法载荷：按魔数选对解码器后 decode 必失败（TESTPLAN §3.1）。
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        bytes.extend_from_slice(b"this is not a valid png payload");
        std::fs::write(&p, bytes).unwrap();
        Self(p)
    }
    fn decode_error(&self) -> String {
        thumbnail::load_image_guess(&self.0)
            .err()
            .expect("魔数正确但载荷非法的 PNG 必须解码失败")
    }
    fn name(&self) -> String {
        self.0.file_name().unwrap().to_string_lossy().into_owned()
    }
}
impl Drop for BadImage {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn fresh_conn() -> rusqlite::Connection {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    db::run_migrations(&conn).unwrap();
    conn
}

fn seed_photo(conn: &rusqlite::Connection, id: &str, name: &str) {
    conn.execute(
        "INSERT INTO photos (id, content_hash, display_name, created_at, updated_at)
         VALUES (?1, ?2, ?3, 't', 't')",
        params![id, format!("hash-{id}"), name],
    )
    .unwrap();
}

fn seed_job(conn: &rusqlite::Connection, id: &str, kind: &str, photo: &str, error: Option<&str>) {
    conn.execute(
        "INSERT INTO jobs (id, kind, photo_id, priority, status, attempts, created_at, error_msg)
         VALUES (?1, ?2, ?3, 5, 'running', 0, 't', ?4)",
        params![id, kind, photo, error],
    )
    .unwrap();
}

fn count(conn: &rusqlite::Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// settle(Err) 每次都把任务退回 pending；下一次 settle 要求 running，
/// 所以模拟「重试三次耗尽」必须先重新认领（等价 runner 的下一轮 claim）。
fn fail_three_times(conn: &rusqlite::Connection, id: &str, msg: &str) {
    for _ in 0..3 {
        conn.execute("UPDATE jobs SET status='running' WHERE id=?1", params![id])
            .unwrap();
        jobs::settle(conn, id, Err(msg.to_string())).unwrap();
    }
}

/// TC-B1：真实解码错误串走 settle → failed → list_failures，断言分类/hint/文件名。
#[test]
fn b1_decode_error_reaches_failure_list() {
    let bad = BadImage::new();
    let msg = bad.decode_error();
    let conn = fresh_conn();
    seed_photo(&conn, "p1", &bad.name());
    seed_job(&conn, "j1", "embed", "p1", None);

    fail_three_times(&conn, "j1", &msg);
    assert_eq!(count(&conn, "SELECT attempts FROM jobs WHERE id='j1'"), 3);
    assert_eq!(
        conn.query_row("SELECT status FROM jobs WHERE id='j1'", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "failed"
    );

    let rows = jobs::list_failures(&conn, None, 50, 0).unwrap();
    assert_eq!(rows.len(), 1, "失败清单应恰好 1 行");
    let row = &rows[0];
    assert_eq!(row.error_kind, "decode", "实际错误串: {msg}");
    assert!(row.error_hint.contains("图片格式损坏"), "hint 应含 B2 面板文案，实际 {}", row.error_hint);
    assert_eq!(row.file_name, bad.name());
    assert_eq!(row.error_msg, msg, "原始错误不得被翻译");
    assert_eq!(row.kind, "embed");
    eprintln!("[P1-15-B1] error_kind={} file={} hint={}", row.error_kind, row.file_name, row.error_hint);
}

/// TC-B2 后端：面板要显示的「图片格式损坏」文案逐字钉死在权威源。
#[test]
fn b2_decode_hint_text_is_exact() {
    assert_eq!(
        job_errors::ErrorKind::Decode.hint_zh(),
        "图片格式损坏或扩展名不符，修复文件后可重试"
    );
}

/// TC-B3：重试闭环 —— failed → pending → 向量化成功 → done，清单清空。
#[test]
fn b3_retry_closes_loop_with_embedding() {
    let conn = fresh_conn();
    seed_photo(&conn, "p3", "retry.png");
    seed_job(&conn, "j3", "embed", "p3", Some("Format error decoding Jpeg: Illegal start bytes"));
    fail_three_times(&conn, "j3", "decode failed");
    assert_eq!(jobs::list_failures(&conn, None, 50, 0).unwrap().len(), 1);
    let before = vector_store::count_embeddings(&conn, model_registry::CLIP_MODEL_VERSION).unwrap();

    let kind = jobs::retry_job(&conn, "j3").unwrap();
    assert_eq!(kind, jobs::JobKind::Embed);
    let (status, attempts): (String, i64) = conn
        .query_row("SELECT status, attempts FROM jobs WHERE id='j3'", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(status, "pending");
    assert_eq!(attempts, 0, "重试必须清空 attempts");
    let err: Option<String> = conn
        .query_row("SELECT error_msg FROM jobs WHERE id='j3'", [], |r| r.get(0))
        .unwrap();
    assert!(err.is_none(), "重试必须清空 error_msg");

    vector_store::upsert_embedding(
        &conn,
        "p3",
        model_registry::CLIP_MODEL_VERSION,
        &vec![0.0_f32; 512],
    )
    .unwrap();
    jobs::settle(&conn, "j3", Ok(())).unwrap();
    let after = vector_store::count_embeddings(&conn, model_registry::CLIP_MODEL_VERSION).unwrap();
    assert_eq!(after, before + 1, "重试成功后 embeddings 必须 +1");
    assert!(jobs::list_failures(&conn, None, 50, 0).unwrap().is_empty());
    eprintln!("[P1-15-B3] embeddings {}→{} failures=0", before, after);
}

/// TC-B5：忽略全部后计数归零；忽略是**可逆**的（SPEC §10），Face 例外。
#[test]
fn b5_dismiss_is_reversible() {
    let conn = fresh_conn();
    seed_photo(&conn, "p1", "bad1.png");
    seed_photo(&conn, "p2", "bad2.png");
    seed_job(&conn, "j1", "embed", "p1", Some("decode failed"));
    seed_job(&conn, "j2", "ocr", "p2", Some("decode failed"));
    for id in ["j1", "j2"] {
        fail_three_times(&conn, id, "decode failed");
    }

    assert_eq!(jobs::dismiss_failed(&conn, None).unwrap(), 2);
    let counts = jobs::counts_by_kind(&conn).unwrap();
    assert_eq!(counts.total, 0, "忽略后失败计数必须归零");
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM jobs WHERE status='failed'"),
        0
    );
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM jobs WHERE status='cancelled'"),
        2
    );

    // SPEC §10：忽略可逆——两张照片都没有产物，重新 enqueue 会把 embed/ocr 补回 pending。
    assert_eq!(jobs::enqueue_missing(&conn, jobs::JobKind::Embed).unwrap(), 2);
    assert_eq!(jobs::enqueue_missing(&conn, jobs::JobKind::Ocr).unwrap(), 2);
    // P0-1 红线：face 只要存在过任务就不再自动入队；忽略也不会让它复活。
    seed_job(&conn, "j3", "face", "p1", None);
    seed_job(&conn, "j4", "face", "p2", None);
    fail_three_times(&conn, "j3", "decode failed");
    fail_three_times(&conn, "j4", "decode failed");
    assert_eq!(jobs::dismiss_failed(&conn, None).unwrap(), 2);
    assert_eq!(jobs::enqueue_missing(&conn, jobs::JobKind::Face).unwrap(), 0);
    eprintln!("[P1-15-B5] failed=0 cancelled=2 requeued embed=2 ocr=2 face=0");
}

/// P1-16 / TC-A3：runner 三次耗尽后 failed 不会被自动认领；只有**显式**补队
/// （`enqueue_missing_reviving`，对应前端「补充入队」/重建）才会为没有产物的照片新建
/// pending（与 P1-15「忽略可逆」是同一口径）。
#[test]
fn a3_failed_stays_failed_until_explicit_retry() {
    let conn = fresh_conn();
    seed_photo(&conn, "pa3", "a3.png");
    seed_job(&conn, "ja3", "embed", "pa3", None);
    fail_three_times(&conn, "ja3", "decode failed");

    let original: (String, i64) = conn
        .query_row(
            "SELECT status, attempts FROM jobs WHERE id='ja3'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(original, ("failed".to_string(), 3), "三次耗尽后应停在 failed");

    // runner 自动路径：failed 不在 claim 候选里，不能被自动复活。
    assert!(
        jobs::claim_next(&conn, jobs::JobKind::Embed).unwrap().is_none(),
        "runner 不得自动复活 failed 任务"
    );
    // 2026-12-07 死循环修复：自动补队同样不得复活耗尽的照片（否则 runner 低水位补水永动）。
    assert_eq!(
        jobs::enqueue_missing(&conn, jobs::JobKind::Embed).unwrap(),
        0,
        "自动补队必须把耗尽的照片挡在门外"
    );

    // 显式补队：原 failed 行保持不变，另建一条 pending。
    assert_eq!(jobs::enqueue_missing_reviving(&conn, jobs::JobKind::Embed).unwrap(), 1);
    let original_after: (String, i64) = conn
        .query_row(
            "SELECT status, attempts FROM jobs WHERE id='ja3'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(original_after, original, "显式补队不得改写原 failed 行");
    let requeued: (String, i64) = conn
        .query_row(
            "SELECT status, attempts FROM jobs WHERE id<>'ja3' AND kind='embed'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(requeued, ("pending".to_string(), 0), "补队应新建 pending 且清零 attempts");
    assert!(
        jobs::list_failures(&conn, None, 50, 0)
            .unwrap()
            .iter()
            .any(|r| r.job_id == "ja3"),
        "原 failed 行仍应在失败清单里"
    );
    eprintln!("[P1-16-A3] status=failed attempts=3 runner_claim=none requeued_pending=1");
}

/// 随机字节 `.jpg`：扩展名是 jpg、内容无任何已知魔数。用于钉死「按真实错误串归类，
/// 不硬凑 decode」——与 B1 的「PNG 魔数 + 非法载荷」形成对照。
struct RandomJpg(PathBuf);
impl RandomJpg {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "lumina-failure-e2e-random-{}.jpg",
            ulid::Ulid::new()
        ));
        // 确定性伪随机字节（LCG），避开所有已知图片魔数，避免测试偶发识别成某种格式。
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut bytes = Vec::with_capacity(256);
        for _ in 0..256 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            bytes.push(((seed >> 33) & 0xFF) as u8);
        }
        std::fs::write(&p, bytes).unwrap();
        Self(p)
    }
    fn decode_error(&self) -> String {
        thumbnail::load_image_guess(&self.0)
            .err()
            .expect("无已知魔数的随机字节 .jpg 必须解码失败")
    }
}
impl Drop for RandomJpg {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// P1-16 / TC-A3 变体：随机字节 .jpg 的真实错误串是「无法识别格式」，
/// classify 归为 unknown（不是 decode）；文案变了就按真实串调整断言。
#[test]
fn a3_random_byte_jpg_classified_by_real_message() {
    let bad = RandomJpg::new();
    let msg = bad.decode_error();
    assert!(
        msg.contains("The image format could not be determined"),
        "实际错误串: {msg}"
    );
    assert_eq!(
        job_errors::classify(&msg),
        job_errors::ErrorKind::Unknown,
        "实际错误串: {msg}"
    );
    eprintln!("[P1-16-A3-JPG] kind=unknown msg={msg}");
}
