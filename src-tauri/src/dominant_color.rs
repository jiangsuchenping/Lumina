//! 主色提取与回填（P1-3）：缩略图直方图主色 + 可取消/可续跑的回填状态机。
//!
//! 算法（DESIGN §3.1）：按比例缩到最长边 32，4bit/通道量化成 4096 桶，
//! 取占比最高的桶的均值作 `#RRGGBB`，再按 HSL 归入 8 色桶。
//! 必须用实际像素数（`width*height`），不得假定 1024。
//!
//! 红线：只读原图/缩略图，只写索引；回填状态可抛弃，删库后可从原图重算。

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

/// 算法版本：写入 photos.color_version。算法变更时 bump 并触发回填。
pub const COLOR_VERSION: &str = "color-v1";
/// 8 色桶（契约的一部分，顺序即枚举顺序）。
pub const BUCKETS: [&str; 8] = [
    "red", "orange", "yellow", "green", "cyan", "blue", "purple", "monochrome",
];

/// 单次回填张数上限（CONTRACT §1：limit 1..=2000）。
pub const MAX_LIMIT: i64 = 2000;
/// failed 重试门槛：attempts < 3 才可重试（SPEC §5.3 终止条件）。
const MAX_ATTEMPTS: i64 = 3;
/// error_msg 截断长度（SPEC §5.4）。
const ERROR_MSG_MAX: usize = 500;

fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339()
}

// ===== 返回类型（CONTRACT §2，键名由 contract.test.mjs 钉死）=====

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorBackfillResult {
    pub processed: i64,
    pub skipped: i64,
    pub failed: i64,
    pub cancelled: bool,
    pub remaining: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorReport {
    pub total: i64,
    pub with_color: i64,
    pub remaining: i64,
    pub by_bucket: BTreeMap<String, i64>,
}

// ===== 直方图主色（DESIGN §3.1）=====

/// RGB → HSL。返回 (h 度 0..360, s 0..1, l 0..1)。
fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let l = (max + min) / 2.0;
    if delta == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = delta / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / delta) % 6.0
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    let h = h * 60.0;
    (if h < 0.0 { h + 360.0 } else { h }, s, l)
}

/// 色桶归类（I2）。低饱和 / 近黑 / 近白 → monochrome；否则按 H 分段。
fn bucket_for(r: u8, g: u8, b: u8) -> &'static str {
    let (h, s, l) = rgb_to_hsl(r, g, b);
    if s < 0.12 || l < 0.08 || l > 0.92 {
        return "monochrome";
    }
    match h {
        h if h < 15.0 || h >= 345.0 => "red",
        h if h < 45.0 => "orange",
        h if h < 75.0 => "yellow",
        h if h < 165.0 => "green",
        h if h < 200.0 => "cyan",
        h if h < 255.0 => "blue",
        _ => "purple",
    }
}

/// 直方图主色（I3）。缩到最长边 32 → 4096 桶 → 最大桶均值 → 色桶。
///
/// 并列时选亮度和更高者，再按 key 字典序（确定性，DESIGN §3.1）。
pub fn from_dynamic_image(img: &image::DynamicImage) -> (String, &'static str) {
    let (w, h) = (img.width().max(1), img.height().max(1));
    let scale = 32.0 / w.max(h) as f32;
    let nw = (w as f32 * scale).round().max(1.0) as u32;
    let nh = (h as f32 * scale).round().max(1.0) as u32;
    let small = img
        .resize_exact(nw, nh, image::imageops::FilterType::Triangle)
        .to_rgb8();

    // key = (r>>4)<<8 | (g>>4)<<4 | (b>>4)，值 = (count, sum_r, sum_g, sum_b)
    let mut bins: std::collections::HashMap<u32, (u64, u64, u64, u64)> =
        std::collections::HashMap::new();
    for p in small.pixels() {
        let key = ((p[0] >> 4) as u32) << 8 | ((p[1] >> 4) as u32) << 4 | (p[2] >> 4) as u32;
        let e = bins.entry(key).or_insert((0, 0, 0, 0));
        e.0 += 1;
        e.1 += p[0] as u64;
        e.2 += p[1] as u64;
        e.3 += p[2] as u64;
    }

    // count 最大 → 亮度和最大 → key 字典序（并列时取大者，保证确定性）
    let mut best_key = 0u32;
    let mut best = (0u64, 0u64, 0u64, 0u64);
    for (k, v) in &bins {
        let win = v.0 > best.0
            || (v.0 == best.0
                && (v.1 + v.2 + v.3) > (best.1 + best.2 + best.3))
            || (v.0 == best.0
                && (v.1 + v.2 + v.3) == (best.1 + best.2 + best.3)
                && *k > best_key);
        if win {
            best_key = *k;
            best = *v;
        }
    }
    debug_assert!(best.0 > 0, "至少一个像素");

    let (count, sr, sg, sb) = best;
    let r = (sr / count) as u8;
    let g = (sg / count) as u8;
    let b = (sb / count) as u8;
    (format!("#{:02X}{:02X}{:02X}", r, g, b), bucket_for(r, g, b))
}

/// 从文件读图算主色（魔数解码，与缩略图同源）。失败返回 Err。
pub fn from_path(path: &Path) -> Result<(String, &'static str), String> {
    let img = crate::thumbnail::load_image_guess(path)?;
    Ok(from_dynamic_image(&img))
}

#[cfg(test)]
mod color_tests {
    use super::*;

    fn solid(w: u32, h: u32, rgb: [u8; 3]) -> image::DynamicImage {
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            w,
            h,
            image::Rgb(rgb),
        ))
    }

    /// I2：纯红/蓝/灰/近黑/近白分类正确（TC-I2a + TC-I2b）。
    #[test]
    fn dominant_color_classifies_pure_colors() {
        let cases: [([u8; 3], &str, &str); 5] = [
            ([255, 0, 0], "#FF0000", "red"),
            ([0, 0, 255], "#0000FF", "blue"),
            ([128, 128, 128], "#808080", "monochrome"),
            ([17, 17, 17], "#111111", "monochrome"),
            ([240, 240, 240], "#F0F0F0", "monochrome"),
        ];
        for (rgb, hex, bucket) in cases {
            let img = solid(64, 64, rgb);
            let (got_hex, got_bucket) = from_dynamic_image(&img);
            assert_eq!(got_hex, hex, "RGB{:?} 主色", rgb);
            assert_eq!(got_bucket, bucket, "RGB{:?} 色桶", rgb);
        }
    }

    /// I3：70% 绿 + 30% 蓝归 green（TC-I3a）。
    #[test]
    fn dominant_color_histogram_and_aspect_ratio() {
        // 64×64 左 70% 绿、右 30% 蓝：直方图绿桶占优，不被平均色误导
        let mut img = image::RgbImage::new(64, 64);
        for (x, _, p) in img.enumerate_pixels_mut() {
            *p = image::Rgb(if x < 45 { [0, 200, 0] } else { [0, 0, 200] });
        }
        let (hex, bucket) = from_dynamic_image(&image::DynamicImage::ImageRgb8(img));
        assert_eq!(bucket, "green", "70%绿+30%蓝应归 green，实际 hex={hex}");

        // 非正方形除数正确（TC-I3b/I3c）：1024×768 与 768×1024 纯色，
        // 缩放后实际像素数为 32×24=768 而非 1024，除错则均值偏暗。
        let (hex, bucket) = from_dynamic_image(&solid(1024, 768, [255, 0, 0]));
        assert_eq!(hex, "#FF0000", "1024×768 纯红应精确");
        assert_eq!(bucket, "red");

        let (hex, bucket) = from_dynamic_image(&solid(768, 1024, [0, 0, 255]));
        assert_eq!(hex, "#0000FF", "768×1024 纯蓝应精确");
        assert_eq!(bucket, "blue");
    }
}

// ===== 回填状态机（DESIGN §3.2）=====

/// 给尚无主色的照片补建 pending 项（幂等：INSERT OR IGNORE）。
fn ensure_items(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "INSERT OR IGNORE INTO color_backfill_items(photo_id,status,attempts,updated_at) \
         SELECT id,'pending',0,?1 FROM photos WHERE dominant_color IS NULL",
        params![now_iso()],
    )
    .map_err(|e| format!("主色回填失败: {e}"))?;
    Ok(())
}

/// 取下一张要处理的 photo_id：pending 优先，retryFailed=true 时附带
/// attempts < 3 的 failed。按 photo_id 排序保证确定性。
fn next_item(conn: &Connection, retry_failed: bool) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT photo_id FROM color_backfill_items \
         WHERE status='pending' OR (?1 AND status='failed' AND attempts < ?2) \
         ORDER BY photo_id LIMIT 1",
        params![retry_failed, MAX_ATTEMPTS],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .map_err(|e| format!("主色回填失败: {e}"))
}

/// 剩余量 = pending + 可重试 failed（SPEC §5.3 终止条件）。
fn remaining(conn: &Connection) -> Result<i64, String> {
    conn.query_row(
        "SELECT COUNT(*) FROM color_backfill_items \
         WHERE status='pending' OR (status='failed' AND attempts < ?1)",
        params![MAX_ATTEMPTS],
        |r| r.get(0),
    )
    .map_err(|e| format!("主色回填失败: {e}"))
}

/// 单张处理结果（不改变签名下的三种终态）。
enum OneOutcome {
    Done,
    Skipped,
    Failed,
}

/// 处理一张：读缩略图（优先）或原图 → 写两列与 item 状态。
/// 每张一个短事务，不整段持有锁（DESIGN §3.3）。
fn process_one(conn: &Connection, photo_id: &str, thumb_dir: &Path) -> Result<OneOutcome, String> {
    // 原图路径（缩略图缺失/损坏时的回退源）；missing → skipped
    let orig: Option<String> = conn
        .query_row(
            "SELECT f.path FROM photos p \
             JOIN files f ON f.id = p.primary_file_id \
             WHERE p.id = ?1",
            params![photo_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| format!("主色回填失败: {e}"))?;
    let orig = match orig {
        Some(p) => p,
        None => {
            set_item(conn, photo_id, "skipped", None, "原图记录缺失")?;
            return Ok(OneOutcome::Skipped);
        }
    };
    let orig_path = Path::new(&orig);
    if !orig_path.exists() {
        set_item(conn, photo_id, "skipped", None, "原图不存在")?;
        return Ok(OneOutcome::Skipped);
    }

    // 缩略图优先，失败回退原图；两路都失败 → failed
    let thumb_path = thumb_dir.join(format!("{}.jpg", photo_id));
    let computed = if thumb_path.exists() {
        from_path(&thumb_path).or_else(|_| from_path(orig_path))
    } else {
        from_path(orig_path)
    };
    let (hex, bucket) = match computed {
        Ok(v) => v,
        Err(e) => {
            let msg: String = e.chars().take(ERROR_MSG_MAX).collect();
            set_item(conn, photo_id, "failed", None, &msg)?;
            return Ok(OneOutcome::Failed);
        }
    };

    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE photos SET dominant_color=?1, color_bucket=?2, color_version=?3 WHERE id=?4",
        params![hex, bucket, COLOR_VERSION, photo_id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE color_backfill_items SET status='done', attempts=attempts+1, \
         error_msg=NULL, updated_at=?2 WHERE photo_id=?1",
        params![photo_id, now_iso()],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(OneOutcome::Done)
}

/// 更新 item 状态（skipped/failed 终态与错误信息）。
fn set_item(
    conn: &Connection,
    photo_id: &str,
    status: &str,
    _attempts: Option<i64>,
    error_msg: &str,
) -> Result<(), String> {
    conn.execute(
        "UPDATE color_backfill_items SET status=?2, attempts=attempts+1, \
         error_msg=?3, updated_at=?4 WHERE photo_id=?1",
        params![photo_id, status, error_msg, now_iso()],
    )
    .map_err(|e| format!("主色回填失败: {e}"))?;
    Ok(())
}

/// 回填主流程（I4/I5）。
///
/// `is_cancelled` 每张前检查；取消只停循环、pending 保留（红线：取消不是删除）。
/// `limit` 非法（<1 或 >2000）直接 Err，零副作用。
pub fn backfill_colors(
    conn: &Connection,
    limit: i64,
    retry_failed: bool,
    is_cancelled: &dyn Fn() -> bool,
    thumb_dir: &Path,
) -> Result<ColorBackfillResult, String> {
    if limit < 1 || limit > MAX_LIMIT {
        return Err(format!("limit 必须在 1 到 {MAX_LIMIT} 之间"));
    }
    ensure_items(conn)?;

    let mut processed = 0i64;
    let mut skipped = 0i64;
    let mut failed = 0i64;
    let mut cancelled = false;

    while processed + skipped + failed < limit {
        if is_cancelled() {
            cancelled = true;
            break;
        }
        let Some(photo_id) = next_item(conn, retry_failed)? else {
            break;
        };
        match process_one(conn, &photo_id, thumb_dir)? {
            OneOutcome::Done => processed += 1,
            OneOutcome::Skipped => skipped += 1,
            OneOutcome::Failed => failed += 1,
        }
    }

    Ok(ColorBackfillResult {
        processed,
        skipped,
        failed,
        cancelled,
        remaining: remaining(conn)?,
    })
}

/// 报告（sync 只读）：总量/已上色/剩余/色桶分布。
pub fn color_report(conn: &Connection) -> Result<ColorReport, String> {
    let total: i64 = conn
        .query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0))
        .map_err(|e| format!("主色回填失败: {e}"))?;
    let with_color: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM photos WHERE dominant_color IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .map_err(|e| format!("主色回填失败: {e}"))?;
    let mut by_bucket = BTreeMap::new();
    let mut stmt = conn
        .prepare(
            "SELECT color_bucket, COUNT(*) FROM photos \
             WHERE color_bucket IS NOT NULL GROUP BY color_bucket",
        )
        .map_err(|e| format!("主色回填失败: {e}"))?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(|e| format!("主色回填失败: {e}"))?;
    for row in rows {
        let (k, v) = row.map_err(|e| format!("主色回填失败: {e}"))?;
        by_bucket.insert(k, v);
    }
    Ok(ColorReport {
        total,
        with_color,
        remaining: remaining(conn)?,
        by_bucket,
    })
}

#[cfg(test)]
mod backfill_tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    struct TempDir(std::path::PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("lumina-color-{tag}-{}", ulid::Ulid::new()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// 造库 + n 张真实 PNG（内容唯一），并建 files/primary_file_id。
    /// `missing` 指定的下标写 files 行但磁盘无文件；`corrupt` 指定的下标写非图片字节。
    fn fixture(
        tag: &str,
        n: u32,
        missing: &[u32],
        corrupt: &[u32],
    ) -> (Connection, TempDir, std::path::PathBuf) {
        let dir = TempDir::new(tag);
        let thumb_dir = dir.0.join("thumbs");
        std::fs::create_dir_all(&thumb_dir).unwrap();
        let conn = Connection::open_in_memory().unwrap();
        crate::db::run_migrations(&conn).unwrap();

        for i in 0..n {
            let path = dir.0.join(format!("p{i:03}.png"));
            if corrupt.contains(&i) {
                std::fs::write(&path, b"not an image at all").unwrap();
            } else if !missing.contains(&i) {
                // 内容唯一 → 不同 content_hash，避免去重复用同一 photo_id
                let img = image::RgbImage::from_pixel(
                    64,
                    64,
                    image::Rgb([(i * 13 % 256) as u8, (i * 7 % 256) as u8, (i * 3 + 40) as u8]),
                );
                img.save(&path).unwrap();
            }
            let photo_id = format!("ph{i:03}");
            let file_id = format!("fi{i:03}");
            let path_str = path.to_string_lossy().to_string();
            conn.execute(
                "INSERT INTO photos (id, content_hash, created_at, updated_at) \
                 VALUES (?1, ?1, 't', 't')",
                params![photo_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type) \
                 VALUES (?1, ?2, ?3, 1, 't', 'png')",
                params![file_id, photo_id, path_str],
            )
            .unwrap();
            conn.execute(
                "UPDATE photos SET primary_file_id=?1 WHERE id=?2",
                params![file_id, photo_id],
            )
            .unwrap();
        }
        (conn, dir, thumb_dir)
    }

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    /// I4：20 张（18 正常 + 1 missing + 1 损坏）计数和 = 20，重复调用不重做成功项
    /// （TC-I4a + TC-I4b）。
    #[test]
    fn backfill_colors_counts_every_photo() {
        let (conn, _dir, thumb_dir) = fixture("i4", 20, &[7], &[13]);
        let no_cancel = || false;

        let r = backfill_colors(&conn, 200, false, &no_cancel, &thumb_dir).unwrap();
        assert_eq!(r.processed, 18, "18 张正常应成功");
        assert_eq!(r.skipped, 1, "1 张 missing 应 skipped");
        assert_eq!(r.failed, 1, "1 张损坏应 failed");
        assert_eq!(
            r.processed + r.skipped + r.failed,
            20,
            "计数和应等于总数 20"
        );
        assert!(!r.cancelled, "未取消");
        // failed attempts=1 < 3 仍可重试 → remaining=1；skipped 是终态不计
        assert_eq!(r.remaining, 1, "损坏项仍可重试");

        // 重复调用：成功项已 done 不再选中 → processed=0
        let r2 = backfill_colors(&conn, 200, false, &no_cancel, &thumb_dir).unwrap();
        assert_eq!(r2.processed, 0, "成功项不应重做");
        assert_eq!(r2.skipped, 0, "skipped 是终态不重选");
        assert_eq!(r2.failed, 0, "retryFailed=false 时不重试 failed");
        assert_eq!(r2.remaining, 1, "remaining 保持");

        // retryFailed=true：本轮会把 failed 一直重试到 attempts=3（终止条件）
        let r3 = backfill_colors(&conn, 200, true, &no_cancel, &thumb_dir).unwrap();
        assert_eq!(r3.failed, 2, "损坏项本轮重试两次（attempts 1→3）");
        assert_eq!(r3.remaining, 0, "attempts=3 达上限，remaining 归零");

        // 报告：18 张有主色
        let rep = color_report(&conn).unwrap();
        assert_eq!(rep.total, 20);
        assert_eq!(rep.with_color, 18, "18 张正常图应有主色");
        let bucket_sum: i64 = rep.by_bucket.values().sum();
        assert_eq!(bucket_sum, 18, "色桶分布之和应等于 with_color");
    }

    /// I5：取消后 pending 保留，再次调用从剩余项继续；remaining 最终归零
    /// （TC-I5，100 张 + 可控取消）。
    #[test]
    fn backfill_colors_cancel_and_resume() {
        let (conn, _dir, thumb_dir) = fixture("i5", 100, &[], &[]);

        // 取消信号：前 30 张放行，之后置位（模拟用户点取消）
        let ticks = Rc::new(Cell::new(0));
        let t2 = ticks.clone();
        let cancel_after_30 = move || {
            t2.set(t2.get() + 1);
            t2.get() > 30
        };

        let r = backfill_colors(&conn, 200, false, &cancel_after_30, &thumb_dir).unwrap();
        assert!(r.cancelled, "应报告取消");
        assert_eq!(r.processed, 30, "取消前处理 30 张");
        assert_eq!(r.remaining, 70, "pending 保留 70 张");
        let pending = count(&conn, "SELECT COUNT(*) FROM color_backfill_items WHERE status='pending'");
        assert_eq!(pending, 70, "取消不删除 pending 项");

        // 续跑：无取消信号，从剩余 70 张继续
        let no_cancel = || false;
        let r2 = backfill_colors(&conn, 200, false, &no_cancel, &thumb_dir).unwrap();
        assert!(!r2.cancelled);
        assert_eq!(r2.processed, 70, "续跑处理剩余 70 张");
        assert_eq!(r2.remaining, 0, "最终 remaining 归零");

        let done = count(&conn, "SELECT COUNT(*) FROM color_backfill_items WHERE status='done'");
        assert_eq!(done, 100, "100 张全部 done");
        let rep = color_report(&conn).unwrap();
        assert_eq!(rep.with_color, 100, "覆盖率 100%");
        assert_eq!(rep.remaining, 0);
    }

    /// limit 非法 → Err 且零副作用（CONTRACT §3）。
    #[test]
    fn backfill_rejects_bad_limit() {
        let (conn, _dir, thumb_dir) = fixture("limit", 3, &[], &[]);
        let no_cancel = || false;
        let err = backfill_colors(&conn, 0, false, &no_cancel, &thumb_dir).unwrap_err();
        assert!(err.contains("limit 必须在 1 到 2000 之间"), "实际: {err}");
        let err = backfill_colors(&conn, 2001, false, &no_cancel, &thumb_dir).unwrap_err();
        assert!(err.contains("limit 必须在 1 到 2000 之间"), "实际: {err}");
        // 零副作用：items 表未初始化
        let n = count(&conn, "SELECT COUNT(*) FROM color_backfill_items");
        assert_eq!(n, 0, "limit 非法不得初始化 items");
    }
}
