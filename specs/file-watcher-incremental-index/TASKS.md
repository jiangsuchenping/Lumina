# TASKS · 文件监听与自动增量索引

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P0-6 |
| 当前进度 | **0 / 26** |
| 迁移编号占用 | `0005_files_path_mtime_index.sql` |
| 依赖 | P0-1（监听只入队，推理交给队列） |
| 最后更新 | 2026-12-02 |

---

## 阶段 0 · 独立可交付的 bug 修复（不依赖监听，先上）

- [ ] **T0.1** 修 `mark_missing_files` 的 `LIKE` 前缀误伤：改 `substr(path,1,length(?1))=?1 AND substr(path,length(?1)+1,1) IN ('/','\')` — `src-tauri/src/scanner.rs` — 验收 F5
- [ ] **T0.2** 单测：临时目录建 `Photos` 与 `Photos2` 两个兄弟目录，各 1 个文件入 `files`，对 `Photos` 标缺失后断言 `Photos2` 的文件 `is_missing` 仍为 0 — `scanner.rs` 内 — 依赖 T0.1 — 验收 F5
- [ ] **T0.3** 单测：路径含 `_` 与 `%` 的根目录（如 `C:\My_Photos`），断言不会误伤 `C:\MyXPhotos` — `scanner.rs` 内 — 依赖 T0.1 — 验收 F5
- [ ] **T0.4** 迁移 0005：**先** `EXPLAIN QUERY PLAN` 确认现有隐式唯一索引是否已覆盖；确实需要才加 `idx_files_path_mtime`，并注册迁移常量 + `SCHEMA_VERSION=5` + 迁移单测 — `migrations/0005_*.sql`、`db.rs` — 验收（性能）

## 阶段 1 · 纯逻辑（不接 notify，可单测）

- [ ] **T1.1** `PendingOp` + `normalize(EventKind, &[PathBuf])`：实现 `DESIGN.md` §3.1 表格的每一行 — `src-tauri/src/watcher.rs`、`lib.rs`（`mod watcher;`） — 验收 F2
- [ ] **T1.2** 单测：`DESIGN.md` §3.1 每一行一个用例（含 `Access` 丢弃、`Rename::Both` 拆两条、`Other` → `ScanDir`） — `watcher.rs` 内 — 依赖 T1.1 — 验收 F2
- [ ] **T1.3** 防抖合并器（独立结构体 `Debouncer`，不依赖线程）：`push(path, op)` + `tick(now) -> Option<Batch>`；`ScanDir` 出现时清空整批 — `watcher.rs` — 依赖 T1.1 — 验收 F2
- [ ] **T1.4** 单测：注入时间序列（0ms 事件 A、100ms 事件 A'、799ms 事件 B、800ms tick），断言合并结果与 `A'` 覆盖 `A` — `watcher.rs` 内 — 依赖 T1.3 — 验收 F2

## 阶段 2 · 接 notify

- [ ] **T2.1** `WatchHandle` + worker 线程 + `recv_timeout` 主循环；**watcher 本体必须存进 handle**（drop 即停监听） — `watcher.rs` — 依赖 T1.4 — 验收 F1
- [ ] **T2.2** `flush(batch)`：`Upsert` → `scanner::index_one`；`Delete` → `mark_one_missing`；`ScanDir` → `scan_root_with_excludes`；用独立连接 `open_scan_conn` — `watcher.rs` — 依赖 T2.1 — 验收 F1/F3
- [ ] **T2.3** `index_one` 从私有改 `pub(crate)`（**复用，不复制逻辑**） — `scanner.rs` — 依赖 T2.2 — 验收 F1
- [ ] **T2.4** 建 watch 前复用 `scan_root_with_excludes` 的排除列表（含 `thumb_dir`），否则缩略图自触发成死循环 — `watcher.rs` — 依赖 T2.1 — 验收 F7
- [ ] **T2.5** `catch_unwind` 包住 flush；panic 后重建 worker 并触发一次 `ScanDir` — `watcher.rs` — 依赖 T2.2 — 验收 F6
- [ ] **T2.6** `watch-progress` 事件（每次 flush 后发一次） — `watcher.rs` — 依赖 T2.2 — 契约 §4.1

## 阶段 3 · 降级与恢复

- [ ] **T3.1** UNC 路径（`\\` 前缀）改走 `PollWatcher`（间隔取 `settings.watch.poll_interval_s`，默认 60s） — `watcher.rs` — 依赖 T2.1 — 验收 F9
- [ ] **T3.2** 离线检测与恢复：每 30s 探测 `degraded` 根，恢复后重建 watch + `ScanDir` — `watcher.rs` — 依赖 T3.1 — 验收 F6
- [ ] **T3.3** 事件风暴保护：>500 事件/秒持续 5s → 升级 `ScanDir` + 暂停该根 30s — `watcher.rs` — 依赖 T2.2 — 验收 F7

## 阶段 4 · 命令与状态

- [ ] **T4.1** `AppState` 加 `watch: Mutex<Option<WatchHandle>>`；5 个命令 `watch_status`(sync) / `watch_start` / `watch_stop` / `watch_rescan` / `watch_set_autostart` — `commands.rs`、`lib.rs` — 依赖 T2.6 — 契约 §1
- [ ] **T4.2** 启动时按 `settings.watch.enabled`（默认 true）自动 `watch_start` — `lib.rs` — 依赖 T4.1 — 验收 F8
- [ ] **T4.3** 与 P0-1 打通：flush 里新增照片后调 `jobs::enqueue_missing(Embed / Ocr)`；`Face` **仅当** `settings.face_enabled=true` 才入队，否则静默跳过（见 DESIGN §3.3）。单测：造 `face_enabled=false` 的库，拷入新图后断言 `jobs WHERE kind='face'` 为 0 — `watcher.rs` — 依赖 T4.1、L2 的公开读设置入口、P0-1 的 T1.2 — 验收 F1/F10

## 阶段 5 · 前端

- [ ] **T5.1** 状态栏监听状态：「监听中 · N 个目录」/「已暂停」/ 降级黄标（hover 显示 `degraded` 路径） — `src/App.vue` — 依赖 T4.1 — 验收 F6
- [ ] **T5.2** 设置里加「自动监听目录变化」开关，接 `watch_set_autostart` — `src/App.vue` — 依赖 T4.1 — 契约 §5
- [ ] **T5.3** 订阅 `watch-progress`：轻提示「刚刚更新 12 张」，若当前在列表顶部则刷新第一页 — `src/App.vue` — 依赖 T2.6、P0-4 的 T4.1 — 验收 F1

## 阶段 6 · 验收与收尾

- [ ] **T6.1** 按 [`TESTPLAN.md`](./TESTPLAN.md) 跑 F1–F9，逐条留证据 — 依赖全部 — 验收 F1–F9
- [ ] **T6.2** 跑四条 DoD 命令，输出贴入「完成记录」 — 依赖 T6.1
- [ ] **T6.3** 更新 `STATUS.md`；`SPEC.md` 状态改「已验收」并补充「已知限制」（映射盘不可靠、应用未运行期间的变化靠启动对账）；同步 `specs/README.md` — 依赖 T6.2

---

## 验收映射

| 验收编号 | 标准摘要 | 对应任务 | 证据位置 |
|---|---|---|---|
| F1 | 拷 1 张新图 ≤3s 内 `photos` +1 | T2.1–T2.3、T4.3、T5.3 | TC-F1（真机） |
| F2 | 拷 500 张 `index_one` 调用 = 500，批次 ≤10 | T1.1–T1.4 | `watcher::tests::debounce_*` + TC-F2 |
| F3 | 删 1 张 → `is_missing=1` 且 `photos` 行仍在；放回后回 0 | T2.2 | TC-F3（真机） |
| F4 | 改名后 `photos` 计数与 `photo_id` 都不变 | T2.2（Rename 折 Delete+Upsert） | TC-F4（真机） |
| F5 | 兄弟目录不被误标缺失 | T0.1–T0.3 | `scanner::tests::mark_missing_*` |
| F6 | 目录离线不 panic；恢复后自动补扫 | T2.5、T3.2、T5.1 | TC-F6（真机） |
| F7 | 拷 3000 张期间 `list_photos` < 100ms | T2.4、T3.3、T5.3 | TC-F7（CDP 计时） |
| F8 | `watch_start` 三次不累积 | T4.1、T4.2 | `commands::tests::watch_start_is_idempotent` |
| F9 | 轮询根改 mtime 后 ≤90s 被发现 | T3.1 | TC-F9（真机） |

---

## 完成记录

### 阶段 0（独立 bug 修复）

```
（待填）
```

### 阶段 1（纯逻辑）

```
（待填）
```

### 阶段 2–3

```
（待填）
```

### 阶段 4–6

```
（待填）
```

### 最终 DoD

```
（待填）
```
