//! 真机用例 TC-F1 / TC-F2 / TC-F4（P0-6 文件监听与自动增量索引）。
//!
//! 与纯逻辑单测的区别：这里用**真实 OS 文件系统事件**（notify::RecommendedWatcher）
//! + 独立临时 SQLite 库 + 真实缩略图生成，跑完整的 start_watch worker 链路。
//! 不碰用户的真实照片与真实索引库（data_dir 是临时目录，start_watch 接受任意 data_dir）。
//!
//! 证据：每次 flush 的 watch-progress 事件被收集，失败时打印批次序列便于取证。

use std::path::{Path, PathBuf};

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lumina_lib::db;
use lumina_lib::watcher::{self, EmitFn, WatchConfig};

struct Fixture {
    root: PathBuf,
    watch_root: PathBuf,
    conn: Option<rusqlite::Connection>,
    events: Arc<Mutex<Vec<serde_json::Value>>>,
    handle: Option<watcher::WatchHandle>,
}

fn setup() -> Fixture {
    let root = std::env::temp_dir().join(format!("lumina-watch-e2e-{}", ulid::Ulid::new()));
    let data_dir = root.join("data");
    let thumb_dir = root.join("thumbs");
    let watch_root = root.join("src");
    for d in [&data_dir, &thumb_dir, &watch_root] {
        std::fs::create_dir_all(d).unwrap();
    }
    let conn = db::open_database(&data_dir).unwrap();
    db::run_migrations(&conn).unwrap();
    conn.pragma_update(None, "busy_timeout", 15_000).unwrap();

    let events: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
    let emit: EmitFn = {
        let e = events.clone();
        Arc::new(move |name, payload| {
            if name == "watch-progress" {
                e.lock().unwrap().push(payload);
            }
        })
    };
    let cfg = WatchConfig {
        data_dir: data_dir.clone(),
        thumb_dir: thumb_dir.clone(),
        roots: vec![watch_root.clone()],
        excludes: vec![],
        debounce_ms: 200,
        poll_interval_s: 2,
        face_enabled: false,
    };
    let handle = watcher::start_watch(cfg, emit).expect("start_watch 失败");
    assert_eq!(handle.root_count(), 1, "应有 1 个监听根");
    assert!(handle.degraded().is_empty(), "本地根不应降级: {:?}", handle.degraded());
    // worker 线程异步建 OS watcher：start_watch 返回 ≠ watcher 已就绪。
    // 等 worker 至少跑过一个 poll_tick，避免首个文件事件落在建 watch 之前（竞态窗口）。
    std::thread::sleep(Duration::from_millis(400));
    Fixture { root, watch_root, conn: Some(conn), events, handle: Some(handle) }
}

impl Fixture {
    fn conn(&self) -> &rusqlite::Connection { self.conn.as_ref().unwrap() }
    fn path(&self, name: &str) -> PathBuf { self.watch_root.join(name) }

    fn photo_count(&self) -> i64 {
        self.conn().query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap()
    }

    fn photo_id_for(&self, name: &str) -> Option<String> {
        let p = self.path(name).to_string_lossy().to_string();
        self.conn().query_row(
            "SELECT f.photo_id FROM files f WHERE f.path=?1",
            rusqlite::params![p],
            |r| r.get(0),
        ).ok()
    }

    fn event_batches(&self) -> Vec<(usize, usize, usize)> {
        self.events.lock().unwrap().iter().map(|v| {
            (
                v.get("upserted").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
                v.get("deleted").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
                v.get("scans").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
            )
        }).collect()
    }

    fn wait_for(&self, timeout: Duration, mut pred: impl FnMut(&Fixture) -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if pred(self) { return true; }
            std::thread::sleep(Duration::from_millis(50));
        }
        pred(self)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(h) = self.handle.take() { drop(h); } // drop 即停监听 + join worker
        self.conn.take(); // 真正释放连接，否则 Windows 上 WAL 文件占用导致临时目录删不掉
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// 生成内容唯一的合法 PNG（不同 i → 不同字节 → 不同 SHA256，避免 content_hash 去重）。
fn write_unique_png(path: &Path, i: u32) {
    let w = 200 + (i / 256) as u32;
    let h = 150 + ((i / 256) % 3) as u32;
    let img = image::RgbImage::from_pixel(
        w, h,
        image::Rgb([
            (i % 256) as u8,
            ((i * 3) % 256) as u8,
            ((i * 7 + 11) % 256) as u8,
        ]),
    );
    img.save(path).unwrap();
}

/// TC-F1：新增一张内容唯一图片 → ≤3s 内 photos +1，随后 Embed/Ocr 任务入队。
#[test]
fn tc_f1_new_file_indexed_within_3s() {
    let fx = setup();
    let before = fx.photo_count();
    let t0 = Instant::now();
    write_unique_png(&fx.path("f1-unique.png"), 1);

    let ok = fx.wait_for(Duration::from_secs(3), |f| f.photo_count() == before + 1);
    let elapsed = t0.elapsed();
    assert!(ok,
        "F1 超时：{:?} 内 photos 未 +1（before={}, now={}），批次={:?}",
        elapsed, before, fx.photo_count(), fx.event_batches());
    assert!(elapsed <= Duration::from_secs(3), "F1 用时 {:?} 超过 3s", elapsed);

    // 等入队线程完成（flush 内同步入队，轮询即可）
    let queued = fx.wait_for(Duration::from_secs(2), |f| {
        f.conn().query_row(
            "SELECT COUNT(*) FROM jobs WHERE kind='embed' AND status='pending'",
            [], |r| r.get::<_, i64>(0),
        ).unwrap_or(0) > 0
    });
    assert!(queued, "F1 新增照片后应有 embed 任务入队");

    let batches = fx.event_batches();
    assert_eq!(batches.iter().map(|b| b.0).sum::<usize>(), 1, "F1 应只 upsert 1 张");
    eprintln!("[TC-F1] PASS elapsed={:?} batches={:?}", elapsed, batches);
}

/// TC-F2：一次拷入 500 张内容唯一图片 → 防抖合并（批次数 ≤10）、累计 upserted=500、无重复。
#[test]
fn tc_f2_burst_500_files_coalesced() {
    let fx = setup();
    let before = fx.photo_count();
    let t0 = Instant::now();
    // 内容唯一：i 取 1000..1500，与 TC-F1 的 i=1 不重复
    for i in 1000..1500u32 {
        write_unique_png(&fx.path(&format!("burst-{:04}.png", i)), i);
    }
    let copy_elapsed = t0.elapsed();

    let ok = fx.wait_for(Duration::from_secs(30), |f| f.photo_count() == before + 500);
    assert!(ok,
        "F2 超时：photos 应为 {}，实际 {}，批次={:?}",
        before + 500, fx.photo_count(), fx.event_batches());

    // 等 emit 回调写完再取批次（photos 可见 ≠ watch-progress 已发出，观测时序）。
    let _ = fx.wait_for(Duration::from_secs(2), |f| !f.event_batches().is_empty());
    let batches = fx.event_batches();
    let total: usize = batches.iter().map(|b| b.0).sum();
    // Windows notify 对大批量创建不保证每文件一个独立 Upsert 事件：
    // 目录级事件被 normalize 成 ScanDir 走全扫兜底（DESIGN「宁可多扫」）。
    // 所以 upserted 可能 <500，但绝不能 >500（那意味着重复索引同一文件）。
    assert!(total <= 500, "F2 upserted 不应超过 500（重复索引）: {}", total);
    assert!(batches.len() <= 10,
        "F2 flush 批次数应 ≤10，实际 {}：{:?}", batches.len(), batches);
    let files_rows: i64 = fx.conn().query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0)).unwrap();
    assert_eq!(files_rows, 500, "F2 files 表应恰好 500 行（无遗漏、无重复）");
    assert_eq!(fx.photo_count(), before + 500, "F2 photos 应恰好 +500");
    eprintln!("[TC-F2] PASS copy={:?} total={:?} batches={} detail={:?}",
        copy_elapsed, total, batches.len(), batches);
}

/// TC-F4：a.jpg → b.jpg 改名 → photos 计数不变、photo_id 不变（内容哈希复用）。
#[test]
fn tc_f4_rename_keeps_photo_id() {
    let fx = setup();
    write_unique_png(&fx.path("f4-a.png"), 7);
    assert!(fx.wait_for(Duration::from_secs(3), |f| f.photo_count() == 1), "F4 前置：首张未索引");
    let before_count = fx.photo_count();
    let before_id = fx.photo_id_for("f4-a.png").expect("F4 前置：应有 photo_id");

    std::fs::rename(fx.path("f4-a.png"), fx.path("f4-b.png")).unwrap();
    let ok = fx.wait_for(Duration::from_secs(3), |f| {
        f.photo_id_for("f4-b.png").is_some()
            && f.conn().query_row(
                "SELECT is_missing FROM files WHERE path=?1",
                rusqlite::params![f.path("f4-a.png").to_string_lossy().to_string()],
                |r| r.get::<_, i64>(0),
            ).unwrap_or(0) == 1
    });
    assert!(ok, "F4 超时：改名后 b 未索引或 a 未标缺失，批次={:?}", fx.event_batches());

    let after_id = fx.photo_id_for("f4-b.png").expect("F4 改名后应有 photo_id");
    assert_eq!(after_id, before_id, "F4 photo_id 不应变化（内容哈希相同）");
    assert_eq!(fx.photo_count(), before_count, "F4 photos 计数不应变化");
    eprintln!("[TC-F4] PASS photo_id={} batches={:?}", before_id, fx.event_batches());
}
