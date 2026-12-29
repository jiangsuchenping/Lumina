//! 启动期自愈：单实例锁、结构化启动状态、整库重建标记。
//!
//! 设计红线：初始化失败绝不 panic——窗口必须照常出现，前端通过
//! `startup_status` 拿到可读错误页。`setup` 永远返回 Ok(())。
//! 契约见 specs/crash-recovery-and-wal/CONTRACT.md。

use serde::Serialize;
use std::path::{Path, PathBuf};

/// 前端可见的启动状态。即使初始化失败，这个状态也必须能被读取。
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupStatus {
    /// ok | dbOpenFailed | migrationFailed | corrupted | locked
    pub state: String,
    /// 面向用户的中文说明；state=ok 时为 None
    pub message: Option<String>,
    /// 数据目录绝对路径，供「打开数据目录」按钮使用
    pub data_dir: String,
    /// state=corrupted 时为 true
    pub can_rebuild: bool,
    /// share_mode(0) 拿不到对端 PID；保留字段供未来扩展
    pub other_pid: Option<u32>,
}

impl StartupStatus {
    pub fn ok(data_dir: &Path) -> Self {
        Self {
            state: "ok".to_string(),
            message: None,
            data_dir: data_dir.to_string_lossy().into_owned(),
            can_rebuild: false,
            other_pid: None,
        }
    }
}

/// 初始化失败的结构化错误（替代 `?` 直接冒泡到 setup）。
#[derive(Debug)]
pub struct StartupError {
    pub state: &'static str,
    pub message: String,
    pub data_dir: PathBuf,
}

impl StartupError {
    pub fn to_status(&self) -> StartupStatus {
        StartupStatus {
            state: self.state.to_string(),
            message: Some(self.message.clone()),
            data_dir: self.data_dir.to_string_lossy().into_owned(),
            can_rebuild: self.state == "corrupted",
            other_pid: None,
        }
    }
}

/// 获取单实例锁。返回的 `File` **必须存活到进程退出**——drop 即释放锁。
///
/// Windows 用 `share_mode(0)`：锁由 OS 句柄持有，进程任何方式退出（含强杀）
/// 都会自动释放，不存在"崩溃后残留锁还要用户点继续"的问题，也不引入新依赖。
/// 非 Windows 退回 `create_new(true)`（桌面端当前只发 Windows，这是保底路径）。
pub fn acquire_lock(data_dir: &Path) -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(data_dir)?;
    let path = data_dir.join("lumina.lock");
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            // 只持有锁句柄，从不读写内容；显式声明不截断，避免打开语义歧义。
            .truncate(false)
            .share_mode(0)
            .open(path)
    }
    #[cfg(not(windows))]
    {
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path)
    }
}

/// `try_init` 成功时交给 `app.manage` 的对象。
pub struct Initialized {
    pub app_state: crate::commands::AppState,
    pub status: StartupStatus,
    /// 必须存活到进程退出；drop 即释放单实例锁。
    pub lock: std::fs::File,
}

const REBUILD_MARKER: &str = "rebuild.pending";

fn fail(state: &'static str, message: String, data_dir: &Path) -> StartupError {
    StartupError {
        state,
        message,
        data_dir: data_dir.to_path_buf(),
    }
}

/// 锁获取失败是否是"另一个实例在跑"：Windows `share_mode(0)` 冲突返回
/// `ERROR_SHARING_VIOLATION`(32)；非 Windows `create_new` 冲突返回 AlreadyExists。
/// 这类失败必须归 `locked`（前端显示双开页），不能误报成"索引库打不开"。
fn is_lock_contention(e: &std::io::Error) -> bool {
    #[cfg(windows)]
    if e.raw_os_error() == Some(32) {
        return true;
    }
    e.kind() == std::io::ErrorKind::AlreadyExists
}

/// 打开/迁移阶段的错误里，这些特征说明"库文件坏了"而不是"迁移脚本写错了"。
/// 截断到 100 字节的库常在 PRAGMA journal_mode 阶段就报 `file is not a database`，
/// 必须在那一层就归到 corrupted，否则用户会看到错误的「升级失败」页。
fn looks_corrupt(e: &rusqlite::Error) -> bool {
    let msg = e.to_string().to_lowercase();
    msg.contains("not a database")
        || msg.contains("malformed")
        || msg.contains("database disk image is malformed")
}

/// 写"下次启动重建整库"标记。只写标记，不在当前进程替换正在打开的 DB 文件。
pub fn schedule_rebuild(data_dir: &Path, confirm: bool) -> Result<(), String> {
    if !confirm {
        return Err("重建索引需要确认".to_string());
    }
    let marker = data_dir.join(REBUILD_MARKER);
    let now = chrono::Utc::now().to_rfc3339();
    std::fs::write(&marker, now.as_bytes())
        .map_err(|e| format!("无法写入重建标记: {}", e))
}

/// 启动时处理重建标记：把旧库（含 -wal/-shm）改名保留，再让 `open_database` 建新库。
/// 返回是否真的执行了重建。
fn apply_pending_rebuild(data_dir: &Path) -> Result<bool, String> {
    let marker = data_dir.join(REBUILD_MARKER);
    if !marker.exists() {
        return Ok(false);
    }
    let requested_at = std::fs::read_to_string(&marker).unwrap_or_default();
    let stamp = chrono::Utc::now()
        .format("%Y%m%dT%H%M%S%.3f")
        .to_string();
    for suffix in ["", "-wal", "-shm"] {
        let from = data_dir.join(format!("lumina.db{}", suffix));
        if from.exists() {
            let to = data_dir.join(format!("lumina.db.corrupt-{}{}", stamp, suffix));
            std::fs::rename(&from, &to).map_err(|e| {
                format!("无法保留损坏的索引库 {} → {}: {}", from.display(), to.display(), e)
            })?;
        }
    }
    std::fs::remove_file(&marker)
        .map_err(|e| format!("无法删除重建标记 {}: {}", marker.display(), e))?;
    crate::log_error!(
        "[startup] 已按请求重建索引库，旧库保留为 lumina.db.corrupt-{}（请求时间 {}）",
        stamp,
        requested_at.trim()
    );
    Ok(true)
}

/// 启动序列（顺序不可调换，见 DESIGN.md §3.1）。
///
/// 1 锁 → 2 重建标记 → 3 打开库 → 4 迁移 → 5 quick_check → 6 stale 复位
/// → 7 checkpoint → 8 组装 AppState。corrupted 时跳过 6–8，只返回错误状态。
pub fn try_init(data_dir: PathBuf) -> Result<Initialized, StartupError> {
    let t0 = std::time::Instant::now();
    crate::log_info!("[startup] try_init 开始 data_dir={}", data_dir.display());
    // 1. 单实例锁必须最先：拿不到锁就绝不碰 DB，否则会把另一实例的活跃任务复位。
    let lock = acquire_lock(&data_dir).map_err(|e| {
        // 数据目录被同名文件占位时 create_dir_all 也会返回 AlreadyExists，
        // 但那不是"另一个实例在跑"。没有这个守卫，TC-C1 会错误地显示双开页
        // （没有重试 / 打开数据目录按钮）。真正的双开目录仍是目录，归 locked。
        if data_dir.is_dir() && is_lock_contention(&e) {
            fail(
                "locked",
                "另一个 Lumina 实例正在运行（索引库被其锁定）。".to_string(),
                &data_dir,
            )
        } else {
            fail(
                "dbOpenFailed",
                format!("无法创建数据目录或获取单实例锁 {}: {}", data_dir.display(), e),
                &data_dir,
            )
        }
    })?;

    // 2. 用户在错误页确认过重建，标记只在下次启动时执行（避开文件占用）。
    if let Err(e) = apply_pending_rebuild(&data_dir) {
        crate::log_error!("[startup] 处理重建标记失败（不阻止启动）: {}", e);
    }

    // 3. 打开库。打开阶段就报「not a database」的，直接归类为损坏。
    let conn = crate::db::open_database(&data_dir).map_err(|e| {
        if looks_corrupt(&e) {
            fail(
                "corrupted",
                format!("索引库文件已损坏: {}。原图不受影响，可重建索引。", e),
                &data_dir,
            )
        } else {
            fail("dbOpenFailed", format!("无法打开索引库: {}", e), &data_dir)
        }
    })?;

    // 4. 自检放在迁移之前：截断库在 user_version 查询阶段就会失败，
    //    若先迁移会被误报成「升级失败」。空库/正常库的 quick_check(1) 都返回 ok。
    let healthy = match crate::db::quick_check(&conn) {
        Ok(v) => v,
        Err(e) => {
            crate::log_error!("[startup] quick_check 执行失败: {}", e);
            false
        }
    };
    if !healthy {
        return Err(fail(
            "corrupted",
            "索引库自检未通过。原图不受影响，可重建索引（会保留旧库供排查）。"
                .to_string(),
            &data_dir,
        ));
    }

    // 5. 库健康后再迁移；真有脚本 bug 才归 migrationFailed。
    crate::db::run_migrations(&conn).map_err(|e| {
        if looks_corrupt(&e) {
            fail(
                "corrupted",
                format!("索引库文件已损坏: {}。原图不受影响，可重建索引。", e),
                &data_dir,
            )
        } else {
            fail("migrationFailed", format!("索引库升级失败: {}", e), &data_dir)
        }
    })?;

    // 6. P0-1 的 stale running 复位；失败不阻止启动（下次启动再试）。
    if let Err(e) = crate::jobs::reset_stale_running(&conn) {
        crate::log_error!("[startup] stale 任务复位失败: {}", e);
    }
    // 7. P0-6 启用 scan_state 前的占位调用；当前为空操作。
    if let Err(e) = crate::scanner::reset_stale_scan_state(&conn) {
        crate::log_error!("[startup] 扫描状态复位失败: {}", e);
    }
    // 8. checkpoint 必须在复位之后，把复位产生的 WAL 一并回写。
    if let Err(e) = crate::db::wal_checkpoint(&conn) {
        crate::log_error!("[startup] WAL checkpoint 失败: {}", e);
    }

    let app_state = crate::commands::build_state(conn, data_dir.clone())
        .map_err(|e| fail("dbOpenFailed", e, &data_dir))?;
    let status = StartupStatus::ok(&data_dir);
    crate::log_duration!("startup_try_init", t0, "data_dir={}", data_dir.display());
    crate::log_info!("[startup] try_init 成功 data_dir={}", data_dir.display());
    Ok(Initialized {
        app_state,
        status,
        lock,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!(
            "lumina-p03-lock-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    /// TC-C1 造数：用一个普通文件占住"数据目录"路径（不是目录）。
    fn temp_blocking_file(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!(
            "lumina-p03-file-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ));
        std::fs::write(&p, b"blocker").unwrap();
        p
    }

    #[test]
    fn lock_is_exclusive() {
        let dir = temp_dir("exclusive");
        let first = acquire_lock(&dir).expect("第一次获取锁应成功");
        let second = acquire_lock(&dir);
        assert!(second.is_err(), "同一路径第二个实例必须拿不到锁");
        #[cfg(windows)]
        assert_eq!(
            second.err().unwrap().raw_os_error(),
            Some(32),
            "Windows share_mode(0) 应返回 ERROR_SHARING_VIOLATION"
        );
        drop(first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lock_released_on_drop() {
        let dir = temp_dir("drop");
        {
            let first = acquire_lock(&dir).expect("第一次获取锁应成功");
            assert!(acquire_lock(&dir).is_err());
            drop(first);
        }
        let third = acquire_lock(&dir);
        assert!(third.is_ok(), "第一个 File drop 后锁必须由 OS 自动释放");
        drop(third);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn try_init_reports_locked_when_lock_held() {
        let dir = temp_dir("locked");
        // 模拟实例 A 持有锁不放。
        let _holder = acquire_lock(&dir).expect("占锁应成功");
        let err = match try_init(dir.clone()) {
            Ok(_) => panic!("锁被占用时 try_init 必须失败"),
            Err(e) => e,
        };
        assert_eq!(err.state, "locked", "双开必须归 locked，而非 dbOpenFailed");
        let st = err.to_status();
        assert!(!st.can_rebuild, "双开页面不得提供重建入口");
        assert!(st.data_dir.contains("lumina-p03-lock-locked") || !st.data_dir.is_empty());
        drop(_holder);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn try_init_reports_db_open_failed_when_data_dir_is_file() {
        let blocker = temp_blocking_file("occupied");
        let path = blocker.to_string_lossy().into_owned();
        let err = match try_init(blocker.clone()) {
            Ok(_) => panic!("数据目录被同名文件占位时 try_init 必须失败"),
            Err(e) => e,
        };
        assert_eq!(
            err.state, "dbOpenFailed",
            "目录占位必须归 dbOpenFailed（显示重试/打开目录按钮），实际 {} / {}",
            err.state, err.message
        );
        assert!(err.message.contains(&path), "message 必须含数据目录路径：{}", err.message);
        let st = err.to_status();
        assert!(!st.can_rebuild, "打不开库时不得提供重建入口");
        assert_eq!(st.data_dir, path);
        let _ = std::fs::remove_file(&blocker);
    }

    #[test]
    fn startup_status_serializes_camel_case() {
        let status = StartupStatus::ok(Path::new("C:/tmp/lumina"));
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["state"], "ok");
        assert_eq!(json["dataDir"], "C:/tmp/lumina");
        assert_eq!(json["canRebuild"], false);
        assert!(json["message"].is_null());
        assert!(json["otherPid"].is_null());
    }

    #[test]
    fn try_init_resets_stale_running_and_checkpoints() {
        let dir = temp_dir("init");
        {
            // 先造一个带 stale running 任务的旧库，再走完整启动序列。
            let conn = rusqlite::Connection::open(dir.join("lumina.db")).unwrap();
            conn.execute_batch(crate::db::MIGRATION_0001).unwrap();
            // 模拟一个已经完成过 0001 的旧库，否则 run_migrations 会重跑 0001。
            conn.pragma_update(None, "user_version", 1u32).unwrap();
            conn.execute(
                "INSERT INTO jobs (id, kind, status, attempts, created_at) VALUES ('j1','embed','running',0,'t')",
                [],
            )
            .unwrap();
        }
        let init = try_init(dir.clone()).expect("正常库应启动成功");
        assert_eq!(init.status.state, "ok");
        {
            let conn = init.app_state.conn.lock().unwrap();
            let status: String = conn
                .query_row("SELECT status FROM jobs WHERE id='j1'", [], |r| r.get(0))
                .unwrap();
            assert_eq!(status, "pending", "stale running 必须在启动时复位");
        }
        let wal = dir.join("lumina.db-wal");
        let wal_size = std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0);
        assert_eq!(wal_size, 0, "启动 checkpoint 后 -wal 必须归零");
    }

    #[test]
    fn try_init_classifies_truncated_db_as_corrupted() {
        let dir = temp_dir("corrupt");
        std::fs::write(dir.join("lumina.db"), vec![0u8; 100]).unwrap();
        let err = match try_init(dir.clone()) {
            Ok(_) => panic!("截断库必须返回结构化错误"),
            Err(e) => e,
        };
        assert_eq!(err.state, "corrupted");
        assert!(err.to_status().can_rebuild);
        assert!(err.to_status().message.unwrap().contains("原图不受影响"));
    }

    #[test]
    fn rebuild_marker_renames_old_db_on_next_start() {
        let dir = temp_dir("rebuild");
        let db = dir.join("lumina.db");
        std::fs::write(&db, b"old").unwrap();

        assert!(schedule_rebuild(&dir, false).is_err());
        assert!(!dir.join(REBUILD_MARKER).exists(), "未确认不得写标记");

        schedule_rebuild(&dir, true).unwrap();
        assert!(dir.join(REBUILD_MARKER).exists());
        let init = try_init(dir.clone()).expect("重建后应正常建新库");
        assert_eq!(init.status.state, "ok");
        assert!(!dir.join(REBUILD_MARKER).exists(), "标记必须被消费");

        let kept = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().starts_with("lumina.db.corrupt-"));
        assert!(kept, "旧库必须改名保留，不能直接删除");
        assert!(db.exists(), "应新建 lumina.db");
    }
}
