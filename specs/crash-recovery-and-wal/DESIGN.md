# DESIGN · 崩溃恢复与 WAL 自愈

> 上游：[`SPEC.md`](./SPEC.md)（P0-3）。本文件只写"怎么实现"，验收标准在 SPEC §7。
> 通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)，连接与重试约定见 §6。

| 项 | 值 |
|---|---|
| 对应规范 | P0-3 |
| 设计版本 | v1（2026-12-02） |
| 新增文件 | `src-tauri/src/startup.rs`、`src/components/StartupError.vue` |
| 修改文件 | `src-tauri/src/lib.rs`、`db.rs`、`commands.rs`、`scanner.rs`、`src/App.vue` |
| 新增依赖 | **无**（`share_mode` 是 std 的 `OpenOptionsExt`） |
| 数据库变更 | **无**（只加 `PRAGMA` 调用） |

---

## 0. 对 SPEC 的一处改进：单实例锁不用 PID

SPEC §5.5 绕了很久，最后定稿是「只用锁文件记录 PID，不做自动清理；发现锁文件时提示用户『若确认没有其他实例在运行，点继续』」。

**这个方案有真问题**：崩溃后锁文件一定残留，用户每次异常退出后都要手动点一次「继续」，而这恰恰是本规范要消灭的"崩溃后还要人介入"。

**更好的做法（Windows）**：用 `OpenOptionsExt::share_mode(0)` 打开锁文件——以**零共享**方式打开，第二个进程再打开会直接拿到 `ERROR_SHARING_VIOLATION`（`os error 32`）。关键性质：

- 锁的持有者是**操作系统句柄**，不是文件内容；
- 进程以任何方式退出（正常、崩溃、被 `taskkill /F`），句柄由内核关闭，锁**自动释放**；
- 因此**不存在残留锁**，也就不需要问用户、不需要存 PID、不需要探测进程存活。

```rust
#[cfg(windows)]
fn acquire_lock(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    // share_mode(0)：不共享读/写/删。第二个进程打开必然失败，且进程退出即释放。
    std::fs::OpenOptions::new()
        .create(true).write(true).share_mode(0)
        .open(path)
}
```

非 Windows 平台退回 `create_new(true)` + PID（Tauri 桌面端当前只发 Windows，这条是保底）。SPEC §5.5 已同步为本方案，**并已实现**（`startup::acquire_lock`，单测 `lock_is_exclusive` / `lock_released_on_drop` / `try_init_reports_locked_when_lock_held` 钉死）。

**代价**：`share_mode(0)` 期间该文件不能被任何其它程序打开（包括杀软扫描）。锁文件是零字节且生命周期等于进程，无影响。

---

## 1. 模块划分

| 文件 | 职责 | 可见性 |
|---|---|---|
| `src-tauri/src/startup.rs` | 单实例锁、`try_init`（返回结构化错误而非 panic）、自检、`StartupStatus` | `pub` |
| `src-tauri/src/db.rs` | 新增 `with_retry` / `quick_check` / `wal_checkpoint` | `pub` |
| `src-tauri/src/lib.rs` | `run()` 改为不 panic：`setup` 里失败就 `manage(StartupError)` | — |
| `src-tauri/src/scanner.rs` | `reset_stale_scan_state`（见 §7 的说明：P0-6 前是空操作） | `pub` |
| `src/components/StartupError.vue` | 启动失败/库损坏页 | 组件 |

---

## 2. 数据结构

### 2.1 `StartupStatus`

```rust
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupStatus {
    /// ok | dbOpenFailed | migrationFailed | corrupted | locked
    pub state: String,
    /// 面向用户的中文说明；state=ok 时为 None
    pub message: Option<String>,
    /// 数据目录绝对路径，供"打开数据目录"按钮使用
    pub dataDir: String,
    /// 是否建议重建索引（state=corrupted 时为 true）
    pub canRebuild: bool,
    /// 另一个实例的 PID（state=locked 且能读到时有值）
    pub otherPid: Option<u32>,
}
```

放在 `app.manage(Mutex<StartupStatus>)`，通过 `startup_status()` 命令读取。**即使初始化失败也必须 manage 一个状态**，否则前端 invoke 会报"state not managed"。

### 2.2 `StartupError`（替代 `?` 直接冒泡）

```rust
pub struct StartupError {
    pub state: &'static str,      // 见上表
    pub message: String,          // 中文 + 原始错误
    pub data_dir: PathBuf,
}
```

`setup` 里不再 `?`，改为：

```rust
.setup(|app| {
    let data_dir = match app.path().app_data_dir() {
        Ok(d) => d,
        Err(e) => { /* manage 错误状态，返回 Ok(())，让窗口照常显示 */ }
    };
    match startup::try_init(&data_dir) {
        Ok(state) => { app.manage(state); app.manage(Mutex::new(StartupStatus::ok(...))); }
        Err(e)    => { app.manage(Mutex::new(e.to_status())); }   // 不返回 Err
    }
    Ok(())
})
```

**关键**：`setup` 永远返回 `Ok(())`，窗口一定会显示。错误通过状态暴露给前端，前端渲染「修复页」。这样 `.expect("Lumina 启动失败")` 也就没有触发机会——同时删掉它，改为 `if let Err(e) = .run(...) { eprintln!(...) }`。

---

## 3. 关键流程

### 3.1 启动序列（顺序不可调换；实现定稿 2026-12-02，与 SPEC §5.1 同步）

```
try_init(data_dir):
  1. acquire_lock(data_dir/lumina.lock)   // 失败：锁冲突(32/AlreadyExists)→locked，其它→dbOpenFailed
  2. apply_pending_rebuild                // 有 rebuild.pending 则旧库改名保留后正常建库
  3. open_database(data_dir)              // 失败 → state=dbOpenFailed；
                                          //   报 not-a-database/malformed → state=corrupted
  4. quick_check(conn)                    // 失败 → state=corrupted，直接返回（不再迁移）
  5. run_migrations(conn)                 // 失败 → state=migrationFailed（损坏特征仍归 corrupted）
  6. reset_stale_running(conn)            // P0-1
  7. reset_stale_scan_state(conn)         // 见 §7
  8. wal_checkpoint(conn, TRUNCATE)
  9. build_state 组装 AppState
```

**与初版设计的两处偏差（实施期修正，均有单测钉死）**：

1. **新增第 2 步**：重建标记必须在打开库之前消费，否则旧库仍被打开、Windows 上无法改名。
2. **quick_check 从迁移后提前到迁移前（第 4 步）**：截断库在 `PRAGMA journal_mode`/
   `user_version` 阶段就会报 `file is not a database`，先迁移会把"库坏了"误报成
   "升级失败"。`looks_corrupt` 把 not-a-database / malformed 特征归类 `corrupted`。

**为什么锁必须在最前**：如果先复位 stale running 再拿锁，而另一个实例正在跑任务，复位会把它的活跃任务全部打回 pending，造成重复推理。**锁未拿到就立即返回，绝不做任何写操作。**

**为什么 quick_check 失败不阻止启动**：库损坏时用户仍需要看到"索引库损坏 + 重建"的界面，而这个界面要能读 `data_dir` 路径。直接退出等于什么都不给。但**不能**让后续复位写操作跑在损坏库上，所以 state=corrupted 时**跳过第 6–9 步**（迁移也不跑），只返回错误状态。

### 3.2 `with_retry`

```rust
pub fn with_retry<T>(mut f: impl FnMut() -> rusqlite::Result<T>) -> rusqlite::Result<T> {
    const BACKOFF_MS: [u64; 3] = [50, 150, 400];
    let mut last = match f() { Ok(v) => return Ok(v), Err(e) => e };
    for delay in BACKOFF_MS {
        if !is_busy(&last) { return Err(last); }
        std::thread::sleep(std::time::Duration::from_millis(delay));
        match f() {
            Ok(v) => return Ok(v),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn is_busy(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(err, _)
        if err.code == rusqlite::ErrorCode::DatabaseBusy
        || err.code == rusqlite::ErrorCode::DatabaseLocked)
}
```

- 总最坏阻塞 = 50+150+400 = **600ms**，加 4 次尝试本身。
- **只有 BUSY/LOCKED 才重试**，其它错误立刻返回（如约束冲突重试多少次都失败，白等 600ms）。
- 调用方通常已持有 `state.conn` 的 Mutex，所以这 600ms 内其它命令会等锁。这是可接受的：BUSY 意味着有并发写，等锁本来就是正确行为。

⚠️ `f` 是 `FnMut`，闭包内若借用外部变量需注意闭包被多次调用。建议调用点写成 `with_retry(|| conn.execute(...))` 这种无捕获或只捕获 `&` 的形式。

### 3.3 WAL checkpoint

```rust
pub fn wal_checkpoint(conn: &Connection) -> Result<()> {
    // TRUNCATE：把 WAL 内容全部回写主库并把 -wal 截断为 0 字节
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    Ok(())
}
```

调用时机（**只有两处**）：

1. 启动序列第 7 步；
2. 每个 job kind 队列**跑完之后**（P0-1 runner 退出前）。

不做定时 checkpoint：需要额外线程 + 定时器，而这两处已能保证 `-wal` 不长期累积。

### 3.4 库损坏处置

```
state=corrupted
  前端显示「索引库损坏」页
  按钮 1「重建索引」→ rebuild_index_db(confirm=true)
     1. 关闭连接（drop AppState 里的 conn？——做不到，进程活着）
     → 改为：把重建做成「下次启动时执行」
  ...
```

这里有个实现陷阱：**进程运行中无法安全替换正在被打开的 `lumina.db`**（Windows 上文件被占用，重命名会失败）。

**定稿方案**：不在当前进程重建，而是：

1. `rebuild_index_db(confirm)` 只做一件事：写一个标记文件 `data_dir/rebuild.pending`（内容为时间戳），然后返回 `{ ok: true, needRestart: true }`；
2. 前端提示「已安排重建，重启后生效」，调用 `getCurrentWindow().close()`（`import { getCurrentWindow } from "@tauri-apps/api/window"`，**已在现有依赖内**，关闭最后一个窗口即退出）；若调用失败，降级为提示用户手动重启。**不引入 `@tauri-apps/plugin-process`**；
3. 下次启动序列**第 2 步之前**检查该标记：存在 → 把 `lumina.db` / `-wal` / `-shm` 重命名为 `lumina.db.corrupt-<时间戳>`，删标记，然后正常建库。

这样既避免了文件占用，也保证了"重命名保留而非删除"的红线。

---

## 4. 完整 SQL / 命令

```sql
-- 自检（只查前 1 页，10 万张库应在百毫秒级）
PRAGMA quick_check(1);          -- 返回 'ok' 或错误描述

-- WAL 截断
PRAGMA wal_checkpoint(TRUNCATE);

-- 诊断用的体积（P0-5 也会用）
PRAGMA page_count;              -- × page_size = 主库字节数
PRAGMA page_size;
```

命令：

| 命令 | 线程 | 返回 |
|---|---|---|
| `startup_status` | sync | `StartupStatus` |
| `rebuild_index_db(confirm)` | async | `{ ok: bool, needRestart: bool }` |
| `open_data_dir` | async | `{ ok: true }`（`explorer` 打开数据目录） |

`open_data_dir` 用 `std::process::Command::new("explorer").arg(path)`，Windows 专用，`#[cfg(windows)]`。

---

## 5. 性能预算

| 操作 | 目标 | 说明 |
|---|---|---|
| `quick_check(1)` | < 200ms（10 万张库） | 只查前 1 页错误即返回 |
| `wal_checkpoint(TRUNCATE)` | < 50ms（WAL < 10MB 时） | WAL 很大时可能到数百毫秒，可接受（启动一次性） |
| 启动到窗口显示 | < 1.5s | 自检不阻塞窗口创建——见 §6 |
| 单实例锁获取 | < 1ms | 一次文件打开 |

**顺序注意**：`setup` 里做这些会推迟窗口显示。实测 `open_database` + `run_migrations` 已是毫秒级，`quick_check` 是唯一可能上百毫秒的。若真机上启动到首屏超过 2 秒，把 `quick_check` 移到窗口显示之后（`on_page_load`）异步执行——这是备选方案，不在首版实现。

---

## 6. 失败模式与处置

| 现象 | 检测点 | 处置 | 用户可见 |
|---|---|---|---|
| 数据目录不可写 | `open_database` 失败 | state=dbOpenFailed，显示路径 + 权限提示 | 是 |
| 迁移失败（如列已存在） | `run_migrations` | state=migrationFailed，显示原始错误 + 数据目录 | 是 |
| 库文件被截断 | `quick_check` 返回非 `ok` | state=corrupted，提供「重建索引」 | 是 |
| 第二个实例启动 | `acquire_lock` 返回 `os error 32` | state=locked，提示「已有一个 Lumina 在运行」 | 是 |
| 重建标记残留但库正常 | 启动时发现 `rebuild.pending` | 照常执行重建（用户已确认过） | 是（提示已重建） |
| `-wal` 巨大（数百 MB） | 启动时 checkpoint 耗时长 | 照常执行；日志记录耗时 | 否 |
| 复位时遇到 BUSY | `with_retry` 耗尽 | 记日志，跳过复位（不阻止启动） | 否（下次启动再试） |

---

## 7. 关于 `reset_stale_scan_state` 的诚实说明

SPEC §5.2 列了 `scan_state.pending_count>0` 的处理，但核实后的事实是：

```
$ grep -rn "scan_state" src-tauri/src/    # 除 db.rs 的迁移常量外，零引用
```

`scan_state` 表**从未被写入过**。因此 P0-3 阶段实现 `reset_stale_scan_state` 只能写成：

```rust
/// 复位中断的扫描状态。
/// ⚠️ 当前 scan_state 表从未被写入（P0-6 才会开始写），本函数是空操作。
/// 保留是为了让 P0-6 落地时不需要再改启动序列。
pub fn reset_stale_scan_state(conn: &Connection) -> Result<usize, String> {
    // P0-6 落地后改为：UPDATE scan_state SET pending_count=0 WHERE ...
    let _ = conn;
    Ok(0)
}
```

**这不算"做了但没用"的代码**：启动序列的位置一旦定好就不该反复改，且 P0-6 的 TASKS 会明确要求"填实这个函数"。但必须在此写明它现在是空操作，避免验收时误以为已验证。

---

## 8. 实现顺序建议

1. **`db.rs` 三个函数 + 单测**（`with_retry` 用 mock 闭包造 BUSY，`quick_check`/`wal_checkpoint` 用内存库与临时库）—— 零风险，可独立验证。
2. **`startup.rs` 单实例锁 + 单测**（两个 `File` 同时打开，第二个必失败）。
3. **`lib.rs` 去 panic** —— 改造后先手工制造一次失败（改坏数据目录权限）确认窗口仍出现。
4. **`rebuild.pending` 标记机制 + 启动时处理**。
5. **前端 `StartupError.vue`**。
6. **联调 P0-1 的 `reset_stale_running`**。

理由：第 1、2 步完全不碰启动流程，可独立测透；第 3 步是唯一会"让应用起不来"的改动，放在有单测兜底之后做；第 4 步依赖第 3 步的错误页才能验证（需要界面上有按钮）。
