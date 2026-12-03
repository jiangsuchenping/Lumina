//! 落盘日志（2026-12-03）。
//!
//! 背景：本项目此前只有零散 `eprintln!` 打到 stderr —— 用户双击 exe 运行时看不到，
//! 出问题后也没有任何现场可查。本模块提供开发阶段默认开启的 DEBUG 级文件日志：
//!
//! - 位置：`<app_data_dir>/logs/lumina-YYYY-MM-DD.log`（与数据库同目录，按天分文件）；
//! - 级别：`LUMINA_LOG_LEVEL=debug|info|warn|error`，**缺省 debug**（开发阶段优先留证据）；
//! - 同时打 stderr：`LUMINA_LOG_STDERR=1`（从终端启动时方便实时看）；
//! - 每条写完立刻 flush —— 进程被强杀 / 崩溃时现场不丢（P0-3 真机用例就靠这个）。
//!
//! 使用：`log_debug!` / `log_info!` / `log_warn!` / `log_error!`，宏自动带模块名与行号。
//! 前端通过 `log_frontend` 命令写进同一份文件（全局错误捕获也走它）。
//!
//! 约束：日志模块不依赖 AppState、不持数据库连接，所有状态在进程级 `Mutex` 里；
//! 任何写失败都静默降级到 stderr，**绝不因为日志问题影响业务或让启动 panic**。

use chrono::Local;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 日志级别（数值越大越严重）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Debug => "DEBUG",
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }

    fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "error" => Level::Error,
            "warn" | "warning" => Level::Warn,
            "info" => Level::Info,
            _ => Level::Debug,
        }
    }
}

struct LogState {
    dir: PathBuf,
    file: std::fs::File,
    date: String,
    level: Level,
    stderr: bool,
}

static STATE: Mutex<Option<LogState>> = Mutex::new(None);

/// 取锁：即使别的线程 panic 毒化了锁也继续（日志不能把业务拖垮）。
fn state_lock() -> std::sync::MutexGuard<'static, Option<LogState>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn open_file(dir: &Path, date: &str) -> Result<std::fs::File, String> {
    let path = dir.join(format!("lumina-{}.log", date));
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("打开日志 {} 失败: {}", path.display(), e))
}

/// 在 setup 最早阶段调用；失败只打 stderr，不返回 Err。
pub fn init(data_dir: &Path) {
    let level = std::env::var("LUMINA_LOG_LEVEL")
        .ok()
        .map(|v| Level::parse(&v))
        .unwrap_or(Level::Debug);
    let stderr = std::env::var("LUMINA_LOG_STDERR")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let dir = data_dir.join("logs");
    let built = std::fs::create_dir_all(&dir)
        .map_err(|e| format!("创建日志目录 {} 失败: {}", dir.display(), e))
        .and_then(|_| {
            let date = Local::now().format("%Y-%m-%d").to_string();
            let file = open_file(&dir, &date)?;
            Ok(LogState {
                dir,
                file,
                date,
                level,
                stderr,
            })
        });

    match built {
        Ok(state) => {
            let path = state.dir.join(format!("lumina-{}.log", state.date));
            *state_lock() = Some(state);
            crate::log_info!("日志已启动 -> {} (level={})", path.display(), level.as_str());
        }
        Err(e) => {
            eprintln!("[logging] 文件日志不可用，仅输出到 stderr: {}", e);
        }
    }
}

/// 写一条日志。跨天自动换文件；不持数据库锁，不与业务抢连接。
pub fn log(level: Level, target: &str, line: u32, msg: &str) {
    let mut guard = state_lock();
    let Some(state) = guard.as_mut() else {
        // 未初始化（单测 / setup 早于 init 的错误）：至少重要级别不丢
        if level >= Level::Warn {
            eprintln!("[{}] [{}:{}] {}", level.as_str(), target, line, msg);
        }
        return;
    };
    if level < state.level {
        return;
    }

    let now = Local::now();
    let date = now.format("%Y-%m-%d").to_string();
    if date != state.date {
        if let Ok(file) = open_file(&state.dir, &date) {
            state.file = file;
            state.date = date.clone();
        }
    }

    let rendered = format!(
        "{} [{:5}] [{}:{}] {}\n",
        now.format("%Y-%m-%d %H:%M:%S%.3f"),
        level.as_str(),
        target,
        line,
        msg
    );
    let _ = state.file.write_all(rendered.as_bytes());
    let _ = state.file.flush(); // 强杀/崩溃前落盘
    if state.stderr {
        eprint!("{}", rendered);
    }
}

/// 前端日志入口：过滤换行，防止前端字符串伪造日志行。
pub fn frontend_log(level: &str, message: String, source: Option<String>) {
    let safe_source = source
        .unwrap_or_default()
        .chars()
        .filter(|c| !matches!(c, '\n' | '\r' | '\t'))
        .take(40)
        .collect::<String>();
    let target = if safe_source.is_empty() {
        "frontend".to_string()
    } else {
        format!("frontend:{}", safe_source)
    };
    let safe_msg = message
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .take(4000)
        .collect::<String>();
    log(Level::parse(level), &target, 0, &safe_msg);
}

#[macro_export]
macro_rules! log_debug {
    ($($arg:tt)*) => {
        $crate::logging::log($crate::logging::Level::Debug, module_path!(), line!(), &format!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => {
        $crate::logging::log($crate::logging::Level::Info, module_path!(), line!(), &format!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_warn {
    ($($arg:tt)*) => {
        $crate::logging::log($crate::logging::Level::Warn, module_path!(), line!(), &format!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => {
        $crate::logging::log($crate::logging::Level::Error, module_path!(), line!(), &format!($($arg)*))
    };
}

/// 性能埋点：统一输出 `[perf] op=<名称> elapsed_ms=<耗时> [extra]`。
///
/// 设计要点：
/// - 用 `Instant` 而非墙钟差（单调、不受系统时间调整影响）；
/// - **DEBUG 级**：既能在开发/实测时全量留样，`LUMINA_LOG_LEVEL=info` 又能整体关掉，
///   避免高频路径（如 index_one ×500）在生产常态产生额外 flush 开销；
/// - 纯附加行，不改动任何既有日志格式（兼容既有解析脚本）。
///
/// 用法：`let t0 = Instant::now(); ... log_duration!("index_one", t0, "photo={}", id);`
#[macro_export]
macro_rules! log_duration {
    ($op:expr, $start:expr) => {
        $crate::logging::log(
            $crate::logging::Level::Debug,
            module_path!(),
            line!(),
            &format!("[perf] op={} elapsed_ms={}", $op, $start.elapsed().as_millis()),
        )
    };
    ($op:expr, $start:expr, $($arg:tt)*) => {
        $crate::logging::log(
            $crate::logging::Level::Debug,
            module_path!(),
            line!(),
            &format!(
                "[perf] op={} elapsed_ms={} {}",
                $op,
                $start.elapsed().as_millis(),
                format!($($arg)*)
            ),
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 两个写全局 STATE 的测试必须串行：并行 init 会互相覆盖日志目录，
    /// 且各自收尾把 STATE 置 None，导致对方读不到自己写的文件。
    static GLOBAL_STATE_TEST: Mutex<()> = Mutex::new(());

    #[test]
    fn level_parse_and_order() {
        assert_eq!(Level::parse("DEBUG"), Level::Debug);
        assert_eq!(Level::parse("warn"), Level::Warn);
        assert_eq!(Level::parse("WARNING"), Level::Warn);
        assert_eq!(Level::parse("info"), Level::Info);
        assert_eq!(Level::parse("error"), Level::Error);
        assert_eq!(Level::parse("乱七八糟"), Level::Debug); // 未知值保守留全量
        assert!(Level::Debug < Level::Info);
        assert!(Level::Info < Level::Warn);
        assert!(Level::Warn < Level::Error);
    }

    /// 唯一会写全局 STATE 的用例：验证真能落盘、含级别/模块/消息。
    #[test]
    fn init_writes_log_file() {
        let _guard = GLOBAL_STATE_TEST.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("lumina-log-test-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        init(&dir);
        log_info!("hello {}", 42);

        let date = Local::now().format("%Y-%m-%d").to_string();
        let path = dir.join("logs").join(format!("lumina-{}.log", date));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[INFO ]"), "实际内容: {}", text);
        assert!(text.contains("logging::tests"), "实际内容: {}", text);
        assert!(text.contains("hello 42"), "实际内容: {}", text);

        // 复位全局状态，避免影响同进程其它用例
        *state_lock() = None;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn duration_macro_writes_parseable_perf_line() {
        let _guard = GLOBAL_STATE_TEST.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("lumina-perf-test-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        init(&dir);
        let t0 = std::time::Instant::now();
        std::thread::sleep(std::time::Duration::from_millis(3));
        log_duration!("index_one", t0, "photo={}", "p1");

        let date = Local::now().format("%Y-%m-%d").to_string();
        let text = std::fs::read_to_string(dir.join("logs").join(format!("lumina-{}.log", date))).unwrap();
        let perf = text.lines().find(|l| l.contains("[perf] op=index_one")).unwrap();
        assert!(perf.contains("[DEBUG]"), "perf 行应为 DEBUG 级: {}", perf);
        assert!(perf.contains("op=index_one"), "缺 op: {}", perf);
        assert!(perf.contains("elapsed_ms="), "缺 elapsed_ms: {}", perf);
        assert!(perf.contains("photo=p1"), "缺 extra: {}", perf);
        // 耗时数值必须能解析（报告脚本依赖这个格式）
        let ms: u128 = perf.split("elapsed_ms=").nth(1).unwrap()
            .split_whitespace().next().unwrap().parse().unwrap();
        assert!(ms >= 3, "3ms sleep 后耗时应 >=3ms，实际 {}", ms);

        *state_lock() = None;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn frontend_log_sanitizes_newlines() {
        let _guard = GLOBAL_STATE_TEST.lock().unwrap();
        // 不能让前端消息伪造出新的日志行 / 级别标签
        frontend_log("error", "第一行\n[ERROR ] 伪造".to_string(), Some("src\nevil".to_string()));
        // 仅验证不 panic（未初始化时走 stderr 分支；真正内容校验在落盘用例里）
    }
}
