//! Tauri 命令桥接：前端调用的 API。
//! 所有命令只读原图；扫描/索引写入 app_data_dir 下的衍生索引库。

use crate::clip::ClipModel;
use crate::db;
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
}

/// 初始化状态：打开库 + 跑迁移
pub fn init_state(data_dir: PathBuf) -> Result<AppState, String> {
    let conn = db::open_database(&data_dir).map_err(|e| e.to_string())?;
    db::run_migrations(&conn).map_err(|e| e.to_string())?;
    let thumb_dir = data_dir.join("thumbs");
    std::fs::create_dir_all(&thumb_dir).map_err(|e| e.to_string())?;
    Ok(AppState {
        conn: Mutex::new(conn),
        data_dir,
        thumb_dir,
        clip: Mutex::new(None),
        clip_error: Mutex::new(None),
    })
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
    match ClipModel::load(&state.data_dir) {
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
    store.search(&vector, top_k.unwrap_or(20).min(200))
}
