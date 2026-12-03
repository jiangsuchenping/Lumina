//! 性能埋点端到端实测：真实扫描临时目录 → [perf] 日志落盘 → 可被 perf-report.py 聚合。
//!
//! 不碰用户真实库/原图：data_dir 与图片目录都是临时目录。
//! 注意：本测试会调用 logging::init 写全局日志状态，需与主库测试隔离（集成测试各自独立进程，天然隔离）。

use std::path::PathBuf;

use lumina_lib::db;
use lumina_lib::scanner;
use lumina_lib::thumbnail::RustThumbnailer;

struct TempData(PathBuf);
impl TempData {
    fn new(tag: &str) -> Self {
        Self(std::env::temp_dir().join(format!("lumina-perf-e2e-{}-{}", tag, ulid::Ulid::new())))
    }
    fn path(&self) -> &PathBuf { &self.0 }
}
impl Drop for TempData {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

#[test]
fn real_scan_writes_parseable_perf_logs() {
    let dir = TempData::new("scan");
    let data_dir = dir.path().join("data");
    let thumbs = dir.path().join("thumbs");
    let src = dir.path().join("src");
    for d in [&data_dir, &thumbs, &src] { std::fs::create_dir_all(d).unwrap(); }

    // 日志落到本测试的临时 data_dir（不碰真实库日志）
    lumina_lib::logging::init(&data_dir);

    // 造 20 张内容唯一的合法 PNG（不同颜色 → 不同 SHA256，避免 content_hash 去重）
    for i in 0..20u32 {
        let img = image::RgbImage::from_pixel(
            320, 240, image::Rgb([(i * 13 % 256) as u8, (i * 7 % 256) as u8, (i * 3 + 40) as u8]),
        );
        img.save(src.join(format!("perf-{:03}.png", i))).unwrap();
    }

    let conn = db::open_database(&data_dir).unwrap();
    db::run_migrations(&conn).unwrap();
    let (added, _skipped, failed) = scanner::scan_root_with_excludes(
        &conn, &src, &thumbs, &RustThumbnailer, &[], None,
    );
    assert_eq!(added, 20, "应索引 20 张新图");
    assert_eq!(failed, 0, "不应有失败");

    // 读回日志，断言 perf 埋点可解析（格式与 scripts/perf-report.py 对齐）
    let date = chrono::Local::now().format("%Y-%m-%d").to_string();
    let log_path = data_dir.join("logs").join(format!("lumina-{}.log", date));
    let text = std::fs::read_to_string(&log_path).unwrap();
    let perf_lines: Vec<&str> = text.lines().filter(|l| l.contains("[perf] op=index_one")).collect();
    assert_eq!(perf_lines.len(), 20, "应写入 20 条 index_one perf 行，实际 {}", perf_lines.len());
    for line in &perf_lines {
        let ms = line.split("elapsed_ms=").nth(1).unwrap()
            .split_whitespace().next().unwrap().parse::<u128>().unwrap();
        assert!(ms < 60_000, "单张索引耗时应合理: {}", line);
        assert!(line.contains("photo="), "应带 photo_id: {}", line);
    }
    eprintln!("[PERF-E2E] 20 条 index_one 埋点已落盘且可解析: {}", log_path.display());

    // 留存证据到固定位置，供 scripts/perf-report.py 离线聚合（真机实测数据，非合成）
    let evidence_dir = PathBuf::from(r"C:\t\evidence");
    if std::fs::create_dir_all(&evidence_dir).is_ok() {
        let dest = evidence_dir.join("perf-sample.log");
        let _ = std::fs::copy(&log_path, &dest);
        eprintln!("[PERF-E2E] 证据已留存: {}", dest.display());
    }
}
