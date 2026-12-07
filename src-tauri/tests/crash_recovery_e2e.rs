//! P1-13：把 P0-3 真机用例的**判定环节**自动化（TESTPLAN §2.2 的 C2/C3/C4）。
//!
//! 边界：这里不启动真实进程、不做 taskkill、不碰 %APPDATA%。用「claim 后不 settle
//! + drop 连接」模拟强杀中断，用多线程混合写模拟扫描 + 向量化并发。窗口渲染与
//! 真实进程行为仍留真机复核。

use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};

use lumina_lib::{db, jobs, startup};
use lumina_lib::jobs::JobKind;
use rusqlite::params;

struct TempData(PathBuf);
impl TempData {
    fn new(tag: &str) -> Self {
        Self(std::env::temp_dir().join(format!(
            "lumina-crash-e2e-{}-{}",
            tag,
            ulid::Ulid::new()
        )))
    }
    fn path(&self) -> &PathBuf {
        &self.0
    }
}
impl Drop for TempData {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn seed_photos(conn: &rusqlite::Connection, n: usize) {
    for i in 0..n {
        conn.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES (?1,?2,'t','t')",
            params![format!("p{i:03}"), format!("h{i:03}")],
        )
        .unwrap();
    }
}

fn count(conn: &rusqlite::Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// TC-C2：强杀续跑的进程内等价物 —— 2 条任务已 settle(done)、3 条 claimed 但未 settle，
/// 连接直接 drop。重启后 running 必须归零、已 done 不回退、剩余 pending+running 守恒，
/// 并能续跑到全部 done。
#[test]
fn kill_simulated_restart_keeps_jobs_and_finishes() {
    let dir = TempData::new("kill");
    let done_before: i64 = 2;
    {
        let conn = db::open_database(dir.path()).unwrap();
        db::run_migrations(&conn).unwrap();
        seed_photos(&conn, 50);
        assert_eq!(jobs::enqueue_missing(&conn, JobKind::Embed).unwrap(), 50);
        // 中断前先真正完成 2 条：重启后这些 done 不能被重置或重复处理。
        for _ in 0..done_before {
            let row = jobs::claim_next(&conn, JobKind::Embed)
                .unwrap()
                .expect("应有可 claim 的任务用于模拟中断前已完成");
            jobs::settle(&conn, &row.id, Ok(())).unwrap();
        }
        assert_eq!(
            count(&conn, "SELECT COUNT(*) FROM jobs WHERE kind='embed' AND status='done'"),
            done_before,
            "中断前应有 2 条已完成"
        );
        for _ in 0..3 {
            assert!(
                jobs::claim_next(&conn, JobKind::Embed).unwrap().is_some(),
                "应能 claim 到 3 条模拟中断任务"
            );
        }
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM jobs WHERE status='running'"), 3);
        // 不 settle、不 checkpoint：模拟进程被强杀，直接 drop 连接。
    }

    let init = startup::try_init(dir.path().clone()).expect("中断后重启应成功");
    assert_eq!(init.status.state, "ok");
    let conn = init.app_state.conn.lock().unwrap();
    let running = count(&conn, "SELECT COUNT(*) FROM jobs WHERE kind='embed' AND status='running'");
    let pending = count(&conn, "SELECT COUNT(*) FROM jobs WHERE kind='embed' AND status='pending'");
    let done_after = count(&conn, "SELECT COUNT(*) FROM jobs WHERE kind='embed' AND status='done'");
    assert_eq!(running, 0, "重启后不能有残留 running");
    assert!(done_after >= done_before, "重启后已 done 的任务不能回退");
    assert_eq!(
        pending + running,
        50 - done_before,
        "中断时剩余任务数必须守恒（扣除中断前已完成的）"
    );

    let mut settled = 0;
    while let Some(row) = jobs::claim_next(&conn, JobKind::Embed).unwrap() {
        jobs::settle(&conn, &row.id, Ok(())).unwrap();
        settled += 1;
    }
    assert_eq!(settled, 50 - done_before, "续跑应处理完剩余的 48 条");
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM jobs WHERE status='done'"), 50);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM jobs WHERE status='failed'"), 0);
    eprintln!(
        "[P1-13-KILL] done_before={done_before} done_after={done_after} running_after_restart=0 pending+running={} settled={settled}",
        50 - done_before
    );
}

/// TC-C3：4 线程扫描式 upsert + 4 线程 claim/settle 并发跑，断言零 database is locked。
/// 退出条件是「任务跑完」而不是定时，慢机器不会误报。
#[test]
fn concurrent_scan_and_index_without_lock_errors() {
    let dir = TempData::new("concurrent");
    // 主连接必须活到所有子线程 join 之后：最后一个连接关闭会 checkpoint 并删除
    // -shm/-wal，此时子线程同时打开会竞态出 "readonly database"。
    let setup = db::open_database(dir.path()).unwrap();
    db::run_migrations(&setup).unwrap();
    seed_photos(&setup, 200);
    assert_eq!(jobs::enqueue_missing(&setup, JobKind::Embed).unwrap(), 200);

    let errors: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(Vec::new()));
    let path = Arc::new(dir.path().clone());
    let mut handles = Vec::new();

    // 扫描侧：每张照片 upsert 一次 display_name（真实扫描会写 photos 表）。
    for t in 0..4 {
        let p = path.clone();
        let errs = errors.clone();
        handles.push(std::thread::spawn(move || {
            let conn = db::open_database(&*p).unwrap();
            for i in 0..50 {
                let id = format!("p{:03}", t * 50 + i);
                let r = db::with_retry(|| {
                    conn.execute(
                        "INSERT INTO photos (id, content_hash, display_name, created_at, updated_at)
                         VALUES (?1, ?2, ?3, 't', 't')
                         ON CONFLICT(id) DO UPDATE SET display_name=excluded.display_name",
                        params![id, format!("h-scan-{t}-{i}"), format!("scan-{t}-{i}")],
                    )
                });
                if let Err(e) = r {
                    errs.lock().unwrap().push(e.to_string());
                }
            }
        }));
    }

    // 索引侧：原子 claim + settle，模拟向量化 worker。
    for _ in 0..4 {
        let p = path.clone();
        let errs = errors.clone();
        handles.push(std::thread::spawn(move || {
            let conn = db::open_database(&*p).unwrap();
            loop {
                match jobs::claim_next(&conn, JobKind::Embed) {
                    Ok(Some(row)) => {
                        if let Err(e) = jobs::settle(&conn, &row.id, Ok(())) {
                            errs.lock().unwrap().push(e);
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        errs.lock().unwrap().push(e);
                        break;
                    }
                }
            }
        }));
    }

    for h in handles {
        h.join().unwrap();
    }
    let errs = errors.lock().unwrap().clone();
    assert!(
        !errs.iter().any(|e| e.to_lowercase().contains("database is locked")),
        "并发写出现 database is locked：{:?}",
        errs
    );
    assert!(errs.is_empty(), "并发写出现其它错误：{:?}", errs);
    assert_eq!(count(&setup, "SELECT COUNT(*) FROM jobs WHERE status='done'"), 200);
    assert_eq!(count(&setup, "SELECT COUNT(*) FROM jobs WHERE status='running'"), 0);
    assert_eq!(count(&setup, "SELECT COUNT(*) FROM photos"), 200);
    eprintln!("[P1-13-CONCURRENT] tasks=200 done=200 locked_errors=0");
}

/// TC-C4：启动 checkpoint 必须把 WAL 压到 1MB 以下（正常为 0）。
#[test]
fn startup_checkpoint_shrinks_wal_below_1mb() {
    let dir = TempData::new("wal");
    // 保持主连接存活，否则 drop 时 SQLite 自动 checkpoint 会把 -wal 删掉，测不到启动行为。
    let conn = db::open_database(dir.path()).unwrap();
    db::run_migrations(&conn).unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    for i in 0..1000 {
        tx.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES (?1,?2,'t','t')",
            params![format!("w{i:04}"), format!("wh{i:04}")],
        )
        .unwrap();
    }
    tx.commit().unwrap();

    let wal = dir.path().join("lumina.db-wal");
    let before = std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0);
    assert!(before > 0, "造数后 -wal 应有内容，实际 {before}");

    let init = startup::try_init(dir.path().clone()).expect("checkpoint 测试启动失败");
    let after = std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0);
    assert!(after < 1024 * 1024, "启动后 -wal 必须 <1MB，实际 {after}");
    assert_eq!(init.status.state, "ok");
    eprintln!("[P1-13-WAL] before={before} after={after}");
}
