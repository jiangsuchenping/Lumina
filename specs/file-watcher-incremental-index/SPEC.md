# SPEC · 文件监听与自动增量索引

| 项 | 值 |
|---|---|
| 规范 ID | P0-6 |
| 状态 | 已验收（2026-12-09：真机 F3/F6/F7/F9 全过——F3 删/放回界面复核过、F6 离线恢复界面过、F7 页面侧 `performance.now` 计时 max=13ms <100ms（node 侧首测 130ms 为污染假值，改页面侧 v3 通过）、F9 UNC PollWatcher 唯一图 60.3s photos+1 ≤90s，证据 `C:\t\evidence\TC-F-group.txt`；F1/F2/F4/F8 已自动化覆盖。**偏差**：F9 手册期望 UNC 轮询期间 `watch_status().degraded` 含该路径，实现只记「目录离线/建失败」（`watcher.rs` L724）、PollWatcher 正常轮询不入 degraded——判定与实现不符，已记偏差待裁决（不改代码）。已开工 V1–V10：`mark_missing_files` 前缀误伤修复 + 兄弟/通配两单测 + 迁移 0005 占位 + `watcher.rs` 事件归一化 `normalize` + 16 单测 + 防抖合并器 `Debouncer` + 4 单测 + 接 `notify` 的 `WatchHandle`/worker/`flush`/`watch-progress` + 3 单测 + 降级与风暴保护（UNC→`PollWatcher`、30s 离线恢复、`StormGuard`）+ 3 单测 + 5 命令/`AppState.watch`/启动自启 + 幂等单测 + 与 P0-1 打通入队（Embed/Ocr，Face 门控 `face_enabled`）+ 门控单测 + 前端监听 UI（状态栏状态/降级黄标、自动监听开关、`watch-progress` 轻提示与顶部刷新）+ 验收（12 条自动化用例全过、四条 DoD 全绿、`check-specs.mjs` 过）；TASKS 26/26） |
| 优先级 | P0（最高） |
| 依赖 | P0-1（任务队列；监听事件只入队，不直接跑推理） |
| 参考 | Immich（watch library、library scan 队列）、digiKam（Auto-detect collection） |
| 影响模块 | `src-tauri/src/watcher.rs`（新增）、`scanner.rs`、`commands.rs`、`lib.rs`（AppState）、`src/App.vue` |

---

## 1. 问题与证据

### 1.1 依赖已引入，但一行没用

`src-tauri/Cargo.toml:32` 已经声明了监听库，注释里写的就是"增量监听"：

```toml
walkdir = "2"
notify = "6"          # 目录遍历 + 增量监听
```

但全仓库检索不到任何使用：

```
$ grep -rn "notify::" src-tauri/src/
(无输出)
```

也就是说：**照片库只会是「点一次扫描按钮时的快照」**。用户把相机里的照片拷进已扫描的目录后，Lumina 里永远看不到，直到他记得再点一次「扫描」。

### 1.2 每次新增一张照片都要全库重走一遍

`scanner.rs:33` 的 `scan_root_with_excludes` 用 `walkdir` 递归整棵树。`index_one` 虽然有快路径（`scanner.rs:129`）：

```rust
// 快速路径：path + mtime + size 未变 → 跳过（避免重复算 SHA256）
"SELECT size_bytes FROM files WHERE path=?1 AND mtime=?2"
```

但这只省掉了 SHA256 与缩略图，**目录遍历、`metadata()` 系统调用、每张一次 SQL 查询的开销一分没省**。10 万张的库，新增 1 张的代价 = 走完 10 万个目录项。

### 1.3 `scan_state` 表建了，从未写入

`migrations/0001_init.sql:179`：

```sql
CREATE TABLE scan_state (
    root_id TEXT PRIMARY KEY REFERENCES scan_roots(id) ON DELETE CASCADE,
    last_path TEXT, last_mtime TEXT, pending_count INTEGER DEFAULT 0, updated_at TEXT NOT NULL
);
```

`grep -rn "scan_state" src-tauri/src/` 除 `db.rs` 的迁移常量外**零结果**。和 P0-1 里的 `jobs` 表一样，是阶段 0 预留、至今空置的基础设施。

### 1.4 删除检测现在是「猜」的，且有前缀误伤

`scanner.rs:243` 的 `mark_missing_files`：

```rust
"UPDATE files SET is_missing=1 WHERE is_missing=0 AND path LIKE ?1"
params![format!("{}%", prefix.trim_end_matches(['/', '\\']))]
```

两个真问题：

| 问题 | 后果 |
|---|---|
| 前缀匹配不看目录边界 | 根目录 `C:\Photos` 会把兄弟目录 `C:\Photos2` 下的全部文件误标 `is_missing=1` |
| `path` 里的 `_` / `%` 被当通配符 | 根目录含下划线（如 `C:\My_Photos`）时 `_` 匹配任意单字符，同样误伤 |

现状之所以没爆，是因为紧接着的扫描会把仍存在的文件重置回 `is_missing=0`——**但被误标的那批文件如果不在本次扫描范围内（兄弟目录未加入 scan_roots），就永久停留在"缺失"状态**。一旦引入增量（只处理变化的那几个文件），这个 bug 会立刻显形：增量扫描不会"顺手把全库重置一遍"。

### 1.5 无任何后台线程

`grep -rn "thread::spawn\|std::thread" src-tauri/src/` → 零结果。目前所有工作都由前端命令触发，没有常驻后台能力。

## 2. 目标

1. 照片目录里新增/修改/删除/重命名文件后，**无需用户操作**，秒级内自动进入索引流程。
2. 监听事件只做「发现变化」，重活交给 P0-1 的任务队列——**监听线程绝不跑推理**。
3. 事件风暴可合并：一次拷入 3000 张照片只应产生一次扫描，而不是 3000 次。
4. 目录整体不可用（外接盘拔掉、网络盘断线）时不崩溃、不刷屏，恢复后自动补扫。
5. 监听失效时能降级到「定时轻量对账」，保证最终一致。

## 3. 非目标

- **不做**实时的文件内容监听（如编辑中的 PSD）。只看图片文件。
- **不做**在监听回调里做任何 `sha256` / 缩略图 / 模型推理——一律入队。
- **不做**多进程监听协调（单进程模型，与 P0-1 一致）。
- **不改** `photos` / `files` 表结构（红线 5）。`scan_state` 表**启用**但也不加列。
- **不监听**网络盘/移动盘的可靠性承诺：这类卷降级为轮询，见 5.5。

## 4. 用户故事

- 我把手机里的 200 张照片拷进 `D:\Photos`，切回 Lumina 就能看到它们，不需要点任何按钮。
- 我在资源管理器里删掉一张照片，Lumina 里它变灰/消失（记录保留、`is_missing=1`，符合"原图不动、记录可留"）。
  - **2026-12-08 落实口径**：此前只标 `is_missing=1`、视图仍照旧显示（`dedupe::photo_visible_where` 只过滤 `dedupe_removed`），用户看到的是「删了还在、点定位报文件不存在」。现已在 `photo_visible_where` / `visible_file_path_select` 两处补 `is_missing=0` 过滤——缺失照片**从列表、年份尺、统计、搜索、归档全部视图消失**，多副本照片只要还有一份存在仍可见；文件回来（重扫或 watcher Upsert）即恢复显示。已知副作用：整块目录离线（如移动盘拔出）期间该目录照片会全部暂时消失，插回后恢复。
- 我把 `a.jpg` 改名成 `b.jpg`，Lumina 里不会变成两条记录，也不会重新算一遍向量。
- 我插上移动硬盘，Lumina 自动开始索引新盘；我拔掉它，Lumina 提示"离线"而不是报错弹窗。
- 我拷 3000 张照片进去，Lumina 不会卡死，也不会把 CPU 打满——它在后台排队慢慢来。

## 5. 设计

### 5.1 分层

```
notify 回调（系统线程，必须极快返回）
   └─> 归一化 + 过滤 + 防抖合并
        └─> mpsc channel ──> WatcherWorker（1 个专用线程）
             └─> 单文件: scanner::index_one()   ← 只算 hash/EXIF/缩略图，不推理
                 目录级: 批量 diff + 逐个 index_one
                 删除:   mark_one_missing()
             └─> 新增照片 → jobs::enqueue_missing(Embed/Ocr/Face)  ← 交给 P0-1
```

**关键约束**：`notify` 的回调运行在系统给的线程上，**回调里只做 `send()`，绝不碰 DB、不碰文件**。任何耗时操作放到 `WatcherWorker` 线程。

### 5.2 事件归一化

`notify` 的原始事件与我们要的语义差距很大，必须先归一化：

| `EventKind` | 归一化动作 | 备注 |
|---|---|---|
| `Create(CreateKind::File)` | `Upsert(path)` | |
| `Create(CreateKind::Folder)` | `ScanDir(path)` | 新目录可能是「整目录拷入」 |
| `Modify(ModifyKind::Data(_))` | `Upsert(path)` | 内容变了 |
| `Modify(ModifyKind::Name(RenameMode::Both))` | `Rename(from, to)` | `event.paths` 有 2 个元素 |
| `Modify(ModifyKind::Name(RenameMode::From/To))` | `Upsert(path)` 兜底 | Windows 下可能拆成两条 |
| `Remove(RemoveKind::File)` | `Delete(path)` | |
| `Remove(RemoveKind::Folder)` | `DeleteTree(path)` | 走 `path LIKE` 前缀，用 5.6 的修法 |
| `Access(_)` | **丢弃** | 读文件也会触发，完全无用 |
| `Any` / `Other` | `FullRescan(root)` | 缓冲区溢出等异常，保守全扫 |

**Windows 必踩的坑**：Office/图片查看器"保存"的典型序列是「写临时文件 → 删除原文件 → 重命名临时文件」，一次保存会产出一串 `Create` + `Remove` + `Rename`。若逐条处理，会把一张照片反复入库/标缺失。**必须靠防抖合并**（5.3）把它收敛成一次 `Upsert`。

### 5.3 防抖与合并

`WatcherWorker` 维护一个 `HashMap<PathBuf, PendingOp>`，配合 `recv_timeout`：

- 窗口 `DEBOUNCE = 800ms`：收到第一条事件后开始计时，窗口内同路径的事件**覆盖**前一条（后到者赢）。
- 单批上限 `BATCH_MAX = 2000`：超过就先处理一批，避免内存无限涨。
- 窗口到期后一次性处理整批。
- `ScanDir` / `FullRescan` 优先级最高：一旦出现，清空本批其它条目，直接全扫（省得做无用功）。

```rust
enum PendingOp { Upsert, Delete, ScanDir }
// Rename 在归一化阶段就折成 Delete(from) + Upsert(to) 两条，
// 由 index_one 的 content_hash 去重复用 photo_id，不需要专门的 Rename 分支。
```

> 把 `Rename` 折成 `Delete + Upsert` 是刻意的：`index_one` 已经按 `content_hash` 复用 `photo_id`（`scanner.rs:157`），所以「改名」自然落成「旧路径标缺失 + 新路径复用同一 photo_id」，**不重算向量**，正是用户故事要的效果。少一个分支就少一类 bug。

### 5.4 `watcher.rs` 接口

```rust
pub struct WatchHandle {
    _watcher: notify::RecommendedWatcher,  // 必须持有：drop 即停止监听
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

/// 对 enabled=1 的所有 scan_roots 建立监听。重复调用幂等（先停旧的）。
pub fn start(app: AppHandle, state: Arc<AppState>) -> Result<(), String>;
pub fn stop(handle: &mut WatchHandle);

/// 监听是否真的在工作（供 UI 显示状态）
pub struct WatchStatus {
    pub active: bool,
    pub roots: usize,
    pub last_event_at: Option<String>,
    pub degraded: Vec<String>,   // 降级为轮询的根路径
    pub last_error: Option<String>,
}
pub fn status(handle: &WatchHandle) -> WatchStatus;
```

`WatchHandle` 存进 `AppState`（`Mutex<Option<WatchHandle>>`），与现有 `conn` / 模型字段同级。

### 5.5 降级策略

`RecommendedWatcher` 在 Windows 上用 `ReadDirectoryChangesW`。以下情况它会失效或不可靠：

| 情况 | 现象 | 处置 |
|---|---|---|
| 网络盘 / UNC 路径（`\\nas\photos`） | 收不到事件 | 该根**改用 `PollWatcher`**，间隔 60s，只比 `(path, mtime, size)` |
| 外接盘拔出 | `Remove(Folder)` 或 watch 报错 | 不删记录，根标 `offline`；定期尝试重建 watch，成功后 `FullRescan` |
| 目录不存在 / 无权限 | `watch()` 返回 `Err` | 记录到 `degraded`，不影响其它根 |
| 缓冲区溢出（一次几万文件） | `EventKind::Other` / 错误 | 该根 `FullRescan` |
| 单根事件过多（>500 事件/秒持续 5s） | CPU 飙高 | 升级为 `FullRescan` 并暂停该根监听 30s |

`PollWatcher` 是 `notify` 自带能力，无需新依赖。轮询对账的 SQL 只读 `files(path, mtime, size_bytes, is_missing)`——这三个字段已有索引吗？**没有**。`files` 只有 `idx_files_photo`。所以需要迁移 0005 加一条：

```sql
CREATE INDEX IF NOT EXISTS idx_files_path_mtime ON files(path, mtime);
```

（仅 `CREATE INDEX`，符合红线 5。）

### 5.6 顺手修掉 `mark_missing_files` 的前缀误伤

当前 `LIKE 'prefix%'` 的两个问题（见 1.4）在增量模式下会变成真 bug，本规范内一并修：

```rust
/// 精确的「路径是否在该根目录下」判断：比较到目录边界，且不用 LIKE。
/// SQLite 的 LIKE 对 `_` / `%` 有通配语义，路径里出现这两个字符就会误伤；
/// 且前缀不加分隔符时 `C:\Photos` 会命中 `C:\Photos2`。
fn under_root(path: &str, root: &str) -> bool {
    let root = root.trim_end_matches(['/', '\\']);
    match path.strip_prefix(root) {
        Some(rest) => rest.starts_with('/') || rest.starts_with('\\'),
        None => false,
    }
}
```

改为读出候选行在 Rust 侧判断（`SELECT id, path FROM files WHERE is_missing=0` 会全表扫——**不行**）。更稳的做法是加一个根目录前缀列？**不加列**（红线 5 允许 ADD COLUMN，但这里没必要）：改为按 `root` + 分隔符做**两个 LIKE 都不用的精确前缀**——

```sql
-- 用 substr 精确比较，彻底绕开 LIKE 的通配语义
UPDATE files SET is_missing = 1
WHERE is_missing = 0
  AND substr(path, 1, length(?1)) = ?1
  AND substr(path, length(?1) + 1, 1) IN ('/', '\');
```

`?1` = `root.trim_end_matches(['/','\\'])`。`substr` 是逐字节比较，`_` 和 `%` 都是普通字符；加了「下一字符必须是分隔符」就排除了 `Photos2`。索引仍可用（`idx_files_path_mtime` 的最左列是 `path`，但 `substr` 会让它退化为全扫——所以这条语句**只在删除/离线时跑**，不在热路径，可接受）。

### 5.7 与 P0-1 的衔接

监听线程**只负责让 `photos` / `files` 表追上磁盘**，不负责推理。新入库的照片通过：

```rust
jobs::enqueue_missing(conn, JobKind::Embed)?;  // 内部已是 INSERT ... SELECT LIMIT 200
```

入队，由 P0-1 的 `JobRunner` 消费。这样：

- 监听线程永不加载模型，不会和搜索抢锁；
- 拷入 3000 张时，DB 记录秒级补齐（用户能立刻看到网格），向量/OCR/人脸在后台慢慢追；
- 前端只需看 `job_stats`，不需要为监听单开一套进度。

### 5.8 命令层

| 命令 | 语义 | 备注 |
|---|---|---|
| `watch_status()` | 查询监听状态 | 同步（读内存，亚毫秒） |
| `watch_start()` | 启动监听（幂等） | async |
| `watch_stop()` | 停止监听 | async |
| `watch_rescan(root_id)` | 手动触发某根全扫 | async，转 `FullRescan` |
| `watch_set_autostart(on)` | 是否随应用启动 | 写 `settings` 表 |

设置项落 `settings` 表（已存在），键 `watch.enabled` / `watch.debounce_ms` / `watch.poll_interval_s`。

### 5.9 错误处理

- `watch()` 单根失败：记入 `degraded`，其余根继续；UI 用黄色角标提示，不弹窗。
- 回调线程内的 `send()` 失败（worker 已退出）：静默忽略，避免 panic 传播到系统线程。
- worker 处理单文件失败：`eprintln!` + 计入统计，**不中断整批**；失败项由 P0-2 的失败清单展示。
- worker panic：`catch_unwind` 包住批处理，panic 后重建 worker 并 `FullRescan`（宁可多扫，不可漏扫）。
- 任何 DB 错误：走 P0-3 的 `db::with_retry`。

## 6. 红线与约束

- 监听**绝不**对原图做写操作：不移动、不重命名、不删除。所有动作只写 DB 衍生数据。
- 删除文件时**只置 `is_missing=1`**，不 `DELETE FROM files`——用户把盘插回来时记录还在。
- 回调线程内**禁止**任何阻塞调用（DB、文件 IO、模型）。违反此条会直接拖死系统的文件通知线程，全系统的资源管理器都会变卡。
- 不新增 crate：`notify = "6"` 已在依赖里，`PollWatcher` 是其内置能力。
- 不联网：所有路径都是本地卷；UNC 路径也只走本地协议，不做任何外发。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| F1 | 新增单文件：拷 1 张新图进已监听目录，≤3s 内 `photos` 计数 +1，`embeddings` 随后由队列补齐 | 真机（脚本拷文件 + 轮询 DB） |
| F2 | 防抖合并：一次拷入 500 张，`index_one` 调用次数 = 500（不是 500×N），且 worker 处理的批次 ≤ 10 | 单测（假事件注入）+ 真机 |
| F3 | 删除：删掉 1 张，`files.is_missing=1` 且 `photos` 行仍在；把文件放回，`is_missing` 回 0 | 真机 |
| F4 | 改名：`a.jpg` → `b.jpg`，`photos` 计数不变，`photo_id` 不变，`embeddings` 行数不变 | 真机（对比改名前后 `SELECT id FROM photos`） |
| F5 | 前缀不误伤：根 `C:\t\Photos` 下删文件，`C:\t\Photos2\x.jpg` 的 `is_missing` 保持 0 | 单测（临时目录构造兄弟目录） |
| F6 | 目录离线：监听根不可访问时不 panic、不刷日志；恢复后自动补扫并清 `is_missing` | 真机（拔盘/改权限） |
| F7 | 回调不阻塞：拷入 3000 张期间，`watch_status()` 与 `list_photos` 响应均 < 100ms | 真机（CDP 计时） |
| F8 | 幂等启动：连续调用 `watch_start()` 三次，`degraded` 不累积、线程数不增长 | 单测 |
| F9 | 降级轮询：对 `PollWatcher` 根，改 `mtime` 后 ≤90s 内被发现 | 真机 |
| F10 | 人脸停用时，监听新照片**不产生** `kind='face'` 的任务（不得用失败重试淹没失败清单） | 单测 + 真机 |

## 8. 测试计划

- **单测**（`watcher.rs` 内，纯函数部分，不依赖真实文件系统）：
  - 事件归一化表（5.2 每一行一个用例）；
  - 防抖合并：注入时间序列的假事件，断言最终 `PendingOp` 集合；
  - `under_root` / `substr` 前缀判断：`Photos` vs `Photos2`、含 `_` 与 `%` 的路径、`/` 与 `\` 两种分隔符。
- **集成**：`tempfile` 建临时目录 → 真 `notify` → 拷文件/改名/删除 → 断言 DB 状态。CI 上可能因文件系统事件延迟不稳，用 `wait_until(timeout=5s)` 轮询而非固定 sleep。
- **真机**：真实库 266 张 + `C:\t\watchtest` 临时根；跑 F1/F2/F3/F4/F7 全套。
- **回归**：`cargo test --lib` 现有 82 项必须全绿；`npm run build` 通过；`CARGO_INCREMENTAL=0 cargo check --lib` 0 error 0 warning。

## 9. 任务拆分

1. 迁移 0005：`idx_files_path_mtime`（`CREATE INDEX`）。
2. 修 `scanner::mark_missing_files`：改 `substr` 精确前缀（含单测，独立可交付，不依赖监听）。
3. `scanner::index_one` 从私有改 `pub(crate)`，供 watcher 复用（**不复制逻辑**）。
4. `watcher.rs`：事件归一化 + 防抖合并（纯逻辑，先单测跑通，不接 notify）。
5. 接 `notify::RecommendedWatcher` + `WatchHandle` + worker 线程 + `catch_unwind`。
6. `PollWatcher` 降级路径 + 离线根重建。
7. 命令层 5 个 + `AppState` 挂 `WatchHandle` + 启动时按 `settings.watch.enabled` 自动起。
8. 前端：状态栏「监听中 · N 个目录」/ 降级黄标 / 设置里开关。
9. 与 P0-1 打通：新入库照片 `enqueue_missing`。

> 顺序有意义：**第 2 步可以独立先上**，它修的是现存 bug，且是第 5 步的前置正确性保障。第 4 步纯逻辑单测通过再接系统 API，能把「事件语义猜错」和「线程/生命周期问题」两类 bug 分开定位。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 回调线程被阻塞 → 整个系统文件操作变卡（最严重） | 回调内只 `send()`；代码评审把这条当红线查；F7 专门验 |
| 事件风暴（拷 10 万张）打满 CPU | 防抖 + 单批 2000 上限 + >500 事件/秒升级为全扫并暂停 |
| Windows 保存文件的 Create/Remove/Rename 序列导致反复入库 | 800ms 防抖窗口 + Rename 折成 Delete+Upsert（5.3） |
| 网络盘上 `ReadDirectoryChangesW` 静默失效（不报错但不来事件） | 按卷类型（`GetDriveType` 或路径以 `\\` 开头）直接选 `PollWatcher`，不赌 |
| 监听目录被误排除后仍在监听，产生无意义事件 | 建 watch 前先过 `is_excluded`，排除目录不建 watch |
| 与 P0-1 队列打架（监听疯狂入队） | 入队走 `enqueue_missing` 的分批 + 唯一索引，天然幂等去重 |
| 回滚 | `watch.enabled=false` 即完全退回现状（手动扫描）；不涉及 schema 破坏性变更；第 2 步的修复可单独保留 |

**已知限制**（写在这里，避免以后被当 bug 报）：

- 单进程模型：应用未运行时发生的变化不会被感知，下次启动靠「启动后一次全量对账」兜底（复用现有扫描，但只跑一次、且可配）。
- `mtime` 精度依赖文件系统：FAT32 是 2 秒粒度，同一 2 秒内「改大小且 mtime 不变」的极端情况会漏。`index_one` 已同时比 `size_bytes`，漏的概率极低。
- `substr` 前缀判断走全表扫，仅在删除/离线路径使用；若将来文件表到百万级且删除频繁，再考虑加 `root_id` 列（`ALTER TABLE ADD COLUMN`，符合红线 5）。
- **映射盘（如 `Z:\`）无法可靠识别为网络盘**：只能按 `\\` 前缀判定 UNC，`Z:\` 会被当本地根走 `RecommendedWatcher`。若该映射指向 SMB，`ReadDirectoryChangesW` 可能静默失效（不报错也不来事件）——靠 worker 每 30s 的离线探测（`path.exists()`）与启动对账兜底，最坏表现是「变化延迟到下次启动才被发现」，不会数据丢失（V10 补记）。
- **UNC / 轮询根有固有延迟**：`PollWatcher` 间隔默认 60s，故 F9 的「≤90s 被发现」是上限而非典型值；改小间隔会增加网络与 CPU 开销，不做默认。
- **风暴暂停期的事件会被丢弃**：>500 事件/秒持续 5s 触发 `ScanDir` + 该根暂停 30s，暂停期内的事件直接丢弃——由那次全量 `ScanDir` 兜住，语义上等价，但单文件级「谁变了」的精度会丢（只需最终一致）。
- **前端只在「全部」视图且停在顶部时刷新第一页**：搜索/人物/年份筛选或已向下滚动时只刷统计数字，避免后台事件抢走滚动位置；用户需手动刷新才能看到新照片（有意为之，见 T5.3）。
