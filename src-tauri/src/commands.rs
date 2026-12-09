//! Tauri 命令桥接：前端调用的 API。
//! 所有命令只读原图；扫描/索引写入 app_data_dir 下的衍生索引库。

use crate::clip::ClipModel;
use crate::ocr::OcrEngine;
use crate::ocr_store;
use crate::scanner;
use crate::thumbnail::RustThumbnailer;
use crate::vector_store::{self, SearchHit, VecRecord, VectorStore};
use rusqlite::{params, Connection};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{Emitter, State};

/// 应用共享状态：SQLite 连接（单写者，Mutex 保护）+ 数据目录 + 缩略图目录
/// + CLIP 模型（懒加载，加载失败时保持 None，可通过 model_status 查看原因）。
#[derive(Clone)]
pub struct AppState {
    pub conn: Arc<Mutex<Connection>>,
    pub data_dir: Arc<PathBuf>,
    pub thumb_dir: Arc<PathBuf>,
    /// CLIP 模型：None=未加载；Some=已加载。用 Mutex 保护（推理需 &mut）。
    pub clip: Arc<Mutex<Option<ClipModel>>>,
    /// 最近一次 CLIP 加载错误（供前端展示）。
    pub clip_error: Arc<Mutex<Option<String>>>,
    /// 共享 ONNX Runtime 环境：CLIP 与 OCR 共用同一份 onnxruntime.dll。
    /// ort 的动态库加载是全局单例，必须复用同一个 Environment。
    pub ort_env: Arc<Mutex<Option<ort::environment::Environment>>>,
    /// OCR 引擎：None=未加载；Some=已加载。用 Mutex 保护（推理需 &mut）。
    pub ocr: Arc<Mutex<Option<OcrEngine>>>,
    /// 最近一次 OCR 加载错误（供前端展示）。
    pub ocr_error: Arc<Mutex<Option<String>>>,
    /// 人脸引擎：None=未加载；Some=已加载。用 Mutex 保护（推理需 &mut）。
    pub face: Arc<Mutex<Option<crate::face::FaceEngine>>>,
    /// 最近一次人脸模型加载错误（供前端展示）。
    pub face_error: Arc<Mutex<Option<String>>>,
    /// 人脸识别是否已启用（隐私开关）。
    ///
    /// 语义（2026-12-01 依用户要求调整为普通设置项，参照 digiKam/Immich）：
    /// - **首次启用**需二次确认（隐私告知），启用后持久化到 settings 表；
    /// - 重启后自动恢复上次状态，**不再重复弹窗**；
    /// - **停用**会清空全部人脸数据（数据丢失操作），永远需要二次确认。
    pub face_enabled: Arc<Mutex<bool>>,
    /// 每种 kind 的 runner 运行状态：用于 run_jobs 判断"已在跑"与取消信号。
    pub runners: Arc<Mutex<std::collections::HashMap<String, RunnerHandle>>>,
    /// 文件监听句柄（P0-6）：None=未监听。`Arc<Mutex<Option<..>>>` 便于 `State` 克隆共享；
    /// `watch_stop` 时 `take()` 后 drop → 停止监听（WatchHandle 的 Drop 会 join worker）。
    pub watch: Arc<Mutex<Option<crate::watcher::WatchHandle>>>,
    /// P1-3 主色回填取消标志：每张前检查，置位后当前张跑完即停、pending 保留。
    /// 红线：取消不是删除；回填状态可抛弃，删库后从原图重算。
    pub color_cancel: Arc<std::sync::atomic::AtomicBool>,
}

/// 一个 kind 的 runner 句柄。drop 时 stop 置位、线程自然退出。
///
/// `paused`（P0-1 T5.4）：暂停标志。置位后 worker **不再 claim 新任务**，但线程
/// 保持存活（每 100ms 空转一次），因此「继续」只是清标志、无需重建线程；
/// 正在处理的那一张会自然跑完（不打断推理，避免半成品向量/OCR 记录）。
pub struct RunnerHandle {
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub paused: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[allow(dead_code)]
    join: Option<std::thread::JoinHandle<()>>,
}

/// 读 settings 表的布尔值（key 不存在或解析失败返回 None）。
fn read_setting_bool(conn: &rusqlite::Connection, key: &str) -> Option<bool> {
    conn.query_row("SELECT value_json FROM settings WHERE key = ?1", [key], |r| {
        r.get::<_, String>(0)
    })
    .ok()
    .and_then(|v| serde_json::from_str::<bool>(&v).ok())
}

/// 写 settings 表的布尔值（UPSERT）。
fn write_setting_bool(conn: &rusqlite::Connection, key: &str, value: bool) -> Result<(), String> {
    conn.execute(
        "INSERT INTO settings (key, value_json) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
        rusqlite::params![key, value.to_string()],
    )
    .map_err(|e| format!("写入设置失败: {}", e))?;
    Ok(())
}

/// 用已打开且已迁移的库连接组装 AppState。
///
/// ⚠️ 打开库、迁移、自检、stale 复位、checkpoint 全部由 `startup::try_init`
/// 按固定顺序完成；这里只负责组装运行时状态，不要再偷偷做写操作。
pub(crate) fn build_state(conn: Connection, data_dir: PathBuf) -> Result<AppState, String> {
    let thumb_dir = data_dir.join("thumbs");
    std::fs::create_dir_all(&thumb_dir).map_err(|e| e.to_string())?;
    // 人脸识别开关恢复：默认自动启用（模型文件就绪即用，无启用门槛——2026-12-01
    // 依用户要求去掉启用确认仪式）；用户显式停用过（settings=false）则保持停用。
    let face_on = read_setting_bool(&conn, "face_enabled").unwrap_or(true);
    Ok(AppState {
        conn: Arc::new(Mutex::new(conn)),
        data_dir: Arc::new(data_dir),
        thumb_dir: Arc::new(thumb_dir),
        clip: Arc::new(Mutex::new(None)),
        clip_error: Arc::new(Mutex::new(None)),
        ort_env: Arc::new(Mutex::new(None)),
        ocr: Arc::new(Mutex::new(None)),
        ocr_error: Arc::new(Mutex::new(None)),
        face: Arc::new(Mutex::new(None)),
        face_error: Arc::new(Mutex::new(None)),
        face_enabled: Arc::new(Mutex::new(face_on)),
        runners: Arc::new(Mutex::new(std::collections::HashMap::new())),
        watch: Arc::new(Mutex::new(None)),
        color_cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    })
}

/// 取共享 ort Environment，未初始化则构建。CLIP 与 OCR 必须共用同一份 DLL。
fn ensure_ort_env(state: &AppState) -> Result<ort::environment::Environment, String> {    let mut guard = state.ort_env.lock().map_err(|e| e.to_string())?;
    if let Some(env) = guard.as_ref() {
        return Ok(env.clone());
    }
    let env = crate::model_registry::build_ort_environment(&state.data_dir)?;
    *guard = Some(env.clone());
    Ok(env)
}

/// 添加扫描根目录（仅记录路径，不移动任何文件）
#[tauri::command]
pub fn add_scan_root(state: State<'_, AppState>, path: String) -> Result<serde_json::Value, String> {
    let p = PathBuf::from(&path);
    if !p.is_dir() {
        return Err(format!("目录不存在: {}", path));
    }
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let id = ulid::Ulid::new().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "INSERT OR IGNORE INTO scan_roots (id, path, created_at) VALUES (?1,?2,?3)",
        rusqlite::params![id, path, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "ok": true, "path": path }))
}

/// 扫描专用连接：与主连接并发读写（WAL 下读不阻塞，写由 SQLite 串行化）。
///
/// 扫描是分钟级操作。若整段占用 `state.conn` 的 Mutex，扫描期间
/// `list_photos` / `read_face_thumbnail` / `list_persons` 等命令会全部排队 ——
/// 表现为"加了目录正在扫描，界面点什么都没反应"。独立连接让读操作照常进行，
/// 写入靠 SQLite 写锁 + busy_timeout 排队。
fn open_scan_conn(state: &AppState) -> Result<rusqlite::Connection, String> {
    let conn = crate::db::open_database(&state.data_dir)
        .map_err(|e| format!("打开扫描连接失败: {}", e))?;
    // 扫描写入与主连接的写入（向量化 / 人脸入库）可能撞车，放宽等待上限
    conn.pragma_update(None, "busy_timeout", 15000)
        .map_err(|e| format!("设置扫描连接 busy_timeout 失败: {}", e))?;
    Ok(conn)
}

/// 扫描指定根目录（前端显示进度）。自动应用全部排除目录。
///
/// ⚠️ 必须 `async`：全盘遍历 + 缩略图生成是分钟级操作，留在主线程会冻结窗口。
/// 扫描使用**独立连接**（见 `open_scan_conn`），不长时间占用 `state.conn`。
#[tauri::command(async)]
pub fn scan_directory(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    path: String,
) -> Result<serde_json::Value, String> {
    let root = PathBuf::from(&path);
    if !root.is_dir() {
        return Err(format!("目录不存在: {}", path));
    }
    // 只短暂持锁读取排除目录，扫描本身走独立连接
    let excludes = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        scanner::list_excludes(&conn)
    };
    let scan_conn = open_scan_conn(&state)?;
    let engine = RustThumbnailer;
    let app_ref = app.clone();
    let (added, skipped, errors) = scanner::scan_root_with_excludes(
        &scan_conn,
        &root,
        &state.thumb_dir,
        &engine,
        &excludes,
        Some(&|scanned, indexed, _| {
            let _ = app_ref.emit("scan-progress", serde_json::json!({
                "scanned": scanned, "indexed": indexed
            }));
        }),
    );
    drop(scan_conn);
    let guard = state.conn.lock().map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "added": added, "skipped": skipped, "errors": errors,
        "stats": scanner::stats(&guard)
    }))
}

/// 扫描全部启用的根目录（Windows Search 风格：一次点按索引所有已勾选位置）
#[tauri::command(async)]
pub fn scan_all(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
) -> Result<serde_json::Value, String> {
    let (paths, excludes, thumb_dir) = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT path FROM scan_roots WHERE enabled=1 ORDER BY created_at")
            .map_err(|e| e.to_string())?;
        let paths: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect();
        (paths, scanner::list_excludes(&conn), state.thumb_dir.clone())
    };

    let mut total_added = 0usize;
    let mut total_skipped = 0usize;
    let mut total_errors = 0usize;
    let mut idx = 0usize;
    let count = paths.len();
    let engine = RustThumbnailer;
    // 整个批量扫描共用一条独立连接，不占用主连接的 Mutex（见 open_scan_conn）
    let scan_conn = open_scan_conn(&state)?;

    for p in &paths {
        idx += 1;
        let root = PathBuf::from(p);
        if !root.is_dir() {
            total_errors += 1;
            continue;
        }
        let _ = app.emit("scan-progress", serde_json::json!({
            "scanned": 0, "indexed": 0, "root": p, "index": idx, "total": count
        }));
        let app_ref = app.clone();
        let (a, s, e) = scanner::scan_root_with_excludes(
            &scan_conn, &root, &thumb_dir, &engine, &excludes,
            Some(&|scanned, indexed, _| {
                let _ = app_ref.emit("scan-progress", serde_json::json!({
                    "scanned": scanned, "indexed": indexed, "root": p, "index": idx, "total": count
                }));
            }),
        );
        total_added += a;
        total_skipped += s;
        total_errors += e;
    }
    drop(scan_conn);

    let guard = state.conn.lock().map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "added": total_added, "skipped": total_skipped, "errors": total_errors,
        "rootsScanned": count, "stats": scanner::stats(&guard)
    }))
}

/// 列出照片（分页）
///
/// 一次可取 2000 行并序列化成 JSON，属于"每次启动都跑"的热路径，放后台线程。
#[tauri::command(async)]
pub fn list_photos(state: State<'_, AppState>, limit: i64, offset: i64) -> Result<Vec<serde_json::Value>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    Ok(scanner::list_photos(&conn, limit, offset))
}

/// 分页列出照片（P0-4）。`limit` 默认 200、上限 500（超过截断，不报错）；
/// `offset` 默认 0、负数按 0。`offset >= total` 时返回空数组 + `exhausted=true`（契约 §3）。
#[tauri::command(async)]
pub fn list_photos_page(
    state: State<'_, AppState>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<scanner::PhotoPage, String> {
    let t0 = std::time::Instant::now();
    let limit = limit.unwrap_or(200).clamp(1, 500);
    let offset = offset.unwrap_or(0).max(0);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let result = scanner::list_photos_page(&conn, limit, offset);
    crate::log_duration!("list_photos_page", t0, "limit={} offset={}", limit, offset);
    result
}

/// 年份桶（P0-4，`list_years`）：一次窗口函数算出 year/count/offset。
#[tauri::command(async)]
pub fn list_years(state: State<'_, AppState>) -> Result<Vec<scanner::YearBucket>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    scanner::list_years(&conn)
}

/// 某年起始偏移（P0-4，`photo_offset_for_year`）。单条 COUNT，亚毫秒，保持 sync（契约 §1）。
/// 年份越界（<1900 或 >2200）返回 Err，前端忽略本次跳转。
#[tauri::command]
pub fn photo_offset_for_year(
    state: State<'_, AppState>,
    year: i64,
) -> Result<scanner::YearOffset, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    scanner::photo_offset_for_year(&conn, year)
}

/// 索引统计
#[tauri::command]
pub fn get_stats(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    Ok(scanner::stats(&conn))
}

/// 列出已配置的扫描根目录
#[tauri::command]
pub fn list_roots(state: State<'_, AppState>) -> Result<Vec<serde_json::Value>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare("SELECT id, path, enabled, last_scan_at FROM scan_roots ORDER BY created_at")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(serde_json::json!({
                "id": r.get::<_, String>(0)?,
                "path": r.get::<_, String>(1)?,
                "enabled": r.get::<_, i64>(2)? != 0,
                "lastScanAt": r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            }))
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

/// 删除扫描目录配置（只删配置行，不删索引记录、不动原图）
#[tauri::command]
pub fn remove_scan_root(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM scan_roots WHERE id=?1", rusqlite::params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 切换扫描目录启用状态（对应 Windows Search 的目录勾选框）
#[tauri::command]
pub fn set_root_enabled(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE scan_roots SET enabled=?1 WHERE id=?2",
        rusqlite::params![if enabled { 1 } else { 0 }, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// 添加排除目录（只需存在，不校验是否在某 root 下——允许排除任意子树）
#[tauri::command]
pub fn add_scan_exclude(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if !p.is_dir() {
        return Err(format!("目录不存在: {}", path));
    }
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let id = ulid::Ulid::new().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "INSERT OR IGNORE INTO scan_excludes (id, path, created_at) VALUES (?1,?2,?3)",
        rusqlite::params![id, path, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// 列出排除目录
#[tauri::command]
pub fn list_excludes(state: State<'_, AppState>) -> Result<Vec<serde_json::Value>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare("SELECT id, path FROM scan_excludes ORDER BY created_at")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(serde_json::json!({
                "id": r.get::<_, String>(0)?,
                "path": r.get::<_, String>(1)?,
            }))
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

/// 删除排除目录配置
#[tauri::command]
pub fn remove_scan_exclude(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM scan_excludes WHERE id=?1", rusqlite::params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

// 目录选择对话框走前端 @tauri-apps/plugin-dialog 的 open({ directory: true })，
// 权限由 capabilities/default.json 的 dialog:allow-open 授予。后端只管存储与扫描。

/// 读取缩略图为 data URL（前端 <img src> 直接用）
///
/// ⚠️ 必须 `async`：启动时前端会并发拉几十~几百张，每张都要读盘 + base64 编码。
/// 留在主线程时这些调用会**串行占满事件循环**，是"启动时界面卡顿"的主因之一。
#[tauri::command(async)]
pub fn read_thumbnail(state: State<'_, AppState>, photo_id: String) -> Result<String, String> {
    let path = state.thumb_dir.join(format!("{}.jpg", photo_id));
    let bytes = std::fs::read(&path).map_err(|e| format!("缩略图不存在: {}", e))?;
    use base64::Engine;
    Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes)))
}

/// 读取某张人脸的裁剪缩略图（data URL，前端 <img src> 直接用）。
///
/// 按 `faces.bbox` 从原图裁出正方形人脸并缩到 128px，缓存到 `face_thumbs/`。
/// 人物相册显示的是**人脸**而非整张照片（用户明确要求，参照小米相册）。
///
/// ⚠️ 必须 `async`：缓存未命中时要从原图解码 + 裁剪 + 编码，且前端会并发拉几十张。
#[tauri::command(async)]
pub fn read_face_thumbnail(state: State<'_, AppState>, face_id: String) -> Result<String, String> {
    let cache = state
        .data_dir
        .join("face_thumbs")
        .join(format!("{}.jpg", face_id));
    if let Ok(bytes) = std::fs::read(&cache) {
        use base64::Engine;
        return Ok(format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        ));
    }

    let (bbox, path) = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT fa.bbox_x, fa.bbox_y, fa.bbox_w, fa.bbox_h, f.path \
             FROM faces fa \
             JOIN files f ON f.photo_id = fa.photo_id AND f.role='primary' \
             WHERE fa.id = ?1",
            [&face_id],
            |r| {
                Ok((
                    (
                        r.get::<_, f64>(0)? as u32,
                        r.get::<_, f64>(1)? as u32,
                        r.get::<_, f64>(2)? as u32,
                        r.get::<_, f64>(3)? as u32,
                    ),
                    r.get::<_, String>(4)?,
                ))
            },
        )
        .map_err(|e| format!("人脸记录不存在: {}", e))?
    };

    let img = crate::thumbnail::crop_face(std::path::Path::new(&path), bbox, 128)?;
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Jpeg)
        .map_err(|e| format!("编码人脸缩略图失败: {}", e))?;
    let bytes = buf.into_inner();

    if let Some(parent) = cache.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&cache, &bytes);
    use base64::Engine;
    Ok(format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    ))
}

/// 补生成缺失的 medium 缩略图（P0-5 T3.2 / E2，DESIGN §3.4）。
///
/// 只补缩略图，**不重新入库**（不重算 hash / EXIF）。逐张调
/// `index_report::regenerate_one`（取 primary 原图、跳过缺失、成功才写记录）；
/// 部分失败返回 `{ ok, failed }` 而非 Err（一张坏图不中断其余，DESIGN §6 表）。
///
/// ⚠️ 必须 `async`：每张都要读原图 + 解码 + 编码 + 写盘，IO 密集。
#[tauri::command(async)]
pub fn regenerate_thumbs(
    state: State<'_, AppState>,
    photo_ids: Vec<String>,
) -> Result<serde_json::Value, String> {
    let conn = state.conn.clone();
    let thumb_dir = state.thumb_dir.clone();

    let mut ok: Vec<String> = Vec::new();
    let mut failed: Vec<String> = Vec::new();

    for id in &photo_ids {
        // 每张单独加锁（生成耗时，不整批占锁），失败计入 failed 不中断
        let res = {
            let c = conn.lock().map_err(|e| e.to_string())?;
            crate::index_report::regenerate_one(&c, &thumb_dir, id)
        };
        match res {
            Ok(()) => ok.push(id.clone()),
            Err(e) => {
                failed.push(id.clone());
                crate::log_error!("[regenerate_thumbs] {} 失败: {}", id, e);
            }
        }
    }

    // CONTRACT（index-diagnostics-and-rebuild §失败语义）：返回计数 `{ok, failed}`，
    // 不是 id 列表——前端文案按张数拼接；失败明细已逐张写入日志。
    Ok(serde_json::json!({ "ok": ok.len(), "failed": failed.len() }))
}

/// 分页检查 medium 缩略图是否仍在磁盘（P0-5 T3.1 / E2）。
///
/// 只读不写，不调 `wal_checkpoint`。返回本批 `checked` 数、缺失的 `missing` 列表、
/// `has_more`（是否还有剩余）与 `total`（面板显示「已检查 X/total」）。
#[tauri::command]
pub fn verify_thumbnails(
    state: State<'_, AppState>,
    limit: i64,
    offset: i64,
) -> Result<crate::index_report::VerifyThumbs, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::index_report::verify_thumbnails(&conn, limit, offset)
}

/// 只读索引诊断报告（P0-5 T1.1 / E1，CONTRACT §1/§5）。
///
/// 聚合 11 条只读 SQL + 2 次文件 `metadata()`，**不写 DB、不遍历目录、不调
/// `wal_checkpoint`**（E5：打开面板不得改变 `lumina.db` 的 mtime）。
/// ⚠️ 必须 `async`：聚合虽快，但首屏 invoke 落在主线程会阻塞事件循环。
#[tauri::command(async)]
pub fn index_report(
    state: State<'_, AppState>,
) -> Result<crate::index_report::IndexReport, String> {
    let data_dir = state.data_dir.clone();
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::index_report::build_index_report(&conn, &data_dir)
}

/// 缩略图目录占用（P0-5 T1.2 / E6，CONTRACT §1/§5，DESIGN §0.2）。
///
/// 遍历 `thumb_dir` 累加每个文件体积，返回 `{ thumbBytes, thumbFiles, elapsedMs }`。
/// 目录不可读返回 Err（前端显示「无法计算」占位，不影响 `index_report` 其它数据）。
/// ⚠️ 必须 `async`：10 万文件目录遍历可达 1–2s，不能占主线程。
#[tauri::command(async)]
pub fn storage_usage(
    state: State<'_, AppState>,
) -> Result<crate::index_report::StorageUsage, String> {
    let thumb_dir = state.thumb_dir.clone();
    crate::index_report::storage_usage(&thumb_dir)
}

/// 手动重建索引（P0-5 T4.1 / E3/E4，DESIGN §3.3）。
///
/// `kind` 取值：`embed` / `ocr`（`face` **拒绝**，红线 DESIGN §0.3——重建人脸会级联删
/// `face_person` → 丢用户命名与锁定）；`confirm` 必须为 `true`，否则**零副作用**直接 Err
/// （E4：`confirm=false` 后目标表行数不变）。
/// - `embed`：`DELETE FROM embeddings WHERE model_version = CLIP_MODEL_VERSION` + 入队 Embed
/// - `ocr`：`ocr_store::delete_ocr_docs_by_engine(OCR_ENGINE_VERSION)` + 入队 Ocr
/// 返回 `{ deleted, enqueued }`。旧版本向量保留（删当前版本，不删全部，DESIGN §3.3 尾注）。
#[tauri::command]
pub fn rebuild_index(
    state: State<'_, AppState>,
    kind: String,
    confirm: bool,
) -> Result<serde_json::Value, String> {
    let c = state.conn.lock().map_err(|e| e.to_string())?;
    rebuild_index_core(&c, &kind, confirm)
}

/// `rebuild_index` 的核心逻辑（抽出以便单测 T4.2 的零副作用断言）。
///
/// `confirm=false` 或 `kind="face"` 时**不碰数据库**直接 Err；`embed`/`ocr` 则删当前版本
/// 并 `enqueue_missing`。返回 `{ deleted, enqueued }`。
pub fn rebuild_index_core(
    conn: &Connection,
    kind: &str,
    confirm: bool,
) -> Result<serde_json::Value, String> {
    // face 红线：无论 confirm 与否都拒绝（且零副作用）
    if kind == "face" {
        return Err("人脸索引不提供手动重建（会级联删除人物归属，丢失命名与锁定）".into());
    }
    // E4：confirm=false 零副作用直接拒绝
    if !confirm {
        return Err("需要二次确认（confirm=true）".into());
    }

    let deleted: i64 = match kind {
        "embed" => conn
            .execute(
                "DELETE FROM embeddings WHERE model_version = ?1",
                rusqlite::params![crate::model_registry::CLIP_MODEL_VERSION],
            )
            .map_err(|e| e.to_string())? as i64,
        "ocr" => {
            let removed = crate::ocr_store::delete_ocr_docs_by_engine(
                conn,
                crate::model_registry::OCR_ENGINE_VERSION,
            )
            .map_err(|e| e.to_string())?;
            removed as i64
        }
        _ => return Err(format!("未知重建类型: {}", kind)),
    };

    let enqueued: i64 = {
        let jkind = crate::jobs::JobKind::parse(kind).map_err(|e| e.to_string())?;
        // 用户点「重建」= 显式补队：产物刚被清空，所有照片都算缺项，已放弃的也要重新试。
        crate::jobs::enqueue_missing_reviving(conn, jkind).map_err(|e| e.to_string())? as i64
    };

    Ok(serde_json::json!({ "deleted": deleted, "enqueued": enqueued }))
}

// ===== P1-2 标签增删改（验收 H1–H6）=====
//
// 分层：confirm 门槛在本文件（未确认不得查库/写库），数据访问在 `tags.rs`。
// 两个 checked core 抽出来是为了让 T2.3 能直接断言「未确认零副作用」。

/// `delete_tag` 带 confirm 门槛的核心（T2.3 断言零副作用用）。
pub fn delete_tag_checked(
    conn: &Connection,
    id: &str,
    confirm: bool,
) -> Result<crate::tags::DeleteTagResult, String> {
    if !confirm {
        return Err("删除标签需二次确认".into());
    }
    crate::tags::delete_tag(conn, id)
}

/// `untag_photos` 带 confirm 门槛的核心（H6 / T2.3）。
pub fn untag_photos_checked(
    conn: &Connection,
    ids: &[String],
    tag_id: &str,
    source: Option<&str>,
    confirm: bool,
) -> Result<crate::tags::TagChange, String> {
    if !confirm {
        return Err("移除标签关联需二次确认".into());
    }
    crate::tags::untag_photos(conn, ids, tag_id, source)
}

/// 列出全部标签及各自关联照片数（sync，只读短锁）。
#[tauri::command]
pub fn list_tags(state: State<'_, AppState>) -> Result<Vec<crate::tags::TagInfo>, String> {
    let c = state.conn.lock().map_err(|e| e.to_string())?;
    crate::tags::list_tags(&c)
}

/// 新建标签。`kind` 缺省 `auto`（0001 的表默认值）。重名报错。
#[tauri::command(async)]
pub fn create_tag(
    state: State<'_, AppState>,
    name: String,
    kind: Option<String>,
) -> Result<crate::tags::TagInfo, String> {
    let c = state.conn.lock().map_err(|e| e.to_string())?;
    crate::tags::create_tag(&c, &name, kind.as_deref().unwrap_or("auto"))
}

/// 重命名标签（不存在 / 空名 / 与他人重名均拒绝）。
#[tauri::command(async)]
pub fn rename_tag(
    state: State<'_, AppState>,
    id: String,
    name: String,
) -> Result<crate::tags::TagInfo, String> {
    let c = state.conn.lock().map_err(|e| e.to_string())?;
    crate::tags::rename_tag(&c, &id, &name)
}

/// 删除标签并级联删关联。`confirm=false` 零副作用。
#[tauri::command(async)]
pub fn delete_tag(
    state: State<'_, AppState>,
    id: String,
    confirm: bool,
) -> Result<crate::tags::DeleteTagResult, String> {
    let c = state.conn.lock().map_err(|e| e.to_string())?;
    delete_tag_checked(&c, &id, confirm)
}

/// 打标（批量）。`source` 缺省 `manual`；auto 不得覆盖已有来源（H4）。
#[tauri::command(async)]
pub fn tag_photos(
    state: State<'_, AppState>,
    photo_ids: Vec<String>,
    tag_id: String,
    source: Option<String>,
) -> Result<crate::tags::TagChange, String> {
    let c = state.conn.lock().map_err(|e| e.to_string())?;
    crate::tags::tag_photos(&c, &photo_ids, &tag_id, source.as_deref().unwrap_or("manual"))
}

/// 去标（批量）。`confirm=false` 零副作用；`source` 给定时只删该来源（H6）。
#[tauri::command(async)]
pub fn untag_photos(
    state: State<'_, AppState>,
    photo_ids: Vec<String>,
    tag_id: String,
    source: Option<String>,
    confirm: bool,
) -> Result<crate::tags::TagChange, String> {
    let c = state.conn.lock().map_err(|e| e.to_string())?;
    untag_photos_checked(&c, &photo_ids, &tag_id, source.as_deref(), confirm)
}

/// 单张照片的标签（sync，只读短锁）。
#[tauri::command]
pub fn tags_for_photo(
    state: State<'_, AppState>,
    photo_id: String,
) -> Result<Vec<crate::tags::TagInfo>, String> {
    let c = state.conn.lock().map_err(|e| e.to_string())?;
    crate::tags::tags_for_photo(&c, &photo_id)
}

// ===== P1-10 照片星级（验收 Q1–Q5）=====

/// 读星级（sync，短锁只读）。无行返回「照片不存在」。
#[tauri::command]
pub fn photo_rating(state: State<'_, AppState>, photo_id: String) -> Result<i64, String> {
    let c = state.conn.lock().map_err(|e| e.to_string())?;
    crate::rating::get_rating(&c, &photo_id)
}

/// 写星级（0–5）。只改 `photos.rating` 一列，不碰原图与其他列。
#[tauri::command(async)]
pub fn set_photo_rating(
    state: State<'_, AppState>,
    photo_id: String,
    rating: i64,
) -> Result<crate::rating::RatingResult, String> {
    let c = state.conn.lock().map_err(|e| e.to_string())?;
    let rating = crate::rating::set_rating(&c, &photo_id, rating)?;
    crate::log_debug!("set_rating photo_id={} rating={}", photo_id, rating);
    Ok(crate::rating::RatingResult { photo_id, rating })
}

// ===== P1-3 主色提取与回填（验收 I1–I6）=====
//
// 回填用独立连接（DESIGN §3.3：不整段持有主连接锁）；取消标志放 AppState，
// 重启后默认 false。每张短事务写回由 dominant_color::process_one 负责。

/// 分批回填主色。`limit` 缺省 200（1..=2000），`retry_failed` 缺省 false。
#[tauri::command(async)]
pub fn backfill_colors(
    state: State<'_, AppState>,
    limit: Option<i64>,
    retry_failed: Option<bool>,
) -> Result<crate::dominant_color::ColorBackfillResult, String> {
    // 新一轮开始：清掉上一轮的取消残留（否则上次取消会立刻打断本次）
    state
        .color_cancel
        .store(false, std::sync::atomic::Ordering::Relaxed);
    let conn = crate::db::open_database(&state.data_dir)
        .map_err(|e| format!("主色回填失败: {e}"))?;
    let cancel = state.color_cancel.clone();
    let thumb_dir = state.thumb_dir.clone();
    crate::dominant_color::backfill_colors(
        &conn,
        limit.unwrap_or(200),
        retry_failed.unwrap_or(false),
        &move || cancel.load(std::sync::atomic::Ordering::Relaxed),
        &thumb_dir,
    )
}

/// 取消进行中的回填（只置标志，当前张跑完后停；pending 不删）。
#[tauri::command(async)]
pub fn cancel_color_backfill(
    state: State<'_, AppState>,
) -> Result<serde_json::Value, String> {
    state
        .color_cancel
        .store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(serde_json::json!({ "cancelled": true }))
}

/// 主色报告（sync，只读短锁）：总量/已上色/剩余/色桶分布。
#[tauri::command]
pub fn color_report(state: State<'_, AppState>) -> Result<crate::dominant_color::ColorReport, String> {
    let c = state.conn.lock().map_err(|e| e.to_string())?;
    crate::dominant_color::color_report(&c)
}

/// 导出索引诊断报告为纯文本（P0-5 T4.3 / E1，DESIGN §3.5）。
///
/// 把 `index_report` 转成人类可读文本（不含文件路径，除非 `include_paths`），
/// 返回 `{ text }`。只读。
#[tauri::command]
pub fn export_index_report(
    state: State<'_, AppState>,
    include_paths: Option<bool>,
) -> Result<serde_json::Value, String> {
    let include_paths = include_paths.unwrap_or(false);
    let report = {
        let c = state.conn.lock().map_err(|e| e.to_string())?;
        crate::index_report::build_index_report(&c, &state.data_dir)
            .map_err(|e| e.to_string())?
    };

    let mut s = String::new();
    s.push_str(&format!("Lumina 索引诊断报告（生成于 {}）\n\n", chrono::Utc::now().to_rfc3339()));
    s.push_str(&format!("照片: {}    文件: {}（缺失 {}）\n", report.photos, report.files, report.files_missing));
    s.push_str(&format!("缩略图(medium) 记录: {}\n\n", report.thumbs.records));

    s.push_str("向量（按模型版本）：\n");
    if report.embeddings.is_empty() {
        s.push_str("  （无）\n");
    } else {
        for g in &report.embeddings {
            s.push_str(&format!("  {:<32} {} 条{}\n",
                g.version, g.count, if g.active { "  ← 当前版本" } else { "" }));
        }
    }
    s.push_str(&format!("\nOCR: 共 {} 条，当前引擎 {} 条（引擎 {}）\n",
        report.ocr.docs, report.ocr.active_docs, report.ocr.engine));
    s.push_str(&format!("人脸: 共 {} 张（排除 {}），人物簇 {} 个（引擎 {}）\n",
        report.faces.total, report.faces.excluded, report.faces.persons, report.faces.engine));
    s.push_str(&format!("任务: 待处理 {} / 运行 {} / 失败 {}\n",
        report.jobs.pending, report.jobs.running, report.jobs.failed));
    s.push_str(&format!("存储: DB {} B, WAL {} B\n", report.storage.db_bytes, report.storage.wal_bytes));
    if let Some(ls) = &report.last_scan_at {
        s.push_str(&format!("最近扫描: {}\n", ls));
    }
    s.push_str(&format!("模型目录: {}\n", if report.model_dir_ok { "可用" } else { "缺失（语义搜索不可用）" }));
    if include_paths {
        s.push_str(&format!("\n（含路径，data_dir: {}）\n", state.data_dir.display()));
    }

    Ok(serde_json::json!({ "text": s }))
}


// ===== 阶段 2：语义检索 =====

/// 模型就绪状态（供前端显示"是否需要下载模型"）。
#[tauri::command]
pub fn model_status(state: State<'_, AppState>) -> serde_json::Value {
    let status = crate::clip::status(&state.data_dir);
    // 附加运行时加载状态与最近错误
    let loaded = state.clip.lock().map(|g| g.is_some()).unwrap_or(false);
    let error = state.clip_error.lock().ok().and_then(|g| g.clone());
    serde_json::json!({
        "version": status.version,
        "visionReady": status.vision_ready,
        "textReady": status.text_ready,
        "vocabReady": status.vocab_ready,
        "dllReady": status.dll_ready,
        "ready": status.ready,
        "loaded": loaded,
        "error": error,
        "message": status.message,
        "paths": {
            "vision": status.vision_path,
            "text": status.text_path,
            "vocab": status.vocab_path,
            "dll": status.dll_path,
        }
    })
}

/// 加载 CLIP 模型（含 SHA256 校验，红线）。返回加载结果与耗时。
///
/// ⚠️ 必须 `async`：Tauri 的同步命令在**主线程**执行，模型加载（SHA256 + ONNX
/// Session 创建）会占住事件循环，表现为窗口卡死、无法最大化/拖动。
#[tauri::command(async)]
pub fn load_model(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    // 已加载则直接返回
    if let Ok(guard) = state.clip.lock() {
        if guard.is_some() {
            return Ok(serde_json::json!({ "loaded": true, "cached": true }));
        }
    }
    let start = std::time::Instant::now();
    // 复用共享 ort 环境（与 OCR 共用同一份 onnxruntime.dll）
    let env = ensure_ort_env(&state)?;
    match ClipModel::load(&state.data_dir, &env) {
        Ok(model) => {
            if let Ok(mut guard) = state.clip.lock() {
                *guard = Some(model);
            }
            if let Ok(mut err) = state.clip_error.lock() {
                *err = None;
            }
            crate::log_duration!("model_load_clip", start);
            Ok(serde_json::json!({
                "loaded": true,
                "cached": false,
                "ms": start.elapsed().as_millis(),
            }))
        }
        Err(e) => {
            crate::log_duration!("model_load_clip", start, "result=failed");
            if let Ok(mut err) = state.clip_error.lock() {
                *err = Some(e.clone());
            }
            Err(e)
        }
    }
}

/// 单张照片处理：按 kind 分派到 CLIP / OCR / 人脸推理并写库。
/// 这是命令层与队列层共用的唯一处理器——队列 runner 与旧命令都调它，
/// 保证"命令能处理、队列不能处理"这类分叉不可能出现。
///
/// 不做隐私/模型加载检查（由调用方在批量开始前一次性检查），
/// 避免每张照片重复加锁检查。返回 Err 表示这张照片处理失败，不应中断整队。
pub(crate) fn process_one(
    state: &AppState,
    kind: crate::jobs::JobKind,
    photo_id: &str,
    path: &str,
) -> Result<(), String> {
    match kind {
        crate::jobs::JobKind::Embed => {
            let vector = {
                let mut guard = state.clip.lock().map_err(|e| e.to_string())?;
                let model = guard.as_mut().ok_or("模型丢失")?;
                model.encode_image(std::path::Path::new(path))?
            };
            let conn = state.conn.lock().map_err(|e| e.to_string())?;
            vector_store::upsert_embedding(
                &conn, photo_id, crate::model_registry::CLIP_MODEL_VERSION, &vector,
            )
        }
        crate::jobs::JobKind::Ocr => {
            let ocr = {
                let mut guard = state.ocr.lock().map_err(|e| e.to_string())?;
                let engine = guard.as_mut().ok_or("OCR 模型丢失")?;
                engine.recognize(std::path::Path::new(path))?
            };
            let conn = state.conn.lock().map_err(|e| e.to_string())?;
            ocr_store::write_ocr_doc(
                &conn, photo_id, &ocr, crate::model_registry::OCR_ENGINE_VERSION,
            )
            .map_err(|e| e.to_string())
        }
        crate::jobs::JobKind::Face => process_face_one(state, photo_id, path),
        // 补漏在 run_loop 里分派（不查主文件、不加载模型），不走这里
        crate::jobs::JobKind::FaceBackfill => {
            Err("face_backfill 不经过 process_one".to_string())
        }
    }
}

/// 统计某照片的人脸行数 / 低质量行数（供旧 face_photos 命令算增量）。
fn count_faces_of_photo(conn: &rusqlite::Connection, photo_id: &str) -> usize {
    conn.query_row(
        "SELECT COUNT(*) FROM faces WHERE photo_id=?1",
        rusqlite::params![photo_id],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0) as usize
}

fn count_rejected_faces_of_photo(conn: &rusqlite::Connection, photo_id: &str) -> usize {
    conn.query_row(
        "SELECT COUNT(*) FROM faces WHERE photo_id=?1 AND quality_rejected=1",
        rusqlite::params![photo_id],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0) as usize
}

/// 单张人脸识别（process_one 的 face 分支）。
/// 注意：这里用魔数解码而非按扩展名，与 thumbnail/clip/ocr 保持一致。
fn process_face_one(state: &AppState, photo_id: &str, path: &str) -> Result<(), String> {
    let engine_version = crate::model_registry::FACE_ENGINE_VERSION;
    let p = std::path::Path::new(path);
    let img = crate::thumbnail::load_image_guess(p)?;

    // 推理（引擎加锁，独占 ONNX 会话）
    let detections = {
        let mut guard = state.face.lock().map_err(|e| e.to_string())?;
        let engine = guard.as_mut().ok_or("人脸模型未加载")?;
        let dets = engine.detect_image(&img)?;
        let mut out = Vec::with_capacity(dets.len());
        for d in &dets {
            if let Ok(v) = engine.embed(&img, &d.landmarks) {
                out.push((d.clone(), v));
            }
        }
        out
    };

    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    for (d, vector) in detections {
        let side = d.w.min(d.h);
        let (gray, gw, gh) = crate::face_quality::crop_gray(
            &img,
            (
                d.x.max(0.0) as u32,
                d.y.max(0.0) as u32,
                d.w as u32,
                d.h as u32,
            ),
        );
        let q = crate::face_quality::evaluate(&gray, gw, gh, side);
        let record = crate::face_store::FaceRecord {
            face_id: ulid::Ulid::new().to_string(),
            photo_id: photo_id.to_string(),
            bbox_x: d.x,
            bbox_y: d.y,
            bbox_w: d.w,
            bbox_h: d.h,
            quality: Some(q.quality),
            blur_score: Some(q.blur_score),
            noise_score: Some(q.noise_score),
            quality_rejected: q.rejected,
            model_version: engine_version.to_string(),
            vector,
            is_excluded: false,
            assigned_round: 0,
        };
        let _ = crate::face_store::upsert_face(&conn, &record);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 队列 runner：后台线程逐条取任务 → 调 process_one → settle → 发进度事件
// ---------------------------------------------------------------------------

/// 从照片 id 取主文件路径。队列只能用 photo_id 定位，这里补上路径查询。
fn primary_path_for_photo(conn: &rusqlite::Connection, photo_id: &str) -> Option<String> {
    conn.query_row(
        "SELECT f.path FROM files f WHERE f.photo_id=?1 AND f.role='primary' LIMIT 1",
        rusqlite::params![photo_id],
        |r| r.get(0),
    )
    .ok()
}

/// 启动某 kind 的 runner（已在跑则返回 false）。
/// 线程内每处理一条都短锁 claim/settle，**处理期间不持锁**。
pub(crate) fn start_runner(
    state: &AppState,
    app: tauri::AppHandle,
    kind: crate::jobs::JobKind,
) -> Result<bool, String> {
    {
        let mut guard = state.runners.lock().map_err(|e| e.to_string())?;
        if guard.contains_key(kind.as_str()) {
            return Ok(false); // 已在跑，不重复起线程
        }
        // 先占位，防止并发调用起两个线程
        guard.insert(
            kind.as_str().to_string(),
            RunnerHandle {
                cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                paused: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                join: None,
            },
        );
    }

    let cancel = state.runners.lock().unwrap()[kind.as_str()].cancel.clone();
    let paused = state.runners.lock().unwrap()[kind.as_str()].paused.clone();
    let kind_str = kind.as_str().to_string();
    let s = state.clone();
    let join = std::thread::Builder::new()
        .name(format!("lumina-job-{}", kind_str))
        .spawn(move || {
            run_loop(&s, &app, kind, &cancel, &paused);
            // 线程结束：清掉自己的 handle，使下次 run_jobs 能重新启动
            if let Ok(mut guard) = s.runners.lock() {
                guard.remove(&kind_str);
            }
        })
        .map_err(|e| format!("启动任务线程失败: {}", e))?;

    // 把 join handle 填回占位项（不阻塞）
    if let Ok(mut guard) = state.runners.lock() {
        if let Some(h) = guard.get_mut(kind.as_str()) {
            h.join = Some(join);
        }
    }
    Ok(true)
}

/// 请求取消某 kind 的 runner：置标志 + pending 批量转 cancelled。
/// 返回值 = 被取消/中断的任务数（补漏只中断当前任务，见下）。
pub(crate) fn cancel_runner(state: &AppState, kind: crate::jobs::JobKind) -> Result<usize, String> {
    let active = {
        let guard = state.runners.lock().map_err(|e| e.to_string())?;
        match guard.get(kind.as_str()) {
            Some(h) => {
                h.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                true
            }
            None => false,
        }
    };
    // P1-5 取消语义（SPEC §5.4）：其余 pending 补漏任务**不动**（保留续跑），
    // 只中断当前任务——由 runner 走 reschedule_interrupted 回 pending 存 cursor。
    if kind == crate::jobs::JobKind::FaceBackfill {
        return Ok(if active { 1 } else { 0 });
    }
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::jobs::cancel_pending(&conn, kind)
}

/// 本轮是否该取任务：既未取消、也未暂停。抽成纯函数以便单测（T5.4）。
fn should_claim(paused: &std::sync::atomic::AtomicBool, cancel: &std::sync::atomic::AtomicBool) -> bool {
    !cancel.load(std::sync::atomic::Ordering::SeqCst)
        && !paused.load(std::sync::atomic::Ordering::SeqCst)
}

/// run_loop 单条任务的统一结果（P1-5 拆出补漏分支）。
enum StepOutcome {
    /// 普通任务成功。
    OkJob,
    /// 补漏完成，`n` = 本次处理脸数（job-progress `done` 语义，CONTRACT §4）。
    OkFaces(usize),
    /// 补漏被取消：带保存 cursor 的负载回 pending，`attempts` 不动（K4）。
    Interrupted(crate::jobs::BackfillPayload),
    Err(String),
}

fn run_loop(
    state: &AppState,
    app: &tauri::AppHandle,
    kind: crate::jobs::JobKind,
    cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    paused: &std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    let mut done = 0usize;
    let mut failed = 0usize;
    let mut since_emit = 0usize;
    let mut last_emit = std::time::Instant::now();

    loop {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
        // 暂停（T5.4）：不 claim、不 exit —— 线程留着，「继续」只清标志即可恢复。
        // 若这里 break，线程会退出并清掉 handle，用户点「继续」就得重建线程（还要过模型检查）。
        if !should_claim(paused, cancel) {
            std::thread::sleep(std::time::Duration::from_millis(100));
            continue;
        }

        let job = {
            let conn = match state.conn.lock() {
                Ok(c) => c,
                Err(e) => {
                    crate::log_error!("[jobs] 取任务锁失败: {}", e);
                    break;
                }
            };
            crate::jobs::claim_next(&conn, kind)
        };
        let job = match job {
            Ok(Some(j)) => j,
            Ok(None) => {
                // 队列空：低水位补一批；补不到就退出线程（不轮询、不占 CPU）
                let refilled = {
                    let conn = match state.conn.lock() {
                        Ok(c) => c,
                        Err(_) => break,
                    };
                    crate::jobs::enqueue_missing(&conn, kind).unwrap_or(0)
                };
                if refilled == 0 {
                    break;
                }
                continue;
            }
            Err(e) => {
                crate::log_error!("[jobs] 取任务失败: {}", e);
                break;
            }
        };

        let photo_id = job.photo_id.clone().unwrap_or_default();
        let step: StepOutcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // P1-5：补漏任务不查主文件、不加载人脸模型——只做向量比对（DESIGN §3.2）
            if kind == crate::jobs::JobKind::FaceBackfill {
                let raw = job.payload_json.clone().unwrap_or_else(|| {
                    crate::jobs::BackfillPayload::new_default().to_json()
                });
                let payload = match crate::jobs::parse_backfill_payload(&raw) {
                    Ok(p) => p,
                    Err(e) => return StepOutcome::Err(e),
                };
                // 先发进度、取 pending 快照再加锁：进度回调在**持锁期间**发事件，
                // 内部再锁 conn 会死锁（emit_progress 会锁 conn，故快照外提）
                emit_progress(state, app, kind, done, failed);
                let pending_snap = {
                    state.conn.lock().ok()
                        .and_then(|c| crate::jobs::stats(&c, kind).ok())
                        .map(|s| s.pending)
                        .unwrap_or(0)
                };
                let conn = match state.conn.lock() {
                    Ok(c) => c,
                    Err(e) => return StepOutcome::Err(format!("锁失败: {}", e)),
                };
                // CONTRACT §4 节流：每 20 脸或 100ms 先到者发一次；
                // `done` = 已处理脸数（本任务前累计 + 本任务内进度）
                let base_done = done;
                let failed_snap = failed;
                let job_faces = std::cell::Cell::new(0usize);
                let since_emit = std::cell::Cell::new(0usize);
                let last_emit = std::cell::Cell::new(std::time::Instant::now());
                let on_progress = |_cursor: i64| {
                    let n = job_faces.get() + 1;
                    job_faces.set(n);
                    let se = since_emit.get() + 1;
                    since_emit.set(se);
                    if se >= 20
                        || last_emit.get().elapsed() >= std::time::Duration::from_millis(100)
                    {
                        since_emit.set(0);
                        last_emit.set(std::time::Instant::now());
                        let _ = app.emit(
                            "job-progress",
                            serde_json::json!({
                                "kind": kind.as_str(), "done": base_done + n,
                                "failed": failed_snap, "pending": pending_snap,
                                "current": null
                            }),
                        );
                    }
                };
                match crate::face_cluster::backfill_photo_core_with_progress(
                    &conn,
                    &photo_id,
                    &payload,
                    cancel.as_ref(),
                    &on_progress,
                ) {
                    Ok(crate::face_cluster::BackfillOutcome::Completed { processed }) => {
                        StepOutcome::OkFaces(processed)
                    }
                    Ok(crate::face_cluster::BackfillOutcome::Interrupted { cursor }) => {
                        StepOutcome::Interrupted(crate::jobs::BackfillPayload {
                            cursor,
                            ..payload
                        })
                    }
                    Err(e) => StepOutcome::Err(e),
                }
            } else {
                let path = {
                    let conn = match state.conn.lock() {
                        Ok(c) => c,
                        Err(e) => return StepOutcome::Err(format!("锁失败: {}", e)),
                    };
                    primary_path_for_photo(&conn, &photo_id)
                };
                match path {
                    Some(p) => match process_one(state, kind, &photo_id, &p) {
                        Ok(()) => StepOutcome::OkJob,
                        Err(e) => StepOutcome::Err(e),
                    },
                    None => StepOutcome::Err(format!("照片 {} 没有主文件路径", photo_id)),
                }
            }
        }))
        .unwrap_or(StepOutcome::Err("处理器 panic".to_string()));

        match step {
            StepOutcome::OkJob => {
                done += 1;
                // settle 单条失败不影响整队
                if let Ok(conn) = state.conn.lock() {
                    let _ = crate::jobs::settle(&conn, &job.id, Ok(()));
                }
            }
            StepOutcome::OkFaces(n) => {
                done += n;
                if let Ok(conn) = state.conn.lock() {
                    let _ = crate::jobs::settle(&conn, &job.id, Ok(()));
                }
            }
            StepOutcome::Interrupted(payload) => {
                // K4：当前任务回 pending 保存 cursor，attempts 不动；其余 pending 不动
                if let Ok(conn) = state.conn.lock() {
                    let _ = crate::jobs::reschedule_interrupted(&conn, &job.id, &payload);
                }
                crate::log_info!(
                    "[queue] 补漏取消 photo={} cursor={}",
                    photo_id,
                    payload.cursor
                );
                emit_progress(state, app, kind, done, failed);
                break;
            }
            StepOutcome::Err(e) => {
                failed += 1;
                crate::log_error!("[jobs] {} 处理失败 {}: {}", kind.as_str(), photo_id, e);
                if let Ok(conn) = state.conn.lock() {
                    let _ = crate::jobs::settle(&conn, &job.id, Err(e));
                }
            }
        }

        // 节流：每 20 条或距上次 ≥100ms 发一次
        since_emit += 1;
        if since_emit >= 20 || last_emit.elapsed() >= std::time::Duration::from_millis(100) {
            emit_progress(state, app, kind, done, failed);
            since_emit = 0;
            last_emit = std::time::Instant::now();
        }
    }

    // P0-3：队列结束后做一次 TRUNCATE checkpoint，避免 -wal 长期累积。
    if let Ok(conn) = state.conn.lock() {
        if let Err(e) = crate::db::wal_checkpoint(&conn) {
            crate::log_error!("[jobs] WAL checkpoint 失败: {}", e);
        }
    }

    // 排空 / 取消时必发一次终态事件
    let pending = {
        let conn = state.conn.lock().ok();
        conn.and_then(|c| crate::jobs::stats(&c, kind).ok())
            .map(|s| s.pending)
            .unwrap_or(0)
    };
    crate::log_info!(
        "[queue] runner 结束 kind={} done={} failed={} pending={}",
        kind.as_str(),
        done,
        failed,
        pending
    );
    emit_progress(state, app, kind, done, failed);
    let _ = app.emit(
        "job-progress",
        serde_json::json!({
            "kind": kind.as_str(), "done": done, "failed": failed,
            "pending": pending, "current": null, "finished": true
        }),
    );
}

fn emit_progress(
    state: &AppState,
    app: &tauri::AppHandle,
    kind: crate::jobs::JobKind,
    done: usize,
    failed: usize,
) {
    let pending = {
        state.conn.lock().ok()
            .and_then(|c| crate::jobs::stats(&c, kind).ok())
            .map(|s| s.pending)
            .unwrap_or(0)
    };
    let _ = app.emit(
        "job-progress",
        serde_json::json!({
            "kind": kind.as_str(), "done": done, "failed": failed,
            "pending": pending, "current": null
        }),
    );
}

// ---------------------------------------------------------------------------
// 队列命令（P0-1）
// ---------------------------------------------------------------------------

/// 按 photoId 取一个代表原图路径（人物相册等人脸缩略图右键菜单用）。
/// 优先 role='primary'，否则按 path 排序取第一条；不写人脸图片/特征到日志。
fn photo_path_by_id_core(conn: &Connection, photo_id: &str) -> Result<String, String> {
    let path = conn
        .query_row(
            "SELECT path FROM files WHERE photo_id=?1 \
             ORDER BY CASE WHEN role='primary' THEN 0 ELSE 1 END, path LIMIT 1",
            params![photo_id],
            |r| r.get::<_, String>(0),
        )
        .map_err(|_| format!("找不到该照片的原图路径: {}", photo_id))?;
    crate::log_debug!("[reveal] 按 photoId 解析原图路径成功");
    Ok(path)
}

/// 前端右键菜单：只有 photoId 时先解析出原图路径再定位。
#[tauri::command]
pub fn photo_path_by_id(state: State<'_, AppState>, photo_id: String) -> Result<String, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    photo_path_by_id_core(&conn, &photo_id)
}

/// 在系统文件管理器中定位到文件/目录并选中它（2026-12-03）。
///
/// 用 std::process::Command 直接调系统命令，不引入 tauri-plugin-opener 依赖：
/// - Windows：`explorer.exe /select, <path>`（两段传参，路径含空格也可靠）；
/// - macOS：`open -R <path>`；
/// - Linux：`xdg-open <父目录>`。
/// 失败只返回可读错误，前端提示用户；日志留痕。
#[tauri::command]
pub fn reveal_in_folder(path: String) -> Result<(), String> {
    use std::path::Path;
    let target = Path::new(&path);
    if !target.exists() {
        return Err(format!("文件不存在: {}", path));
    }
    #[cfg(target_os = "windows")]
    let result = std::process::Command::new("explorer.exe")
        .arg("/select,")
        .arg(&path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("打开文件管理器失败: {}", e));
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open")
        .arg("-R")
        .arg(&path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("打开文件管理器失败: {}", e));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let result = {
        let parent = target.parent().unwrap_or(target);
        std::process::Command::new("xdg-open")
            .arg(parent)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("打开文件管理器失败: {}", e))
    };
    match &result {
        Ok(()) => crate::log_info!("[reveal] 定位到文件: {}", path),
        Err(e) => crate::log_warn!("[reveal] 定位失败 {}: {}", path, e),
    }
    result
}

/// 前端日志桥（2026-12-03）：浏览器侧错误/关键流程写进同一份落盘日志。
/// 失败也返回 Ok —— 日志写入本身绝不能让前端调用方报错。
#[tauri::command]
pub fn log_frontend(level: String, message: String, source: Option<String>) -> Result<(), String> {
    crate::logging::frontend_log(&level, message, source);
    Ok(())
}

#[tauri::command]
pub fn job_stats(state: State<'_, AppState>, kind: String) -> Result<crate::jobs::JobStats, String> {
    let k = crate::jobs::JobKind::parse(&kind)?;
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::jobs::stats(&conn, k)
}

/// P1-16：命令体抽成可测内部函数（Y1 幂等单测直接调用），返回 JSON 逐字不变。
pub(crate) fn do_enqueue_jobs(
    state: &AppState,
    kind: crate::jobs::JobKind,
) -> Result<serde_json::Value, String> {
    let inserted = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        // 前端「补充入队」是人触发的显式补队，允许为已放弃的照片另起一条 pending。
        crate::jobs::enqueue_missing_reviving(&conn, kind)?
    };
    let backlog = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        crate::jobs::stats(&conn, kind)?
    };
    Ok(serde_json::json!({
        "inserted": inserted,
        "backlog": backlog.pending + backlog.running
    }))
}

#[tauri::command(async)]
pub fn enqueue_jobs(state: State<'_, AppState>, kind: String) -> Result<serde_json::Value, String> {
    do_enqueue_jobs(&state, crate::jobs::JobKind::parse(&kind)?)
}

#[tauri::command(async)]
pub fn run_jobs(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    kind: String,
) -> Result<serde_json::Value, String> {
    let k = crate::jobs::JobKind::parse(&kind)?;
    // 模型未加载时直接返回可读错误，避免队列把"没加载模型"记成照片失败次数
    let check = match k {
        crate::jobs::JobKind::Embed => {
            let g = state.clip.lock().map_err(|e| e.to_string())?;
            if g.is_none() { Some("模型未加载，请先调用 load_model") } else { None }
        }
        crate::jobs::JobKind::Ocr => {
            let g = state.ocr.lock().map_err(|e| e.to_string())?;
            if g.is_none() { Some("OCR 模型未加载，请先调用 load_ocr_model") } else { None }
        }
        crate::jobs::JobKind::Face => {
            let g = state.face_enabled.lock().map_err(|e| e.to_string())?;
            if !*g { Some("人脸识别未启用，请先在设置中确认启用") } else { None }
        }
        // 补漏只允许手动 run_face_backfill 触发（SPEC §5.4，绝不自动运行）
        crate::jobs::JobKind::FaceBackfill => {
            Some("补漏任务请使用 run_face_backfill 手动触发")
        }
    };
    if let Some(msg) = check {
        return Err(msg.to_string());
    }

    let state_arc = state.inner().clone();
    let started = start_runner(&state_arc, app, k)?;
    crate::log_info!("[queue] run_jobs kind={} started={}", kind, started);
    Ok(serde_json::json!({ "started": started }))
}

#[tauri::command(async)]
pub fn cancel_jobs(state: State<'_, AppState>, kind: String) -> Result<serde_json::Value, String> {
    let k = crate::jobs::JobKind::parse(&kind)?;
    let cancelled = cancel_runner(&state, k)?;
    Ok(serde_json::json!({ "cancelled": cancelled }))
}

// ---------------------------------------------------------------------------
// 人脸聚类夜间补漏（P1-5，2026-12-04；接口按 CONTRACT v2 冻结）
// ---------------------------------------------------------------------------

/// `run_face_backfill` 返回（CONTRACT §2）。
/// 注：Rust 侧带 `Face` 前缀——`commands::BackfillResult` 已被
/// `backfill_image_hashes`（哈希补算）占用，避免类型名冲突；
/// 前端 TS 接口仍叫 `BackfillResult`（不同文件互不冲突）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FaceBackfillResult {
    /// 本次新入队照片数（幂等：已有活跃任务的照片不重复入队）
    pub enqueued_jobs: i64,
    /// 候选脸总数（与入队同谓词，只读统计）
    pub candidate_faces: i64,
}

/// `face_backfill_status` 返回（CONTRACT §2）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FaceBackfillStatus {
    pub pending_jobs: i64,
    pub running_jobs: i64,
    pub candidate_faces: i64,
    pub last_run_at: Option<String>,
}

/// `cancel_face_backfill` 返回（CONTRACT §2）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelFaceBackfillResult {
    /// true = 有正在跑的补漏 runner 被请求中断（≤2s 停住）
    pub cancelled: bool,
}

/// 写 settings 表的字符串值（UPSERT，`face_backfill_last_run_at` 用）。
fn write_setting_string(conn: &rusqlite::Connection, key: &str, value: &str) -> Result<(), String> {
    let json = serde_json::to_string(value).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO settings (key, value_json) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
        rusqlite::params![key, json],
    )
    .map_err(|e| format!("写入设置失败: {}", e))?;
    Ok(())
}

/// 读 settings 表的字符串值（key 不存在或解析失败返回 None）。
fn read_setting_string(conn: &rusqlite::Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value_json FROM settings WHERE key = ?1", [key], |r| {
        r.get::<_, String>(0)
    })
    .ok()
    .and_then(|v| serde_json::from_str::<String>(&v).ok())
}

/// 手动触发补漏（SPEC §5.4 / CONTRACT §1）：门禁 → 入队候选照片 → 启动 runner。
/// **绝不自动运行**（enqueue_missing 对 face_backfill 恒返回 0）。
/// 门禁仅 `face_enabled`（TASKS T3.1）：补漏只比对**已有向量**，不加载人脸模型。
///
/// - `limit`：照片数，默认 500、必须 1..=2000（CONTRACT §3）。
/// - 无候选脸 / 无可用簇心 → `enqueuedJobs=0` 正常返回，不报错。
/// - 已有 pending（上次取消续跑）时同样会启动 runner。
#[tauri::command(async)]
pub fn run_face_backfill(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    limit: Option<i64>,
) -> Result<FaceBackfillResult, String> {
    {
        let enabled = state.face_enabled.lock().map_err(|e| e.to_string())?;
        if !*enabled {
            return Err("人脸识别未启用，请先在设置中确认启用".to_string());
        }
    }
    let limit = match limit {
        None => 500,
        Some(l) if (1..=2000).contains(&l) => l,
        Some(_) => return Err("limit 必须在 1 到 2000 之间".to_string()),
    };
    let (enqueued, candidate_faces) = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let candidate_faces = crate::jobs::count_backfill_candidates(&conn)?;
        // 无可用簇心 → 不入队（挂了也白挂），按契约正常返回 enqueuedJobs=0
        let enqueued = if crate::face_cluster::unlocked_centers(&conn)?.is_empty() {
            0
        } else {
            crate::jobs::enqueue_backfill(&conn, limit)? as i64
        };
        if enqueued > 0 {
            write_setting_string(&conn, "face_backfill_last_run_at", &chrono::Utc::now().to_rfc3339())?;
        }
        (enqueued, candidate_faces)
    };
    // 有任务（新入队或上次取消留下的 pending）才起 runner；幂等：已在跑则不重复起
    let pending = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        crate::jobs::stats(&conn, crate::jobs::JobKind::FaceBackfill)?.pending
    };
    let started = if pending > 0 {
        let state_arc = state.inner().clone();
        start_runner(&state_arc, app, crate::jobs::JobKind::FaceBackfill)?
    } else {
        false
    };
    crate::log_info!(
        "[queue] run_face_backfill enqueued={} candidates={} started={}",
        enqueued,
        candidate_faces,
        started
    );
    Ok(FaceBackfillResult {
        enqueued_jobs: enqueued,
        candidate_faces,
    })
}

/// 补漏状态（CONTRACT §1，sync）：队列计数 + 候选脸总数 + 最近一次入队时间。
#[tauri::command]
pub fn face_backfill_status(state: State<'_, AppState>) -> Result<FaceBackfillStatus, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let stats = crate::jobs::stats(&conn, crate::jobs::JobKind::FaceBackfill)?;
    let candidate_faces = crate::jobs::count_backfill_candidates(&conn)?;
    let last_run_at = read_setting_string(&conn, "face_backfill_last_run_at");
    Ok(FaceBackfillStatus {
        pending_jobs: stats.pending,
        running_jobs: stats.running,
        candidate_faces,
        last_run_at,
    })
}

/// 取消补漏（SPEC §5.4 / CONTRACT §1）：中断当前任务（回 pending 存 cursor，≤2s），
/// 其余 pending 补漏任务不动，可再次 run_face_backfill 续跑。
#[tauri::command(async)]
pub fn cancel_face_backfill(state: State<'_, AppState>) -> Result<CancelFaceBackfillResult, String> {
    let n = cancel_runner(&state, crate::jobs::JobKind::FaceBackfill)?;
    Ok(CancelFaceBackfillResult { cancelled: n > 0 })
}

// ---------------------------------------------------------------------------
// 暂停 / 继续（P0-1 T5.4）
// ---------------------------------------------------------------------------

/// 暂停/继续的共用实现：**只在 runner 存在时生效**。
///
/// 返回 `(paused, running)`：`running=false` 表示该 kind 当前没有 worker 线程
/// （队列没在跑，或已取消/排空退出）。此时不报错、也不凭空起线程——起线程要先过
/// 模型检查，那是 `run_jobs` 的职责；前端据此把按钮渲染成「未运行」而不是「继续」。
fn set_runner_paused(
    state: &AppState,
    kind: crate::jobs::JobKind,
    paused: bool,
) -> Result<(bool, bool), String> {
    let guard = state.runners.lock().map_err(|e| e.to_string())?;
    match guard.get(kind.as_str()) {
        Some(h) => {
            h.paused
                .store(paused, std::sync::atomic::Ordering::SeqCst);
            Ok((paused, true))
        }
        None => Ok((false, false)),
    }
}

/// runner 运行态（供前端决定显示「暂停」还是「继续」）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunnerState {
    pub kind: String,
    pub running: bool,
    pub paused: bool,
}

/// 一次返回三种 kind 的运行态，省掉前端 3 次 invoke（T5.4）。
#[tauri::command]
pub fn job_runner_states(state: State<'_, AppState>) -> Result<Vec<RunnerState>, String> {
    let guard = state.runners.lock().map_err(|e| e.to_string())?;
    Ok([
        crate::jobs::JobKind::Embed,
        crate::jobs::JobKind::Ocr,
        crate::jobs::JobKind::Face,
        crate::jobs::JobKind::FaceBackfill,
    ]
    .iter()
    .map(|k| match guard.get(k.as_str()) {
        Some(h) => RunnerState {
            kind: k.as_str().to_string(),
            running: true,
            paused: h.paused.load(std::sync::atomic::Ordering::SeqCst),
        },
        None => RunnerState {
            kind: k.as_str().to_string(),
            running: false,
            paused: false,
        },
    })
    .collect())
}

/// 暂停某 kind 的队列：不 claim 新任务，线程保留；正在处理的那一张会跑完。
#[tauri::command]
pub fn pause_jobs(state: State<'_, AppState>, kind: String) -> Result<serde_json::Value, String> {
    let k = crate::jobs::JobKind::parse(&kind)?;
    let (paused, running) = set_runner_paused(&state, k, true)?;
    crate::log_info!("[queue] pause kind={} paused={} running={}", kind, paused, running);
    Ok(serde_json::json!({ "paused": paused, "running": running }))
}

/// 继续某 kind 的队列：清暂停标志，worker 下一轮（≤100ms）即恢复 claim。
#[tauri::command]
pub fn resume_jobs(state: State<'_, AppState>, kind: String) -> Result<serde_json::Value, String> {
    let k = crate::jobs::JobKind::parse(&kind)?;
    let (paused, running) = set_runner_paused(&state, k, false)?;
    crate::log_info!("[queue] resume kind={} paused={} running={}", kind, paused, running);
    Ok(serde_json::json!({ "paused": paused, "running": running }))
}

#[tauri::command(async)]
pub fn retry_failed_jobs(
    state: State<'_, AppState>,
    kind: Option<String>,
) -> Result<serde_json::Value, String> {
    let k = match kind.as_deref() {
        None | Some("") => None,
        Some(s) => Some(crate::jobs::JobKind::parse(s)?),
    };
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let retried = crate::jobs::retry_failed(&conn, k)?;
    Ok(serde_json::json!({ "retried": retried }))
}

// ---------------------------------------------------------------------------
// 失败可见与可重试（P0-2）
// ---------------------------------------------------------------------------

/// 失败清单（分页）。`kind` 为 None/省略时返回全部三种类型。
/// 分类在查询内逐行现算，锁持有时间只覆盖 SQL 本身。
#[tauri::command(async)]
pub fn list_job_failures(
    state: State<'_, AppState>,
    kind: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<Vec<crate::jobs::FailureRow>, String> {
    let k = match kind.as_deref() {
        None | Some("") => None,
        Some(s) => Some(crate::jobs::JobKind::parse(s)?),
    };
    let limit = limit.unwrap_or(50).clamp(1, 200);
    let offset = offset.unwrap_or(0).max(0);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::jobs::list_failures(&conn, k, limit, offset)
}

/// 状态栏徽标计数。单条 GROUP BY，亚毫秒，保持 sync（契约 §1）。
#[tauri::command]
pub fn failure_counts(state: State<'_, AppState>) -> Result<crate::jobs::FailureCounts, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::jobs::counts_by_kind(&conn)
}

/// 单条重试：failed → pending（attempts 归零）。成功后尝试自动拉起对应 runner——
/// 用户点重试的期望是"开始重新处理"，而不是"变回排队但没人管"（DESIGN §3.3）。
/// 模型未加载时 start_runner 会失败：静默忽略，任务留在 pending，
/// 由前端下次自动流水线或用户手动触发处理。
#[tauri::command(async)]
pub fn retry_job(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    job_id: String,
) -> Result<serde_json::Value, String> {
    let kind = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        crate::jobs::retry_job(&conn, &job_id)?
    };
    let state_arc = state.inner().clone();
    if let Err(e) = start_runner(&state_arc, app, kind) {
        crate::log_error!("[jobs] 重试后自动拉起 {} runner 失败（任务保持 pending）: {}", kind.as_str(), e);
    }
    Ok(serde_json::json!({ "ok": true }))
}

/// 忽略失败项：failed → cancelled，不再提示。不影响原图与已建索引。
#[tauri::command(async)]
pub fn dismiss_failures(
    state: State<'_, AppState>,
    kind: Option<String>,
) -> Result<serde_json::Value, String> {
    let k = match kind.as_deref() {
        None | Some("") => None,
        Some(s) => Some(crate::jobs::JobKind::parse(s)?),
    };
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let dismissed = crate::jobs::dismiss_failed(&conn, k)?;
    Ok(serde_json::json!({ "dismissed": dismissed }))
}

/// 同步排空队列：取任务 → 调 handle → 结算。供三个旧命令的薄封装使用。
///
/// 与后台 runner 共用 `claim_next` / `settle`，所以"命令能处理的，队列也能处理"，
/// 不会出现两条代码路径行为分叉。每次只在取/结算时短锁，处理期间不持锁。
/// `limit` 是本次最多尝试的任务数（包括失败重试）。
fn drain_jobs_sync<F>(
    state: &AppState,
    kind: crate::jobs::JobKind,
    limit: usize,
    mut handle: F,
) -> Result<(usize, usize), String>
where
    F: FnMut(&AppState, &str, &str) -> Result<(), String>,
{
    let mut processed = 0usize;
    let mut failed = 0usize;
    for _ in 0..limit {
        let job = {
            let conn = state.conn.lock().map_err(|e| e.to_string())?;
            crate::jobs::claim_next(&conn, kind)?
        };
        let Some(job) = job else { break };
        let photo_id = job.photo_id.unwrap_or_default();
        let path = {
            let conn = state.conn.lock().map_err(|e| e.to_string())?;
            primary_path_for_photo(&conn, &photo_id)
        };
        let outcome = match path {
            Some(p) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                handle(state, &photo_id, &p)
            }))
            .unwrap_or_else(|_| Err("处理器 panic".to_string())),
            None => Err(format!("照片 {} 没有主文件路径", photo_id)),
        };
        match &outcome {
            Ok(()) => processed += 1,
            Err(e) => {
                failed += 1;
                crate::log_error!("[jobs] 同步排空 {} 失败 {}: {}", kind.as_str(), photo_id, e);
            }
        }
        {
            let conn = state.conn.lock().map_err(|e| e.to_string())?;
            crate::jobs::settle(&conn, &job.id, outcome)?;
        }
    }
    Ok((processed, failed))
}

/// 旧命令薄封装的公共部分：补队 → 排空，直到达到 limit 或确实没有任务。
/// `limit=None` 表示处理当前全部缺项（分批入队，单次入队上限仍受 jobs.rs 约束）。
fn run_old_command<F>(
    state: &AppState,
    kind: crate::jobs::JobKind,
    limit: Option<usize>,
    handle: F,
) -> Result<(usize, usize), String>
where
    F: FnMut(&AppState, &str, &str) -> Result<(), String>,
{
    let max = limit.unwrap_or(usize::MAX);
    let mut processed = 0usize;
    let mut failed = 0usize;
    let mut handle = handle;
    while processed + failed < max {
        let inserted = {
            let conn = state.conn.lock().map_err(|e| e.to_string())?;
            crate::jobs::enqueue_missing(&conn, kind)?
        };
        let remaining = max - processed - failed;
        let (p, f) = drain_jobs_sync(state, kind, remaining, &mut handle)?;
        processed += p;
        failed += f;
        // 没有任务被取到：要么真没了，要么已被另一个 runner 取走，退出避免空转。
        if p == 0 && f == 0 {
            let _ = inserted;
            break;
        }
    }
    Ok((processed, failed))
}

// 三个旧命令的返回结构**不同构**，集中在这里构造并用单测钉住键名。
fn embed_result(processed: usize, failed: usize, vectorized: i64) -> serde_json::Value {
    serde_json::json!({
        "processed": processed, "failed": failed,
        "total": processed + failed, "vectorized": vectorized,
    })
}

fn ocr_result(
    processed: usize,
    failed: usize,
    with_text: usize,
    ocr_docs: i64,
) -> serde_json::Value {
    serde_json::json!({
        "processed": processed, "failed": failed,
        "total": processed + failed, "withText": with_text, "ocrDocs": ocr_docs,
    })
}

fn face_result(
    processed: usize,
    failed: usize,
    faces: usize,
    rejected: usize,
) -> serde_json::Value {
    serde_json::json!({
        "processed": processed, "failed": failed,
        "total": processed + failed, "faces": faces, "rejected": rejected,
    })
}

/// 批量向量化（旧命令薄封装）：入队 → 走同一套 claim/settle 同步排空。
/// 返回结构与改造前完全一致：`{ processed, failed, total, vectorized }`。
///
/// ⚠️ 必须 `async`：单张 CLIP 推理 + 全库遍历是分钟级操作，留在主线程会冻结窗口。
#[tauri::command(async)]
pub fn embed_photos(
    state: State<'_, AppState>,
    _app: tauri::AppHandle,
    limit: Option<usize>,
) -> Result<serde_json::Value, String> {
    {
        let guard = state.clip.lock().map_err(|e| e.to_string())?;
        if guard.is_none() {
            return Err("模型未加载，请先调用 load_model".to_string());
        }
    }

    let kind = crate::jobs::JobKind::Embed;
    let (processed, failed) = run_old_command(&state, kind, limit, |s, photo_id, path| {
        process_one(s, kind, photo_id, path)
    })?;

    let final_conn = state.conn.lock().map_err(|e| e.to_string())?;
    let vectorized = vector_store::count_embeddings(
        &final_conn,
        crate::model_registry::CLIP_MODEL_VERSION,
    ).unwrap_or(0);
    drop(final_conn);
    Ok(embed_result(processed, failed, vectorized))
}

/// 自然语言搜图：文本→向量→Top-K。返回照片 id + 相似度分数。
///
/// 文本编码 + 向量检索在后台线程执行（大库时 USearch 检索可能占几十毫秒）。
#[tauri::command(async)]
pub fn search_text(
    state: State<'_, AppState>,
    query: String,
    top_k: Option<usize>,
) -> Result<Vec<SearchHit>, String> {
    if query.trim().is_empty() {
        return Ok(Vec::new());
    }
    let t0 = std::time::Instant::now();
    // 文本编码
    let vector = {
        let mut guard = state.clip.lock().map_err(|e| e.to_string())?;
        let model = guard.as_mut().ok_or("模型未加载，请先调用 load_model")?;
        model.encode_text(&query)?
    };
    // 从库加载所有向量（当前用暴力扫描，保证正确性；10万级再切 USearch）
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let records: Vec<VecRecord> = vector_store::load_embeddings(
        &conn, crate::model_registry::CLIP_MODEL_VERSION,
    )?;
    // P1-6：语义搜索候选先按统一可见性规则过滤，隐藏照片不出现在结果里。
    let visible = crate::dedupe::visible_photo_ids(&conn)?;
    drop(conn);
    let records: Vec<VecRecord> = records
        .into_iter()
        .filter(|r| visible.contains(&r.photo_id))
        .collect();
    let mut store = vector_store::BruteForceStore::default();
    store.build(&records)?;
    // 返回按余弦相似度降序的 topK 结果，不做阈值过滤：前端卡片显示相似度百分比，
    // 由用户按分数自行判断。CLIP 余弦只保证排序不保证"相关"，分数连续分布没有
    // 天然分界线（实测「艺考」对 264 张真实向量：0.26~0.43 连续，Top-1 0.43 命中）。
    let hits = store.search(&vector, top_k.unwrap_or(20).min(200))?;
    crate::log_duration!("search_text", t0, "query_len={} hits={}", query.len(), hits.len());
    Ok(hits)
}

// ===== 阶段 3：OCR 检索 =====

/// OCR 模型状态（供前端显示"是否需要下载 OCR 模型"）。
#[tauri::command]
pub fn ocr_status(state: State<'_, AppState>) -> serde_json::Value {
    let status = crate::ocr::status(&state.data_dir);
    let loaded = state.ocr.lock().map(|g| g.is_some()).unwrap_or(false);
    let error = state.ocr_error.lock().ok().and_then(|g| g.clone());
    serde_json::json!({
        "version": status.version,
        "detReady": status.det_ready,
        "recReady": status.rec_ready,
        "dictReady": status.dict_ready,
        "ready": status.ready,
        "loaded": loaded,
        "error": error,
        "message": status.message,
        "paths": {
            "det": status.det_path,
            "rec": status.rec_path,
            "dict": status.dict_path,
        }
    })
}

/// 加载 OCR 模型（含 SHA256 校验，红线）。返回加载结果与耗时。
/// 加载 OCR 模型（含 SHA256 校验，红线）。耗时操作，必须离开主线程。
#[tauri::command(async)]
pub fn load_ocr_model(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    // 已加载则直接返回
    {
        let guard = state.ocr.lock().map_err(|e| e.to_string())?;
        if guard.is_some() {
            return Ok(serde_json::json!({ "loaded": true, "cached": true }));
        }
    }
    let start = std::time::Instant::now();
    // 复用共享 ort 环境（与 CLIP 共用同一份 onnxruntime.dll）
    let env = ensure_ort_env(&state)?;
    match OcrEngine::load(&state.data_dir, &env) {
        Ok(engine) => {
            if let Ok(mut guard) = state.ocr.lock() {
                *guard = Some(engine);
            }
            if let Ok(mut err) = state.ocr_error.lock() {
                *err = None;
            }
            crate::log_duration!("model_load_ocr", start);
            Ok(serde_json::json!({
                "loaded": true,
                "cached": false,
                "ms": start.elapsed().as_millis(),
            }))
        }
        Err(e) => {
            crate::log_duration!("model_load_ocr", start, "result=failed");
            if let Ok(mut err) = state.ocr_error.lock() {
                *err = Some(e.clone());
            }
            Err(e)
        }
    }
}

/// 批量 OCR（旧命令薄封装）：入队 → 队列排空。返回结构保持不变：
/// `{ processed, failed, total, withText, ocrDocs }`（比 embed 多两个字段）。
#[tauri::command(async)]
pub fn ocr_photos(
    state: State<'_, AppState>,
    _app: tauri::AppHandle,
    limit: Option<usize>,
) -> Result<serde_json::Value, String> {
    {
        let guard = state.ocr.lock().map_err(|e| e.to_string())?;
        if guard.is_none() {
            return Err("OCR 模型未加载，请先调用 load_ocr_model".to_string());
        }
    }

    let engine_version = crate::model_registry::OCR_ENGINE_VERSION;
    let kind = crate::jobs::JobKind::Ocr;
    let mut with_text = 0usize;
    let (processed, failed) = run_old_command(&state, kind, limit, |s, photo_id, path| {
        process_one(s, kind, photo_id, path)?;
        // 保持旧返回结构：with_text 是"识别到非空文字"的张数
        let conn = s.conn.lock().map_err(|e| e.to_string())?;
        let text: Option<String> = conn
            .query_row(
                "SELECT text FROM ocr_docs WHERE photo_id=?1 AND engine_version=?2",
                rusqlite::params![photo_id, engine_version],
                |r| r.get(0),
            )
            .ok();
        drop(conn);
        if text.map_or(false, |t| !t.trim().is_empty()) {
            with_text += 1;
        }
        Ok(())
    })?;

    let final_conn = state.conn.lock().map_err(|e| e.to_string())?;
    let ocr_count = ocr_store::count_ocr_docs(&final_conn, engine_version).unwrap_or(0);
    drop(final_conn);
    Ok(ocr_result(processed, failed, with_text, ocr_count))
}

/// 按文件名/路径子串检索。文件名是用户亲手起的强信号（如「大宝.jpg」），
/// OCR 与 CLIP 都覆盖不到它，单列一路。score 固定 1.0，仅用于 RRF 排名。
#[tauri::command(async)]
pub fn search_by_name(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<SearchHit>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let pattern = format!("%{}%", q.replace('%', ""));
    // P1-6：路径匹配只落在未隐藏文件上，且照片本身须可见。
    let visible = crate::dedupe::photo_visible_where("p");
    let mut stmt = conn
        .prepare(&format!(
            "SELECT p.id FROM photos p \
             WHERE {visible} AND (p.display_name LIKE ?1 \
               OR EXISTS (SELECT 1 FROM files vf \
                          WHERE vf.photo_id = p.id AND vf.dedupe_removed = 0 AND vf.path LIKE ?1)) \
             ORDER BY p.taken_at DESC LIMIT ?2",
        ))
        .map_err(|e| format!("查询文件名失败: {}", e))?;
    let hits: Vec<SearchHit> = stmt
        .query_map(
            rusqlite::params![pattern, limit.unwrap_or(30).min(100) as i64],
            |r| Ok(SearchHit { photo_id: r.get::<_, String>(0)?, score: 1.0 }),
        )
        .map_err(|e| format!("读取文件名命中失败: {}", e))?
        .filter_map(|r| r.ok())
        .collect();
    Ok(hits)
}

/// 图片内文字检索：FTS5 全文检索 OCR 文本，返回命中照片 id 与高亮片段。
#[tauri::command(async)]
pub fn search_text_in_image(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<serde_json::Value>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let hits = ocr_store::search_text_in_image(&conn, &query, limit.unwrap_or(50))
        .map_err(|e| format!("全文检索失败: {}", e))?;
    Ok(hits
        .into_iter()
        .map(|h| {
            serde_json::json!({
                "photoId": h.photo_id,
                "text": h.text,
                "snippet": h.snippet,
                "score": h.score,
            })
        })
        .collect())
}

/// 读取单张照片的 OCR 文本（供前端展示命中详情）。
#[tauri::command]
pub fn get_ocr_text(state: State<'_, AppState>, photo_id: String) -> Result<serde_json::Value, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let found = ocr_store::get_ocr_text(
        &conn,
        &photo_id,
        crate::model_registry::OCR_ENGINE_VERSION,
    )
    .map_err(|e| format!("读取 OCR 文本失败: {}", e))?;
    match found {
        Some((text, engine_version, created_at)) => Ok(serde_json::json!({
            "photoId": photo_id,
            "text": text,
            "engineVersion": engine_version,
            "createdAt": created_at,
        })),
        None => Err("该照片暂无 OCR 文本".to_string()),
    }
}

// ===== 阶段 4：人脸聚类 =====

/// 人脸识别隐私开关的当前状态。
///
/// 关键约束（2026-12-01 依用户要求调整）：
/// **首次启用属于隐私功能授权，必须二次确认；之后记住选择、重启自动恢复。**
/// - 默认关闭；首次启用需前端弹窗确认（明确告知会做什么、存什么）。
/// - 启用状态持久化到 settings 表，重启恢复，不再重复弹窗。
/// - 关闭时：引擎卸载、**清空全部人脸数据**（faces / persons / face_person），
///   并置 `is_locked` 的人工修正记录也一并清除（属于同一份隐私数据），
///   因此停用永远需要二次确认。
#[tauri::command]
pub fn get_face_enabled(state: State<'_, AppState>) -> serde_json::Value {
    let enabled = state.face_enabled.lock().map(|g| *g).unwrap_or(false);
    serde_json::json!({ "enabled": enabled })
}

/// 设置人脸识别启用状态。
///
/// 语义（2026-12-01 依用户要求：人脸识别默认自动启用，无启用门槛）：
/// - **启用**（`enabled=true`）：不弹确认框（前端直接传 `confirm=true`）。
///   启用不是数据丢失操作，且告知文案在首次进入时已展示过。
/// - **关闭**（`enabled=false`）：会**清空全部人脸数据**（faces / persons /
///   face_person），属于数据丢失操作，**永远**必须确认（前端弹窗 + `confirm=true`
///   服务端兜底，防止前端漏弹窗静默删数据）。
/// - 开关持久化到 settings 表；`build_state` 默认自动启用（用户显式停用过才停）。
#[tauri::command]
pub fn set_face_enabled(
    state: State<'_, AppState>,
    enabled: bool,
    confirm: bool,
) -> Result<serde_json::Value, String> {
    if !confirm {
        return Err(if enabled {
            "启用人脸识别需要二次确认（confirm=true）".to_string()
        } else {
            "关闭人脸识别会删除全部人脸数据，需要二次确认（confirm=true）".to_string()
        });
    }

    if enabled {
        // 先持久化（用户明确授权过一次），再置内存开关。
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        write_setting_bool(&conn, "face_enabled", true)?;
        drop(conn);
        let mut guard = state.face_enabled.lock().map_err(|e| e.to_string())?;
        *guard = true;
        return Ok(serde_json::json!({ "enabled": true }));
    }

    // —— 关闭：清空全部人脸数据并卸载引擎 ——
    // 顺序：清数据 + 持久化开关（同一事务），再关内存开关，最后卸载引擎。
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("开启事务失败: {}", e))?;
    tx.execute("DELETE FROM face_person", [])
        .map_err(|e| format!("清除人脸归属失败: {}", e))?;
    tx.execute("DELETE FROM faces", [])
        .map_err(|e| format!("清除人脸记录失败: {}", e))?;
    tx.execute("DELETE FROM persons", [])
        .map_err(|e| format!("清除人物簇失败: {}", e))?;
    tx.execute(
        "INSERT INTO settings (key, value_json) VALUES ('face_enabled', 'false') \
         ON CONFLICT(key) DO UPDATE SET value_json = 'false'",
        [],
    )
    .map_err(|e| format!("写入设置失败: {}", e))?;
    tx.commit()
        .map_err(|e| format!("提交清除失败: {}", e))?;
    drop(conn);

    {
        let mut guard = state.face_enabled.lock().map_err(|e| e.to_string())?;
        *guard = false;
    }
    if let Ok(mut guard) = state.face.lock() {
        *guard = None;
    }
    Ok(serde_json::json!({ "enabled": false, "dataCleared": true }))
}

/// 人脸模型状态（供前端显示"是否需要下载人脸模型"）。
#[tauri::command]
pub fn face_status(state: State<'_, AppState>) -> serde_json::Value {
    let status = crate::face::status(&state.data_dir);
    let loaded = state.face.lock().map(|g| g.is_some()).unwrap_or(false);
    let error = state.face_error.lock().ok().and_then(|g| g.clone());
    let enabled = state.face_enabled.lock().map(|g| *g).unwrap_or(false);
    let (face_count, person_count, unassigned) = state
        .conn
        .lock()
        .ok()
        .and_then(|conn| {
            let fc = crate::face_store::count_faces(
                &conn,
                crate::model_registry::FACE_ENGINE_VERSION,
            )
            .ok()?;
            let pc = crate::face_store::count_persons(&conn).ok()?;
            let ua = crate::face_store::count_unassigned_faces(
                &conn,
                crate::model_registry::FACE_ENGINE_VERSION,
            )
            .ok()?;
            Some((fc, pc, ua))
        })
        .unwrap_or((0, 0, 0));
    serde_json::json!({
        "version": status.version,
        "detReady": status.det_ready,
        "recReady": status.rec_ready,
        "ready": status.ready,
        "loaded": loaded,
        "enabled": enabled,
        "error": error,
        "message": status.message,
        "faceCount": face_count,
        "personCount": person_count,
        "unassignedCount": unassigned,
        "cosineThreshold": crate::face::FACE_COSINE_THRESHOLD,
    })
}

/// 加载人脸模型（含 SHA256 校验，红线）。返回加载结果与耗时。
///
/// ⚠️ 必须 `async`：两个 ONNX Session 创建（YuNet + SFace）会占住主线程。
#[tauri::command(async)]
pub fn load_face_model(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    // 未启用则拒绝（隐私红线）
    {
        let guard = state.face_enabled.lock().map_err(|e| e.to_string())?;
        if !*guard {
            return Err("人脸识别未启用，请先在设置中确认启用".to_string());
        }
    }
    {
        let guard = state.face.lock().map_err(|e| e.to_string())?;
        if guard.is_some() {
            return Ok(serde_json::json!({ "loaded": true, "cached": true }));
        }
    }
    let start = std::time::Instant::now();
    // 复用共享 ort 环境（与 CLIP/OCR 共用同一份 onnxruntime.dll）
    let env = ensure_ort_env(&state)?;
    match crate::face::FaceEngine::load(&state.data_dir, &env) {
        Ok(engine) => {
            if let Ok(mut guard) = state.face.lock() {
                *guard = Some(engine);
            }
            if let Ok(mut err) = state.face_error.lock() {
                *err = None;
            }
            crate::log_duration!("model_load_face", start);
            Ok(serde_json::json!({
                "loaded": true,
                "cached": false,
                "ms": start.elapsed().as_millis(),
            }))
        }
        Err(e) => {
            crate::log_duration!("model_load_face", start, "result=failed");
            if let Ok(mut err) = state.face_error.lock() {
                *err = Some(e.clone());
            }
            Err(e)
        }
    }
}

/// 批量人脸识别：对尚未识别的照片检测人脸、提取特征、评估质量并入库。
///
/// 人脸识别（旧命令薄封装）：入队 → 队列排空。返回结构保持不变：
/// `{ processed, faces, rejected, failed, total }`（**没有** `vectorized` / `withText`）。
/// 低质量人脸（FIQA 判定）只记录质量分但不参与聚类。
#[tauri::command(async)]
pub fn face_photos(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    limit: Option<usize>,
) -> Result<serde_json::Value, String> {
    // 隐私红线：未启用则拒绝执行
    {
        let guard = state.face_enabled.lock().map_err(|e| e.to_string())?;
        if !*guard {
            return Err("人脸识别未启用，请先在设置中确认启用".to_string());
        }
    }
    {
        let guard = state.face.lock().map_err(|e| e.to_string())?;
        if guard.is_none() {
            return Err("人脸模型未加载，请先调用 load_face_model".to_string());
        }
    }

    let kind = crate::jobs::JobKind::Face;
    let mut face_count = 0usize;
    let mut rejected = 0usize;
    let (processed, failed) = run_old_command(&state, kind, limit, |s, photo_id, path| {
        let before = {
            let conn = s.conn.lock().map_err(|e| e.to_string())?;
            (
                count_faces_of_photo(&conn, photo_id),
                count_rejected_faces_of_photo(&conn, photo_id),
            )
        };
        process_one(s, kind, photo_id, path)?;
        let conn = s.conn.lock().map_err(|e| e.to_string())?;
        let after = count_faces_of_photo(&conn, photo_id);
        let after_rejected = count_rejected_faces_of_photo(&conn, photo_id);
        drop(conn);
        face_count += after.saturating_sub(before.0);
        rejected += after_rejected.saturating_sub(before.1);
        Ok(())
    })?;

    let total = processed + failed;
    let _ = app.emit(
        "face-progress",
        serde_json::json!({ "done": total, "total": total, "finished": true }),
    );

    Ok(face_result(processed, failed, face_count, rejected))
}

/// 执行一轮人脸聚类（增量 DBSCAN）。
///
/// `round` 取 "seed" | "mid" | "dense"，对应 ADR-005 的分步调优：
/// 先用高阈值（minFaces 15）建种子簇，再降到 10、3 挂接低密度人脸。
///
/// 真正的聚类与落库逻辑在 `face_cluster::run_round`，
/// 命令层只做隐私开关校验与参数转换 —— E2E 测试跑的是同一份代码。
/// 执行一轮人脸聚类（O(n²) 邻域计算）。必须在主线程之外跑。
#[tauri::command(async)]
pub fn cluster_faces(
    state: State<'_, AppState>,
    round: Option<String>,
) -> Result<serde_json::Value, String> {
    {
        let guard = state.face_enabled.lock().map_err(|e| e.to_string())?;
        if !*guard {
            return Err("人脸识别未启用，请先在设置中确认启用".to_string());
        }
    }

    let round_kind = match round.as_deref() {
        None | Some("seed") => crate::face_cluster::ClusterRound::Seed,
        Some("mid") => crate::face_cluster::ClusterRound::Mid,
        Some("dense") => crate::face_cluster::ClusterRound::Dense,
        Some(other) => return Err(format!("未知的聚类轮次: {}", other)),
    };

    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let stats = crate::face_cluster::run_round(&conn, round_kind)?;
    Ok(serde_json::to_value(stats).map_err(|e| format!("序列化聚类结果失败: {}", e))?)
}

/// 列出人物簇及其成员（前端人物相册用）。
///
/// 返回 `{persons, unassigned, faceTotal}`：
/// - `persons`：人物簇，含人脸粒度成员（可逐脸改名归属 / 排除）
/// - `unassigned`：尚未归入任何簇的人脸，供人工归类
#[tauri::command]
pub fn list_persons(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    {
        let guard = state.face_enabled.lock().map_err(|e| e.to_string())?;
        if !*guard {
            return Err("人脸识别未启用，请先在设置中确认启用".to_string());
        }
    }
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let album =
        crate::face_store::load_face_album(&conn, crate::model_registry::FACE_ENGINE_VERSION)?;
    Ok(serde_json::to_value(album).map_err(|e| format!("序列化人物簇失败: {}", e))?)
}

/// 设置人物簇名称（人工修正）。
#[tauri::command]
pub fn set_person_name(
    state: State<'_, AppState>,
    person_id: String,
    display_name: Option<String>,
) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::face_store::set_person_name(&conn, &person_id, display_name.as_deref())
}

/// 锁定 / 解锁人物簇。
///
/// 锁定后重整聚类时该簇的成员关系**冻结**，绝不自动改动（ADR-005）。
#[tauri::command]
pub fn set_person_locked(
    state: State<'_, AppState>,
    person_id: String,
    locked: bool,
) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::face_store::set_person_locked(&conn, &person_id, locked)
}

/// 人工修正：把一张人脸改到指定人物簇（覆盖算法结果）。
#[tauri::command]
pub fn reassign_face(
    state: State<'_, AppState>,
    face_id: String,
    person_id: String,
) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::face_store::reassign_face(&conn, &face_id, &person_id, Some(1.0))
}

/// 人工修正：把一张人脸移出人物簇（回到"未分配"待确认区）。
#[tauri::command]
pub fn unassign_face(state: State<'_, AppState>, face_id: String) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::face_store::unassign_face(&conn, &face_id)
}

/// 排除 / 恢复一张人脸（误检，如画作、雕像）。
#[tauri::command]
pub fn set_face_excluded(
    state: State<'_, AppState>,
    face_id: String,
    excluded: bool,
) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::face_store::set_face_excluded(&conn, &face_id, excluded)
}

// ---------------------------------------------------------------------------
// 启动状态与修复入口（P0-3）：即使 AppState 未 manage，这三个命令也必须可用
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn startup_status(state: State<'_, Mutex<crate::startup::StartupStatus>>) -> crate::startup::StartupStatus {
    match state.lock() {
        Ok(guard) => guard.clone(),
        Err(poisoned) => {
            let guard = poisoned.into_inner();
            crate::startup::StartupStatus {
                state: "dbOpenFailed".to_string(),
                message: Some("启动状态读取失败（状态锁已损坏）".to_string()),
                data_dir: guard.data_dir.clone(),
                can_rebuild: false,
                other_pid: None,
            }
        }
    }
}

#[tauri::command(async)]
pub fn open_data_dir(state: State<'_, Mutex<crate::startup::StartupStatus>>) -> Result<serde_json::Value, String> {
    let path = {
        let guard = state.lock().map_err(|e| e.to_string())?;
        guard.data_dir.clone()
    };
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("无法打开数据目录: {}", e))?;
    }
    #[cfg(not(windows))]
    {
        crate::log_debug!("[startup] 打开数据目录（非 Windows 仅记录路径）: {}", path);
    }
    Ok(serde_json::json!({ "ok": true }))
}

#[tauri::command(async)]
pub fn rebuild_index_db(
    state: State<'_, Mutex<crate::startup::StartupStatus>>,
    confirm: bool,
) -> Result<serde_json::Value, String> {
    let data_dir = {
        let guard = state.lock().map_err(|e| e.to_string())?;
        if guard.state != "corrupted" {
            return Err("当前状态不需要重建索引".to_string());
        }
        PathBuf::from(&guard.data_dir)
    };
    crate::startup::schedule_rebuild(&data_dir, confirm)?;
    Ok(serde_json::json!({ "ok": true, "needRestart": true }))
}

// ───────────────────────── P0-6 文件监听命令 ─────────────────────────

/// 读 settings 表的数字（u64），key 不存在或解析失败返回 None。
fn read_setting_u64(conn: &rusqlite::Connection, key: &str) -> Option<u64> {
    conn.query_row("SELECT value_json FROM settings WHERE key = ?1", [key], |r| {
        r.get::<_, String>(0)
    })
    .ok()
    .and_then(|v| serde_json::from_str::<u64>(&v).ok())
}

/// 监听相关设置（默认值见 CONTRACT §5）：enabled=true / debounce_ms=800 / poll_interval_s=60。
fn watch_settings(conn: &rusqlite::Connection) -> (bool, u64, u64) {
    (
        read_setting_bool(conn, "watch.enabled").unwrap_or(true),
        read_setting_u64(conn, "watch.debounce_ms").unwrap_or(800),
        read_setting_u64(conn, "watch.poll_interval_s").unwrap_or(60),
    )
}

/// 由 AppHandle 构造事件发射回调（`watcher` 模块不依赖 tauri，便于单测注入空回调）。
fn make_emit(app: tauri::AppHandle) -> crate::watcher::EmitFn {
    use tauri::Emitter;
    Arc::new(move |name, payload| {
        let _ = app.emit(name, payload);
    })
}

/// 启动监听的核心逻辑（命令与启动自启共用；emit 注入便于单测）。
///
/// **幂等**：已有句柄直接返回当前状态，不新建（F8：三次 start 不累积线程）。
pub(crate) fn do_watch_start(
    state: &AppState,
    emit: crate::watcher::EmitFn,
) -> Result<crate::watcher::WatchActionResult, String> {
    // 幂等：已在监听 → 直接返回
    {
        let guard = state.watch.lock().map_err(|e| e.to_string())?;
        if let Some(h) = guard.as_ref() {
            return Ok(crate::watcher::WatchActionResult {
                ok: true,
                roots: h.root_count(),
                failed: h
                    .degraded_failures()
                    .into_iter()
                    .map(|(path, reason)| crate::watcher::WatchFailure { path, reason })
                    .collect(),
            });
        }
    }

    let (roots, excludes, debounce_ms, poll_interval_s) = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT path FROM scan_roots WHERE enabled=1 ORDER BY created_at")
            .map_err(|e| e.to_string())?;
        let roots: Vec<PathBuf> = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .map(PathBuf::from)
            .collect();
        let excludes = scanner::list_excludes(&conn);
        let (_, debounce_ms, poll_interval_s) = watch_settings(&conn);
        (roots, excludes, debounce_ms, poll_interval_s)
    };

    if roots.is_empty() {
        return Err("尚未添加扫描目录".to_string());
    }

    // 人脸门控：取运行时隐私开关（与 settings.face_enabled 同步），监听入队时据此决定是否入 Face。
    let face_enabled = *state.face_enabled.lock().map_err(|e| e.to_string())?;
    let cfg = crate::watcher::WatchConfig {
        data_dir: (*state.data_dir).clone(),
        thumb_dir: (*state.thumb_dir).clone(),
        roots,
        excludes,
        debounce_ms,
        poll_interval_s,
        face_enabled,
    };
    let handle = crate::watcher::start_watch(cfg, emit)?;
    let roots_n = handle.root_count();
    let failed: Vec<crate::watcher::WatchFailure> = handle
        .degraded_failures()
        .into_iter()
        .map(|(path, reason)| crate::watcher::WatchFailure { path, reason })
        .collect();
    *state.watch.lock().map_err(|e| e.to_string())? = Some(handle);
    Ok(crate::watcher::WatchActionResult {
        ok: roots_n > 0,
        roots: roots_n,
        failed,
    })
}

/// 监听状态（sync，读内存，亚毫秒）。
#[tauri::command]
pub fn watch_status(state: State<'_, AppState>) -> Result<crate::watcher::WatchStatus, String> {
    let autostart = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        read_setting_bool(&conn, "watch.enabled").unwrap_or(true)
    };
    let guard = state.watch.lock().map_err(|e| e.to_string())?;
    Ok(match guard.as_ref() {
        Some(h) => crate::watcher::WatchStatus {
            active: true,
            root_count: h.root_count(),
            degraded: h.degraded(),
            last_event_at: h.last_event_at(),
            last_error: h.last_error(),
            autostart,
        },
        None => crate::watcher::WatchStatus {
            active: false,
            root_count: 0,
            degraded: Vec::new(),
            last_event_at: None,
            last_error: None,
            autostart,
        },
    })
}

/// 启动监听（async：建 OS 句柄可能阻塞数百毫秒，尤其网络盘）。
#[tauri::command(async)]
pub fn watch_start(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
) -> Result<crate::watcher::WatchActionResult, String> {
    do_watch_start(&state, make_emit(app))
}

/// 停止监听（drop 句柄 → worker 退出，OS 句柄关闭）。
#[tauri::command(async)]
pub fn watch_stop(state: State<'_, AppState>) -> Result<crate::watcher::WatchActionResult, String> {
    let mut guard = state.watch.lock().map_err(|e| e.to_string())?;
    *guard = None; // drop → cancel + join worker
    Ok(crate::watcher::WatchActionResult {
        ok: true,
        roots: 0,
        failed: Vec::new(),
    })
}

/// 对指定根触发一次全扫（不受监听暂停影响）。
#[tauri::command(async)]
pub fn watch_rescan(
    state: State<'_, AppState>,
    root_id: String,
) -> Result<crate::watcher::WatchActionResult, String> {
    let path = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT path FROM scan_roots WHERE id=?1",
            rusqlite::params![root_id],
            |r| r.get::<_, String>(0),
        )
        .ok()
    };
    let path = match path {
        Some(p) => PathBuf::from(p),
        None => return Err(format!("扫描目录不存在: {}", root_id)),
    };
    let excludes = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        scanner::list_excludes(&conn)
    };
    let scan_conn = open_scan_conn(&state)?;
    let engine = RustThumbnailer;
    let _ = scanner::scan_root_with_excludes(
        &scan_conn,
        &path,
        &state.thumb_dir,
        &engine,
        &excludes,
        None,
    );
    Ok(crate::watcher::WatchActionResult {
        ok: true,
        roots: 1,
        failed: Vec::new(),
    })
}

/// 设置「自动监听目录变化」开关；关闭时立即停止当前监听。
#[tauri::command(async)]
pub fn watch_set_autostart(
    state: State<'_, AppState>,
    on: bool,
) -> Result<serde_json::Value, String> {
    {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        write_setting_bool(&conn, "watch.enabled", on)?;
    }
    if !on {
        let mut guard = state.watch.lock().map_err(|e| e.to_string())?;
        *guard = None;
    }
    Ok(serde_json::json!({ "ok": true }))
}

/// 启动自启：按 `settings.watch.enabled`（默认 true）自动 start（T4.2）。
/// 失败只打日志，不影响应用启动。
pub fn autostart_watch(app: &tauri::AppHandle, state: &AppState) {
    let enabled = {
        let conn = match state.conn.lock() {
            Ok(c) => c,
            Err(_) => return,
        };
        read_setting_bool(&conn, "watch.enabled").unwrap_or(true)
    };
    if !enabled {
        return;
    }
    if let Err(e) = do_watch_start(state, make_emit(app.clone())) {
        crate::log_error!("[watch] 自动启动监听失败: {}", e);
    }
}

// ---------------------------------------------------------------------------
// 完全重复 / 几乎相同（2026-12-03）
// ---------------------------------------------------------------------------

/// exact 组内单个文件副本（P1-6 T1.4）：file_id 是去重操作的最小粒度。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateFile {
    pub file_id: String,
    pub path: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub content_hash: String,
    pub photo_id: String,
    pub name: String,
    /// 保留字段兼容旧前端；新代码请用 `files`（含 file_id，可直接喂 dedupe_apply）
    pub paths: Vec<String>,
    pub files: Vec<DuplicateFile>,
    pub count: usize,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SimilarMatch {
    pub photo_id: String,
    pub name: String,
    pub path: String,
    pub distance: u8,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SimilarGroup {
    pub photo_id: String,
    pub name: String,
    pub path: String,
    pub matches: Vec<SimilarMatch>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillResult {
    pub computed: usize,
    pub skipped: usize,
    pub failed: usize,
}

/// 完全重复：content_hash 相同的文件在扫描时已复用同一 photo_id，
/// 因此按 photo 分组列出其所有路径即可（SQL 层不做内容比对）。
fn duplicate_groups_core(conn: &Connection) -> Result<Vec<DuplicateGroup>, String> {
    let mut stmt = conn.prepare(
        "SELECT p.id, p.content_hash, COALESCE(p.display_name, '') \
         FROM photos p WHERE (SELECT COUNT(*) FROM files f WHERE f.photo_id=p.id) > 1 \
         ORDER BY p.content_hash",
    )
    .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let (photo_id, hash, name) = row.map_err(|e| e.to_string())?;
        let mut ps = conn
            .prepare("SELECT id, path FROM files WHERE photo_id=?1 ORDER BY path")
            .map_err(|e| e.to_string())?;
        let files: Vec<DuplicateFile> = ps
            .query_map(params![photo_id], |r| {
                Ok(DuplicateFile {
                    file_id: r.get::<_, String>(0)?,
                    path: r.get::<_, String>(1)?,
                })
            })
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect();
        let paths: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
        let count = paths.len();
        out.push(DuplicateGroup {
            content_hash: hash,
            photo_id,
            name,
            paths,
            files,
            count,
        });
    }
    crate::log_info!("[dedupe] duplicate_groups 返回 {} 组", out.len());
    Ok(out)
}

#[tauri::command(async)]
pub fn duplicate_groups(state: State<'_, AppState>) -> Result<Vec<DuplicateGroup>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    duplicate_groups_core(&conn)
}

/// 几乎相同：对 image_hashes 的 pHash 做两两汉明距离比较（阈值默认 8/64）。
/// 上限 5000 张防止超大库 O(n²) 把命令拖死；超出时记 warn 并只比较前 5000 张。
fn similar_groups_core(conn: &Connection, thr: u8) -> Result<Vec<SimilarGroup>, String> {
    let mut stmt = conn.prepare(
        "SELECT h.photo_id, h.hash, COALESCE(p.display_name, ''), \
                COALESCE((SELECT f.path FROM files f WHERE f.photo_id=h.photo_id AND f.role='primary' LIMIT 1), '') \
         FROM image_hashes h LEFT JOIN photos p ON p.id=h.photo_id \
         WHERE h.algorithm='phash_v1' ORDER BY h.photo_id",
    )
    .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut items: Vec<(String, [u8; 8], String, String)> = Vec::new();
    for row in rows {
        let (id, blob, name, path) = row.map_err(|e| e.to_string())?;
        if let Some(hash) = crate::perceptual_hash::from_blob(&blob) {
            items.push((id, hash, name, path));
        }
    }
    if items.len() > 5000 {
        crate::log_warn!("[dedupe] pHash 数量 {} 超过 5000，本次只比较前 5000 张", items.len());
        items.truncate(5000);
    }

    let mut out = Vec::new();
    for i in 0..items.len() {
        let mut matches = Vec::new();
        let mut has_newer = false;
        for j in 0..items.len() {
            if i == j {
                continue;
            }
            let d = crate::perceptual_hash::hamming(&items[i].1, &items[j].1);
            if d <= thr {
                matches.push(SimilarMatch {
                    photo_id: items[j].0.clone(),
                    name: items[j].2.clone(),
                    path: items[j].3.clone(),
                    distance: d,
                });
                if items[j].0 > items[i].0 {
                    has_newer = true;
                }
            }
        }
        // 对每对只出一个组（id 字典序较小的一侧作为代表），避免 A→B 与 B→A 重复
        if has_newer {
            matches.sort_by_key(|m| m.distance);
            out.push(SimilarGroup {
                photo_id: items[i].0.clone(),
                name: items[i].2.clone(),
                path: items[i].3.clone(),
                matches,
            });
        }
    }
    crate::log_info!(
        "[dedupe] similar_groups threshold={} hashes={} groups={}",
        thr,
        items.len(),
        out.len()
    );
    Ok(out)
}

#[tauri::command(async)]
pub fn similar_groups(
    state: State<'_, AppState>,
    threshold: Option<i32>,
) -> Result<Vec<SimilarGroup>, String> {
    let thr = threshold.unwrap_or(8).clamp(1, 24) as u8;
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    similar_groups_core(&conn, thr)
}

/// 为已有照片补算 pHash（老库升级 / 扫描前就存在的照片）。幂等：已有则跳过。
fn backfill_image_hashes_core(conn: &Connection) -> Result<BackfillResult, String> {
    let pending: Vec<(String, String)> = {
        let mut stmt = conn.prepare(
            "SELECT p.id, f.path FROM photos p \
             JOIN files f ON f.photo_id=p.id AND f.role='primary' \
             WHERE NOT EXISTS (SELECT 1 FROM image_hashes h \
                               WHERE h.photo_id=p.id AND h.algorithm='phash_v1')",
        )
        .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        let found: Vec<(String, String)> = rows.filter_map(|r| r.ok()).collect();
        found
    };
    let mut result = BackfillResult {
        computed: 0,
        skipped: 0,
        failed: 0,
    };
    for (photo_id, path) in pending {
        if crate::scanner::ensure_phash(&conn, &photo_id, std::path::Path::new(&path)) {
            result.computed += 1;
        } else if !std::path::Path::new(&path).exists() {
            result.skipped += 1;
        } else {
            result.failed += 1;
        }
    }
    crate::log_info!(
        "[dedupe] backfill 完成 computed={} skipped={} failed={}",
        result.computed,
        result.skipped,
        result.failed
    );
    Ok(result)
}

#[tauri::command(async)]
pub fn backfill_image_hashes(state: State<'_, AppState>) -> Result<BackfillResult, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    backfill_image_hashes_core(&conn)
}

// ---------------------------------------------------------------------------
// XMP sidecar 写回（P1-8，CONTRACT §1，2026-12-04）
// ---------------------------------------------------------------------------

/// `xmp_set_enabled`（async）：confirm 硬门槛在 xmp::set_enabled_core（冻结文案 CONTRACT §3）。
#[tauri::command(async)]
pub fn xmp_set_enabled(
    state: State<'_, AppState>,
    enabled: bool,
    confirm: bool,
) -> Result<serde_json::Value, String> {
    {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        crate::xmp::set_enabled_core(&conn, enabled, confirm)?;
    }
    Ok(serde_json::json!({ "enabled": enabled }))
}

/// `xmp_status`（sync，CONTRACT §1）：短锁读 settings + 统计，无文件 IO。
#[tauri::command]
pub fn xmp_status(state: State<'_, AppState>) -> Result<crate::xmp::XmpStatus, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::xmp::status_core(&conn)
}

/// `xmp_write`（async）：三段锁 —— DB 读（门槛+计划）→ 文件写（不持锁）→ DB 更新时间。
/// 单文件失败计入 failed 不中断整批（CONTRACT §3）。
#[tauri::command(async)]
pub fn xmp_write(
    state: State<'_, AppState>,
    photo_ids: Option<Vec<String>>,
    confirm: bool,
) -> Result<crate::xmp::XmpWriteResult, String> {
    let plan = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        crate::xmp::prepare_write(&conn, photo_ids.as_deref(), confirm)?
    };
    let (result, written) = crate::xmp::execute_write(&plan);
    if !written.is_empty() {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        if let Err(e) = crate::xmp::mark_synced(&conn, &written) {
            crate::log_warn!("[xmp] 写回成功但更新 xmp_synced_at 失败: {}", e);
        }
    }
    Ok(result)
}

/// `xmp_import`（async）：三段锁 —— DB 读（门槛+目标）→ 文件读（不持锁）→ DB 写（标签/星级）。
#[tauri::command(async)]
pub fn xmp_import(
    state: State<'_, AppState>,
    photo_ids: Option<Vec<String>>,
    confirm: bool,
) -> Result<crate::xmp::XmpImportResult, String> {
    let plan = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        crate::xmp::prepare_import(&conn, photo_ids.as_deref(), confirm)?
    };
    let outcomes = crate::xmp::execute_import(&plan);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::xmp::apply_import(&conn, outcomes)
}

// ---------------------------------------------------------------------------
// 规则归档与可撤销移动（P2-1，CONTRACT §1，2026-12-04）
// ---------------------------------------------------------------------------

/// 规则列表（sync）：短锁只读。
#[tauri::command]
pub fn archive_rule_list(state: State<'_, AppState>) -> Result<Vec<crate::archive::ArchiveRule>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::archive::list_rules(&conn)
}

/// 保存规则（sync）：校验在 core 内（失败零写入）；id 空=新建。不动文件，无 confirm。
#[tauri::command]
pub fn archive_rule_save(
    state: State<'_, AppState>,
    rule: crate::archive::ArchiveRule,
) -> Result<crate::archive::ArchiveRule, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::archive::save_rule(&conn, rule)
}

/// 删除规则（sync）：confirm 硬门槛在 core（冻结文案）；历史 action 保留。
#[tauri::command]
pub fn archive_rule_delete(
    state: State<'_, AppState>,
    id: String,
    confirm: bool,
) -> Result<serde_json::Value, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::archive::delete_rule_checked(&conn, &id, confirm)?;
    Ok(serde_json::json!({ "ok": true }))
}

/// 预览（async）：与 execute 共用同一 resolve；纯 DB 查询无文件 IO。
#[tauri::command(async)]
pub fn archive_preview(
    state: State<'_, AppState>,
    rule_id: String,
) -> Result<crate::archive::ArchivePreview, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::archive::prepare_preview(&conn, &rule_id)
}

/// 执行归档（async）：独立连接跑「逐文件移动 + 短事务落库」（分钟级操作，
/// 不整段占用主连接 Mutex，CONVENTIONS §6）；进度经 `archive-progress` 事件推送。
#[tauri::command(async)]
pub fn archive_execute(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    rule_id: String,
    confirm: bool,
) -> Result<crate::archive::ArchiveExecResult, String> {
    let conn = open_scan_conn(&state)?;
    let plan = crate::archive::prepare_execute(&conn, &rule_id, confirm)?;
    let progress = |done: usize, total: usize| {
        let _ = app.emit(
            "archive-progress",
            serde_json::json!({ "done": done, "total": total }),
        );
    };
    Ok(crate::archive::execute_plan(
        &conn,
        &plan,
        Some(&progress),
        Default::default(),
    ))
}

/// 历史列表（sync）：聚合 targets 计数，短锁只读。
#[tauri::command]
pub fn archive_history(
    state: State<'_, AppState>,
) -> Result<Vec<crate::archive::ArchiveAction>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::archive::history(&conn)
}

/// 撤销归档（async）：confirm 硬门槛在 core；独立连接逐文件反向移回。
#[tauri::command(async)]
pub fn archive_undo(
    state: State<'_, AppState>,
    action_id: String,
    confirm: bool,
) -> Result<crate::archive::ArchiveUndoResult, String> {
    let conn = open_scan_conn(&state)?;
    crate::archive::undo_checked(&conn, &action_id, confirm)
}

// ---------------------------------------------------------------------------
// 去重决策与撤销闭环（P1-6，2026-12-04）
// ---------------------------------------------------------------------------

/// 应用一次去重（exact 按文件 / similar 按照片）。`confirm=true` 是硬门槛，
/// 未确认在 core 内直接拒绝且零副作用（CONTRACT §1）。
#[tauri::command(async)]
pub fn dedupe_apply(
    state: State<'_, AppState>,
    input: crate::dedupe::DedupeApplyInput,
) -> Result<crate::dedupe::DedupeApplyResult, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::dedupe::apply_core(&conn, &input)
}

/// 撤销一条去重操作：整批恢复，但仍被其他未撤销操作引用的目标跳过。
#[tauri::command(async)]
pub fn dedupe_undo(
    state: State<'_, AppState>,
    input: crate::dedupe::DedupeUndoInput,
) -> Result<crate::dedupe::DedupeUndoResult, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::dedupe::undo_core(&conn, &input)
}

/// 去重操作历史（按时间倒序，含规范化目标列表）。
#[tauri::command(async)]
pub fn dedupe_history(state: State<'_, AppState>) -> Result<Vec<crate::dedupe::DedupeAction>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::dedupe::history_core(&conn)
}

// ---------------------------------------------------------------------------
// 多维筛选（P1-4，2026-12-04）
// ---------------------------------------------------------------------------

/// 多维筛选（P1-4）：任意 AND 组合，tagIds 内部 OR；空条件与 `list_photos_page` 等价。
/// 短锁内完成 total + items，避免并发扫描导致总数漂移（DESIGN §3.3）。
#[tauri::command(async)]
pub fn filter_photos(
    state: State<'_, AppState>,
    input: crate::filter::FilterInput,
) -> Result<scanner::PhotoPage, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::filter::filter_photos_core(&conn, input)
}

/// 筛选面板下拉选项（P1-4）：年份 / 相机 / 镜头 / 色桶 / 标签计数。
#[tauri::command(async)]
pub fn filter_options(state: State<'_, AppState>) -> Result<crate::filter::FilterOptions, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::filter::filter_options_core(&conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::model_registry;

    fn keys(v: &serde_json::Value) -> Vec<String> {
        let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
    }

    /// P1-2 最小三表（外键级联必须开，否则删标签不带关联）。
    fn tag_fixture() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE photos (id TEXT PRIMARY KEY);
             CREATE TABLE tags (
                 id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE,
                 kind TEXT DEFAULT 'auto', source TEXT, confidence REAL,
                 color TEXT, created_at TEXT NOT NULL DEFAULT '');
             CREATE TABLE photo_tags (
                 photo_id TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
                 tag_id TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
                 confidence REAL, source TEXT, created_at TEXT NOT NULL DEFAULT '',
                 PRIMARY KEY (photo_id, tag_id));",
        )
        .unwrap();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        conn.execute("INSERT INTO tags (id, name, kind) VALUES ('t1','标签','manual')", []).unwrap();
        crate::tags::tag_photos(&conn, &["p1".to_string()], "t1", "manual").unwrap();
        conn
    }

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    /// T2.1：delete_tag 未确认必须零副作用（标签与关联都还在）。
    #[test]
    fn delete_tag_requires_confirm_with_no_side_effects() {
        let conn = tag_fixture();
        let err = delete_tag_checked(&conn, "t1", false).unwrap_err();
        assert_eq!(err, "删除标签需二次确认");
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM tags"), 1, "标签不得被删");
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM photo_tags"), 1, "关联不得被删");

        // 确认后才执行，且级联带走关联
        let r = delete_tag_checked(&conn, "t1", true).unwrap();
        assert_eq!(r.removed_relations, 1);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM tags"), 0);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM photo_tags"), 0, "级联删关联");
    }

    /// T2.3 / H6：去标未确认被拒（零副作用），确认后按 source 过滤删除。
    #[test]
    fn untag_requires_confirm_and_filters_source() {
        let conn = tag_fixture();
        let ids = vec!["p1".to_string()];

        // 未确认：拒绝且不碰数据
        let err = untag_photos_checked(&conn, &ids, "t1", None, false).unwrap_err();
        assert_eq!(err, "移除标签关联需二次确认");
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM photo_tags"), 1, "零副作用");

        // 确认 + source 不匹配：0 变化，关联保留
        let r = untag_photos_checked(&conn, &ids, "t1", Some("auto"), true).unwrap();
        assert_eq!(r.changed, 0);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM photo_tags"), 1);

        // 确认 + source 匹配：删除
        let r2 = untag_photos_checked(&conn, &ids, "t1", Some("manual"), true).unwrap();
        assert_eq!(r2.changed, 1);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM photo_tags"), 0);
    }

    /// 回归 P0-1 评审 S1：三个旧命令返回结构不同构，薄封装后必须原样保留。
    #[test]
    fn legacy_command_results_keep_distinct_shapes() {
        let embed = embed_result(1, 2, 3);
        let ocr = ocr_result(1, 2, 3, 4);
        let face = face_result(1, 2, 3, 4);
        assert_eq!(
            keys(&embed),
            vec!["failed", "processed", "total", "vectorized"]
        );
        assert_eq!(
            keys(&ocr),
            vec!["failed", "ocrDocs", "processed", "total", "withText"]
        );
        assert_eq!(
            keys(&face),
            vec!["faces", "failed", "processed", "rejected", "total"]
        );
        assert_ne!(keys(&embed), keys(&ocr));
        assert_ne!(keys(&ocr), keys(&face));
    }

    /// T4.2：`confirm=false` 后 `embeddings` 行数不变；`kind="face"` 后
    /// `faces`/`face_person` 行数不变（E4 零副作用）。
    #[test]
    fn rebuild_requires_confirm_and_rejects_face() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        let now = "2024-01-01T00:00:00+00:00";

        // 造数：1 张当前版本向量 + 1 张人脸 + 1 条 face_person 归属
        {
            conn.execute(
                "INSERT INTO photos (id, content_hash, created_at, updated_at)
                 VALUES ('p1', 'h1', ?1, ?1)",
                rusqlite::params![now],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO embeddings (photo_id, model_version, dim, vector, normalized, created_at)
                 VALUES ('p1', ?1, 8, x'0101', 1, ?2)",
                rusqlite::params![model_registry::CLIP_MODEL_VERSION, now],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO faces (id, photo_id, bbox_x, bbox_y, bbox_w, bbox_h,
                 model_version, vector, created_at)
                 VALUES ('f1', 'p1', 0.0, 0.0, 10.0, 10.0, ?1, x'01', ?2)",
                rusqlite::params![model_registry::FACE_ENGINE_VERSION, now],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO persons (id, created_at, updated_at) VALUES ('per1', ?1, ?1)",
                rusqlite::params![now],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO face_person (face_id, person_id, source, assigned_at)
                 VALUES ('f1', 'per1', 'seed', ?1)",
                rusqlite::params![now],
            )
            .unwrap();
        }

        // ① confirm=false（embed）→ Err，且 embeddings 行数不变
        let r = rebuild_index_core(&conn, "embed", false);
        assert!(r.is_err(), "confirm=false 应拒绝");
        let emb: i64 = conn.query_row("SELECT COUNT(*) FROM embeddings", [], |r| r.get(0)).unwrap();
        assert_eq!(emb, 1, "confirm=false 零副作用：向量仍在");

        // ② kind=face（confirm=true 也拒绝）→ Err，且 faces / face_person 不变
        let r = rebuild_index_core(&conn, "face", true);
        assert!(r.is_err(), "face 应拒绝（红线）");
        let faces: i64 = conn.query_row("SELECT COUNT(*) FROM faces", [], |r| r.get(0)).unwrap();
        let fp: i64 = conn
            .query_row("SELECT COUNT(*) FROM face_person", [], |r| r.get(0))
            .unwrap();
        assert_eq!(faces, 1, "face 拒绝零副作用：人脸仍在");
        assert_eq!(fp, 1, "face 拒绝零副作用：归属仍在");

        // ③ kind=embed, confirm=true → 删当前版本向量（1 条），入队 Embed
        let v = rebuild_index_core(&conn, "embed", true).unwrap();
        assert_eq!(v["deleted"], 1, "应删除 1 条当前版本向量");
        let emb2: i64 = conn.query_row("SELECT COUNT(*) FROM embeddings", [], |r| r.get(0)).unwrap();
        assert_eq!(emb2, 0, "重建后向量清零（等待队列重算）");
        // 删掉 p1 当前版本向量后 p1 变成"缺向量"，enqueue_embed_batch 重新入队 1 条
        let enq: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM jobs WHERE kind='embed' AND status='pending'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(enq, 1, "删向量后应入队 1 条 Embed 任务（p1）");
        assert_eq!(v["enqueued"], 1, "返回的 enqueued 应为 1");

        // ④ 未知 kind → Err
        assert!(rebuild_index_core(&conn, "bogus", true).is_err());
    }

    /// P0-6 F8：`watch_start` 三次调用不累积（幂等）。
    ///
    /// 用真实临时目录 + 真实 watcher，验证第二次/第三次 start 直接复用已有句柄
    /// （不新建线程、不重复 watch），并在 stop 后句柄清空。
    #[test]
    fn watch_start_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("lumina-watch-idem-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        conn.execute(
            "INSERT INTO scan_roots (id, path, created_at) VALUES ('r1', ?1, 't')",
            rusqlite::params![dir.to_string_lossy().to_string()],
        )
        .unwrap();

        let state = build_state(conn, dir.clone()).unwrap();
        let emit: crate::watcher::EmitFn = Arc::new(|_, _| {});

        let r1 = do_watch_start(&state, emit.clone()).unwrap();
        let r2 = do_watch_start(&state, emit.clone()).unwrap();
        let r3 = do_watch_start(&state, emit).unwrap();

        assert_eq!(r1.roots, 1, "首次启动应建立 1 个根");
        assert_eq!(r2.roots, 1, "重复 start 复用同一句柄");
        assert_eq!(r3.roots, 1, "三次 start 不累积");
        assert!(state.watch.lock().unwrap().is_some(), "句柄仍在");

        // stop 后清空（drop 触发 worker 退出）
        *state.watch.lock().unwrap() = None;
        assert!(state.watch.lock().unwrap().is_none(), "stop 后无句柄");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T5.4：暂停/取消任一置位都不该 claim 新任务（run_loop 的取任务门）。
    #[test]
    fn should_claim_gates_on_pause_and_cancel() {
        use std::sync::atomic::AtomicBool;
        let fresh = AtomicBool::new(false);
        let set = AtomicBool::new(true);
        assert!(should_claim(&fresh, &fresh), "未暂停未取消应取任务");
        assert!(!should_claim(&set, &fresh), "暂停期间不取任务");
        assert!(!should_claim(&fresh, &set), "取消期间不取任务");
        assert!(!should_claim(&set, &set), "两者都置位不取任务");
    }

    /// T5.4：没有 runner 时 pause/resume 不报错、也不凭空起线程，
    /// 返回 (paused=false, running=false) 让前端按「未运行」渲染。
    #[test]
    fn pause_resume_requires_running_runner() {
        let dir = std::env::temp_dir().join(format!("lumina-pause-idle-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        let state = build_state(conn, dir.clone()).unwrap();

        let k = crate::jobs::JobKind::Embed;
        assert_eq!(set_runner_paused(&state, k, true).unwrap(), (false, false));
        assert_eq!(set_runner_paused(&state, k, false).unwrap(), (false, false));
        assert!(
            state.runners.lock().unwrap().is_empty(),
            "不应凭空创建 runner 句柄"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T5.4：有 runner 时 pause 置位、resume 清位，running 始终为 true。
    #[test]
    fn pause_resume_toggles_existing_runner() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let dir = std::env::temp_dir().join(format!("lumina-pause-toggle-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        let state = build_state(conn, dir.clone()).unwrap();

        // 手工放一个「已在跑」的句柄（不真起线程，避免依赖模型）
        let paused = Arc::new(AtomicBool::new(false));
        state.runners.lock().unwrap().insert(
            "embed".to_string(),
            RunnerHandle {
                cancel: Arc::new(AtomicBool::new(false)),
                paused: paused.clone(),
                join: None,
            },
        );

        let k = crate::jobs::JobKind::Embed;
        assert_eq!(set_runner_paused(&state, k, true).unwrap(), (true, true));
        assert!(paused.load(Ordering::SeqCst), "暂停标志已置位");
        assert_eq!(set_runner_paused(&state, k, false).unwrap(), (false, true));
        assert!(!paused.load(Ordering::SeqCst), "继续后标志已清");

        // job_runner_states 的映射语义（直接查同一份 HashMap，避开 tauri State 构造）
        let guard = state.runners.lock().unwrap();
        assert!(guard.contains_key("embed"), "embed 在跑");
        assert!(!guard.contains_key("ocr"), "ocr 未跑");
        drop(guard);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 完全重复：同一 photo 下两个文件应归为一组（content_hash 唯一 → 同内容共享 photo）。
    #[test]
    fn duplicate_groups_groups_same_content_files() {
        let dir = std::env::temp_dir().join(format!("lumina-dupgrp-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        let now = "2024-01-01T00:00:00+00:00";
        conn.execute(
            "INSERT INTO photos (id,content_hash,display_name,created_at,updated_at) \
             VALUES ('p1','h1','a.jpg',?1,?1)", params![now],
        ).unwrap();
        conn.execute(
            "INSERT INTO photos (id,content_hash,display_name,created_at,updated_at) \
             VALUES ('p2','h2','b.jpg',?1,?1)", params![now],
        ).unwrap();
        for (id, photo, path) in [("f1", "p1", "x:/a.jpg"), ("f2", "p1", "y:/a-copy.jpg"), ("f3", "p2", "x:/b.jpg")] {
            conn.execute(
                "INSERT INTO files (id,photo_id,path,size_bytes,mtime,file_type,indexed_at) \
                 VALUES (?1,?2,?3,1,?4,'jpg',?4)",
                params![id, photo, path, now],
            ).unwrap();
        }
        let state = build_state(conn, dir.clone()).unwrap();
        let guard = state.conn.lock().unwrap();
        let groups = duplicate_groups_core(&guard).unwrap();
        assert_eq!(groups.len(), 1, "只有 p1 有两个路径");
        assert_eq!(groups[0].photo_id, "p1");
        assert_eq!(groups[0].count, 2);
        assert!(groups[0].paths.contains(&"y:/a-copy.jpg".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// L7：exact 组造数必须走真实扫描器（禁止手工插重复 content_hash）——
    /// 3 个字节完全相同的 PNG → 1 个 photoId、3 个 fileId，组返回完整 files 列表。
    #[test]
    fn duplicate_groups_exact_fixture_uses_scanner() {
        use crate::thumbnail::RustThumbnailer;
        let dir = std::env::temp_dir().join(format!("lumina-l7-{}", ulid::Ulid::new()));
        let img_dir = dir.join("photos");
        std::fs::create_dir_all(&img_dir).unwrap();

        // 3 个字节完全相同的 PNG（不同文件名）
        let bytes = {
            let mut buf = Vec::new();
            image::DynamicImage::new_rgb8(48, 48)
                .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
                .unwrap();
            buf
        };
        for n in ["orig.png", "copy-1.png", "copy-2.png"] {
            std::fs::write(img_dir.join(n), &bytes).unwrap();
        }

        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        let engine = RustThumbnailer;
        crate::scanner::scan_root(&conn, &img_dir, &dir.join("thumbs"), &engine, None);

        // 造数断言：1 photoId、3 fileIds（同 content_hash 复用）
        let (photos, files): (i64, i64) = conn
            .query_row("SELECT (SELECT COUNT(*) FROM photos), (SELECT COUNT(*) FROM files)", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(photos, 1, "字节相同应复用同一 photoId");
        assert_eq!(files, 3, "应保留 3 个 fileId");

        let groups = duplicate_groups_core(&conn).unwrap();
        assert_eq!(groups.len(), 1, "应产出 1 个 exact 组");
        assert_eq!(groups[0].count, 3, "组内 3 个文件");
        assert_eq!(groups[0].paths.len(), 3);
        assert_eq!(groups[0].files.len(), 3, "组必须返回 files（P1-6 契约）");
        for f in &groups[0].files {
            assert!(!f.file_id.is_empty(), "files[].fileId 不得为空");
            assert!(f.path.ends_with(".png"), "files[].path 应为真实路径");
        }
        let mut ids: Vec<&str> = groups[0].files.iter().map(|f| f.file_id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 3, "fileId 应互不相同");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 几乎相同：pHash 距离在阈值内才成组，且每对只出一个代表组。
    #[test]
    fn similar_groups_uses_hamming_threshold() {
        let dir = std::env::temp_dir().join(format!("lumina-simgrp-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        let now = "2024-01-01T00:00:00+00:00";
        let mut near = [0u8; 8];
        near[0] = 0b0000_1111; // 距离 4
        let far = [0xffu8; 8];
        for (id, hash, name) in [("pa", [0u8;8], "a.jpg"), ("pb", near, "b.jpg"), ("pc", far, "c.jpg")] {
            conn.execute(
                "INSERT INTO photos (id,content_hash,display_name,created_at,updated_at) \
                 VALUES (?1,?2,?3,?4,?4)",
                params![id, format!("h-{}", id), name, now],
            ).unwrap();
            conn.execute(
                "INSERT INTO image_hashes (photo_id,algorithm,hash,created_at) \
                 VALUES (?1,'phash_v1',?2,?3)",
                params![id, hash.as_slice(), now],
            ).unwrap();
        }
        let state = build_state(conn, dir.clone()).unwrap();
        let guard = state.conn.lock().unwrap();
        let groups = similar_groups_core(&guard, 8).unwrap();
        assert_eq!(groups.len(), 1, "只有 pa/pb 在阈值内，且只出一个代表组");
        assert_eq!(groups[0].photo_id, "pa");
        assert_eq!(groups[0].matches.len(), 1);
        assert_eq!(groups[0].matches[0].photo_id, "pb");
        assert_eq!(groups[0].matches[0].distance, 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 右键菜单按 photoId 取路径：优先 primary，找不到时返回可读错误。
    #[test]
    fn photo_path_by_id_prefers_primary() {
        let dir = std::env::temp_dir().join(format!("lumina-pathbyid-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        let now = "2024-01-01T00:00:00+00:00";
        conn.execute(
            "INSERT INTO photos (id,content_hash,display_name,created_at,updated_at) \
             VALUES ('p1','h1','a.jpg',?1,?1)", params![now],
        ).unwrap();
        for (id, path, role) in [("f1", "z:/copy.jpg", "duplicate"), ("f2", "a:/primary.jpg", "primary")] {
            conn.execute(
                "INSERT INTO files (id,photo_id,path,size_bytes,mtime,file_type,role,indexed_at) \
                 VALUES (?1,'p1',?2,1,?3,'jpg',?4,?3)",
                params![id, path, now, role],
            ).unwrap();
        }
        assert_eq!(photo_path_by_id_core(&conn, "p1").unwrap(), "a:/primary.jpg");
        assert!(photo_path_by_id_core(&conn, "missing").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P1-16 / TC-A1：命令层幂等 —— 第二次调用 inserted=0、backlog 不变、总任务数不回退。
    #[test]
    fn enqueue_jobs_command_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("lumina-enqueue-idem-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        conn.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES ('p1','h1','t','t')",
            [],
        ).unwrap();
        let state = build_state(conn, dir.clone()).unwrap();

        let first = do_enqueue_jobs(&state, crate::jobs::JobKind::Embed).unwrap();
        assert_eq!(first["inserted"].as_i64(), Some(1));
        assert_eq!(first["backlog"].as_i64(), Some(1));
        let second = do_enqueue_jobs(&state, crate::jobs::JobKind::Embed).unwrap();
        assert_eq!(second["inserted"].as_i64(), Some(0), "第二次入队必须 inserted=0");
        assert_eq!(second["backlog"].as_i64(), Some(1), "backlog 不得因重复入队增长");
        let total: i64 = state.conn.lock().unwrap().query_row(
            "SELECT COUNT(*) FROM jobs WHERE kind='embed'", [], |r| r.get(0),
        ).unwrap();
        assert_eq!(total, 1, "job_stats.total 必须保持不变");
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
