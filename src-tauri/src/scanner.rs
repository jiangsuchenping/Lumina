//! 扫描核心：目录遍历 + 增量比对 + 入库 + 缩略图生成。
//! 红线：只读原图，绝不移动/重命名/删除（ADR-006）。

use crate::exif_reader;
use crate::hash;
use crate::thumbnail::Thumbnailer;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

#[cfg(test)]
use crate::db;
#[cfg(test)]
use std::path::PathBuf;

/// 支持的图片扩展名（阶段 1 先覆盖常见格式，RAW/HEIC 阶段 2 接 LibRaw/libheif）
pub const IMAGE_EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "bmp", "webp", "tiff", "tif",
];

/// 复位中断的扫描状态。
///
/// ⚠️ 当前 `scan_state` 表从未被写入（P0-6 才会开始写），所以这个函数是**空操作**。
/// 保留启动序列里的调用位置，P0-6 落地时只需填实函数体，不必再改启动流程。
pub fn reset_stale_scan_state(conn: &Connection) -> Result<usize, String> {
    let _ = conn;
    Ok(0)
}

/// 扫描进度回调：scanned=已遍历, indexed=新入库, skipped=未变化。
/// 显式生命周期的 trait object：回调同步执行、不跨线程存储，None 时无需类型推断。
pub fn scan_root<'a>(
    conn: &Connection,
    root: &Path,
    thumb_dir: &Path,
    engine: &dyn Thumbnailer,
    on_progress: Option<&'a dyn Fn(usize, usize, usize)>,
) -> (usize, usize, usize) {
    scan_root_with_excludes(conn, root, thumb_dir, engine, &[], on_progress)
}

/// 带排除目录的扫描。excludes 中的路径（及子路径）整棵子树跳过。
pub fn scan_root_with_excludes<'a>(
    conn: &Connection,
    root: &Path,
    thumb_dir: &Path,
    engine: &dyn Thumbnailer,
    excludes: &[String],
    on_progress: Option<&'a dyn Fn(usize, usize, usize)>,
) -> (usize, usize, usize) {
    let mut added = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let root_id = ensure_root(conn, root);

    std::fs::create_dir_all(thumb_dir).ok();

    // 缩略图目录若落在扫描根目录下必须排除，否则扫描过程中生成的缩略图会被自索引。
    // 用完整路径而非目录名匹配，避免误伤用户同名的普通目录。
    let mut effective_excludes: Vec<String> = excludes.to_vec();
    effective_excludes.push(thumb_dir.to_string_lossy().to_string());

    let walker = walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            // 跳过隐藏目录与已知缓存目录名
            if e.depth() > 0 {
                let name = e.file_name().to_string_lossy();
                if name.starts_with('.') || name == "node_modules" || name == "lumina-thumbs" {
                    return false;
                }
            }
            // 用户排除目录 + 缩略图目录：命中即整棵子树跳过
            if is_excluded(e.path(), &effective_excludes) {
                return false;
            }
            true
        });

    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => {
                errors += 1;
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !is_image(path) {
            continue;
        }

        match index_one(conn, path, thumb_dir, engine) {
            Ok(true) => added += 1,
            Ok(false) => skipped += 1,
            Err(e) => {
                errors += 1;
                eprintln!("[scan] 跳过 {}: {}", path.display(), e);
            }
        }

        let total = added + skipped + errors;
        if let Some(cb) = on_progress {
            if total % 20 == 0 {
                cb(added + skipped + errors, added, skipped);
            }
        }
    }

    // 标记本次扫描完成（集中写一次 last_scan_at）
    let now = now_iso();
    let _ = conn.execute(
        "UPDATE scan_roots SET last_scan_at=?1 WHERE id=?2",
        params![now, root_id],
    );
    mark_missing_files(conn, &root_id);

    if let Some(cb) = on_progress {
        cb(added + skipped + errors, added, skipped);
    }
    (added, skipped, errors)
}

/// 判断单文件是否变化并入库。返回 Ok(true)=新增/更新, Ok(false)=未变化跳过。
fn index_one(
    conn: &Connection,
    path: &Path,
    thumb_dir: &Path,
    engine: &dyn Thumbnailer,
) -> Result<bool, String> {
    let path_str = path.to_string_lossy().to_string();
    let mtime = mtime_iso(path)?;
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len() as i64;

    // 快速路径：path + mtime + size 未变 → 跳过（避免重复算 SHA256）
    let unchanged: Option<i64> = conn
        .query_row(
            "SELECT size_bytes FROM files WHERE path=?1 AND mtime=?2",
            params![path_str, mtime],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if unchanged == Some(size) {
        // 文件仍在（本次扫描已见到）：重置 is_missing，保证 mark_missing_files
        // 只把真正消失的文件标为缺失（快路径跳过的文件不会走下面的 ON CONFLICT 分支）
        let _ = conn.execute(
            "UPDATE files SET is_missing=0 WHERE path=?1",
            params![path_str],
        );
        return Ok(false);
    }

    // 内容哈希 = 文件身份。同一张照片多个副本 → 复用 photo_id
    let hash = hash::file_sha256(path).map_err(|e| e.to_string())?;
    let meta = exif_reader::read_meta(path);

    // unchecked_transaction 接受 &Connection：外层 AppState 的 Mutex 已保证单写者，
    // 这里不需要不可变借用检查（sqlite 自身在事务期间独占写锁）。
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let photo_id: String = tx
        .query_row(
            "SELECT id FROM photos WHERE content_hash=?1",
            params![hash],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| ulid::Ulid::new().to_string());

    let now = now_iso();
    if tx
        .query_row("SELECT 1 FROM photos WHERE id=?1", params![photo_id], |_| Ok(()))
        .optional()
        .map_err(|e| e.to_string())?
        .is_none()
    {
        let taken = meta.taken_at.as_deref().unwrap_or(&now);
        let display = path.file_name().map(|n| n.to_string_lossy().to_string());
        tx.execute(
            "INSERT INTO photos (id, content_hash, display_name, width, height, taken_at, \
             latitude, longitude, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)",
            params![
                photo_id, hash, display, meta.width, meta.height, taken,
                meta.latitude, meta.longitude, now
            ],
        )
        .map_err(|e| e.to_string())?;

        tx.execute(
            "INSERT INTO metadata (photo_id, exif_json, camera_make, camera_model, lens_model, \
             aperture, shutter, iso, focal_length) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                photo_id, meta.to_json(), meta.camera_make, meta.camera_model, meta.lens_model,
                meta.aperture, meta.shutter, meta.iso, meta.focal_length
            ],
        )
        .map_err(|e| e.to_string())?;
    }

    // 文件记录：路径唯一，已存在则更新 mtime/size（内容可能变了）
    let file_id = ulid::Ulid::new().to_string();
    let file_type = extension(path).unwrap_or("unknown").to_lowercase();
    tx.execute(
        "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type, indexed_at) \
         VALUES (?1,?2,?3,?4,?5,?6,?7) \
         ON CONFLICT(path) DO UPDATE SET mtime=excluded.mtime, size_bytes=excluded.size_bytes, \
         is_missing=0, indexed_at=excluded.indexed_at",
        params![file_id, photo_id, path_str, size, mtime, file_type, now],
    )
    .map_err(|e| e.to_string())?;

    // 主文件指针：首张照片指向自己
    tx.execute(
        "UPDATE photos SET primary_file_id=COALESCE(primary_file_id, ?1), updated_at=?2 WHERE id=?3",
        params![file_id, now, photo_id],
    )
    .map_err(|e| e.to_string())?;

    tx.commit().map_err(|e| e.to_string())?;

    // 缩略图在事务外生成（IO 密集，不阻塞 DB 锁）；生成成功才写记录，
    // 失败不写（避免 DB 谎报"有缩略图"导致前端永远拿不到文件）
    let thumb_path = thumb_dir.join(format!("{}.jpg", photo_id));
    if !thumb_path.exists() && engine.generate(path, &thumb_path, 400).is_ok() {
        let _ = conn.execute(
            "INSERT OR REPLACE INTO thumbnails (photo_id, size, path, generated_at) \
             VALUES (?1, 'medium', ?2, ?3)",
            params![photo_id, thumb_path.to_string_lossy().to_string(), now_iso()],
        );
    }
    Ok(true)
}

/// 确保 scan_roots 有记录，返回其 id
fn ensure_root(conn: &Connection, root: &Path) -> String {
    let path = root.to_string_lossy().to_string();
    let id = ulid::Ulid::new().to_string();
    let now = now_iso();
    let _ = conn.execute(
        "INSERT OR IGNORE INTO scan_roots (id, path, created_at) VALUES (?1,?2,?3)",
        params![id, path, now],
    );
    conn.query_row("SELECT id FROM scan_roots WHERE path=?1", params![path], |r| r.get(0))
        .unwrap_or(id)
}

/// 扫描后标记消失的文件（不删除记录，只置 is_missing，符合可抛弃原则）
fn mark_missing_files(conn: &Connection, root_id: &str) {
    let root_path: Option<String> = conn
        .query_row("SELECT path FROM scan_roots WHERE id=?1", params![root_id], |r| r.get(0))
        .optional()
        .ok()
        .flatten();
    if let Some(prefix) = root_path {
        let _ = conn.execute(
            "UPDATE files SET is_missing=1 WHERE is_missing=0 AND path LIKE ?1",
            params![format!("{}%", prefix.trim_end_matches(['/', '\\']))],
        );
    }
}

/// 列出照片（按拍摄时间倒序，分页），供 Vue 网格浏览
pub fn list_photos(conn: &Connection, limit: i64, offset: i64) -> Vec<serde_json::Value> {
    let mut stmt = match conn.prepare(
        "SELECT p.id, p.display_name, p.taken_at, p.width, p.height, \
                (SELECT path FROM thumbnails WHERE photo_id=p.id AND size='medium') AS thumb_path, \
                (SELECT path FROM files WHERE photo_id=p.id AND role='primary' LIMIT 1) AS file_path \
         FROM photos p ORDER BY p.taken_at DESC LIMIT ?1 OFFSET ?2",
    ) {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    let rows = stmt.query_map(params![limit, offset], |r| {
        Ok(serde_json::json!({
            "id": r.get::<_, String>(0)?,
            "name": r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            "takenAt": r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            "width": r.get::<_, Option<i64>>(3)?.unwrap_or(0),
            "height": r.get::<_, Option<i64>>(4)?.unwrap_or(0),
            "thumbPath": r.get::<_, Option<String>>(5)?.unwrap_or_default(),
            "filePath": r.get::<_, Option<String>>(6)?.unwrap_or_default(),
        }))
    });
    match rows {
        Ok(iter) => iter.filter_map(|r| r.ok()).collect(),
        Err(_) => vec![],
    }
}

/// 统计信息（照片数、文件数、带缩略图数）
pub fn stats(conn: &Connection) -> serde_json::Value {
    let photos: i64 = conn.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap_or(0);
    let files: i64 = conn.query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0)).unwrap_or(0);
    let thumbs: i64 = conn.query_row("SELECT COUNT(*) FROM thumbnails", [], |r| r.get(0)).unwrap_or(0);
    let roots: i64 = conn.query_row("SELECT COUNT(*) FROM scan_roots", [], |r| r.get(0)).unwrap_or(0);
    serde_json::json!({ "photos": photos, "files": files, "thumbnails": thumbs, "roots": roots })
}

/// 路径规范化为可比较的字符串：统一分隔符、Windows 下忽略大小写。
/// 不做 canonicalize（排除目录可能已不存在，且符号链接不跟随）。
fn normalize_for_compare(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let compressed: String = {
        let mut last = '\0';
        let mut out = String::with_capacity(raw.len());
        for ch in raw.chars() {
            if ch == '/' && last == '/' { continue; }
            out.push(ch);
            last = ch;
        }
        out.trim_end_matches('/').to_string()
    };
    if cfg!(windows) { compressed.to_lowercase() } else { compressed }
}

/// 判断 path 是否落在任一排除目录内（等于或为其子路径）。
/// 组件边界判断，避免 /photos/2024 误伤 /photos/202405。
pub fn is_excluded(path: &Path, excludes: &[String]) -> bool {
    if excludes.is_empty() {
        return false;
    }
    let target = normalize_for_compare(path);
    excludes.iter().any(|ex| {
        let base = normalize_for_compare(Path::new(ex));
        if base.is_empty() {
            return false;
        }
        target == base || target.starts_with(&format!("{}/", base))
    })
}

/// 从数据库读取全部排除目录路径
pub fn list_excludes(conn: &Connection) -> Vec<String> {
    let mut stmt = match conn.prepare("SELECT path FROM scan_excludes ORDER BY path") {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    stmt.query_map([], |r| r.get::<_, String>(0))
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
}

fn is_image(path: &Path) -> bool {
    extension(path).map(|e| IMAGE_EXTS.contains(&e.to_lowercase().as_str())).unwrap_or(false)
}

fn extension(path: &Path) -> Option<&str> {
    path.extension().and_then(|e| e.to_str())
}

fn mtime_iso(path: &Path) -> Result<String, String> {
    let mtime = std::fs::metadata(path)
        .map_err(|e| e.to_string())?
        .modified()
        .map_err(|e| e.to_string())?;
    let dt: chrono::DateTime<chrono::Utc> = mtime.into();
    Ok(dt.to_rfc3339())
}

fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thumbnail::RustThumbnailer;
    use image::DynamicImage;

    fn fixture_dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("lumina-scan-test-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn scan_indexes_and_is_incremental() {
        let dir = fixture_dir();
        let img_dir = dir.join("photos");
        let thumb_dir = dir.join("thumbs");
        std::fs::create_dir_all(&img_dir).unwrap();

        // 造 3 张真实 PNG（不同内容）
        for i in 0..3 {
            DynamicImage::new_rgb8(100 + i * 10, 80)
                .save(img_dir.join(format!("p{}.png", i)))
                .unwrap();
        }
        // 非图片应被忽略
        std::fs::write(img_dir.join("note.txt"), "hello").unwrap();

        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        let engine = RustThumbnailer;

        let (added, _skipped, errors) = scan_root(&conn, &img_dir, &thumb_dir, &engine, None);
        assert_eq!(added, 3, "首次应入库 3 张");
        assert_eq!(errors, 0);
        assert_eq!(stats(&conn)["photos"], 3);
        assert_eq!(stats(&conn)["thumbnails"], 3);

        // 二次扫描应全部跳过（增量）
        let (added2, skipped2, _) = scan_root(&conn, &img_dir, &thumb_dir, &engine, None);
        assert_eq!(added2, 0, "二次扫描不应重复入库");
        assert_eq!(skipped2, 3);

        let list = list_photos(&conn, 10, 0);
        assert_eq!(list.len(), 3);
        assert!(list[0].get("id").is_some());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn excludes_skip_subtree_without_prefix_false_positive() {
        // 路径边界：排除 2024 不应误伤 202405
        assert!(is_excluded(Path::new("D:/photos/2024/a.jpg"), &["D:/photos/2024".into()]));
        assert!(is_excluded(Path::new("D:\\photos\\2024\\sub\\a.jpg"), &["D:/photos/2024".into()]));
        assert!(!is_excluded(Path::new("D:/photos/202405/a.jpg"), &["D:/photos/2024".into()]));
        assert!(!is_excluded(Path::new("D:/photos/2023/a.jpg"), &["D:/photos/2024".into()]));
        assert!(!is_excluded(Path::new("D:/photos/a.jpg"), &[]));
    }

    #[test]
    fn scan_respects_excluded_directories() {
        let dir = fixture_dir();
        let keep = dir.join("keep");
        let skip = dir.join("skip");
        let thumbs = dir.join("thumbs");
        std::fs::create_dir_all(&keep).unwrap();
        std::fs::create_dir_all(&skip).unwrap();
        DynamicImage::new_rgb8(30, 30).save(keep.join("a.png")).unwrap();
        DynamicImage::new_rgb8(40, 40).save(keep.join("b.png")).unwrap();
        DynamicImage::new_rgb8(50, 50).save(skip.join("c.png")).unwrap();

        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        let excludes = vec![skip.to_string_lossy().to_string()];
        let engine = RustThumbnailer;
        let (added, _, errors) =
            scan_root_with_excludes(&conn, &dir, &thumbs, &engine, &excludes, None);

        assert_eq!(errors, 0);
        assert_eq!(added, 2, "排除目录里的照片不应入库");
        assert_eq!(stats(&conn)["photos"], 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn list_excludes_reads_from_db() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        conn.execute(
            "INSERT INTO scan_excludes (id, path, created_at) VALUES ('e1','/tmp/ex','t')",
            [],
        )
        .unwrap();
        assert_eq!(list_excludes(&conn), vec!["/tmp/ex".to_string()]);
    }

    #[test]
    fn duplicate_content_reuses_photo() {
        let dir = fixture_dir();
        let img_dir = dir.join("photos");
        std::fs::create_dir_all(&img_dir).unwrap();

        let bytes = {
            let mut buf = Vec::new();
            DynamicImage::new_rgb8(50, 50).write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png).unwrap();
            buf
        };
        std::fs::write(img_dir.join("a.png"), &bytes).unwrap();
        std::fs::write(img_dir.join("copy.png"), &bytes).unwrap();

        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        let engine = RustThumbnailer;
        scan_root(&conn, &img_dir, &dir.join("thumbs"), &engine, None);

        assert_eq!(stats(&conn)["photos"], 1, "相同内容应复用同一 photo");
        assert_eq!(stats(&conn)["files"], 2, "但保留两个文件路径");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
