//! Tauri 命令桥接：前端调用的 API。
//! 所有命令只读原图；扫描/索引写入 app_data_dir 下的衍生索引库。

use crate::db;
use crate::scanner;
use crate::thumbnail::RustThumbnailer;
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Emitter, State};

/// 应用共享状态：SQLite 连接（单写者，Mutex 保护）+ 数据目录 + 缩略图目录
pub struct AppState {
    pub conn: Mutex<Connection>,
    pub data_dir: PathBuf,
    pub thumb_dir: PathBuf,
}

/// 初始化状态：打开库 + 跑迁移
pub fn init_state(data_dir: PathBuf) -> Result<AppState, String> {
    let conn = db::open_database(&data_dir).map_err(|e| e.to_string())?;
    db::run_migrations(&conn).map_err(|e| e.to_string())?;
    let thumb_dir = data_dir.join("thumbs");
    std::fs::create_dir_all(&thumb_dir).map_err(|e| e.to_string())?;
    Ok(AppState { conn: Mutex::new(conn), data_dir, thumb_dir })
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
