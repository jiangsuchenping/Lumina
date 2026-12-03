//! 真机用例：启动性能（TESTPLAN §5「首屏 <3 秒」的可自动化部分）。
//!
//! 边界说明：`try_init` 是 Tauri setup 里**同步阻塞窗口显示**的全部后端工作
//! （单实例锁 + 打开库 + 迁移 + 构建 AppState + 自动启动监听）。前端 WebView
//! 渲染耗时无法在无 CDP 环境测，故本测试只断言后端初始化 <3s；
//! 真实运行的 8 次 try_init 日志耗时见 TESTPLAN（20~371ms）。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use lumina_lib::startup;

struct TempData(PathBuf);
impl TempData {
    fn new(tag: &str) -> Self {
        Self(std::env::temp_dir().join(format!("lumina-startup-e2e-{}-{}", tag, ulid::Ulid::new())))
    }
    fn path(&self) -> &PathBuf { &self.0 }
}
impl Drop for TempData {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

/// 冷启动：空 data_dir → try_init < 3s，且状态为 ok。
#[test]
fn cold_start_empty_db_under_3s() {
    let dir = TempData::new("empty");
    let t0 = Instant::now();
    let init = startup::try_init(dir.path().clone()).expect("空库 try_init 失败");
    let elapsed = t0.elapsed();
    assert_eq!(init.status.state, "ok", "启动状态应为 ok: {:?}", init.status);
    assert!(elapsed < Duration::from_secs(3), "冷启动 try_init 用时 {:?} 超过 3s", elapsed);
    eprintln!("[STARTUP-COLD] empty elapsed={:?}", elapsed);
    // lock 必须存活到测试结束（drop 即释放），保持 init 不被提前回收
    let _ = &init.lock;
}

/// 温启动：库内 300 条照片 → try_init < 3s（覆盖首屏有数据的常见场景）。
#[test]
fn warm_start_300_photos_under_3s() {
    let dir = TempData::new("warm");
    // 用 db 层建库 + 造 300 条（不生成缩略图，只测启动开销）
    {
        let conn = lumina_lib::db::open_database(dir.path()).unwrap();
        lumina_lib::db::run_migrations(&conn).unwrap();
        for i in 0..300 {
            conn.execute(
                "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES (?1,?2,'t','t')",
                rusqlite::params![format!("p{}", i), format!("h{}", i)],
            ).unwrap();
        }
    }
    let t0 = Instant::now();
    let init = startup::try_init(dir.path().clone()).expect("温库 try_init 失败");
    let elapsed = t0.elapsed();
    assert_eq!(init.status.state, "ok", "启动状态应为 ok: {:?}", init.status);
    assert!(elapsed < Duration::from_secs(3), "温启动 try_init 用时 {:?} 超过 3s", elapsed);
    let count: i64 = init.app_state.conn.lock().unwrap()
        .query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap();
    assert_eq!(count, 300, "启动后数据应完整");
    eprintln!("[STARTUP-WARM] 300 photos elapsed={:?}", elapsed);
    let _ = &init.lock;
}
