//! Tauri 命令桥接：前端调用的 API。
//! 所有命令只读原图；扫描/索引写入 app_data_dir 下的衍生索引库。

use crate::clip::ClipModel;
use crate::ocr::OcrEngine;
use crate::ocr_store;
use crate::scanner;
use crate::thumbnail::RustThumbnailer;
use crate::vector_store::{self, SearchHit, VecRecord, VectorStore};
use rusqlite::Connection;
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
}

/// 一个 kind 的 runner 句柄。drop 时 stop 置位、线程自然退出。
pub struct RunnerHandle {
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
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
    let limit = limit.unwrap_or(200).clamp(1, 500);
    let offset = offset.unwrap_or(0).max(0);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    scanner::list_photos_page(&conn, limit, offset)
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
            Ok(serde_json::json!({
                "loaded": true,
                "cached": false,
                "ms": start.elapsed().as_millis(),
            }))
        }
        Err(e) => {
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
                join: None,
            },
        );
    }

    let cancel = state.runners.lock().unwrap()[kind.as_str()].cancel.clone();
    let kind_str = kind.as_str().to_string();
    let s = state.clone();
    let join = std::thread::Builder::new()
        .name(format!("lumina-job-{}", kind_str))
        .spawn(move || {
            run_loop(&s, &app, kind, &cancel);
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
pub(crate) fn cancel_runner(state: &AppState, kind: crate::jobs::JobKind) -> Result<usize, String> {
    if let Ok(guard) = state.runners.lock() {
        if let Some(h) = guard.get(kind.as_str()) {
            h.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::jobs::cancel_pending(&conn, kind)
}

fn run_loop(
    state: &AppState,
    app: &tauri::AppHandle,
    kind: crate::jobs::JobKind,
    cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    let mut done = 0usize;
    let mut failed = 0usize;
    let mut since_emit = 0usize;
    let mut last_emit = std::time::Instant::now();

    loop {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }

        let job = {
            let conn = match state.conn.lock() {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("[jobs] 取任务锁失败: {}", e);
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
                eprintln!("[jobs] 取任务失败: {}", e);
                break;
            }
        };

        let photo_id = job.photo_id.clone().unwrap_or_default();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let path = {
                let conn = match state.conn.lock() {
                    Ok(c) => c,
                    Err(e) => return Err(format!("锁失败: {}", e)),
                };
                primary_path_for_photo(&conn, &photo_id)
            };
            match path {
                Some(p) => process_one(state, kind, &photo_id, &p),
                None => Err(format!("照片 {} 没有主文件路径", photo_id)),
            }
        }));

        let outcome = match result {
            Ok(r) => r,
            Err(_) => Err("处理器 panic".to_string()),
        };
        if outcome.is_ok() {
            done += 1;
        } else if let Err(ref e) = outcome {
            failed += 1;
            eprintln!("[jobs] {} 处理失败 {}: {}", kind.as_str(), photo_id, e);
        }

        // settle 单条失败不影响整队
        {
            if let Ok(conn) = state.conn.lock() {
                let _ = crate::jobs::settle(&conn, &job.id, outcome);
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
            eprintln!("[jobs] WAL checkpoint 失败: {}", e);
        }
    }

    // 排空 / 取消时必发一次终态事件
    let pending = {
        let conn = state.conn.lock().ok();
        conn.and_then(|c| crate::jobs::stats(&c, kind).ok())
            .map(|s| s.pending)
            .unwrap_or(0)
    };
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

#[tauri::command]
pub fn job_stats(state: State<'_, AppState>, kind: String) -> Result<crate::jobs::JobStats, String> {
    let k = crate::jobs::JobKind::parse(&kind)?;
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    crate::jobs::stats(&conn, k)
}

#[tauri::command(async)]
pub fn enqueue_jobs(state: State<'_, AppState>, kind: String) -> Result<serde_json::Value, String> {
    let k = crate::jobs::JobKind::parse(&kind)?;
    let inserted = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        crate::jobs::enqueue_missing(&conn, k)?
    };
    let backlog = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        crate::jobs::stats(&conn, k)?
    };
    Ok(serde_json::json!({
        "inserted": inserted,
        "backlog": backlog.pending + backlog.running
    }))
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
    };
    if let Some(msg) = check {
        return Err(msg.to_string());
    }

    let state_arc = state.inner().clone();
    let started = start_runner(&state_arc, app, k)?;
    Ok(serde_json::json!({ "started": started }))
}

#[tauri::command(async)]
pub fn cancel_jobs(state: State<'_, AppState>, kind: String) -> Result<serde_json::Value, String> {
    let k = crate::jobs::JobKind::parse(&kind)?;
    let cancelled = cancel_runner(&state, k)?;
    Ok(serde_json::json!({ "cancelled": cancelled }))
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
        eprintln!("[jobs] 重试后自动拉起 {} runner 失败（任务保持 pending）: {}", kind.as_str(), e);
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
                eprintln!("[jobs] 同步排空 {} 失败 {}: {}", kind.as_str(), photo_id, e);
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
    drop(conn);
    let mut store = vector_store::BruteForceStore::default();
    store.build(&records)?;
    // 返回按余弦相似度降序的 topK 结果，不做阈值过滤：前端卡片显示相似度百分比，
    // 由用户按分数自行判断。CLIP 余弦只保证排序不保证"相关"，分数连续分布没有
    // 天然分界线（实测「艺考」对 264 张真实向量：0.26~0.43 连续，Top-1 0.43 命中）。
    store.search(&vector, top_k.unwrap_or(20).min(200))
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
            Ok(serde_json::json!({
                "loaded": true,
                "cached": false,
                "ms": start.elapsed().as_millis(),
            }))
        }
        Err(e) => {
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
    let mut stmt = conn
        .prepare(
            "SELECT p.id FROM photos p \
             JOIN files f ON f.id = p.primary_file_id \
             WHERE f.path LIKE ?1 OR p.display_name LIKE ?1 \
             ORDER BY p.taken_at DESC LIMIT ?2",
        )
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
            Ok(serde_json::json!({
                "loaded": true,
                "cached": false,
                "ms": start.elapsed().as_millis(),
            }))
        }
        Err(e) => {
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
        eprintln!("[startup] 打开数据目录（非 Windows 仅记录路径）: {}", path);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(v: &serde_json::Value) -> Vec<String> {
        let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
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
}
