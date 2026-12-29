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
    crate::log_info!(
        "[scan] 开始 root={} excludes={} thumb_dir={}",
        root.display(),
        excludes.len(),
        thumb_dir.display()
    );
    let root_id = ensure_root(conn, root);

    // P1-19 修复：先集中标缺失，再由 walk 中 index_one 逐个重置「本次见到的」文件。
    // 旧实现反过来了（walk 后 mark），导致扫描结束时根下所有存在文件都被误标 is_missing=1。
    mark_missing_files(conn, &root_id);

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
                crate::log_warn!("[scan] 跳过 {}: {}", path.display(), e);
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

    if let Some(cb) = on_progress {
        cb(added + skipped + errors, added, skipped);
    }
    crate::log_info!(
        "[scan] 结束 root={} added={} skipped={} errors={}",
        root.display(),
        added,
        skipped,
        errors
    );
    (added, skipped, errors)
}

/// 判断单文件是否变化并入库。返回 Ok(true)=新增/更新, Ok(false)=未变化/非图片跳过。
///
/// `pub(crate)`：文件监听（P0-6 `watcher::flush`）复用同一份入库逻辑，**不复制**。
pub(crate) fn index_one(
    conn: &Connection,
    path: &Path,
    thumb_dir: &Path,
    engine: &dyn Thumbnailer,
) -> Result<bool, String> {
    let t0 = std::time::Instant::now();
    let path_str = path.to_string_lossy().to_string();
    let mtime = mtime_iso(path)?;
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len() as i64;

    // 白名单收口在这里：scan_root 的 walk 循环已经挡过一道，但 watcher 的 Upsert
    // 分支是直接调本函数（notify 事件不带目录遍历），漏挡会让浏览器下载中的
    // `.crdownload`/`.part` 也建成照片，且文件消失后留下永远失败的索引任务。
    if !is_image(path) {
        return Ok(false);
    }

    // 此前标记缺失、现在又读得到 = 文件回来了（下载完成/网盘重新同步/从回收站还原）。
    // 必须解除入队闸门，否则这张照片从此不再被索引（红线 2：索引要能从原图重建）。
    let back_again: Option<String> = conn
        .query_row(
            "SELECT photo_id FROM files WHERE path=?1 AND is_missing=1",
            params![path_str],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(lost) = back_again {
        match crate::jobs::reset_abandoned_jobs(conn, &lost) {
            Ok(n) if n > 0 => crate::log_info!("[scan] {} 重新出现，解除 {} 个已放弃任务", path_str, n),
            Ok(_) => {}
            Err(e) => crate::log_warn!("[scan] 解除已放弃任务失败 {}: {}", path_str, e),
        }
    }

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

    // 文件记录：路径唯一，已存在则更新 mtime/size，并把 photo_id 重指到本次内容
    // 对应的照片——同路径被覆盖成不同内容时，按 content_hash 查到的是新照片行，
    // 若不重指 photo_id，新照片会变成零 file 行的孤儿（任务永久报「没有主文件
    // 路径」），旧行还留着过期的 content_hash（真机 TC-B3，2026-12-09）。
    let prev_owner: Option<String> = tx
        .query_row(
            "SELECT photo_id FROM files WHERE path=?1",
            params![path_str],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let new_file_id = ulid::Ulid::new().to_string();
    let file_type = extension(path).unwrap_or("unknown").to_lowercase();
    tx.execute(
        "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type, indexed_at) \
         VALUES (?1,?2,?3,?4,?5,?6,?7) \
         ON CONFLICT(path) DO UPDATE SET photo_id=excluded.photo_id, mtime=excluded.mtime, \
         size_bytes=excluded.size_bytes, is_missing=0, indexed_at=excluded.indexed_at",
        params![new_file_id, photo_id, path_str, size, mtime, file_type, now],
    )
    .map_err(|e| e.to_string())?;
    // 冲突时真身是已有行（新 id 被 ON CONFLICT 丢弃）：主文件指针必须用真实 id
    let file_id: String = tx
        .query_row(
            "SELECT id FROM files WHERE path=?1",
            params![path_str],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;

    // 文件移交给别的照片后：旧照片若再无文件行 → 整行删除（索引可抛弃，附属表
    // 级联清理，磁盘缩略图尽力删除）；若同内容还在别的路径则保留，并纠正可能
    // 被移走的主文件指针。
    if let Some(prev) = prev_owner.filter(|p| p != &photo_id) {
        let remaining: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM files WHERE photo_id=?1",
                params![prev],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if remaining == 0 {
            tx.execute("DELETE FROM photos WHERE id=?1", params![prev])
                .map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(thumb_dir.join(format!("{}.jpg", prev)));
        } else {
            let points_away: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM photos WHERE id=?1 AND primary_file_id=?2",
                    params![prev, file_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            if points_away > 0 {
                let fallback: Option<String> = tx
                    .query_row(
                        "SELECT id FROM files WHERE photo_id=?1 ORDER BY is_missing, id LIMIT 1",
                        params![prev],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?;
                if let Some(fb) = fallback {
                    tx.execute(
                        "UPDATE photos SET primary_file_id=?1, updated_at=?2 WHERE id=?3",
                        params![fb, now, prev],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }
    }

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

    // 主色（P1-3）：缩略图优先，失败回退原图；两路都失败只不写颜色，
    // 不影响照片入库（与缩略图同策略）。只在新照片/内容变化时走到这里
    // （未变化的快速路径已在上面 return），回填命令负责存量。
    let tc = std::time::Instant::now();
    let color_src = crate::dominant_color::from_path(&thumb_path)
        .or_else(|_| crate::dominant_color::from_path(path));
    if let Ok((hex, bucket)) = color_src {
        let _ = conn.execute(
            "UPDATE photos SET dominant_color=?1, color_bucket=?2, color_version=?3 WHERE id=?4",
            params![hex, bucket, crate::dominant_color::COLOR_VERSION, photo_id],
        );
    }
    crate::log_duration!("color_one", tc, "photo={}", photo_id);

    // 感知哈希（重复/相似检测）：只算一次，已存在则不重算（缩略图生成已够重）
    ensure_phash(conn, &photo_id, path);
    crate::log_duration!("index_one", t0, "photo={}", photo_id);
    Ok(true)
}

/// 为一张照片补算 64bit pHash 并写入 image_hashes（幂等：已有 phash_v1 直接跳过）。
/// 失败只记日志，不影响入库结果——感知哈希只是附加索引，不是照片身份。
pub(crate) fn ensure_phash(conn: &Connection, photo_id: &str, path: &Path) -> bool {
    let known: bool = conn
        .query_row(
            "SELECT 1 FROM image_hashes WHERE photo_id=?1 AND algorithm='phash_v1'",
            params![photo_id],
            |_| Ok(true),
        )
        .unwrap_or(false);
    if known {
        return false;
    }
    match crate::perceptual_hash::phash(path) {
        Ok(h) => {
            let wrote = conn
                .execute(
                    "INSERT OR REPLACE INTO image_hashes (photo_id, algorithm, hash, created_at) \
                     VALUES (?1, 'phash_v1', ?2, ?3)",
                    params![photo_id, h.as_slice(), now_iso()],
                )
                .is_ok();
            crate::log_debug!("[phash] 计算 photo={} path={} 写入={}", photo_id, path.display(), wrote);
            wrote
        }
        Err(e) => {
            crate::log_warn!("[phash] 计算失败 photo={} path={}: {}", photo_id, path.display(), e);
            false
        }
    }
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
    if let Some(root_path) = root_path {
        // 用「目录前缀 + 下一字符必须是分隔符」精确判定归属，避免 LIKE 通配误伤：
        // 旧写法 path LIKE '<root>%' 会把兄弟目录（Photos 误伤 Photos2）以及路径里
        // 的 _ / %（My_Photos 通配 MyXPhotos）一并标缺失。改用字符串精确前缀比较：
        // ① substr(path,1,length(root)) = root —— 前缀逐字符相等，_/% 不再当通配
        // ② 紧跟 root 的下一个字符必须是 / 或 \ —— 排除 Photos2 这类前缀同名的兄弟
        let prefix = root_path.trim_end_matches(['/', '\\']);
        if prefix.is_empty() {
            // 根就是文件系统根（trim 后为空）：无法用目录前缀判定，保守跳过，
            // 避免把全部文件误标缺失。
            return;
        }
        let changed = conn
            .execute(
                "UPDATE files SET is_missing=1 WHERE is_missing=0 \
                 AND substr(path, 1, length(?1)) = ?1 \
                 AND substr(path, length(?1) + 1, 1) IN ('/', '\\')",
                params![prefix],
            )
            .unwrap_or_else(|e| {
                crate::log_error!("标缺失失败 root={} prefix={}: {}", root_id, prefix, e);
                0
            });
        // 开发阶段留现场：扫描后到底标了多少文件为缺失（266 项异常的定位关键）
        crate::log_info!(
            "mark_missing root={} path={} prefix={} 标记 {} 个文件为缺失",
            root_id,
            root_path,
            prefix,
            changed
        );
    }
}

/// 单文件标缺失（DESIGN §4.2）。监听收到 `Delete` 事件时用——只置 `is_missing=1`，
/// **不删记录**（可抛弃原则：盘可能是临时拔了，记录留着等它回来复用 photo_id）。
///
/// `pub(crate)`：供 P0-6 `watcher::flush` 调用。
pub(crate) fn mark_one_missing(conn: &Connection, path: &Path) {
    let path_str = path.to_string_lossy().to_string();
    let _ = conn.execute(
        "UPDATE files SET is_missing = 1 WHERE path = ?1 AND is_missing = 0",
        params![path_str],
    );
}

/// 启动对账：把「仍标着缺失、但文件其实在盘上」的记录恢复为 `is_missing=0`。
///
/// 为什么需要（2026-12-03）：发布版实测出现 266 个文件全部 `is_missing=1`，
/// 而 266 个路径**全部真实存在**——缺失标记是旧扫描/监听留下的陈旧状态，
/// 与磁盘不符。SPEC §10「已知限制」承诺「应用未运行期间的变化靠启动对账兜底」，
/// 但此前只有扫描结束时的 `mark_missing_files`，没有反向恢复。本函数补上这一半。
///
/// 返回 `(cleared, still_missing)`。只做 `Path::exists()`，不读文件内容、不算哈希；
/// 266 个路径实测 <10ms。放后台线程调用，避免超大库阻塞首屏。
pub(crate) fn reconcile_missing_files(conn: &Connection) -> (usize, usize) {
    let paths: Vec<String> = {
        let mut stmt = match conn.prepare("SELECT path FROM files WHERE is_missing=1") {
            Ok(s) => s,
            Err(e) => {
                crate::log_error!("[reconcile] 查询缺失文件失败: {}", e);
                return (0, 0);
            }
        };
        let rows = stmt.query_map([], |r| r.get::<_, String>(0));
        match rows {
            Ok(rows) => rows.filter_map(|r| r.ok()).collect(),
            Err(e) => {
                crate::log_error!("[reconcile] 读取缺失文件失败: {}", e);
                return (0, 0);
            }
        }
    };
    let total = paths.len();
    let mut cleared = 0usize;
    for path in paths {
        if !std::path::Path::new(&path).exists() {
            continue;
        }
        let photo_id: Option<String> = conn
            .query_row(
                "SELECT photo_id FROM files WHERE path=?1 AND is_missing=1",
                params![path],
                |r| r.get(0),
            )
            .optional()
            .unwrap_or(None);
        match conn.execute(
            "UPDATE files SET is_missing=0 WHERE path=?1 AND is_missing=1",
            params![path],
        ) {
            Ok(0) => {}
            Ok(n) => {
                cleared += n;
                // 顺带解除入队闸门：应用在关闭期间文件回来的话不会有 watcher 事件，
                // 这里是最可靠的兜底点；不解除的话这张照片从此不再被索引。
                if let Some(pid) = photo_id {
                    match crate::jobs::reset_abandoned_jobs(conn, &pid) {
                        Ok(0) => {}
                        Ok(k) => crate::log_info!("[reconcile] {} 已回来，解除 {} 个已放弃任务", path, k),
                        Err(e) => crate::log_warn!("[reconcile] 解除已放弃任务失败 {}: {}", path, e),
                    }
                }
            }
            Err(e) => crate::log_warn!("[reconcile] 恢复 {} 失败: {}", path, e),
        }
    }
    (cleared, total.saturating_sub(cleared))
}

/// 列出照片（按拍摄时间倒序，分页），供 Vue 网格浏览
pub fn list_photos(conn: &Connection, limit: i64, offset: i64) -> Vec<serde_json::Value> {
    let visible = crate::dedupe::photo_visible_where("p");
    let file_path = crate::dedupe::visible_file_path_select("p");
    let mut stmt = match conn.prepare(&format!(
        "SELECT p.id, p.display_name, p.taken_at, p.width, p.height, \
                (SELECT path FROM thumbnails WHERE photo_id=p.id AND size='medium') AS thumb_path, \
                {file_path} AS file_path, \
                COALESCE(p.rating, 0) AS rating \
         FROM photos p WHERE {visible} ORDER BY p.taken_at DESC LIMIT ?1 OFFSET ?2",
    )) {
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
            // P1-12：SQL 已 COALESCE，这里必为 0..=5（未评分 = 0，不会是 null）
            "rating": r.get::<_, i64>(7)?,
        }))
    });
    match rows {
        Ok(iter) => iter.filter_map(|r| r.ok()).collect(),
        Err(_) => vec![],
    }
}

/// 分页返回体（契约 §2.1）。`exhausted=true` 表示 offset 已越过总数，前端应停止请求。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoPage {
    /// 与 `list_photos` 单项 key 逐字一致（id/name/takenAt/width/height/thumbPath/filePath）
    pub items: Vec<serde_json::Value>,
    pub total: i64,
    pub exhausted: bool,
}

/// 年份桶（契约 §2.1）：年、数量、该年第一张在全库中的 0 基序号。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct YearBucket {
    pub year: i64,
    pub count: i64,
    pub offset: i64,
}

/// 某年起始偏移（契约 §2.1）。`exists=false` 时前端应忽略跳转。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct YearOffset {
    pub offset: i64,
    pub exists: bool,
}

/// 分页列出照片（P0-4，`list_photos` 的增强版）。
///
/// 与 `list_photos` 的关键差异：
/// - 排序加 `id DESC` 做 tie-breaker（DESIGN §3.2）——同一秒拍摄的照片分页不重不漏；
/// - 附带 `total` 与 `exhausted`，`offset >= total` 时返回空数组 + `exhausted=true`（契约 §3）。
pub fn list_photos_page(
    conn: &Connection,
    limit: i64,
    offset: i64,
) -> Result<PhotoPage, String> {
    let visible = crate::dedupe::photo_visible_where("p");
    let file_path = crate::dedupe::visible_file_path_select("p");
    let total: i64 = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM photos p WHERE {visible}"),
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let exhausted = offset >= total;
    let items = if exhausted {
        Vec::new()
    } else {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT p.id, p.display_name, p.taken_at, p.width, p.height, \
                 (SELECT path FROM thumbnails WHERE photo_id=p.id AND size='medium') AS thumb_path, \
                 {file_path} AS file_path, \
                 COALESCE(p.rating, 0) AS rating \
                 FROM photos p WHERE {visible} \
                 ORDER BY p.taken_at DESC, p.id DESC LIMIT ?1 OFFSET ?2",
            ))
            .map_err(|e| format!("读取照片分页失败: {}", e))?;
        let rows = stmt.query_map(params![limit, offset], |r| {
            Ok(serde_json::json!({
                "id": r.get::<_, String>(0)?,
                "name": r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                "takenAt": r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                "width": r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                "height": r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                "thumbPath": r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                "filePath": r.get::<_, Option<String>>(6)?.unwrap_or_default(),
                // P1-12：SQL 已 COALESCE，这里必为 0..=5（未评分 = 0，不会是 null）
                "rating": r.get::<_, i64>(7)?,
            }))
        });
        match rows {
            Ok(iter) => iter
                .filter_map(|r| r.ok())
                .collect::<Vec<_>>(),
            Err(e) => return Err(format!("读取照片分页失败: {}", e)),
        }
    };
    Ok(PhotoPage { items, total, exhausted })
}

/// 年份桶（P0-4，`list_years`）：一次窗口函数算出 year/count/offset（DESIGN §5.1）。
///
/// offset 语义（对齐 TESTPLAN §2.1）：按 `year DESC` 累计，最上面一年 offset=0，
/// 逐项累加后最后一项 `offset + count = total`。
/// 只统计 `taken_at IS NOT NULL`（NULL 会单独成组显示成 null，必须排除）。
pub fn list_years(conn: &Connection) -> Result<Vec<YearBucket>, String> {
    let visible = crate::dedupe::photo_visible_where("p");
    let mut stmt = conn
        .prepare(&format!(
            "SELECT CAST(substr(p.taken_at, 1, 4) AS INTEGER) AS year, \
                    COUNT(*) AS cnt, \
                    SUM(COUNT(*)) OVER (ORDER BY substr(p.taken_at, 1, 4) DESC) - COUNT(*) AS offset \
             FROM photos p \
             WHERE p.taken_at IS NOT NULL AND {visible} \
             GROUP BY substr(p.taken_at, 1, 4) \
             ORDER BY year DESC",
        ))
        .map_err(|e| format!("读取年份列表失败: {}", e))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(YearBucket {
                year: r.get(0)?,
                count: r.get::<_, i64>(1)?,
                offset: r.get::<_, i64>(2)?,
            })
        })
        .map_err(|e| format!("读取年份列表失败: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取年份列表失败: {}", e))
}

/// 某年起始偏移（P0-4，`photo_offset_for_year`）。单条 `COUNT(*)`，走 `idx_photos_taken_at`。
///
/// 返回的 offset 与 `list_years` 中该年的 offset 严格一致（同按 `year DESC` 累计）：
/// "比该年晚的（年号更大的）照片总数"。`exists` 标记该年是否真有照片。
/// 年份越界（<1900 或 >2200）返回 Err（契约 §3，前端忽略本次跳转）。
pub fn photo_offset_for_year(
    conn: &Connection,
    year: i64,
) -> Result<YearOffset, String> {
    if year < 1900 || year > 2200 {
        return Err(format!("年份超出有效范围: {}", year));
    }
    let visible = crate::dedupe::photo_visible_where("p");
    let later: i64 = conn
        .query_row(
            &format!(
                "SELECT COUNT(*) FROM photos p WHERE p.taken_at IS NOT NULL \
                  AND CAST(substr(p.taken_at, 1, 4) AS INTEGER) > ?1 AND {visible}"
            ),
            params![year],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let in_year: i64 = conn
        .query_row(
            &format!(
                "SELECT COUNT(*) FROM photos p WHERE p.taken_at IS NOT NULL \
                  AND CAST(substr(p.taken_at, 1, 4) AS INTEGER) = ?1 AND {visible}"
            ),
            params![year],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok(YearOffset {
        offset: later,
        exists: in_year > 0,
    })
}

/// 统计信息（照片数、文件数、带缩略图数）
///
/// P1-6：三个计数都走统一可见性规则 —— 隐藏照片及其文件/缩略图不计入。
pub fn stats(conn: &Connection) -> serde_json::Value {
    let visible = crate::dedupe::photo_visible_where("p");
    let photos: i64 = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM photos p WHERE {visible}"),
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let files: i64 = conn
        .query_row(
            &format!(
                "SELECT COUNT(*) FROM files vf \
                 WHERE vf.dedupe_removed=0 AND EXISTS \
                 (SELECT 1 FROM photos p WHERE p.id=vf.photo_id AND {visible})"
            ),
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let thumbs: i64 = conn
        .query_row(
            &format!(
                "SELECT COUNT(*) FROM thumbnails th \
                 WHERE EXISTS (SELECT 1 FROM photos p WHERE p.id=th.photo_id AND {visible})"
            ),
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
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

    /// teardown 专用：Windows 实时杀软/索引器会瞬时占用刚写入的缩略图，
    /// `remove_dir_all` 删到一半报 ERROR_DIR_NOT_EMPTY(145)。
    /// 对 145 做有限重试（最多 10 次 × 100ms）；其他错误与耗尽后的失败
    /// 照常 panic，不掩盖真实问题。
    fn cleanup_dir(dir: &Path) {
        let mut retries = 0;
        loop {
            match std::fs::remove_dir_all(dir) {
                Ok(()) => return,
                Err(e) if retries < 10 && e.raw_os_error() == Some(145) => {
                    retries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                Err(e) => panic!("清理测试目录失败: {e}"),
            }
        }
    }

    /// 回归：`index_one` 必须自带扩展名白名单。`scan_root` 的 walk 循环虽然挡过一道，
    /// 但 watcher 的 Upsert 分支是直接调本函数（notify 事件不带目录遍历）——真机因此把
    /// 浏览器下载中的 `未确认 NNN.crdownload` 建成照片，文件消失后又刷出 11.8 万条失败任务。
    #[test]
    fn index_one_rejects_non_image_extension() {
        let dir = fixture_dir();
        let thumb_dir = dir.join("thumbs");
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();

        let partial = dir.join("未确认 495873.crdownload");
        std::fs::write(&partial, b"partial-download-bytes").unwrap();
        assert!(!is_image(&partial), "白名单不该放行 .crdownload");
        assert!(
            !index_one(&conn, &partial, &thumb_dir, &RustThumbnailer).unwrap(),
            "非图片应静默跳过（Ok(false)），不得报错"
        );

        let real = dir.join("ok.png");
        DynamicImage::new_rgb8(40, 30).save(&real).unwrap();
        assert!(index_one(&conn, &real, &thumb_dir, &RustThumbnailer).unwrap());

        let photos: i64 = conn.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap();
        assert_eq!(photos, 1, "只应入库那张 PNG");
        let files: i64 = conn.query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0)).unwrap();
        assert_eq!(files, 1);
        cleanup_dir(&dir);
    }

    /// 同路径被覆盖成不同内容：files.photo_id 必须重指到新内容的照片行，旧行无剩余
    /// 文件时删除——否则新照片成零 file 行的孤儿，任务永久报「没有主文件路径」
    /// （真机 TC-B3 发现的缺陷，2026-12-09）。
    #[test]
    fn index_one_repoints_file_when_content_overwritten() {
        let dir = fixture_dir();
        let thumb_dir = dir.join("thumbs");
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();

        let img = dir.join("shot.png");
        DynamicImage::new_rgb8(40, 30).save(&img).unwrap();
        assert!(index_one(&conn, &img, &thumb_dir, &RustThumbnailer).unwrap());
        let old_id: String = conn
            .query_row("SELECT id FROM photos LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert!(thumb_dir.join(format!("{}.jpg", old_id)).exists());

        // 覆盖为不同内容（尺寸不同 → 文件大小与 content_hash 都不同，必走慢路径）
        DynamicImage::new_rgb8(77, 55).save(&img).unwrap();
        assert!(index_one(&conn, &img, &thumb_dir, &RustThumbnailer).unwrap());

        let photos: i64 = conn
            .query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0))
            .unwrap();
        assert_eq!(photos, 1, "旧照片行应被删除，不得留下无文件的孤儿");
        let new_id: String = conn
            .query_row("SELECT id FROM photos", [], |r| r.get(0))
            .unwrap();
        assert_ne!(new_id, old_id, "内容变了应是新的照片行");
        let path_str = img.to_string_lossy().to_string();
        let (owner, file_row_id): (String, String) = conn
            .query_row(
                "SELECT photo_id, id FROM files WHERE path=?1",
                params![path_str],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(owner, new_id, "files 行必须重指到新照片");
        let primary: Option<String> = conn
            .query_row(
                "SELECT primary_file_id FROM photos WHERE id=?1",
                params![new_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            primary.as_deref(),
            Some(file_row_id.as_str()),
            "主文件指针必须指向真实存在的 file 行"
        );
        let orphans: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM photos p WHERE NOT EXISTS \
                 (SELECT 1 FROM files f WHERE f.photo_id = p.id)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(orphans, 0, "不允许出现零 file 行的照片");
        assert!(
            !thumb_dir.join(format!("{}.jpg", old_id)).exists(),
            "旧照片的磁盘缩略图应随之清理"
        );
        cleanup_dir(&dir);
    }

    /// 文件重新出现（下载完成 / 网盘回同步）→ 解除入队闸门，否则这张照片从此不再被索引。
    #[test]
    fn index_one_lifts_giveup_mark_when_file_returns() {
        let dir = fixture_dir();
        let thumb_dir = dir.join("thumbs");
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();

        let img = dir.join("back.png");
        DynamicImage::new_rgb8(50, 40).save(&img).unwrap();
        assert!(index_one(&conn, &img, &thumb_dir, &RustThumbnailer).unwrap());
        let photo: String = conn
            .query_row("SELECT id FROM photos LIMIT 1", [], |r| r.get(0))
            .unwrap();

        // 模拟：文件一度消失（标记缺失），embed 重试到上限进了 failed
        crate::scanner::mark_one_missing(&conn, &img);
        conn.execute(
            "INSERT INTO jobs (id,kind,photo_id,status,attempts,error_msg,created_at)
             VALUES ('j1','embed',?1,'failed',3,'打开失败','t')",
            params![photo],
        )
        .unwrap();
        assert_eq!(
            crate::jobs::enqueue_missing(&conn, crate::jobs::JobKind::Embed).unwrap(),
            0,
            "已放弃的照片不再自动入队"
        );

        // 文件回来：同 mtime/size 走的是快路径，闸门也必须被解除
        assert!(!index_one(&conn, &img, &thumb_dir, &RustThumbnailer).unwrap());
        assert_eq!(
            conn.query_row("SELECT is_missing FROM files WHERE path=?1", params![img.to_string_lossy().to_string()], |r| r.get::<_, i64>(0)).unwrap(),
            0,
            "文件回来应撤销缺失标记"
        );
        assert_eq!(
            crate::jobs::enqueue_missing(&conn, crate::jobs::JobKind::Embed).unwrap(),
            1,
            "文件回来后要能重新入队"
        );
        cleanup_dir(&dir);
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

        cleanup_dir(&dir);
    }

    /// P1-19 回归保护：扫描结束后，只把本次未见到的文件标缺失，
    /// 盘上仍存在的文件必须保持 is_missing=0。
    /// 旧实现把 mark_missing_files 放在 walk 之后，会把所有文件（含存在的）全标 1，
    /// 这个单测直接钉死「存在 vs 消失」的区分语义（毫秒级，不依赖 e2e）。
    #[test]
    fn scan_marks_only_absent_files_missing() {
        let dir = fixture_dir();
        let img_dir = dir.join("photos");
        let thumb_dir = dir.join("thumbs");
        std::fs::create_dir_all(&img_dir).unwrap();

        for i in 0..3 {
            DynamicImage::new_rgb8(100 + i * 10, 80)
                .save(img_dir.join(format!("p{}.png", i)))
                .unwrap();
        }
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        let engine = RustThumbnailer;

        // 首扫：3 张全在，全部 is_missing=0
        scan_root(&conn, &img_dir, &thumb_dir, &engine, None);
        for i in 0..3 {
            let p = img_dir.join(format!("p{}.png", i)).to_string_lossy().to_string();
            assert_eq!(is_missing(&conn, &p), 0, "首扫后 p{} 应存在", i);
        }

        // 删掉 p1，再扫：p0/p2 仍 0，p1 才 1
        std::fs::remove_file(img_dir.join("p1.png")).unwrap();
        scan_root(&conn, &img_dir, &thumb_dir, &engine, None);
        for i in [0usize, 2] {
            let p = img_dir.join(format!("p{}.png", i)).to_string_lossy().to_string();
            assert_eq!(is_missing(&conn, &p), 0, "再扫后仍存在的 p{} 不应被误标缺失", i);
        }
        let gone = img_dir.join("p1.png").to_string_lossy().to_string();
        assert_eq!(is_missing(&conn, &gone), 1, "被删除的 p1 应标缺失");
        // 标缺失不删 photos 行：表行数仍 3；但可见数（stats）已降为 2（缺失照片从列表消失）
        let raw: i64 = conn.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap();
        assert_eq!(raw, 3, "标缺失不应删 photos 行");
        assert_eq!(stats(&conn)["photos"], 2, "缺失照片应从可见统计中排除");

        cleanup_dir(&dir);
    }

    /// P1-19 边界：排除目录与 mark_missing 的交互。
    /// 语义 = 用户主动排除某目录后，该目录的文件应从索引「消失」（is_missing=1），
    /// 而保留目录的文件仍 is_missing=0。验证 mark_missing（按根前缀标缺失、不识别 excludes）
    /// 与 walk（跳过 excludes、不重置其文件）的组合是否达成这个语义。
    #[test]
    fn excludes_make_previously_indexed_files_missing() {
        let dir = fixture_dir();
        let keep = dir.join("keep");
        let skip = dir.join("skip");
        let thumb_dir = dir.join("thumbs");
        std::fs::create_dir_all(&keep).unwrap();
        std::fs::create_dir_all(&skip).unwrap();
        DynamicImage::new_rgb8(30, 30).save(keep.join("k.png")).unwrap();
        DynamicImage::new_rgb8(40, 40).save(skip.join("s.png")).unwrap();

        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        let engine = RustThumbnailer;
        let kp = keep.join("k.png").to_string_lossy().to_string();
        let sp = skip.join("s.png").to_string_lossy().to_string();

        // 首扫无 excludes：两张都入库、都 is_missing=0
        scan_root(&conn, &dir, &thumb_dir, &engine, None);
        assert_eq!(is_missing(&conn, &kp), 0, "首扫 keep 应存在");
        assert_eq!(is_missing(&conn, &sp), 0, "首扫 skip 应存在");

        // 再扫带 excludes=[skip]：skip 文件应被标缺失，keep 仍存在
        let excludes = vec![skip.to_string_lossy().to_string()];
        scan_root_with_excludes(&conn, &dir, &thumb_dir, &engine, &excludes, None);
        assert_eq!(is_missing(&conn, &kp), 0, "排除 skip 后 keep 仍应存在");
        assert_eq!(is_missing(&conn, &sp), 1, "被排除的 skip 文件应从索引消失（is_missing=1）");
        // 排除只标缺失不删行：表行数仍 2；可见数降为 1（被排除的照片从列表消失）
        let raw: i64 = conn.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap();
        assert_eq!(raw, 2, "排除只标缺失，不删 photos 行");
        assert_eq!(stats(&conn)["photos"], 1, "被排除照片应从可见统计中排除");

        cleanup_dir(&dir);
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
        cleanup_dir(&dir);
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
        cleanup_dir(&dir);
    }

    /// 造一条 photos 记录（最小必填列：id/content_hash/created_at/updated_at）
    fn insert_photo(conn: &Connection, id: &str, taken_at: &str) {
        conn.execute(
            "INSERT INTO photos (id, content_hash, taken_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, '2024-01-01T00:00:00+00:00', '2024-01-01T00:00:00+00:00')",
            params![id, format!("h-{}", id), taken_at],
        )
        .unwrap();
    }

    /// 造一条 scan_roots 记录（mark_missing_files 靠 root_id 反查 path）
    fn insert_root(conn: &Connection, id: &str, path: &str) {
        conn.execute(
            "INSERT INTO scan_roots (id, path, created_at) VALUES (?1, ?2, '2024-01-01T00:00:00+00:00')",
            params![id, path],
        )
        .unwrap();
    }

    /// 造一条 files 记录（挂到某 photo；最小必填列）
    fn insert_file(conn: &Connection, photo_id: &str, path: &str) {
        let fid = ulid::Ulid::new().to_string();
        conn.execute(
            "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type, is_missing)
             VALUES (?1, ?2, ?3, 100, '2024-01-01T00:00:00+00:00', 'jpg', 0)",
            params![fid, photo_id, path],
        )
        .unwrap();
    }

    /// 取某 path 的 is_missing 值
    fn is_missing(conn: &Connection, path: &str) -> i64 {
        conn.query_row(
            "SELECT is_missing FROM files WHERE path=?1",
            params![path],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// 启动对账：盘上存在却标着缺失的记录恢复，真丢失的保持缺失。
    #[test]
    fn reconcile_restores_existing_files_only() {
        let dir = fixture_dir();
        let present = dir.join("still-here.jpg");
        std::fs::write(&present, b"x").unwrap();
        let gone = dir.join("really-gone.jpg");

        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        insert_photo(&conn, "pr", "2020-01-01T00:00:00+00:00");
        let p1 = present.to_string_lossy().to_string();
        let p2 = gone.to_string_lossy().to_string();
        insert_file(&conn, "pr", &p1);
        insert_file(&conn, "pr", &p2);
        conn.execute("UPDATE files SET is_missing=1", []).unwrap();

        let (cleared, still) = reconcile_missing_files(&conn);
        assert_eq!(cleared, 1, "只恢复盘上存在的那条");
        assert_eq!(still, 1, "真丢失的保持缺失");
        assert_eq!(is_missing(&conn, &p1), 0);
        assert_eq!(is_missing(&conn, &p2), 1);

        // 幂等：再跑一次不应有变化
        let (cleared2, still2) = reconcile_missing_files(&conn);
        assert_eq!((cleared2, still2), (0, 1));
        cleanup_dir(&dir);
    }

    /// T0.2 / F5：兄弟目录不被误标缺失。
    /// 根 `C:\pics\Photos`，文件分属 `...\Photos\` 与 `...\Photos2\`（前缀同名的兄弟）。
    /// 旧 `LIKE '<root>%'` 会把 `Photos2` 也匹配上；修复后靠「下一字符必须是分隔符」排除。
    #[test]
    fn mark_missing_does_not_hit_sibling_dir() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();

        insert_root(&conn, "root-ph", "C:\\pics\\Photos");
        insert_photo(&conn, "pa", "2020-01-01T00:00:00+00:00");
        insert_photo(&conn, "pb", "2020-01-01T00:00:00+00:00");
        insert_file(&conn, "pa", "C:\\pics\\Photos\\a.jpg");
        insert_file(&conn, "pb", "C:\\pics\\Photos2\\b.jpg");

        mark_missing_files(&conn, "root-ph");

        assert_eq!(is_missing(&conn, "C:\\pics\\Photos\\a.jpg"), 1, "根目录下的文件应标缺失");
        assert_eq!(is_missing(&conn, "C:\\pics\\Photos2\\b.jpg"), 0, "前缀同名的兄弟目录 Photos2 不应被误伤");
    }

    /// T0.3 / F5：根路径含 LIKE 通配符 `_` 与 `%` 时不被当通配。
    /// 根 `C:\My_Photos%9`，兄弟 `C:\MyXPhotos%9`；旧写法 `_`/`%` 会通配命中兄弟。
    #[test]
    fn mark_missing_does_not_treat_like_wildcards() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();

        insert_root(&conn, "root-mp", "C:\\My_Photos%9");
        insert_photo(&conn, "px", "2020-01-01T00:00:00+00:00");
        insert_photo(&conn, "py", "2020-01-01T00:00:00+00:00");
        insert_file(&conn, "px", "C:\\My_Photos%9\\x.jpg");
        insert_file(&conn, "py", "C:\\MyXPhotos%9\\y.jpg");

        mark_missing_files(&conn, "root-mp");

        assert_eq!(is_missing(&conn, "C:\\My_Photos%9\\x.jpg"), 1, "根目录下的文件应标缺失");
        assert_eq!(is_missing(&conn, "C:\\MyXPhotos%9\\y.jpg"), 0, "兄弟 MyXPhotos%9 不应被 _ / % 通配误伤");
    }

    /// 排序稳定性（TESTPLAN §2.1 pagination_is_stable）：
    /// 20 条、其中 5 条同 taken_at，每页 7 条连取 3 页，合并 id 无重无漏。
    #[test]
    fn pagination_is_stable_with_same_timestamps() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        for i in 1..=20 {
            // 前 5 条同秒，后面递增
            let taken = if i <= 5 {
                "2021-06-01T12:00:00+00:00"
            } else {
                &format!("2021-06-01T12:00:0{}+00:00", i)
            };
            insert_photo(&conn, &format!("p{:02}", i), taken);
        }
        let mut seen = std::collections::HashSet::new();
        let offsets = [0i64, 7, 14];
        for off in offsets {
            let page = list_photos_page(&conn, 7, off).unwrap();
            assert_eq!(page.total, 20);
            assert!(!page.exhausted, "offset < total 时不应 exhausted");
            for item in &page.items {
                let id = item.get("id").unwrap().as_str().unwrap().to_string();
                assert!(seen.insert(id.clone()), "重复 id: {} (offset={})", id, off);
            }
        }
        assert_eq!(seen.len(), 20, "3 页(7+7+6)应覆盖全部 20 张，无重无漏");
        // 第 4 页越界：exhausted=true、items 空
        let page4 = list_photos_page(&conn, 7, 20).unwrap();
        assert!(page4.exhausted && page4.items.is_empty());
    }

    /// offset >= total 返回空 + exhausted（TESTPLAN pagination_exhausted_flag）
    #[test]
    fn pagination_exhausted_flag() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        for i in 0..10 {
            insert_photo(&conn, &format!("p{}", i), "2020-01-01T00:00:00+00:00");
        }
        let page = list_photos_page(&conn, 200, 10).unwrap();
        assert!(page.exhausted && page.items.is_empty() && page.total == 10);
    }

    /// limit clamp 由命令层负责（契约 §1）；SQL 层本身不截断，此处验证上限行为交给命令。
    #[test]
    fn pagination_clamps_limit_at_command_layer() {
        // 占位：真正 clamp 在 commands.rs，这里仅确认 10 条全取回（不报错）
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        for i in 0..10 {
            insert_photo(&conn, &format!("p{}", i), "2020-01-01T00:00:00+00:00");
        }
        let page = list_photos_page(&conn, 500, 0).unwrap();
        assert_eq!(page.items.len(), 10);
    }

    /// list_years 的 offset 逐项累加，最后一项 offset+count=total（TESTPLAN list_years_offsets_sum）
    #[test]
    fn list_years_offsets_sum_to_total() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        // 2020×3 / 2021×4 / 2022×5，共 12
        for i in 0..3 { insert_photo(&conn, &format!("y2020-{}", i), &format!("2020-01-0{}T00:00:00+00:00", i + 1)); }
        for i in 0..4 { insert_photo(&conn, &format!("y2021-{}", i), &format!("2021-01-0{}T00:00:00+00:00", i + 1)); }
        for i in 0..5 { insert_photo(&conn, &format!("y2022-{}", i), &format!("2022-01-0{}T00:00:00+00:00", i + 1)); }
        let years = list_years(&conn).unwrap();
        assert_eq!(years.len(), 3);
        // DESC：2022 在最上，offset=0；2021 offset=5；2020 offset=9
        assert_eq!(years[0].year, 2022);
        assert_eq!(years[0].count, 5);
        assert_eq!(years[0].offset, 0);
        assert_eq!(years[1].year, 2021);
        assert_eq!(years[1].count, 4);
        assert_eq!(years[1].offset, 5);
        assert_eq!(years[2].year, 2020);
        assert_eq!(years[2].count, 3);
        assert_eq!(years[2].offset, 9);
        let last = &years[years.len() - 1];
        assert_eq!(last.offset + last.count, 12, "最后一项 offset+count 应等于 total");
    }

    /// taken_at IS NULL 的不进年份列表（TESTPLAN list_years_excludes_null_taken_at）
    #[test]
    fn list_years_excludes_null_taken_at() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        insert_photo(&conn, "y1", "2019-05-05T00:00:00+00:00");
        conn.execute(
            "INSERT INTO photos (id, content_hash, taken_at, created_at, updated_at)
             VALUES ('null1','h-null', NULL, '2024-01-01T00:00:00+00:00','2024-01-01T00:00:00+00:00')",
            [],
        ).unwrap();
        let years = list_years(&conn).unwrap();
        assert_eq!(years.len(), 1, "NULL taken_at 不应成组");
        assert_eq!(years[0].year, 2019);
    }

    /// photo_offset_for_year 与 list_years 的 offset 一致（TESTPLAN offset_for_year_matches_list_years）
    #[test]
    fn offset_for_year_matches_list_years() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        for i in 0..3 { insert_photo(&conn, &format!("y2020-{}", i), "2020-02-02T00:00:00+00:00"); }
        for i in 0..4 { insert_photo(&conn, &format!("y2021-{}", i), "2021-03-03T00:00:00+00:00"); }
        let years = list_years(&conn).unwrap();
        for b in &years {
            let off = photo_offset_for_year(&conn, b.year).unwrap();
            assert_eq!(off.offset, b.offset, "年份 {} offset 不一致", b.year);
            assert!(off.exists);
        }
        // 不存在的年份 exists=false、offset 仍为"比它晚的总数"
        let none = photo_offset_for_year(&conn, 2025).unwrap();
        assert!(!none.exists);
        assert_eq!(none.offset, 0);
    }

    /// 年份越界报错（契约 §3）
    #[test]
    fn photo_offset_for_year_rejects_out_of_range() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        assert!(photo_offset_for_year(&conn, 1000).is_err());
        assert!(photo_offset_for_year(&conn, 3000).is_err());
    }

    /// P1-12 S1：三处列表查询的 item 都带 `rating`，未评分为 **0 而不是 null**。
    ///
    /// 三处查询是手写 JSON、共用同一种 item 形状（P1-4 的 J5 要求 `filter_photos`
    /// 与 `list_photos_page` 同构），所以必须一条测试把三处都跑一遍——
    /// 只测一处，漏改的那处会在切视图时静默变成 `★undefined`。
    #[test]
    fn rating_present_in_all_list_queries() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        insert_photo(&conn, "p0", "2026-01-01T00:00:00+00:00");
        insert_photo(&conn, "p3", "2026-01-02T00:00:00+00:00");
        insert_photo(&conn, "p5", "2026-01-03T00:00:00+00:00");
        for (id, rating) in [("p0", 0i64), ("p3", 3), ("p5", 5)] {
            conn.execute("UPDATE photos SET rating=?1 WHERE id=?2", params![rating, id])
                .unwrap();
        }

        fn collect(rows: &[serde_json::Value]) -> Vec<(String, i64)> {
            let mut v: Vec<(String, i64)> = rows
                .iter()
                .map(|r| {
                    (
                        r["id"].as_str().unwrap().to_string(),
                        r["rating"].as_i64().unwrap_or_else(|| {
                            panic!("rating 必须是整数（COALESCE 后不会是 null），实际整行 = {r}")
                        }),
                    )
                })
                .collect();
            v.sort();
            v
        }
        let expect = vec![
            ("p0".to_string(), 0i64),
            ("p3".to_string(), 3),
            ("p5".to_string(), 5),
        ];

        let a = list_photos(&conn, 10, 0);
        assert_eq!(a.len(), 3);
        assert_eq!(collect(&a), expect, "list_photos 必须带 rating");

        let b = list_photos_page(&conn, 10, 0).unwrap();
        assert_eq!(collect(&b.items), expect, "list_photos_page 必须带 rating");

        let c = crate::filter::filter_photos_core(
            &conn,
            crate::filter::FilterInput {
                limit: 10,
                offset: 0,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            collect(&c.items),
            expect,
            "filter_photos 必须与 list_photos_page 同构（J5）"
        );
    }
}
