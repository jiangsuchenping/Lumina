//! Tauri 命令桥接：前端调用的 API。
//! 所有命令只读原图；扫描/索引写入 app_data_dir 下的衍生索引库。

use crate::clip::ClipModel;
use crate::db;
use crate::ocr::OcrEngine;
use crate::ocr_store;
use crate::scanner;
use crate::thumbnail::RustThumbnailer;
use crate::vector_store::{self, SearchHit, VecRecord, VectorStore};
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Emitter, State};

/// 应用共享状态：SQLite 连接（单写者，Mutex 保护）+ 数据目录 + 缩略图目录
/// + CLIP 模型（懒加载，加载失败时保持 None，可通过 model_status 查看原因）。
pub struct AppState {
    pub conn: Mutex<Connection>,
    pub data_dir: PathBuf,
    pub thumb_dir: PathBuf,
    /// CLIP 模型：None=未加载；Some=已加载。用 Mutex 保护（推理需 &mut）。
    pub clip: Mutex<Option<ClipModel>>,
    /// 最近一次 CLIP 加载错误（供前端展示）。
    pub clip_error: Mutex<Option<String>>,
    /// 共享 ONNX Runtime 环境：CLIP 与 OCR 共用同一份 onnxruntime.dll。
    /// ort 的动态库加载是全局单例，必须复用同一个 Environment。
    pub ort_env: Mutex<Option<ort::environment::Environment>>,
    /// OCR 引擎：None=未加载；Some=已加载。用 Mutex 保护（推理需 &mut）。
    pub ocr: Mutex<Option<OcrEngine>>,
    /// 最近一次 OCR 加载错误（供前端展示）。
    pub ocr_error: Mutex<Option<String>>,
    /// 人脸引擎：None=未加载；Some=已加载。用 Mutex 保护（推理需 &mut）。
    pub face: Mutex<Option<crate::face::FaceEngine>>,
    /// 最近一次人脸模型加载错误（供前端展示）。
    pub face_error: Mutex<Option<String>>,
    /// 人脸识别是否已启用（隐私开关）。
    ///
    /// 语义（2026-12-01 依用户要求调整为普通设置项，参照 digiKam/Immich）：
    /// - **首次启用**需二次确认（隐私告知），启用后持久化到 settings 表；
    /// - 重启后自动恢复上次状态，**不再重复弹窗**；
    /// - **停用**会清空全部人脸数据（数据丢失操作），永远需要二次确认。
    pub face_enabled: Mutex<bool>,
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

/// 初始化状态：打开库 + 跑迁移
pub fn init_state(data_dir: PathBuf) -> Result<AppState, String> {
    let conn = db::open_database(&data_dir).map_err(|e| e.to_string())?;
    db::run_migrations(&conn).map_err(|e| e.to_string())?;
    let thumb_dir = data_dir.join("thumbs");
    std::fs::create_dir_all(&thumb_dir).map_err(|e| e.to_string())?;
    // 人脸识别开关恢复：默认自动启用（模型文件就绪即用，无启用门槛——2026-12-01
    // 依用户要求去掉启用确认仪式）；用户显式停用过（settings=false）则保持停用。
    let face_on = read_setting_bool(&conn, "face_enabled").unwrap_or(true);
    Ok(AppState {
        conn: Mutex::new(conn),
        data_dir,
        thumb_dir,
        clip: Mutex::new(None),
        clip_error: Mutex::new(None),
        ort_env: Mutex::new(None),
        ocr: Mutex::new(None),
        ocr_error: Mutex::new(None),
        face: Mutex::new(None),
        face_error: Mutex::new(None),
        face_enabled: Mutex::new(face_on),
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

/// 扫描指定根目录（同步执行，前端显示进度）。自动应用全部排除目录。
#[tauri::command]
pub fn scan_directory(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    path: String,
) -> Result<serde_json::Value, String> {
    let root = PathBuf::from(&path);
    if !root.is_dir() {
        return Err(format!("目录不存在: {}", path));
    }
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let excludes = scanner::list_excludes(&conn);
    let engine = RustThumbnailer;
    let app_ref = app.clone();
    let (added, skipped, errors) = scanner::scan_root_with_excludes(
        &conn,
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
    drop(conn);
    let guard = state.conn.lock().map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "added": added, "skipped": skipped, "errors": errors,
        "stats": scanner::stats(&guard)
    }))
}

/// 扫描全部启用的根目录（Windows Search 风格：一次点按索引所有已勾选位置）
#[tauri::command]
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
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let app_ref = app.clone();
        let (a, s, e) = scanner::scan_root_with_excludes(
            &conn, &root, &thumb_dir, &engine, &excludes,
            Some(&|scanned, indexed, _| {
                let _ = app_ref.emit("scan-progress", serde_json::json!({
                    "scanned": scanned, "indexed": indexed, "root": p, "index": idx, "total": count
                }));
            }),
        );
        drop(conn);
        total_added += a;
        total_skipped += s;
        total_errors += e;
    }

    let guard = state.conn.lock().map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "added": total_added, "skipped": total_skipped, "errors": total_errors,
        "rootsScanned": count, "stats": scanner::stats(&guard)
    }))
}

/// 列出照片（分页）
#[tauri::command]
pub fn list_photos(state: State<'_, AppState>, limit: i64, offset: i64) -> Result<Vec<serde_json::Value>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    Ok(scanner::list_photos(&conn, limit, offset))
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
#[tauri::command]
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
#[tauri::command]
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
#[tauri::command]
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

/// 批量向量化：对尚未生成 embedding 的照片，用 CLIP 视觉塔生成 512 维向量入库。
/// 返回 {processed, skipped, failed, total}。通过 Tauri event 推送进度。
#[tauri::command]
pub fn embed_photos(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    limit: Option<usize>,
) -> Result<serde_json::Value, String> {
    // 确保模型已加载
    {
        let guard = state.clip.lock().map_err(|e| e.to_string())?;
        if guard.is_none() {
            return Err("模型未加载，请先调用 load_model".to_string());
        }
    }

    // 读取待向量化的照片（id + 原图路径）
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT p.id, f.path FROM photos p \
             JOIN files f ON f.id = p.primary_file_id \
             LEFT JOIN embeddings e ON e.photo_id = p.id AND e.model_version = ?1 \
             WHERE e.photo_id IS NULL ORDER BY p.taken_at DESC",
        )
        .map_err(|e| format!("查询待向量化照片失败: {}", e))?;
    let rows: Vec<(String, String)> = stmt
        .query_map([crate::model_registry::CLIP_MODEL_VERSION], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|e| format!("读取照片失败: {}", e))?
        .filter_map(|r| r.ok())
        .collect();
    drop(stmt);
    drop(conn);

    let limit = limit.unwrap_or(rows.len());
    let total = rows.len().min(limit);
    let mut processed = 0usize;
    let mut failed = 0usize;

    for (idx, (photo_id, path)) in rows.into_iter().take(limit).enumerate() {
        let encode_result = {
            let mut clip_guard = state.clip.lock().map_err(|e| e.to_string())?;
            let model = clip_guard.as_mut().ok_or("模型丢失")?;
            model.encode_image(std::path::Path::new(&path))
        };
        match encode_result {
            Ok(vector) => {
                let conn = state.conn.lock().map_err(|e| e.to_string())?;
                if let Err(e) = vector_store::upsert_embedding(
                    &conn, &photo_id, crate::model_registry::CLIP_MODEL_VERSION, &vector,
                ) {
                    eprintln!("[embed] 写入失败 {}: {}", photo_id, e);
                    failed += 1;
                } else {
                    processed += 1;
                }
            }
            Err(e) => {
                eprintln!("[embed] 编码失败 {} ({}): {}", photo_id, path, e);
                failed += 1;
            }
        }
        let _ = app.emit("embed-progress", serde_json::json!({
            "processed": processed, "failed": failed, "current": idx + 1, "total": total
        }));
    }

    let final_conn = state.conn.lock().map_err(|e| e.to_string())?;
    let vectorized = vector_store::count_embeddings(
        &final_conn,
        crate::model_registry::CLIP_MODEL_VERSION,
    ).unwrap_or(0);
    drop(final_conn);
    Ok(serde_json::json!({
        "processed": processed,
        "failed": failed,
        "total": total,
        "vectorized": vectorized,
    }))
}

/// 自然语言搜图：文本→向量→Top-K。返回照片 id + 相似度分数。
#[tauri::command]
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
#[tauri::command]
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

/// 批量 OCR：对尚未做 OCR 的照片识别文字并写入 ocr_docs + ocr_fts。
/// 返回 {processed, skipped, failed, total, withText}。通过 Tauri event 推送进度。
#[tauri::command]
pub fn ocr_photos(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    limit: Option<usize>,
) -> Result<serde_json::Value, String> {
    // 确保模型已加载
    {
        let guard = state.ocr.lock().map_err(|e| e.to_string())?;
        if guard.is_none() {
            return Err("OCR 模型未加载，请先调用 load_ocr_model".to_string());
        }
    }

    let engine_version = crate::model_registry::OCR_ENGINE_VERSION;

    // 读取待 OCR 的照片（id + 原图路径）：跳过已有 OCR 记录的照片
    // 注意 ocr_docs.photo_id 是主键（每图一条），换引擎重跑即覆盖
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT p.id, f.path FROM photos p \
             JOIN files f ON f.id = p.primary_file_id \
             LEFT JOIN ocr_docs d ON d.photo_id = p.id \
             WHERE d.photo_id IS NULL ORDER BY p.taken_at DESC",
        )
        .map_err(|e| format!("查询待 OCR 照片失败: {}", e))?;
    let rows: Vec<(String, String)> = stmt
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|e| format!("读取照片失败: {}", e))?
        .filter_map(|r| r.ok())
        .collect();
    drop(stmt);
    drop(conn);

    let limit = limit.unwrap_or(rows.len());
    let total = rows.len().min(limit);
    let mut processed = 0usize;
    let mut failed = 0usize;
    let mut with_text = 0usize;

    for (idx, (photo_id, path)) in rows.into_iter().take(limit).enumerate() {
        let result = {
            let mut ocr_guard = state.ocr.lock().map_err(|e| e.to_string())?;
            let engine = ocr_guard.as_mut().ok_or("OCR 模型丢失")?;
            engine.recognize(std::path::Path::new(&path))
        };
        match result {
            Ok(ocr) => {
                // 写库：ocr_docs（内容表）+ ocr_fts（FTS5 影子表）
                let conn = state.conn.lock().map_err(|e| e.to_string())?;
                if let Err(e) = ocr_store::write_ocr_doc(&conn, &photo_id, &ocr, engine_version) {
                    eprintln!("[ocr] 写入失败 {}: {}", photo_id, e);
                    failed += 1;
                } else {
                    processed += 1;
                    if !ocr.full_text.trim().is_empty() {
                        with_text += 1;
                    }
                }
            }
            Err(e) => {
                eprintln!("[ocr] 识别失败 {} ({}): {}", photo_id, path, e);
                failed += 1;
            }
        }
        let _ = app.emit("ocr-progress", serde_json::json!({
            "processed": processed, "failed": failed, "current": idx + 1, "total": total
        }));
    }

    let final_conn = state.conn.lock().map_err(|e| e.to_string())?;
    let ocr_count = ocr_store::count_ocr_docs(&final_conn, engine_version).unwrap_or(0);
    drop(final_conn);
    Ok(serde_json::json!({
        "processed": processed,
        "failed": failed,
        "total": total,
        "withText": with_text,
        "ocrDocs": ocr_count,
    }))
}

/// 按文件名/路径子串检索。文件名是用户亲手起的强信号（如「大宝.jpg」），
/// OCR 与 CLIP 都覆盖不到它，单列一路。score 固定 1.0，仅用于 RRF 排名。
#[tauri::command]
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
#[tauri::command]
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
/// - 开关持久化到 settings 表；`init_state` 默认自动启用（用户显式停用过才停）。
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
#[tauri::command]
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
/// 返回 {processed, faces, skipped, rejected, failed}，通过 Tauri event 推送进度。
/// 低质量人脸（FIQA 判定）只记录质量分但不参与聚类。
#[tauri::command]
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

    let engine_version = crate::model_registry::FACE_ENGINE_VERSION;

    // 读取待处理照片（跳过已有 face 记录的照片）
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT p.id, f.path FROM photos p \
             JOIN files f ON f.id = p.primary_file_id \
             LEFT JOIN faces fa ON fa.photo_id = p.id AND fa.model_version = ?1 \
             WHERE fa.id IS NULL ORDER BY p.taken_at DESC",
        )
        .map_err(|e| format!("查询待处理照片失败: {}", e))?;
    let rows: Vec<(String, String)> = stmt
        .query_map([engine_version], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|e| format!("读取照片失败: {}", e))?
        .filter_map(|r| r.ok())
        .collect();
    drop(stmt);
    drop(conn);

    let limit = limit.unwrap_or(rows.len());
    let total = rows.len().min(limit);
    let mut processed = 0usize;
    let mut face_count = 0usize;
    let mut rejected = 0usize;
    let mut failed = 0usize;

    for (idx, (photo_id, path)) in rows.into_iter().take(limit).enumerate() {
        let _ = app.emit(
            "face-progress",
            serde_json::json!({ "done": idx, "total": total, "photoId": photo_id }),
        );

        // 推理（引擎加锁，独占 ONNX 会话）
        let detections = {
            let mut guard = state.face.lock().map_err(|e| e.to_string())?;
            let engine = guard.as_mut().ok_or("人脸模型未加载")?;
            let img = match image::open(&path) {
                Ok(i) => i,
                Err(_) => {
                    failed += 1;
                    continue;
                }
            };
            let dets = match engine.detect_image(&img) {
                Ok(d) => d,
                Err(_) => {
                    failed += 1;
                    continue;
                }
            };
            // 提取每张脸的特征
            let mut out = Vec::with_capacity(dets.len());
            for d in &dets {
                match engine.embed(&img, &d.landmarks) {
                    Ok(v) => out.push((d.clone(), v)),
                    Err(_) => continue,
                }
            }
            out
        };

        // 质量评估 + 入库
        {
            let conn = state.conn.lock().map_err(|e| e.to_string())?;
            let img = match image::open(&path) {
                Ok(i) => i,
                Err(_) => {
                    failed += 1;
                    continue;
                }
            };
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
                    photo_id: photo_id.clone(),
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
                if crate::face_store::upsert_face(&conn, &record).is_ok() {
                    face_count += 1;
                    if q.rejected {
                        rejected += 1;
                    }
                }
            }
        }
        processed += 1;
    }

    let _ = app.emit(
        "face-progress",
        serde_json::json!({ "done": total, "total": total, "finished": true }),
    );

    Ok(serde_json::json!({
        "processed": processed,
        "faces": face_count,
        "rejected": rejected,
        "failed": failed,
        "total": total,
    }))
}

/// 执行一轮人脸聚类（增量 DBSCAN）。
///
/// `round` 取 "seed" | "mid" | "dense"，对应 ADR-005 的分步调优：
/// 先用高阈值（minFaces 15）建种子簇，再降到 10、3 挂接低密度人脸。
///
/// 真正的聚类与落库逻辑在 `face_cluster::run_round`，
/// 命令层只做隐私开关校验与参数转换 —— E2E 测试跑的是同一份代码。
#[tauri::command]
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
