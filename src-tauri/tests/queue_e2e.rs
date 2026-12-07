//! P1-16：P0-1 真机用例 A4 的判定自动化（TESTPLAN §2.2）。
//!
//! 用内存库验取消瞬间的计数守恒与幂等；「≤2s」和 runner 当前任务的停止
//! 时序属进程级判定，留真机。

use lumina_lib::{db, jobs};
use rusqlite::params;

fn fresh_conn() -> rusqlite::Connection {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    db::run_migrations(&conn).unwrap();
    conn
}

fn seed_job(conn: &rusqlite::Connection, id: &str, status: &str, attempts: i64) {
    conn.execute(
        "INSERT INTO jobs (id, kind, status, attempts, created_at) VALUES (?1,'embed',?2,?3,'t')",
        params![id, status, attempts],
    )
    .unwrap();
}

fn count(conn: &rusqlite::Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// TC-A4：200 pending 取消后 pending=0、cancelled=200、done 不回退；再次取消幂等。
#[test]
fn a4_cancel_counts_are_conserved() {
    let conn = fresh_conn();
    for i in 0..200 {
        seed_job(&conn, &format!("p{i:03}"), "pending", 0);
    }
    seed_job(&conn, "running", "running", 0);
    seed_job(&conn, "done1", "done", 0);
    seed_job(&conn, "done2", "done", 0);

    let cancelled = jobs::cancel_pending(&conn, jobs::JobKind::Embed).unwrap();
    assert_eq!(cancelled, 200, "取消数必须等于取消瞬间的 pending 数");
    let stats = jobs::stats(&conn, jobs::JobKind::Embed).unwrap();
    assert_eq!(stats.pending, 0, "取消后 pending 必须归零");
    assert_eq!(stats.running, 1, "正在跑的那条由 runner 标志处理，不在此改");
    assert_eq!(stats.cancelled, 200);
    assert_eq!(stats.done, 2, "done 不得回退");
    assert_eq!(stats.total, 203, "总任务数守恒");

    assert_eq!(jobs::cancel_pending(&conn, jobs::JobKind::Embed).unwrap(), 0, "重复取消必须幂等");
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM jobs WHERE status='cancelled'"), 200);
    eprintln!(
        "[P1-16-A4] cancelled={} pending={} running={} done={} total={}",
        cancelled, stats.pending, stats.running, stats.done, stats.total
    );
}

/// TC-A4 补充：取消只改状态，不删行；显式补队会新建 pending（可逆），原 cancelled 保持。
#[test]
fn a4_cancelled_not_requeued_by_enqueue() {
    let conn = fresh_conn();
    conn.execute(
        "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES ('p1','h1','t','t')",
        [],
    )
    .unwrap();
    seed_job(&conn, "c1", "cancelled", 0);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM jobs WHERE status='pending'"), 0);

    let added = jobs::enqueue_missing(&conn, jobs::JobKind::Embed).unwrap();
    assert_eq!(added, 1, "用户主动补队应新增 1 条 pending（P1-15 可逆口径）");
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM jobs WHERE id='c1' AND status='cancelled'"), 1,
        "原 cancelled 行不得被改写");
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM jobs WHERE status='cancelled'"), 1);
    eprintln!("[P1-16-A4] after_explicit_enqueue pending={} cancelled=1 preserved", added);
}
