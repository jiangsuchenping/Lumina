//! 文件监听与自动增量索引（P0-6）。
//!
//! 模块边界红线（DESIGN §1）：本模块**只把「磁盘变了」翻译成「`photos`/`files` 要更新」
//! 加「`jobs` 要入队」**，绝不引用 ClipModel / OcrEngine / FaceEngine——推理由 P0-1 的
//! runner 做。
//!
//! 分阶段落地（见 RESUME 手册 V3–V6）：
//! - V3：`PendingOp` + `normalize()` 纯函数——把 `notify::EventKind`
//!   归一化成 `(path, op)` 列表。**不接 notify、无线程**，可单测，对应 DESIGN §3.1 表格。
//! - V4：防抖合并器（`Debouncer`，独立结构体不依赖线程）。
//! - V5（本文件当前）：接 `notify::RecommendedWatcher` + worker 线程 + `WatchHandle` +
//!   `flush(batch)` + `watch-progress` 事件。真机联调留 F1（用户执行）。
//! - V6：UNC/映射盘降级 `PollWatcher` + 离线恢复 + 事件风暴保护。
//!
//! 为什么把 normalize 单独抽出来先做（DESIGN §7）：「事件语义理解错」和「线程/生命周期错」
//! 的症状都是「没反应」，混在一起排查极其痛苦。先纯函数钉死事件语义，再接 watcher。

use notify::event::{
    CreateKind, DataChange, EventKind, ModifyKind, RemoveKind, RenameMode,
};
use notify::{Event, RecursiveMode, Watcher};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// 归一化后的待处理操作（DESIGN §2.3 / §3.1）。
///
/// - `Upsert`：新增或内容变化的文件 → 走 `scanner::index_one`（按 content_hash 复用 photo_id，
///   不重算已建好的向量）。
/// - `Delete`：文件被删/改名离开 → 标 `is_missing=1`（可抛弃原则，不删记录）。
/// - `ScanDir`：目录级变化 / 无法细化的事件 → 对该根跑一次全量扫（`scan_root_with_excludes`
///   自带快路径，未变文件几乎零成本），省得逐条猜。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingOp {
    Upsert,
    Delete,
    ScanDir,
}

/// 把一次 notify 事件（`EventKind` + 相关路径）归一化成 `(path, PendingOp)` 列表。
///
/// 纯函数：只读入参，不碰 DB / IO / notify，因此可单测。规则对应 DESIGN §3.1 表格逐行实现：
///
/// | `EventKind`            | 归一化结果                              |
/// |------------------------|----------------------------------------|
/// | `Create(File)`         | `[(p, Upsert)]`                        |
/// | `Create(Folder)`       | `[(p, ScanDir)]`                       |
/// | `Create(Any/Other)`    | `[(p, ScanDir)]`（不确定 → 保守全扫）    |
/// | `Modify(Data(_))`      | `[(p, Upsert)]`                        |
/// | `Modify(Metadata(_))`  | `[]`（只改 mtime/权限，不碰内容，丢弃）   |
/// | `Modify(Name(Both))`   | `[(old, Delete), (new, Upsert)]`       |
/// | `Modify(Name(From))`   | `[(p, Delete)]`                        |
/// | `Modify(Name(To))`     | `[(p, Upsert)]`                        |
/// | `Modify(Name(Any))`    | `[(p, ScanDir)]`（方向未知 → 保守全扫）  |
/// | `Modify(Any/Other)`    | `[(p, ScanDir)]`（保守全扫）            |
/// | `Remove(File)`         | `[(p, Delete)]`                        |
/// | `Remove(Folder)`       | `[(p, ScanDir)]`（worker 展开为删该子树） |
/// | `Remove(Any/Other)`    | `[(p, ScanDir)]`（保守全扫）            |
/// | `Access(_)`            | `[]`（读文件也触发，完全无用，丢弃）        |
/// | `Any` / `Other`        | `[(root, ScanDir)]`（缓冲区溢出等，保守） |
///
/// Rename 折成 Delete + Upsert 而非单独分支（DESIGN §3.1）：`index_one` 已按 content_hash
/// 复用 photo_id，所以「删旧路径 + 加新路径」自然落成「旧路径标缺失 + 新路径复用同一
/// photo_id」，不重算向量。少一个分支少一类 bug。
///
/// 路径约定：
/// - 单路径事件用 `paths[0]`。
/// - `RenameMode::Both` 需要两个路径（old=`paths[0]`, new=`paths[1]`）；若 notify 只给到
///   一个（实现退化），退化成 `ScanDir`（保守全扫，宁可多扫不可漏扫）。
/// - 空 `paths`（理论上不该发生）→ 返回 `[]`，不 panic。
/// P1-8 T2.3：normalize **前**过滤 sidecar 与备份路径（DESIGN §3.5）。
/// `.xmp` / 含 `.xmp.bak-`（大小写不敏感）一律忽略，防止写回自身触发索引回环。
pub fn drop_sidecar_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths
        .into_iter()
        .filter(|p| !crate::xmp::is_sidecar_path(p))
        .collect()
}

pub fn normalize(kind: &EventKind, paths: &[PathBuf]) -> Vec<(PathBuf, PendingOp)> {
    match kind {
        EventKind::Access(_) => {
            // 读文件/打开/关闭都归为 Access，与索引无关，直接丢弃。
            Vec::new()
        }
        EventKind::Create(c) => match c {
            CreateKind::File => single(paths, PendingOp::Upsert),
            CreateKind::Folder => single(paths, PendingOp::ScanDir),
            // CreateKind::Any / Other：不确定是文件还是目录 → 保守全扫
            _ => single(paths, PendingOp::ScanDir),
        },
        EventKind::Modify(m) => match m {
            // 内容变化 → 重新索引（Upsert 走快路径，未变则几乎零成本）
            ModifyKind::Data(DataChange::Any | DataChange::Size | DataChange::Content) => {
                single(paths, PendingOp::Upsert)
            }
            // 只改元数据（mtime/权限/属主）不改内容 → 丢弃，避免无效重索引
            ModifyKind::Data(DataChange::Other) => Vec::new(),
            ModifyKind::Metadata(_) => Vec::new(),
            ModifyKind::Name(mode) => match mode {
                // 完整重命名：旧路径删、新路径加。需要两个路径。
                RenameMode::Both => match (paths.first(), paths.get(1)) {
                    (Some(old), Some(new)) => vec![(old.clone(), PendingOp::Delete), (new.clone(), PendingOp::Upsert)],
                    // notify 退化成只给一个路径 → 保守全扫
                    _ => single(paths, PendingOp::ScanDir),
                },
                RenameMode::From => single(paths, PendingOp::Delete),
                RenameMode::To => single(paths, PendingOp::Upsert),
                // 方向未知 → 保守全扫
                RenameMode::Any => single(paths, PendingOp::ScanDir),
                RenameMode::Other => single(paths, PendingOp::ScanDir),
            },
            // ModifyKind::Any / Other：细类未知 → 保守全扫
            _ => single(paths, PendingOp::ScanDir),
        },
        EventKind::Remove(r) => match r {
            RemoveKind::File => single(paths, PendingOp::Delete),
            // 目录删除：由 worker 展开为「标记该子树缺失」，这里先记 ScanDir
            RemoveKind::Folder => single(paths, PendingOp::ScanDir),
            // RemoveKind::Any / Other：保守全扫
            _ => single(paths, PendingOp::ScanDir),
        },
        // 事件类型完全未知（含 notify 的 Other / 缓冲区溢出兜底）→ 保守全扫
        EventKind::Any | EventKind::Other => single(paths, PendingOp::ScanDir),
    }
}

/// 单路径事件取 `paths[0]` 生成一条 `(path, op)`；空 `paths` 返回空列表。
fn single(paths: &[PathBuf], op: PendingOp) -> Vec<(PathBuf, PendingOp)> {
    match paths.first() {
        Some(p) => vec![(p.clone(), op)],
        None => Vec::new(),
    }
}

/// 防抖合并器（DESIGN §3.2）——**不依赖线程 / notify / 时钟**，故可单测。
///
/// 语义（对应 §3.2 worker 主循环里的 `batch` + `deadline` 两个局部状态抽成结构体）：
/// - `push(path, op)`：把一次归一化事件并入待处理批次。
///   - `op == ScanDir`：**清空整批**（目录级变化让逐条 upsert 全失效），只留这一条
///     `ScanDir`——DESIGN §3.2 里 `batch.clear(); batch.insert(root_of(path), ScanDir)`。
///   - 其余：`同路径后到者覆盖前到者`（`HashMap::insert` 天然覆盖）。
///   - 首次 `push` 起算 deadline（`now + debounce`）；之后的 `push` **不**延长 deadline
///     （§3.2：deadline 只在 `deadline.is_none()` 时设定一次，避免「拷 3000 张一直有事件
///     导致 deadline 被无限推后、迟迟不 flush」）。
/// - `tick(now)`：`now >= deadline` 时取出整批（清空内部状态）返回 `Some(batch)`，否则 `None`。
///   批为空（无待处理）时返回 `None`。
///
/// 时间用注入的 `u64` 毫秒而非 `Instant`，这样 T1.4 能精确注入序列
/// （0ms A / 100ms A' / 799ms B / 800ms tick）断言合并与覆盖。
#[derive(Debug, Default)]
pub struct Debouncer {
    /// 待处理批次：`path → 最新 op`（同路径后到覆盖前到）。
    batch: HashMap<PathBuf, PendingOp>,
    /// 防抖窗口长度（ms），默认 800（DESIGN §3.2 `DEBOUNCE`）。
    debounce_ms: u64,
    /// 起算时刻（首次 push 的 now），None 表示尚无事件。
    deadline: Option<u64>,
}

impl Debouncer {
    /// 用指定防抖窗口（ms）构造。`0` 表示「push 即到期」（单测用）。
    pub fn with_debounce(debounce_ms: u64) -> Self {
        Self {
            batch: HashMap::new(),
            debounce_ms,
            deadline: None,
        }
    }

    /// 合并一条归一化事件。`ScanDir` 清空整批（DESIGN §3.2 关键规则）。
    /// 返回当前批次是否已非空（供 caller 判断是否需要调度 flush）。
    pub fn push(&mut self, now: u64, path: PathBuf, op: PendingOp) {
        if op == PendingOp::ScanDir {
            // 目录级变化：逐条 upsert 全失效，清空后只留这条全扫。
            self.batch.clear();
            self.batch.insert(path, op);
        } else {
            self.batch.insert(path, op);
        }
        // deadline 只在「首次有事件」时设定，之后 push 不延长（§3.2）。
        if self.deadline.is_none() {
            self.deadline = Some(now + self.debounce_ms);
        }
    }

    /// 到点（`now >= deadline`）且批次非空 → 取出整批并清空，返回 `Some(batch)`；
    /// 未到点或批次为空 → `None`。取出后 `deadline` 复位，等待下一波。
    pub fn tick(&mut self, now: u64) -> Option<HashMap<PathBuf, PendingOp>> {
        let due = self.deadline.map_or(false, |d| now >= d);
        if due && !self.batch.is_empty() {
            self.deadline = None;
            Some(std::mem::take(&mut self.batch))
        } else {
            None
        }
    }

    /// 当前批次条目数（诊断用；`ScanDir` 独占时 = 1）。
    pub fn len(&self) -> usize {
        self.batch.len()
    }
    pub fn is_empty(&self) -> bool {
        self.batch.is_empty()
    }
}

// ───────────────────────── V5：flush + WatchHandle ─────────────────────────

/// 一批 flush 的统计结果（对应 `watch-progress` 事件 payload，CONTRACT §4.1）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlushStats {
    /// 本批新增/更新的文件数
    pub upserted: usize,
    /// 本批标记缺失的文件数
    pub deleted: usize,
    /// 本批触发的全扫次数（通常 0）
    pub scans: usize,
}

/// 把任意路径映射回「它所属的已注册扫描根」的**下标**（DESIGN §3.2 `root_of`）。
///
/// 用「目录前缀逐字符相等 + 下一字符必须是分隔符」判定归属（与 `mark_missing_files`
/// 同一套精确前缀逻辑，不用 `LIKE` 以免 `_`/`%` 通配误伤）。多个根重叠时取**最长**匹配
/// （最具体的那个根）。
fn root_index_of(path: &Path, roots: &[PathBuf]) -> Option<usize> {
    let p = path.to_string_lossy();
    roots
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            let rp = r.to_string_lossy();
            let rp = rp.trim_end_matches(['/', '\\']);
            if rp.is_empty() {
                return false;
            }
            match p.strip_prefix(rp) {
                Some(rest) => rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\'),
                None => false,
            }
        })
        .max_by_key(|(_, r)| r.as_os_str().len())
        .map(|(i, _)| i)
}

/// 判断根是否需要轮询监听（DESIGN §3.4）：UNC 路径（`\\` 前缀）无法可靠用事件式监听，
/// 改走 `PollWatcher`。映射盘（`Z:\`）在不引入 `windows` crate 的前提下无法可靠识别，
/// 按 DESIGN §3.4 的已知限制接受「可能不工作」，靠离线探测 + 启动对账兜底。
fn needs_polling(root: &Path) -> bool {
    root.to_string_lossy().starts_with(r"\\")
}

/// 事件风暴保护判定结果（DESIGN §3.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StormAction {
    /// 正常事件，照常合并进防抖批次。
    Pass,
    /// 判定为风暴：调用方应升级为 `ScanDir` 并暂停该根 30s。
    Triggered,
}

/// 单根事件风暴计数器（DESIGN §3.3：>500 事件/秒、持续 5 秒 → 判定风暴）。
///
/// 纯逻辑，时间由调用方注入（毫秒），可单测。窗口为 1 秒：
/// 窗口滚动时结算上一秒——超过阈值则 `streak+1`，否则 `streak` 归零；
/// `streak >= streak_needed` 时返回 `Triggered` 并复位 `streak`。
pub struct StormGuard {
    window_start: u64,
    window_count: u32,
    streak: u32,
    threshold_per_sec: u32,
    streak_needed: u32,
}

impl StormGuard {
    /// 自定义阈值（单测用小阈值；生产用 `default_guard`）。
    pub fn new(threshold_per_sec: u32, streak_needed: u32) -> Self {
        Self {
            window_start: 0,
            window_count: 0,
            streak: 0,
            threshold_per_sec,
            streak_needed: streak_needed.max(1),
        }
    }

    /// 生产默认：>500/秒、持续 5 秒。
    pub fn default_guard() -> Self {
        Self::new(500, 5)
    }

    /// 记录一次事件（`now_ms` 单调时间）。返回本次是否触发风暴。
    pub fn observe(&mut self, now_ms: u64) -> StormAction {
        if now_ms.saturating_sub(self.window_start) >= 1000 {
            // 窗口滚动：结算上一秒是否超阈值
            if self.window_count > self.threshold_per_sec {
                self.streak = self.streak.saturating_add(1);
            } else {
                self.streak = 0;
            }
            self.window_start = now_ms;
            self.window_count = 0;
        }
        self.window_count = self.window_count.saturating_add(1);
        if self.streak >= self.streak_needed {
            self.streak = 0;
            return StormAction::Triggered;
        }
        StormAction::Pass
    }
}

/// 把一批变化落到 DB（DESIGN §3.3）。**用独立连接**（调用方传入），不占用主连接。
///
/// 分组处理：`ScanDir` → 对该根 `scan_root_with_excludes`（未变文件走快路径）；
/// `Upsert` → 逐条 `scanner::index_one`；`Delete` → 逐条 `scanner::mark_one_missing`。
/// 单文件失败只 `eprintln` 不中断整批（P0-2 会在失败清单里展示）。
///
/// 入队（`jobs::enqueue_missing`，含人脸门控）属 V8/T4.3，本函数暂不做。
pub(crate) fn flush(
    conn: &rusqlite::Connection,
    thumb_dir: &Path,
    engine: &dyn crate::thumbnail::Thumbnailer,
    excludes: &[String],
    batch: HashMap<PathBuf, PendingOp>,
    face_enabled: bool,
) -> FlushStats {
    let t0 = std::time::Instant::now();
    let mut stats = FlushStats::default();
    let mut scan_dirs: Vec<PathBuf> = Vec::new();
    let mut upserts: Vec<PathBuf> = Vec::new();
    let mut deletes: Vec<PathBuf> = Vec::new();
    for (path, op) in batch {
        match op {
            PendingOp::ScanDir => scan_dirs.push(path),
            PendingOp::Upsert => upserts.push(path),
            PendingOp::Delete => deletes.push(path),
        }
    }

    for root in scan_dirs {
        let (added, _skipped, _errors) = crate::scanner::scan_root_with_excludes(
            conn, &root, thumb_dir, engine, excludes, None,
        );
        stats.upserted += added;
        stats.scans += 1;
    }
    for path in upserts {
        match crate::scanner::index_one(conn, &path, thumb_dir, engine) {
            Ok(true) => stats.upserted += 1,
            Ok(false) => {}
            Err(e) => crate::log_error!("[watch] 索引 {} 失败: {}", path.display(), e),
        }
    }
    for path in deletes {
        crate::scanner::mark_one_missing(conn, &path);
        stats.deleted += 1;
    }

    // 新增照片才入队（DESIGN §3.3）；Face 受 face_enabled 门控（T4.3）。
    enqueue_after_flush(conn, stats.upserted, face_enabled);
    if stats.upserted > 0 || stats.deleted > 0 || stats.scans > 0 {
        crate::log_info!(
            "[watch] flush upserted={} deleted={} scans={}",
            stats.upserted,
            stats.deleted,
            stats.scans
        );
        crate::log_duration!("watch_flush", t0,
            "upserted={} deleted={} scans={}", stats.upserted, stats.deleted, stats.scans);
    }
    stats
}

/// flush 后按需入队（DESIGN §3.3 / T4.3）：仅当新增照片 >0 才入队 Embed/Ocr；
/// **Face 仅当 `face_enabled`** 才入队，否则静默跳过——否则隐私开关会被监听绕过，
/// 200 个 face 任务还会因「未启用」跑满 3 次重试淹没失败清单。
/// 入队失败只打日志，不影响本批已落库的结果。
fn enqueue_after_flush(conn: &rusqlite::Connection, upserted: usize, face_enabled: bool) {
    if upserted == 0 {
        return;
    }
    if let Err(e) = crate::jobs::enqueue_missing(conn, crate::jobs::JobKind::Embed) {
        crate::log_error!("[watch] 入队 Embed 失败: {}", e);
    }
    if let Err(e) = crate::jobs::enqueue_missing(conn, crate::jobs::JobKind::Ocr) {
        crate::log_error!("[watch] 入队 Ocr 失败: {}", e);
    }
    if face_enabled {
        if let Err(e) = crate::jobs::enqueue_missing(conn, crate::jobs::JobKind::Face) {
            crate::log_error!("[watch] 入队 Face 失败: {}", e);
        }
    }
}

/// 启动监听所需的一切配置（由 V7 命令层从 `AppState` + settings 收集后传入）。
pub struct WatchConfig {
    /// 数据目录（worker 用它打开独立连接）。
    pub data_dir: PathBuf,
    /// 缩略图目录（扫描时排除 + 事件过滤，防自触发死循环，DESIGN §6）。
    pub thumb_dir: PathBuf,
    /// 要监听的扫描根。
    pub roots: Vec<PathBuf>,
    /// 用户配置的排除目录（会再追加 `thumb_dir`）。
    pub excludes: Vec<String>,
    /// 防抖窗口（ms），默认 800（`settings.watch.debounce_ms`）。
    pub debounce_ms: u64,
    /// 轮询监听的间隔（秒），默认 60（`settings.watch.poll_interval_s`），仅 UNC 根使用。
    pub poll_interval_s: u64,
    /// 人脸识别是否启用（`settings.face_enabled`）。**门控**：false 时监听入队静默跳过 Face，
    /// 避免隐私开关被监听绕过（DESIGN §3.3 / T4.3）。
    pub face_enabled: bool,
}

/// 事件发射回调（V7 传 `Arc::new(move |name, payload| { let _ = app.emit(name, payload); })`）。
/// 用 trait object 让 `watcher.rs` 不依赖 tauri，便于单测。
pub type EmitFn = Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>;

/// 监听状态（CONTRACT §2.1 `WatchStatus`），`watch_status` 返回。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchStatus {
    pub active: bool,
    pub root_count: usize,
    /// 降级为轮询或建 watch 失败的根路径（`路径: 原因`）。
    pub degraded: Vec<String>,
    pub last_event_at: Option<String>,
    pub last_error: Option<String>,
    /// 用户设置项 settings.watch.enabled
    pub autostart: bool,
}

/// 监听操作结果（CONTRACT §2.1 `WatchActionResult`）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchActionResult {
    pub ok: bool,
    /// 本次实际建立监听的根数量
    pub roots: usize,
    /// 本次失败/降级的根，附原因
    pub failed: Vec<WatchFailure>,
}

/// 单个根的失败信息（CONTRACT §2.1 `WatchFailure`）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchFailure {
    pub path: String,
    pub reason: String,
}

/// 监听句柄。**drop 即停监听**。
///
/// V5 曾把 watcher 本体直接存在 handle 里；V6 起 watcher 改由 worker 线程持有
/// （降级/离线恢复需要动态重建 watch，见 T3.1/T3.2）。「drop 即停」语义不变：
/// `Drop` 置 `cancel` → `join` worker → worker 退出时 drop 全部 watcher，关闭 OS 句柄。
pub struct WatchHandle {
    cancel: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    roots: Vec<PathBuf>,
    /// 降级根：`(路径, 原因)` 结构化保存，供 `degraded()` 与 `degraded_failures()` 两种视图。
    degraded: Arc<Mutex<Vec<(String, String)>>>,
    last_event_at: Arc<Mutex<Option<String>>>,
    last_error: Arc<Mutex<Option<String>>>,
}

impl WatchHandle {
    /// 实际建立监听的根数量。
    pub fn root_count(&self) -> usize {
        self.roots.len()
    }
    /// 实际建立监听的根列表。
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }
    /// 建 watch 失败的根（`路径: 原因`），供 `watch_status().degraded`。
    pub fn degraded(&self) -> Vec<String> {
        self.degraded
            .lock()
            .map(|g| g.iter().map(|(p, r)| format!("{}: {}", p, r)).collect())
            .unwrap_or_default()
    }
    /// 降级根的 `(路径, 原因)` 结构化视图，供 `WatchActionResult.failed`。
    pub fn degraded_failures(&self) -> Vec<(String, String)> {
        self.degraded.lock().map(|g| g.clone()).unwrap_or_default()
    }
    /// 最近一次 flush 成功的时间（RFC3339）。
    pub fn last_event_at(&self) -> Option<String> {
        self.last_event_at.lock().ok().and_then(|g| g.clone())
    }
    /// 最近一次错误（连接失败 / flush panic）。
    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().ok().and_then(|g| g.clone())
    }
    /// 请求 worker 退出（`watch_stop` 用；不阻塞）。
    pub fn request_stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        // 置 cancel：worker 的 recv_timeout 最多等 poll_interval（≤200ms）就会看到并退出。
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        // worker 退出时 drop 全部 per-root watcher，关闭 OS 句柄（drop 即停）。
    }
}

/// 单个根的运行时状态（worker 线程私有）。
struct RootState {
    path: PathBuf,
    /// 已建立的 watcher；None = 未建立/已降级（建 watch 失败或目录离线）。
    /// 用 trait object 统一 `RecommendedWatcher` 与 `PollWatcher`。
    watcher: Option<Box<dyn Watcher>>,
    /// 降级原因（None = 正常监听）。
    degraded_reason: Option<String>,
    /// 该根的事件风暴计数器（T3.3）。
    storm: StormGuard,
    /// 风暴暂停到期时刻（monotonic ms）；Some 且 now < 该值 → 丢弃该根事件。
    paused_until: Option<u64>,
}

/// 为单个根建立 watcher（UNC → `PollWatcher`，本地 → `RecommendedWatcher`）。
/// 成功返回 true；失败把原因写入 `degraded_reason` 返回 false。
fn try_watch(
    st: &mut RootState,
    tx: &mpsc::Sender<notify::Result<Event>>,
    poll_interval_s: u64,
) -> bool {
    let root = st.path.clone();
    let built: notify::Result<Box<dyn Watcher>> = if needs_polling(&root) {
        // UNC 根：PollWatcher 定时轮询（T3.1，间隔取 settings.watch.poll_interval_s）。
        let cfg = notify::Config::default()
            .with_poll_interval(Duration::from_secs(poll_interval_s.max(1)));
        notify::PollWatcher::new(tx.clone(), cfg).and_then(|mut w| {
            w.watch(&root, RecursiveMode::Recursive)?;
            Ok(Box::new(w) as Box<dyn Watcher>)
        })
    } else {
        notify::RecommendedWatcher::new(tx.clone(), notify::Config::default()).and_then(|mut w| {
            w.watch(&root, RecursiveMode::Recursive)?;
            Ok(Box::new(w) as Box<dyn Watcher>)
        })
    };
    match built {
        Ok(w) => {
            st.watcher = Some(w);
            st.degraded_reason = None;
            true
        }
        Err(e) => {
            st.watcher = None;
            st.degraded_reason = Some(e.to_string());
            false
        }
    }
}

/// 汇总当前所有根的降级状态写进共享状态（`(路径, 原因)`）。
fn publish_degraded(arc: &Arc<Mutex<Vec<(String, String)>>>, roots: &[RootState]) {
    let list: Vec<(String, String)> = roots
        .iter()
        .filter_map(|s| {
            s.degraded_reason
                .as_ref()
                .map(|r| (s.path.display().to_string(), r.clone()))
        })
        .collect();
    if let Ok(mut g) = arc.lock() {
        *g = list;
    }
}

/// 建立监听并启动 worker 线程（T2.1）。
///
/// 每个根**独立 watcher**：UNC 根走 `PollWatcher`（T3.1），本地根走 `RecommendedWatcher`；
/// 单根失败不影响其它根（记入 `degraded`，CONTRACT §3）。worker 用 `Debouncer` 合并后
/// `flush`，每次 flush 发一次 `watch-progress`（T2.6）；每 30s 做一次离线探测与恢复（T3.2）；
/// 单根事件风暴时升级 `ScanDir` 并暂停该根 30s（T3.3）。
pub fn start_watch(cfg: WatchConfig, emit: EmitFn) -> Result<WatchHandle, String> {
    let (tx, rx) = mpsc::channel::<notify::Result<Event>>();

    // 排除列表 = 用户排除 + thumb_dir（防缩略图自触发死循环，DESIGN §6）。
    let mut excludes = cfg.excludes.clone();
    let thumb = cfg.thumb_dir.to_string_lossy().to_string();
    if !excludes.iter().any(|e| e == &thumb) {
        excludes.push(thumb);
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let degraded_arc = Arc::new(Mutex::new(Vec::new()));
    let last_event_at = Arc::new(Mutex::new(None));
    let last_error = Arc::new(Mutex::new(None));

    let cancel_w = cancel.clone();
    let degraded_w = degraded_arc.clone();
    let last_event_w = last_event_at.clone();
    let last_error_w = last_error.clone();
    let data_dir = cfg.data_dir.clone();
    let thumb_dir = cfg.thumb_dir.clone();
    let excludes_w = excludes.clone();
    let debounce_ms = cfg.debounce_ms;
    let poll_interval_s = cfg.poll_interval_s.max(1);
    let face_enabled = cfg.face_enabled;
    let root_paths: Vec<PathBuf> = cfg.roots.clone();
    let root_paths_w = root_paths.clone();

    let join = std::thread::Builder::new()
        .name("lumina-watch".into())
        .spawn(move || {
            let t0 = Instant::now();
            let now_ms = move || t0.elapsed().as_millis() as u64;

            // 每根运行时状态在 worker 内构造（含非 Send 的 watcher）。
            let mut roots: Vec<RootState> = root_paths_w
                .iter()
                .map(|root| {
                    let excluded = crate::scanner::is_excluded(root, &excludes_w);
                    RootState {
                        path: root.clone(),
                        watcher: None,
                        degraded_reason: if excluded {
                            Some("命中排除目录，跳过监听".to_string())
                        } else {
                            None
                        },
                        storm: StormGuard::default_guard(),
                        paused_until: None,
                    }
                })
                .collect();

            let conn = match crate::db::open_database(&data_dir) {
                Ok(c) => {
                    let _ = c.pragma_update(None, "busy_timeout", 15000);
                    c
                }
                Err(e) => {
                    if let Ok(mut g) = last_error_w.lock() {
                        *g = Some(format!("监听连接打开失败: {}", e));
                    }
                    return;
                }
            };
            let engine = crate::thumbnail::RustThumbnailer;
            let mut debouncer = Debouncer::with_debounce(debounce_ms);

            // 初始建 watch（命中排除的根已有 degraded_reason，跳过）。
            for st in roots.iter_mut() {
                if st.degraded_reason.is_none() {
                    try_watch(st, &tx, poll_interval_s);
                }
            }
            publish_degraded(&degraded_w, &roots);

            let poll_tick = Duration::from_millis(200.min(debounce_ms.max(1)));
            let mut last_maintenance = Instant::now();

            loop {
                if cancel_w.load(Ordering::Relaxed) {
                    break;
                }
                match rx.recv_timeout(poll_tick) {
                    Ok(Ok(ev)) => {
                        // P1-8 T2.3：sidecar/备份在 normalize 之前过滤（DESIGN §3.5）。
                        let paths = drop_sidecar_paths(ev.paths);
                        if paths.is_empty() {
                            continue;
                        }
                        for (path, op) in normalize(&ev.kind, &paths) {
                            // 缩略图 / 用户排除目录的事件直接丢弃（防自触发）。
                            if crate::scanner::is_excluded(&path, &excludes_w) {
                                continue;
                            }
                            // 归属根（不属于任何根的忽略，如其它盘的噪音）。
                            let idx = match root_index_of(&path, &root_paths_w) {
                                Some(i) => i,
                                None => continue,
                            };
                            // 风暴暂停中：丢弃该根事件，直到暂停到期。
                            if let Some(until) = roots[idx].paused_until {
                                if now_ms() < until {
                                    continue;
                                }
                                roots[idx].paused_until = None;
                            }
                            // 风暴检测（T3.3）：持续超阈值 → 升级 ScanDir + 暂停 30s。
                            if roots[idx].storm.observe(now_ms()) == StormAction::Triggered {
                                debouncer.push(
                                    now_ms(),
                                    root_paths_w[idx].clone(),
                                    PendingOp::ScanDir,
                                );
                                roots[idx].paused_until = Some(now_ms() + 30_000);
                                continue;
                            }
                            if op == PendingOp::ScanDir {
                                // 目录级变化映射回所属根再全扫（避免把子目录注册成新根）。
                                debouncer.push(now_ms(), root_paths_w[idx].clone(), op);
                            } else {
                                debouncer.push(now_ms(), path, op);
                            }
                        }
                    }
                    Ok(Err(_)) => { /* notify 底层错误：忽略，不 panic（DESIGN §6） */ }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }

                // 每 30s：离线检测 + 恢复（T3.2，DESIGN §3.5）。
                if last_maintenance.elapsed() >= Duration::from_secs(30) {
                    last_maintenance = Instant::now();
                    let mut changed = false;
                    for st in roots.iter_mut() {
                        if !st.path.exists() {
                            // 目录离线：drop watcher、标降级，不删任何记录。
                            if st.watcher.is_some() {
                                st.watcher = None;
                                st.degraded_reason = Some("目录离线".to_string());
                                changed = true;
                            }
                        } else if st.watcher.is_none() {
                            // 目录恢复（或之前建 watch 失败）：重建 watch + 触发一次全扫。
                            if try_watch(st, &tx, poll_interval_s) {
                                debouncer.push(now_ms(), st.path.clone(), PendingOp::ScanDir);
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        publish_degraded(&degraded_w, &roots);
                    }
                }

                if let Some(batch) = debouncer.tick(now_ms()) {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        flush(&conn, &thumb_dir, &engine, &excludes_w, batch, face_enabled)
                    }));
                    match result {
                        Ok(stats) => {
                            if let Ok(mut g) = last_event_w.lock() {
                                *g = Some(chrono::Utc::now().to_rfc3339());
                            }
                            emit(
                                "watch-progress",
                                serde_json::json!({
                                    "upserted": stats.upserted,
                                    "deleted": stats.deleted,
                                    "scans": stats.scans,
                                }),
                            );
                        }
                        Err(_) => {
                            // flush panic（T2.5）：记录 + 对全部根各触发一次全扫（宁可多扫）。
                            if let Ok(mut g) = last_error_w.lock() {
                                *g = Some("监听处理线程 panic，已恢复".to_string());
                            }
                            for root in &root_paths_w {
                                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    crate::scanner::scan_root_with_excludes(
                                        &conn, root, &thumb_dir, &engine, &excludes_w, None,
                                    );
                                }));
                            }
                        }
                    }
                }
            }
            // worker 退出：roots（含各 per-root watcher）在此 drop，关闭 OS 句柄。
        })
        .map_err(|e| format!("启动监听线程失败: {}", e))?;

    Ok(WatchHandle {
        cancel,
        join: Some(join),
        roots: root_paths,
        degraded: degraded_arc,
        last_event_at,
        last_error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::AccessKind;
    use std::path::PathBuf;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }
    fn one(s: &str) -> Vec<PathBuf> {
        vec![p(s)]
    }

    // ── 逐行钉死 DESIGN §3.1 表格（TASKS T1.2：每行一个用例）─────────────

    /// 表格行：Create(File) → Upsert
    #[test]
    fn create_file_is_upsert() {
        let ops = normalize(&EventKind::Create(CreateKind::File), &one("C:\\pics\\a.jpg"));
        assert_eq!(ops, vec![(p("C:\\pics\\a.jpg"), PendingOp::Upsert)]);
    }

    /// 表格行：Create(Folder) → ScanDir
    #[test]
    fn create_folder_is_scan_dir() {
        let ops = normalize(&EventKind::Create(CreateKind::Folder), &one("C:\\pics\\sub"));
        assert_eq!(ops, vec![(p("C:\\pics\\sub"), PendingOp::ScanDir)]);
    }

    /// 不确定（Create(Any)）→ 保守全扫
    #[test]
    fn create_unknown_is_scan_dir() {
        let ops = normalize(&EventKind::Create(CreateKind::Any), &one("C:\\pics\\x"));
        assert_eq!(ops, vec![(p("C:\\pics\\x"), PendingOp::ScanDir)]);
    }

    /// 表格行：Modify(Data(_)) → Upsert
    #[test]
    fn modify_data_is_upsert() {
        for dc in [DataChange::Any, DataChange::Size, DataChange::Content] {
            let ops = normalize(&EventKind::Modify(ModifyKind::Data(dc)), &one("C:\\pics\\a.jpg"));
            assert_eq!(
                ops,
                vec![(p("C:\\pics\\a.jpg"), PendingOp::Upsert)],
                "Data({:?}) 应 Upsert",
                dc
            );
        }
    }

    /// 只改元数据（mtime 等）不改内容 → 丢弃，不重索引
    #[test]
    fn modify_metadata_is_dropped() {
        let ops = normalize(
            &EventKind::Modify(ModifyKind::Metadata(notify::event::MetadataKind::WriteTime)),
            &one("C:\\pics\\a.jpg"),
        );
        assert!(ops.is_empty(), "Metadata 变化不应触发重索引");
    }

    /// 表格行：Modify(Name(Both)) → 拆成 (old, Delete) + (new, Upsert)
    #[test]
    fn rename_both_splitted() {
        let paths = vec![p("C:\\pics\\old.jpg"), p("C:\\pics\\new.jpg")];
        let ops = normalize(&EventKind::Modify(ModifyKind::Name(RenameMode::Both)), &paths);
        assert_eq!(
            ops,
            vec![
                (p("C:\\pics\\old.jpg"), PendingOp::Delete),
                (p("C:\\pics\\new.jpg"), PendingOp::Upsert),
            ]
        );
    }

    /// Rename(Both) 但 notify 只给一个路径（退化）→ 保守全扫，不 panic
    #[test]
    fn rename_both_missing_new_degrades_to_scan() {
        let ops = normalize(
            &EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
            &one("C:\\pics\\only.jpg"),
        );
        assert_eq!(ops, vec![(p("C:\\pics\\only.jpg"), PendingOp::ScanDir)]);
    }

    /// 表格行：Modify(Name(From)) → Delete；To → Upsert
    #[test]
    fn rename_from_to() {
        let from = normalize(
            &EventKind::Modify(ModifyKind::Name(RenameMode::From)),
            &one("C:\\pics\\old.jpg"),
        );
        assert_eq!(from, vec![(p("C:\\pics\\old.jpg"), PendingOp::Delete)]);

        let to = normalize(
            &EventKind::Modify(ModifyKind::Name(RenameMode::To)),
            &one("C:\\pics\\new.jpg"),
        );
        assert_eq!(to, vec![(p("C:\\pics\\new.jpg"), PendingOp::Upsert)]);
    }

    /// 表格行：Modify(Name(Any)) 方向未知 → 保守全扫
    #[test]
    fn rename_unknown_is_scan_dir() {
        let ops = normalize(
            &EventKind::Modify(ModifyKind::Name(RenameMode::Any)),
            &one("C:\\pics\\x.jpg"),
        );
        assert_eq!(ops, vec![(p("C:\\pics\\x.jpg"), PendingOp::ScanDir)]);
    }

    /// 表格行：Remove(File) → Delete；Remove(Folder) → ScanDir
    #[test]
    fn remove_file_and_folder() {
        let f = normalize(&EventKind::Remove(RemoveKind::File), &one("C:\\pics\\a.jpg"));
        assert_eq!(f, vec![(p("C:\\pics\\a.jpg"), PendingOp::Delete)]);

        let dir = normalize(&EventKind::Remove(RemoveKind::Folder), &one("C:\\pics\\sub"));
        assert_eq!(dir, vec![(p("C:\\pics\\sub"), PendingOp::ScanDir)]);
    }

    /// 表格行：Remove(Any/Other) → 保守全扫
    #[test]
    fn remove_unknown_is_scan_dir() {
        let ops = normalize(&EventKind::Remove(RemoveKind::Other), &one("C:\\pics\\x"));
        assert_eq!(ops, vec![(p("C:\\pics\\x"), PendingOp::ScanDir)]);
    }

    /// 表格行：Access(_) → 丢弃（读文件也触发，无用）
    #[test]
    fn access_is_dropped() {
        for ak in [AccessKind::Any, AccessKind::Read, AccessKind::Other] {
            let ops = normalize(&EventKind::Access(ak), &one("C:\\pics\\a.jpg"));
            assert!(ops.is_empty(), "Access({:?}) 应被丢弃", ak);
        }
    }

    /// 表格行：EventKind::Any / Other → 保守全扫
    #[test]
    fn any_and_other_is_scan_dir() {
        for k in [EventKind::Any, EventKind::Other] {
            let ops = normalize(&k, &one("C:\\pics\\x"));
            assert_eq!(ops, vec![(p("C:\\pics\\x"), PendingOp::ScanDir)], "事件 {k:?}");
        }
    }

    /// Modify(Any/Other) → 保守全扫
    #[test]
    fn modify_unknown_is_scan_dir() {
        let ops = normalize(&EventKind::Modify(ModifyKind::Any), &one("C:\\pics\\x"));
        assert_eq!(ops, vec![(p("C:\\pics\\x"), PendingOp::ScanDir)]);
    }

    /// 空路径（notify 理论上不会给，但防御）→ 空列表，不 panic
    #[test]
    fn empty_paths_returns_empty() {
        let ops = normalize(&EventKind::Create(CreateKind::File), &[]);
        assert!(ops.is_empty());
    }

    /// 多路径事件只取第一个（notify 的 paths[0] 语义；Rename Both 除外）
    #[test]
    fn only_first_path_used_for_single_ops() {
        let paths = vec![p("C:\\pics\\a.jpg"), p("C:\\pics\\b.jpg")];
        let ops = normalize(&EventKind::Create(CreateKind::File), &paths);
        assert_eq!(ops, vec![(p("C:\\pics\\a.jpg"), PendingOp::Upsert)]);
    }

    // ── T1.4 防抖合并器（Debouncer）时序注入 ─────────────────────────

    /// T1.4 主序列：0ms 事件 A（Delete a.jpg）、100ms 事件 A'（Upsert a.jpg，覆盖 A）、
    /// 799ms 事件 B（Upsert b.jpg）、800ms tick。
    /// 断言：① 三个事件收敛成**一次** batch（2 条 path）；② A' 覆盖 A（a.jpg 终态是
    /// Upsert 而非 Delete）；③ 799ms 时未到 800ms deadline，tick 返回 None。
    #[test]
    fn debounce_sequence_merges_and_covers() {
        let mut d = Debouncer::with_debounce(800);
        // 0ms：A = Delete a.jpg → deadline = 0 + 800 = 800
        d.push(0, p("C:\\pics\\a.jpg"), PendingOp::Delete);
        // 100ms：A' = Upsert a.jpg（同路径覆盖 Delete）；deadline 不延长，仍 800
        d.push(100, p("C:\\pics\\a.jpg"), PendingOp::Upsert);
        // 799ms：B = Upsert b.jpg（新路径并入）
        d.push(799, p("C:\\pics\\b.jpg"), PendingOp::Upsert);

        assert_eq!(d.len(), 2, "三事件收敛成 2 条 path");
        // 799 < 800：未到 deadline，不应 flush
        assert!(d.tick(799).is_none(), "799ms 未到 800ms deadline，tick 应为 None");
        assert_eq!(d.len(), 2, "未到点不消耗批次");

        // 800ms：到点，取出整批
        let batch = d.tick(800).expect("800ms 到点应取出批次");
        assert_eq!(batch.len(), 2);
        assert_eq!(batch.get(&p("C:\\pics\\a.jpg")), Some(&PendingOp::Upsert), "A' 应覆盖 A");
        assert_eq!(batch.get(&p("C:\\pics\\b.jpg")), Some(&PendingOp::Upsert));
        // 取出后内部清空
        assert!(d.is_empty());
        // 取出后 deadline 复位：紧接的 tick 即使过了原 800 也应 None（无新事件）
        assert!(d.tick(900).is_none());
    }

    /// `ScanDir` 出现即清空整批（DESIGN §3.2 关键规则）：先攒两条 upsert，再来一条
    /// ScanDir → 批次只剩这一条 ScanDir。
    #[test]
    fn debounce_scan_dir_clears_batch() {
        let mut d = Debouncer::with_debounce(800);
        d.push(0, p("C:\\pics\\a.jpg"), PendingOp::Upsert);
        d.push(10, p("C:\\pics\\b.jpg"), PendingOp::Upsert);
        assert_eq!(d.len(), 2);
        // 目录级变化：清空整批，只留 ScanDir
        d.push(20, p("C:\\pics\\sub"), PendingOp::ScanDir);
        assert_eq!(d.len(), 1, "ScanDir 清空后仅剩 1 条");
        let batch = d.tick(820).unwrap();
        assert_eq!(batch.len(), 1);
        assert_eq!(batch.get(&p("C:\\pics\\sub")), Some(&PendingOp::ScanDir));
    }

    /// deadline **不**被后续 push 延长：800ms 窗口，0ms 起算；即便 700ms 又有新事件，
    /// deadline 仍是 800（否则拷 3000 张会一直有事件、deadline 被无限推后）。
    #[test]
    fn debounce_deadline_not_extended_by_later_push() {
        let mut d = Debouncer::with_debounce(800);
        d.push(0, p("C:\\pics\\a.jpg"), PendingOp::Upsert); // deadline = 800
        d.push(700, p("C:\\pics\\c.jpg"), PendingOp::Upsert); // 不延长，仍 800
        assert!(d.tick(799).is_none(), "799 < 800 不应到点");
        assert!(d.tick(800).is_some(), "800 到点（未被 700ms 的事件推到 1500）");
    }

    /// 批次为空时 tick 返回 None（即使到点），不产出空批。
    #[test]
    fn debounce_empty_batch_tick_returns_none() {
        let mut d = Debouncer::with_debounce(0);
        // 无 push，batch 空
        assert!(d.tick(1000).is_none());
    }

    // ── V5：root_of / flush ───────────────────────────────────────

    /// `root_index_of`：路径归属判定——最长匹配 + 分隔符边界（`C:\pics2` 不属于 `C:\pics`）。
    #[test]
    fn root_index_of_picks_longest_matching_root() {
        let roots = vec![PathBuf::from("C:\\pics"), PathBuf::from("C:\\pics\\sub")];
        assert_eq!(root_index_of(Path::new("C:\\pics\\a.jpg"), &roots), Some(0));
        assert_eq!(root_index_of(Path::new("C:\\pics\\sub\\b.jpg"), &roots), Some(1));
        assert_eq!(root_index_of(Path::new("C:\\other\\c.jpg"), &roots), None);
        // 兄弟前缀同名目录：C:\pics2 不属于 C:\pics（下一字符不是分隔符）
        assert_eq!(root_index_of(Path::new("C:\\pics2\\d.jpg"), &roots), None);
    }

    /// `needs_polling`：UNC（`\\` 前缀）走轮询，本地盘走事件式（DESIGN §3.4）。
    #[test]
    fn needs_polling_detects_unc_only() {
        assert!(needs_polling(Path::new(r"\\server\share\photos")));
        assert!(needs_polling(Path::new(r"\\192.168.1.10\pics")));
        assert!(!needs_polling(Path::new(r"C:\pics")));
        assert!(!needs_polling(Path::new("/home/me/pics")));
    }

    /// 风暴保护：连续 2 个「每秒 >3 事件」的窗口后触发（T3.3，用小阈值复现 5 秒语义）。
    #[test]
    fn storm_guard_triggers_after_sustained_burst() {
        let mut g = StormGuard::new(3, 2);
        // 第 1 秒：4 个事件（>3）
        for _ in 0..4 {
            assert_eq!(g.observe(0), StormAction::Pass);
        }
        // 第 2 秒：窗口滚动结算上一秒（4>3 → streak=1），本秒再 4 个
        let mut last = StormAction::Pass;
        for _ in 0..4 {
            last = g.observe(1000);
        }
        assert_eq!(last, StormAction::Pass, "streak 才到 1，未触发");
        // 第 3 秒：滚动结算（4>3 → streak=2）→ 触发
        assert_eq!(g.observe(2000), StormAction::Triggered);
        // 触发后 streak 复位
        assert_eq!(g.observe(2000), StormAction::Pass);
    }

    /// 风暴保护：中间出现一个安静秒（≤阈值）会把连续计数清零，不误判。
    #[test]
    fn storm_guard_resets_on_quiet_second() {
        let mut g = StormGuard::new(3, 2);
        for _ in 0..4 {
            g.observe(0);
        }
        g.observe(1000); // 结算：streak=1
        g.observe(2000); // 结算：上一秒只 1 个（≤3）→ streak 归零
        for _ in 0..3 {
            g.observe(2000); // 本秒补到 4 个
        }
        assert_eq!(g.observe(3000), StormAction::Pass, "streak 归零后重新计到 1");
        for _ in 0..3 {
            g.observe(3000);
        }
        assert_eq!(g.observe(4000), StormAction::Triggered, "又连续 2 秒超阈值才触发");
    }

    /// 建一个跑完迁移的内存库（含 photos/files 表）。
    fn mem_conn() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::run_migrations(&conn).unwrap();
        conn
    }

    fn insert_photo_and_file(conn: &rusqlite::Connection, path: &str) {
        conn.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) \
             VALUES ('ph1','h1','t','t')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type, is_missing) \
             VALUES ('f1','ph1',?1,10,'m','image',0)",
            rusqlite::params![path],
        )
        .unwrap();
    }

    /// flush 的 `Delete` 分支：置 is_missing=1、deleted+1，且**不删记录**（可抛弃原则）。
    #[test]
    fn flush_delete_marks_one_missing() {
        let conn = mem_conn();
        insert_photo_and_file(&conn, "C:\\pics\\a.jpg");
        let mut batch = HashMap::new();
        batch.insert(PathBuf::from("C:\\pics\\a.jpg"), PendingOp::Delete);
        let thumb = PathBuf::from("C:\\data\\lumina-thumbs");
        let stats = flush(&conn, &thumb, &crate::thumbnail::RustThumbnailer, &[], batch, false);
        assert_eq!(stats.deleted, 1);
        assert_eq!(stats.upserted, 0);
        let missing: i64 = conn
            .query_row("SELECT is_missing FROM files WHERE path=?1", rusqlite::params!["C:\\pics\\a.jpg"], |r| r.get(0))
            .unwrap();
        assert_eq!(missing, 1, "Delete 应置 is_missing=1");
        let rows: i64 = conn.query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 1, "记录仍在（不删，等文件回来复用）");
    }

    /// flush 的 `Upsert` 分支对不存在的文件：index_one 返回 Err → 只 eprintln，
    /// 不计入 upserted，也不 panic（单文件失败不中断整批，DESIGN §6）。
    #[test]
    fn flush_upsert_nonexistent_file_is_noop() {
        let conn = mem_conn();
        let mut batch = HashMap::new();
        batch.insert(PathBuf::from("C:\\nope\\missing.jpg"), PendingOp::Upsert);
        let thumb = PathBuf::from("C:\\data\\lumina-thumbs");
        let stats = flush(&conn, &thumb, &crate::thumbnail::RustThumbnailer, &[], batch, false);
        assert_eq!(stats.upserted, 0, "文件不存在不应计入 upserted");
        assert_eq!(stats.deleted, 0);
    }

    /// V8/T4.3：flush 后入队——`face_enabled=false` 时**不入** Face，但 Embed/Ocr 照入；
    /// `true` 时 Face 也入；`upserted=0` 时一条都不入（DESIGN §3.3 门控）。
    #[test]
    fn flush_enqueues_jobs_and_gates_face() {
        fn count_jobs(conn: &rusqlite::Connection, kind: &str) -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM jobs WHERE kind=?1",
                rusqlite::params![kind],
                |r| r.get(0),
            )
            .unwrap()
        }

        // 造 1 张照片（无向量 / 无 OCR / 无 face 任务）
        let seed = |conn: &rusqlite::Connection, id: &str, h: &str| {
            conn.execute(
                "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES (?1,?2,'t','t')",
                rusqlite::params![id, h],
            )
            .unwrap();
        };

        // ① face_enabled=false → 不入 face，入 embed + ocr
        let conn = mem_conn();
        seed(&conn, "p1", "h1");
        enqueue_after_flush(&conn, 1, false);
        assert_eq!(count_jobs(&conn, "face"), 0, "face_enabled=false 不应入队 Face");
        assert_eq!(count_jobs(&conn, "embed"), 1, "应入队 Embed");
        assert_eq!(count_jobs(&conn, "ocr"), 1, "应入队 Ocr");

        // ② face_enabled=true → Face 也入队
        let conn2 = mem_conn();
        seed(&conn2, "p2", "h2");
        enqueue_after_flush(&conn2, 1, true);
        assert_eq!(count_jobs(&conn2, "face"), 1, "face_enabled=true 应入队 Face");

        // ③ upserted=0 → 一条都不入
        let conn3 = mem_conn();
        seed(&conn3, "p3", "h3");
        enqueue_after_flush(&conn3, 0, true);
        let total: i64 = conn3.query_row("SELECT COUNT(*) FROM jobs", [], |r| r.get(0)).unwrap();
        assert_eq!(total, 0, "无新增照片不入队");
    }

    /// P1-8 T2.3/N8：sidecar 与备份在 normalize 前被过滤；普通图片不受影响。
    #[test]
    fn sidecar_paths_filtered_before_normalize() {
        let img = p("C:\\pics\\a.jpg");
        let sc = p("C:\\pics\\a.jpg.xmp");
        let sc_upper = p("C:\\pics\\a.jpg.XMP");
        let bak = p("C:\\pics\\a.jpg.xmp.bak-20261204T000000.000000Z");
        let not_sc = p("C:\\pics\\xmp.jpg");

        // 混合批次：只保留非 sidecar 路径（worker 侧对过滤结果为空的事件直接 continue）
        let kept = drop_sidecar_paths(vec![img.clone(), sc.clone(), sc_upper, bak.clone()]);
        assert_eq!(kept, vec![img.clone()], "sidecar/备份必须被过滤，原图保留");

        // 全部被过滤 → 空批次（worker 不再调 normalize，不产生任何 PendingOp）
        assert!(drop_sidecar_paths(vec![sc, bak]).is_empty());
        assert_eq!(
            drop_sidecar_paths(vec![not_sc]),
            vec![p("C:\\pics\\xmp.jpg")],
            "文件名含 xmp 但不是 .xmp 后缀的图片不得被过滤"
        );

        // 过滤后 normalize 照常工作（防自触发的同时不破坏正常事件）
        let ops = normalize(
            &EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
            &kept,
        );
        assert!(
            ops.iter().any(|(p, op)| *p == img && matches!(op, PendingOp::ScanDir)),
            "过滤后的正常路径仍应归一为事件"
        );
    }
}
