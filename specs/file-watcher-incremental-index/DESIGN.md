# DESIGN · 文件监听与自动增量索引

> 上游：[`SPEC.md`](./SPEC.md)（P0-6）。本文件只写"怎么实现"，验收标准在 SPEC §7。
> 通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)，连接与并发见 §6。

| 项 | 值 |
|---|---|
| 对应规范 | P0-6 |
| 设计版本 | v1（2026-12-02） |
| 新增文件 | `src-tauri/src/watcher.rs`、`migrations/0005_files_path_mtime_index.sql` |
| 修改文件 | `scanner.rs`、`commands.rs`、`lib.rs`、`src/App.vue` |
| 新增依赖 | **无**（`notify = "6"` 已在 `Cargo.toml:32`，`PollWatcher` 是其内置能力） |
| 数据库变更 | `0005`：`idx_files_path_mtime` |

---

## 0. 依赖现状（先确认，避免重复引入）

```toml
# src-tauri/Cargo.toml:31-32
walkdir = "2"
notify = "6"          # 目录遍历 + 增量监听
```

`grep -rn "notify::" src-tauri/src/` → **零结果**。依赖已在，代码没用过，所以本规范不需要改 `Cargo.toml`。

**不要**引入 `notify-debouncer-mini` / `notify-debouncer-full`：它们是为"通用防抖"设计的，会引入额外依赖树，而我们的防抖逻辑只有 §3.2 那 40 行，自己写更可控（尤其是"`ScanDir` 一出现就清空整批"这条特殊规则，通用库表达不了）。

---

## 1. 模块划分

| 文件 | 职责 | 可见性 |
|---|---|---|
| `src-tauri/src/watcher.rs` | 事件归一化、防抖合并、worker 线程、`WatchHandle` | `pub` |
| `src-tauri/src/scanner.rs` | `index_one` 改 `pub(crate)`；新增 `mark_one_missing`、`mark_tree_missing`（修 LIKE 前缀 bug） | `pub(crate)` |
| `commands.rs` | 5 个命令 | `#[tauri::command]` |
| `lib.rs` | `AppState` 加 `watch: Mutex<Option<WatchHandle>>`；启动时按 `settings` 自动起 | — |

**边界红线**：`watcher.rs` **不得**引用 `ClipModel` / `OcrEngine` / `FaceEngine`。它只把"磁盘变了"翻译成"`photos`/`files` 要更新"+"`jobs` 要入队"。推理由 P0-1 的 runner 做。

---

## 2. 数据结构

### 2.1 迁移 0005

```sql
-- migrations/0005_files_path_mtime_index.sql
-- 目的：轮询对账（PollWatcher）与增量 diff 需要按 path 查 mtime，
-- 现有 files 表只有 idx_files_photo（按 photo_id），按 path 查是全表扫。
-- 注意：path 已有 UNIQUE 约束，SQLite 会为它自动建索引，但那是隐式索引，
-- 联合 (path, mtime) 才能让 "SELECT path,mtime FROM files" 覆盖查询免回表。
CREATE INDEX IF NOT EXISTS idx_files_path_mtime ON files(path, mtime);
```

> 若实测发现隐式唯一索引已足够（`EXPLAIN QUERY PLAN` 显示 `USING COVERING INDEX sqlite_autoindex_files_1`），则本迁移可省。**实现时先用 `EXPLAIN QUERY PLAN` 确认，不要盲加索引。**

### 2.2 `WatchHandle`

```rust
pub struct WatchHandle {
    /// 必须持有：notify 的 watcher 一旦 drop 就停止监听
    _watchers: Vec<notify::RecommendedWatcher>,
    /// 网络盘/UNC 用的轮询 watcher
    _pollers: Vec<notify::PollWatcher>,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
    /// 供 status() 读取
    state: Arc<Mutex<WatchState>>,
}

struct WatchState {
    active_roots: usize,
    degraded: Vec<String>,       // 降级为轮询的根路径
    last_event_at: Option<String>,
    last_error: Option<String>,
}
```

⚠️ **生命周期陷阱**：`RecommendedWatcher` 是 RAII 句柄，`drop` 即取消监听。如果把 watcher 建在局部变量里、只把 channel 传出去，监听会在函数返回时静默停止——**没有任何错误提示**，表现为"加了监听但收不到事件"。所以必须把 watcher 本体存进 `AppState`。

### 2.3 `PendingOp`

```rust
#[derive(Clone, Copy, PartialEq)]
enum PendingOp { Upsert, Delete, ScanDir }
```

### 2.4 settings 表的读写入口

`migrations/0001_init.sql:223` 的表结构是 `settings(key TEXT PRIMARY KEY, value_json TEXT NOT NULL)`——**不是**任意列的值表。本规范用三个键：

| 键 | 值类型 | 默认 | 读取方 |
|---|---|---|---|
| `watch.enabled` | JSON boolean | `true` | `lib.rs` 启动、`watch_status` |
| `watch.debounce_ms` | JSON number | `800` | worker 防抖窗口 |
| `watch.poll_interval_s` | JSON number | `60` | `PollWatcher` |
| `face_enabled` | JSON boolean | `true` | **S2 的 face 入队门控** |

⚠️ `commands.rs:47` 的 `read_setting_bool` 当前是**私有**函数，watcher 拿不到。实现时必须在 `commands.rs`（或抽到 `settings.rs`）提供 `pub fn read_setting_bool` / `pub fn write_setting_json`，否则 T4.3 的隐私门控无法落地。这是 P0-6 与 P0-1 之间的前置依赖，已写进 TASKS T4.3。

---

## 3. 关键流程

### 3.1 事件归一化（纯函数，可单测）

```rust
fn normalize(kind: &notify::EventKind, paths: &[PathBuf]) -> Vec<(PathBuf, PendingOp)>
```

| `EventKind` | 归一化 |
|---|---|
| `Create(CreateKind::File)` | `[(p, Upsert)]` |
| `Create(CreateKind::Folder)` | `[(p, ScanDir)]` |
| `Modify(ModifyKind::Data(_))` | `[(p, Upsert)]` |
| `Modify(ModifyKind::Name(RenameMode::Both))` | `[(paths[0], Delete), (paths[1], Upsert)]` |
| `Modify(ModifyKind::Name(RenameMode::From))` | `[(p, Delete)]` |
| `Modify(ModifyKind::Name(RenameMode::To))` | `[(p, Upsert)]` |
| `Remove(RemoveKind::File)` | `[(p, Delete)]` |
| `Remove(RemoveKind::Folder)` | `[(p, ScanDir)]`（由 worker 处理时展开为删除该子树） |
| `Access(_)` | `[]`（**丢弃**：读文件也触发，完全无用） |
| `Any` / `Other` | `[(root, ScanDir)]`（缓冲区溢出等，保守全扫） |

**Rename 折成 Delete + Upsert 而不是单独分支**：`index_one` 已按 `content_hash` 复用 `photo_id`（`scanner.rs:157`），所以"删旧路径 + 加新路径"自然落成"旧路径标缺失 + 新路径复用同一 photo_id"，**不重算向量**。少一个分支少一类 bug。

### 3.2 防抖合并

worker 线程主循环：

```rust
let mut batch: HashMap<PathBuf, PendingOp> = HashMap::new();
let mut deadline: Option<Instant> = None;

loop {
    let timeout = deadline.map(|d| d.saturating_duration_since(Instant::now()))
                          .unwrap_or(Duration::from_millis(200));
    match rx.recv_timeout(timeout) {
        Ok(ev) => {
            for (path, op) in normalize(&ev.kind, &ev.paths) {
                if op == PendingOp::ScanDir {
                    // 目录级变化：清空整批，直接全扫，省得做无用功
                    batch.clear();
                    batch.insert(root_of(&path), PendingOp::ScanDir);
                } else {
                    batch.insert(path, op);   // 同路径后到者覆盖前到者
                }
            }
            if deadline.is_none() { deadline = Some(Instant::now() + DEBOUNCE); }
            if batch.len() > BATCH_MAX { flush(&mut batch); deadline = None; }
        }
        Err(RecvTimeoutError::Timeout) => {
            if deadline.map_or(false, |d| Instant::now() >= d) {
                flush(&mut batch); deadline = None;
            }
        }
        Err(RecvTimeoutError::Disconnected) => break,
    }
}
```

常量：`DEBOUNCE = 800ms`、`BATCH_MAX = 2000`。

**为什么 800ms**：Windows 上"另存为"的典型序列（写临时文件 → 删原文件 → 重命名）在 100ms 内完成；800ms 足以把它们收敛成一次 `Upsert`，又不会让用户觉得"拷进去半天没反应"。实测目标是拷入后 ≤3s 可见（F1），800ms 防抖 + 索引耗时仍有余量。

### 3.3 flush（把一批变化落到 DB）

```
flush(batch):
  按 op 分组：
    ScanDir → 对该根跑 scan_root_with_excludes（已有函数，全量但很快：未变文件走快路径）
    Upsert  → 逐条 scanner::index_one(conn, path, thumb_dir, engine)
    Delete  → 逐条 scanner::mark_one_missing(conn, path)

  统计新增照片数 → 若 >0，jobs::enqueue_missing(Embed / Ocr)
  人脸单独判断：仅当 settings.face_enabled = true 才 enqueue_missing(Face)，
  否则静默跳过（不能让 200 个 face 任务因「未启用」跑满 3 次重试淹没失败清单）
  emit "watch-progress" { upserted, deleted, scanned }
```

**用独立连接**（`open_scan_conn`，`busy_timeout=15000`），不整段持有 `state.conn`——与扫描一致，避免监听处理时界面卡住。

### 3.4 降级判定

```rust
fn needs_polling(root: &Path) -> bool {
    let s = root.to_string_lossy();
    s.starts_with(r"\\")                       // UNC 路径
        || get_drive_type(root) == DRIVE_REMOTE // 映射的网络盘
}
```

`GetDriveTypeW` 需要 `windows` crate？**不引入**。简化：只按 `\\` 前缀判定 UNC；映射盘（`Z:\`）无法可靠识别，接受"可能不工作"并在 `status().degraded` 里如实显示。这是 `DESIGN` 层面的已知限制，写进 SPEC 的「已知限制」。

### 3.5 离线与恢复

worker 每 30 秒对 `degraded` 根做一次轻量探测（`root.exists()`）：

- 存在且之前不在 → 重建 watch + 一次 `ScanDir`；
- 不存在 → 只更新状态，**不删任何记录**（原图可能只是盘没插）。

---

## 4. 完整 SQL

### 4.1 修 `mark_missing_files` 的前缀误伤（**独立可交付**）

```sql
-- 旧（有 bug）：LIKE 前缀会命中兄弟目录，且 `_`/`%` 是通配符
UPDATE files SET is_missing=1 WHERE is_missing=0 AND path LIKE ?1;

-- 新：substr 精确比较 + 强制下一个字符是分隔符
UPDATE files SET is_missing = 1
WHERE is_missing = 0
  AND substr(path, 1, length(?1)) = ?1
  AND substr(path, length(?1) + 1, 1) IN ('/', '\');
```

`?1` = `root.trim_end_matches(['/', '\\'])`。

### 4.2 单文件标缺失

```sql
UPDATE files SET is_missing = 1 WHERE path = ?1 AND is_missing = 0;
```

### 4.3 轮询对账（PollWatcher 兜底用）

```sql
-- 取某根下所有已索引文件的 (path, mtime, size)，供与磁盘快照比对
SELECT path, mtime, size_bytes FROM files
WHERE is_missing = 0
  AND substr(path, 1, length(?1)) = ?1
  AND substr(path, length(?1) + 1, 1) IN ('/', '\');
```

---

## 5. 性能预算

| 操作 | 目标 | 说明 |
|---|---|---|
| 事件回调 | < 100µs | 只做 `send()`，不碰 DB/IO |
| 单批 flush（200 条 Upsert） | < 500ms | 走快路径的文件几乎零成本 |
| 拷入 3000 张后的首批可见 | < 3s | 防抖 800ms + 首屏索引 |
| 监听空闲 CPU | 0% | `recv_timeout` 阻塞，不轮询 |
| `watch_status()` | < 1ms | 读内存 |

---

## 6. 失败模式与处置

| 现象 | 检测点 | 处置 | 用户可见 |
|---|---|---|---|
| `watch()` 返回 Err（目录不存在/无权限） | 建 watch 时 | 记入 `degraded`，其它根继续 | 是（黄色角标） |
| 回调线程 `send()` 失败（worker 已退出） | `send` 返回 Err | 静默忽略（**不得 panic**，会传染给系统线程） | 否 |
| worker 处理单文件失败 | `index_one` 返回 Err | `eprintln!("[watch] ...")`，继续下一条 | 否（P0-2 会展示） |
| worker panic | 线程结束 | 重启 worker + 一次 `ScanDir`（宁可多扫不可漏扫） | 否 |
| 缓冲区溢出（一次几万文件） | `EventKind::Other` | 该根 `ScanDir` | 否 |
| 事件风暴（>500/秒持续 5s） | worker 计数 | 升级 `ScanDir` 并暂停该根 30s | 否 |
| 外接盘拔出 | `root.exists()` 为假 | 标记离线，不删记录，30s 后重试 | 是（角标） |
| 缩略图目录被监听 | 建 watch 前 `is_excluded` | 排除目录不建 watch（否则自己生成的缩略图会触发事件） | 否 |

**最后一条特别重要**：`scan_root_with_excludes` 已经把 `thumb_dir` 加入排除列表（`scanner.rs:51`）。建 watch 时必须复用同一份排除列表，否则每次生成缩略图都会触发 `Create` 事件 → 又去索引 → 又生成缩略图 → **死循环**。

---

## 7. 实现顺序建议

1. **修 `mark_missing_files` 的 `substr` 版本 + 单测** —— 独立可交付，修现存 bug，且是增量正确性的前置。
2. **迁移 0005**（先 `EXPLAIN QUERY PLAN` 确认是否真需要）。
3. **`normalize()` 纯函数 + 单测** —— 不接 notify，用构造的 `EventKind` 测表 3.1 每一行。
4. **防抖合并逻辑 + 单测** —— 用假事件序列注入，断言最终 `batch`。
5. **接 `notify::RecommendedWatcher` + worker + `WatchHandle`**。
6. **`PollWatcher` 降级 + 离线恢复**。
7. **命令层 + 前端状态**。
8. **与 P0-1 打通 `enqueue_missing`**。

理由：第 3、4 步把"事件语义理解错"和"线程/生命周期错"彻底分开——这两类 bug 的症状都是"没反应"，混在一起排查会非常痛苦。第 1 步单独先上，因为它不依赖任何监听代码却能立刻修掉现存 bug。
