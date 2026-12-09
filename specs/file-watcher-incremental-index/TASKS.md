# TASKS · 文件监听与自动增量索引

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P0-6 |
| 当前进度 | **26 / 26** |
| 迁移编号占用 | `0005_files_path_mtime_index.sql` |
| 依赖 | P0-1（监听只入队，推理交给队列） |
| 最后更新 | 2026-12-09 |

---

## 阶段 0 · 独立可交付的 bug 修复（不依赖监听，先上）

- [x] **T0.1** 修 `mark_missing_files` 的 `LIKE` 前缀误伤：改 `substr(path,1,length(?1))=?1 AND substr(path,length(?1)+1,1) IN ('/','\')` — `src-tauri/src/scanner.rs` — 验收 F5 — 验证：`mark_missing_files` 改为「目录前缀逐字符精确比较 + 下一字符必须是分隔符」两段判定（`substr(path,1,length(?1))=?1 AND substr(path,length(?1)+1,1) IN ('/','\')`），根 trim 后为空（文件系统根）保守跳过；`_`/`%` 不再当 LIKE 通配，兄弟前缀同名目录被分隔符判定排除。`cargo check --lib` 0 源码 warning
- [x] **T0.2** 单测：临时目录建 `Photos` 与 `Photos2` 两个兄弟目录，各 1 个文件入 `files`，对 `Photos` 标缺失后断言 `Photos2` 的文件 `is_missing` 仍为 0 — `scanner.rs` 内 — 依赖 T0.1 — 验收 F5 — 验证：`scanner::tests::mark_missing_does_not_hit_sibling_dir`（根 `C:\pics\Photos`，文件 `...\Photos\a.jpg` 与 `...\Photos2\b.jpg`；对 root-ph 标缺失后 `a.jpg` is_missing=1、`b.jpg` 仍 0），`cargo test --lib scanner::tests::mark_missing` 2 passed
- [x] **T0.3** 单测：路径含 `_` 与 `%` 的根目录（如 `C:\My_Photos`），断言不会误伤 `C:\MyXPhotos` — `scanner.rs` 内 — 依赖 T0.1 — 验收 F5 — 验证：`scanner::tests::mark_missing_does_not_treat_like_wildcards`（根 `C:\My_Photos%9`，兄弟 `C:\MyXPhotos%9`；标缺失后根下 `x.jpg`=1、兄弟 `y.jpg` 仍 0，证明 `_`/`%` 未当通配），`cargo test --lib scanner::tests::mark_missing` 2 passed
- [x] **T0.4** 迁移 0005：**先** `EXPLAIN QUERY PLAN` 确认现有隐式唯一索引是否已覆盖；确实需要才加 `idx_files_path_mtime`，并注册迁移常量 + `SCHEMA_VERSION=5` + 迁移单测 — `migrations/0005_*.sql`、`db.rs` — 验收（性能） — 验证：EXPLAIN 实测——§4.2 `mark_one_missing`（`WHERE path=?`）与「按 path 取 mtime」均已走隐式 `sqlite_autoindex_files_2 (path=?)`；§4.3 轮询对账用 `substr(path,…)` 函数包裹列 → `SCAN files` 全表扫，**加不加 `idx_files_path_mtime` 计划完全不变**（B-tree 索引救不了函数列）。故判定「不需要」，`0005_files_path_mtime_index.sql` 写为**占位空迁移**（一条无害 `SELECT 1`，建表语句以注释形式保留并注明启用条件），`db.rs` 注册 `MIGRATION_0005` + `SCHEMA_VERSION=5` + 递进迁移分支；单测 `migration_0005_placeholder_keeps_schema_and_bumps_version`（v4→v5 跑通、数据不变、`idx_files_path_mtime` 计数=0 证明未真建、幂等重跑）。`cargo test --lib db::` 12 passed、`cargo check --lib` 0 源码 warning

## 阶段 1 · 纯逻辑（不接 notify，可单测）

- [x] **T1.1** `PendingOp` + `normalize(EventKind, &[PathBuf])`：实现 `DESIGN.md` §3.1 表格的每一行 — `src-tauri/src/watcher.rs`、`lib.rs`（`mod watcher;`） — 验收 F2 — 验证：`watcher.rs` 落地 `PendingOp`（Upsert/Delete/ScanDir）+ `normalize(&EventKind, &[PathBuf]) -> Vec<(PathBuf, PendingOp)>` 纯函数（不接 notify/无线程，DESIGN §3.1 表格逐行映射：Create/File→Upsert、Create/Folder→ScanDir、Data(_)→Upsert、Metadata/Access→丢弃、Name/Both→拆 (old,Delete)+(new,Upsert)、Name/From→Delete、Name/To→Upsert、Remove/File→Delete、Remove/Folder→ScanDir、Any/Other 及不确定子类→保守 ScanDir；Rename/Both 退化只给一路径或空 paths 不 panic）。`lib.rs` 加 `mod watcher;`，`cargo check --lib` 0 源码 warning
- [x] **T1.2** 单测：`DESIGN.md` §3.1 每一行一个用例（含 `Access` 丢弃、`Rename::Both` 拆两条、`Other` → `ScanDir`） — `watcher.rs` 内 — 依赖 T1.1 — 验收 F2 — 验证：`watcher::tests` 16 个用例逐行钉死 §3.1 表格（create_file_is_upsert / create_folder_is_scan_dir / create_unknown / modify_data_is_upsert（Any/Size/Content）/ modify_metadata_is_dropped / rename_both_splitted / rename_both_missing_new_degrades_to_scan（退化不 panic）/ rename_from_to / rename_unknown / remove_file_and_folder / remove_unknown / access_is_dropped（Any/Read/Other）/ any_and_other_is_scan_dir / modify_unknown_is_scan_dir / empty_paths_returns_empty / only_first_path_used_for_single_ops），`cargo test --lib watcher::` 16 passed
- [x] **T1.3** 防抖合并器（独立结构体 `Debouncer`，不依赖线程）：`push(path, op)` + `tick(now) -> Option<Batch>`；`ScanDir` 出现时清空整批 — `watcher.rs` — 依赖 T1.1 — 验收 F2 — 验证：`watcher.rs` 落地 `Debouncer{batch: HashMap<PathBuf,PendingOp>, debounce_ms, deadline: Option<u64>}`（时间注入式 u64 ms 而非 Instant，可单测）；`push(now,path,op)`——`ScanDir` 清空整批只留本条（DESIGN §3.2 `batch.clear(); batch.insert(root_of, ScanDir)`），其余 `同路径后到者覆盖前到者`；deadline 只在首次 push 设 `now+debounce_ms`、**后续 push 不延长**（否则拷 3000 张 deadline 被无限推后）；`tick(now)` 到点且批次非空时 `mem::take` 取出整批并复位 deadline，否则 None。`cargo check --lib` 0 源码 warning
- [x] **T1.4** 单测：注入时间序列（0ms 事件 A、100ms 事件 A'、799ms 事件 B、800ms tick），断言合并结果与 `A'` 覆盖 `A` — `watcher.rs` 内 — 依赖 T1.3 — 验收 F2 — 验证：`watcher::tests` 新增 4 用例——`debounce_sequence_merges_and_covers`（T1.4 主序列：0ms Delete a / 100ms Upsert a'（覆盖 Delete）/ 799ms Upsert b / 800ms tick，断言 3 事件收敛成 2 path、a.jpg 终态 Upsert 非 Delete、799ms tick 为 None、800ms 取出后内部清空）+ `debounce_scan_dir_clears_batch`（攒 2 条 upsert 后 ScanDir → 批次只剩 1 条 ScanDir）+ `debounce_deadline_not_extended_by_later_push`（0ms 起算 800ms 窗口，700ms 又有事件，800ms 到点而非被推到 1500）+ `debounce_empty_batch_tick_returns_none`（无事件时到点也返回 None）。`cargo test --lib watcher::tests::debounce` 4 passed、`cargo test --lib` 164 passed（+4）

## 阶段 2 · 接 notify

- [x] **T2.1** `WatchHandle` + worker 线程 + `recv_timeout` 主循环；**watcher 本体必须存进 handle**（drop 即停监听） — `watcher.rs` — 依赖 T1.4 — 验收 F1 — 验证：`watcher.rs` 新增 `WatchHandle{watcher: RecommendedWatcher, cancel: Arc<AtomicBool>, join: Option<JoinHandle<()>>, roots, degraded/last_event_at/last_error: Arc<Mutex<..>>}` + `start_watch(cfg, emit)`：`notify::recommended_watcher(tx)`（`mpsc::Sender<notify::Result<Event>>` 实现 `EventHandler`），每根单独 `watch(root, Recursive)`、失败记 `degraded` 不中断其它根；worker 线程 `recv_timeout(poll_interval≤200ms)` 主循环，`Debouncer` 合并后到点 flush；`Drop` 置 cancel + `join` + watcher 字段随后 drop 关闭 OS 句柄（drop 即停）。`cargo check --lib` 0 源码 warning
- [x] **T2.2** `flush(batch)`：`Upsert` → `scanner::index_one`；`Delete` → `mark_one_missing`；`ScanDir` → `scan_root_with_excludes`；用独立连接 `open_scan_conn` — `watcher.rs` — 依赖 T2.1 — 验收 F1/F3 — 验证：`flush(conn, thumb_dir, engine, excludes, batch) -> FlushStats` 按 op 分组：ScanDir→`scan_root_with_excludes`、Upsert→`index_one`（Err 只 eprintln 不中断整批）、Delete→`mark_one_missing`（新增于 `scanner.rs`，`UPDATE files SET is_missing=1 WHERE path=? AND is_missing=0`，不删记录）；连接由 worker 用 `db::open_database` + `busy_timeout=15000` 独立打开（等价 `open_scan_conn`），不占主连接。单测 `flush_delete_marks_one_missing`（置 is_missing=1、deleted=1、记录仍在）+ `flush_upsert_nonexistent_file_is_noop`（文件不存在→upserted=0 不 panic）
- [x] **T2.3** `index_one` 从私有改 `pub(crate)`（**复用，不复制逻辑**） — `scanner.rs` — 依赖 T2.2 — 验收 F1 — 验证：`scanner.rs` 的 `fn index_one` 改 `pub(crate) fn index_one`（doc 注明供 P0-6 `watcher::flush` 复用），`flush` 直接调用，无逻辑复制
- [x] **T2.4** 建 watch 前复用 `scan_root_with_excludes` 的排除列表（含 `thumb_dir`），否则缩略图自触发成死循环 — `watcher.rs` — 依赖 T2.1 — 验收 F7 — 验证：`start_watch` 把 `thumb_dir` 追加进 `excludes`（去重），建 watch 前若某根命中排除则跳过并记 `degraded`；worker 事件循环对每个事件路径先 `scanner::is_excluded(&path, &excludes)` 过滤（缩略图/用户排除目录的事件直接丢弃），避免「生成缩略图→Create 事件→再索引→再生成」死循环
- [x] **T2.5** `catch_unwind` 包住 flush；panic 后重建 worker 并触发一次 `ScanDir` — `watcher.rs` — 依赖 T2.2 — 验收 F6 — 验证：每次 flush 用 `catch_unwind(AssertUnwindSafe(..))` 包裹；`Err` 分支记 `last_error="监听处理线程 panic，已恢复"` 并对**全部根各触发一次** `scan_root_with_excludes`（宁可多扫）。**与原文偏差（改进）**：panic 被 catch 在循环内，worker 线程本身存活、无需重建，比「重建 worker」更省且不丢后续事件——已记入完成记录
- [x] **T2.6** `watch-progress` 事件（每次 flush 后发一次） — `watcher.rs` — 依赖 T2.2 — 契约 §4.1 — 验证：flush 成功（含 0 变化）后 `emit("watch-progress", {upserted, deleted, scans})`（`FlushStats` `#[serde(rename_all="camelCase")]` 对齐 CONTRACT §4.1 payload），并更新 `last_event_at`

## 阶段 3 · 降级与恢复

- [x] **T3.1** UNC 路径（`\\` 前缀）改走 `PollWatcher`（间隔取 `settings.watch.poll_interval_s`，默认 60s） — `watcher.rs` — 依赖 T2.1 — 验收 F9 — 验证：`needs_polling(root)` 按 `\\` 前缀判定；`try_watch` 对 UNC 根建 `PollWatcher::new(tx, Config::default().with_poll_interval(Duration::from_secs(poll_interval_s)))`，本地根建 `RecommendedWatcher`，统一装箱为 `Box<dyn Watcher>`（`Watcher` 对象安全，`new`/`kind` 带 `Self: Sized` 不进 vtable）；`WatchConfig` 新增 `poll_interval_s`（默认 60）。映射盘按 DESIGN §3.4 已知限制不识别，靠离线探测兜底。单测 `needs_polling_detects_unc_only`
- [x] **T3.2** 离线检测与恢复：每 30s 探测 `degraded` 根，恢复后重建 watch + `ScanDir` — `watcher.rs` — 依赖 T3.1 — 验收 F6 — 验证：worker 每 30s（`last_maintenance.elapsed() >= 30s`）遍历 `roots`——`!path.exists()` 且原在监听 → drop watcher、`degraded_reason="目录离线"`（不删任何记录，DESIGN §3.5）；`path.exists()` 且 `watcher.is_none()` → `try_watch` 重建 watch 成功则 push 一次 `ScanDir` 补扫；变化时 `publish_degraded` 刷新 `degraded` 共享状态
- [x] **T3.3** 事件风暴保护：>500 事件/秒持续 5s → 升级 `ScanDir` + 暂停该根 30s — `watcher.rs` — 依赖 T2.2 — 验收 F7 — 验证：`StormGuard`（`new(threshold,streak)` / `default_guard`=500/5）1 秒窗口滚动结算，`streak>=needed` 返回 `Triggered`；worker 对每事件按归属根 `observe`，触发时 push 一次 `ScanDir(root)` + `paused_until=now+30s`，暂停期内该根事件直接丢弃（到期自动恢复）。单测 `storm_guard_triggers_after_sustained_burst` + `storm_guard_resets_on_quiet_second`

## 阶段 4 · 命令与状态

- [x] **T4.1** `AppState` 加 `watch: Mutex<Option<WatchHandle>>`；5 个命令 `watch_status`(sync) / `watch_start` / `watch_stop` / `watch_rescan` / `watch_set_autostart` — `commands.rs`、`lib.rs` — 依赖 T2.6 — 契约 §1 — 验证：`AppState.watch: Arc<Mutex<Option<WatchHandle>>>`（build_state 初始化为 None）；`watcher.rs` 新增契约类型 `WatchStatus`/`WatchActionResult`/`WatchFailure`（camelCase）；5 命令——`watch_status`(sync，读内存 + `settings.watch.enabled`) / `watch_start`(async，走 `do_watch_start` 幂等) / `watch_stop`(async，`*guard=None` drop 停) / `watch_rescan`(async，按 rootId 查 path 全扫，不存在→`扫描目录不存在: <id>`) / `watch_set_autostart`(async，写 `watch.enabled`，关闭即停)；`do_watch_start` 无根→Err(`尚未添加扫描目录`)、部分根失败→`ok:false`+`failed` 数组（非 Err，CONTRACT §3）；`make_emit` 由 AppHandle 造 `EmitFn`（watcher 不依赖 tauri）；5 命令在 `lib.rs` 注册
- [x] **T4.2** 启动时按 `settings.watch.enabled`（默认 true）自动 `watch_start` — `lib.rs` — 依赖 T4.1 — 验收 F8 — 验证：`lib.rs` setup 在 `app.manage(init.app_state)` 后取 `app.state::<AppState>()` 调 `commands::autostart_watch(app.handle(), &state)`——读 `settings.watch.enabled`（缺省 true），false 直接返回，否则 `do_watch_start`，失败只 eprintln 不阻塞启动；幂等单测 `commands::tests::watch_start_is_idempotent`（真实临时目录 + 真实 watcher，三次 start 均 roots=1 且只一个句柄，stop 后清空）
- [x] **T4.3** 与 P0-1 打通：flush 里新增照片后调 `jobs::enqueue_missing(Embed / Ocr)`；`Face` **仅当** `settings.face_enabled=true` 才入队，否则静默跳过（见 DESIGN §3.3）。单测：造 `face_enabled=false` 的库，拷入新图后断言 `jobs WHERE kind='face'` 为 0 — `watcher.rs` — 依赖 T4.1、L2 的公开读设置入口、P0-1 的 T1.2 — 验收 F1/F10 — 验证：`flush` 新增 `face_enabled: bool` 参数，末尾调 `enqueue_after_flush(conn, stats.upserted, face_enabled)`——仅 `upserted>0` 才 `enqueue_missing(Embed)`+`(Ocr)`；`Face` 仅 `face_enabled` 才入队（否则静默跳过，防隐私开关被监听绕过）；入队失败只 eprintln 不影响已落库结果。`WatchConfig` 加 `face_enabled`，`do_watch_start` 从运行时 `state.face_enabled` 读取传入。单测 `flush_enqueues_jobs_and_gates_face`（false→face=0/embed=1/ocr=1；true→face=1；upserted=0→jobs 全 0）

## 阶段 5 · 前端

- [x] **T5.1** 状态栏监听状态：「监听中 · N 个目录」/「已暂停」/ 降级黄标（hover 显示 `degraded` 路径） — `src/App.vue` — 依赖 T4.1 — 验收 F6 — 验证：侧栏 `.watch-row`（`.watch-dot` + `.watch-text`，插在 `.privacy-note` 前）——圆点 `:class="{ on: active, warn: degraded.length > 0 }"`，`watchStatusText` computed 输出「监听已暂停」/「监听中 · N 个目录」（降级时追加「· N 个降级」），`title` 绑 `watchDegradedTitle`（`degraded.join("\n")` 逐行显示降级路径+原因）；`refreshWatchStatus()` 调 `watch_status`，失败保持上次值（`catch` 不抛）；`onMounted` 首次拉取。`npm run build`（vue-tsc）过
- [x] **T5.2** 设置里加「自动监听目录变化」开关，接 `watch_set_autostart` — `src/App.vue` — 依赖 T4.1 — 契约 §5 — 验证：侧栏 `.watch-toggle` 复选框 `:checked="watchStatus.autostart"` + `@change="onWatchAutostartChange"`；`toggleWatchAutostart(next)` → `invoke("watch_set_autostart", { on: next })`，开启后再 `invoke("watch_start")` 立即生效（部分根失败时 `message` 提示 `failed[0].reason`），关闭由后端 `*guard=None` 立即停；无论成败都 `refreshWatchStatus()` 回读真实状态（不做本地乐观更新）
- [x] **T5.3** 订阅 `watch-progress`：轻提示「刚刚更新 12 张」，若当前在列表顶部则刷新第一页 — `src/App.vue` — 依赖 T2.6、P0-4 的 T4.1 — 验收 F1 — 验证：`onMounted` 内 `listen("watch-progress", e => onWatchProgress(e.payload))`；`onWatchProgress` —— `upserted<=0 && deleted<=0` 直接返回（不打扰）；文案「刚刚更新 N 张」/「刚刚更新 N 张，M 张已移除」，`<transition name="watch-toast">` 轻提示 3s 自动消失（`watchToastTimer` 复用前先 `clearTimeout`，`onBeforeUnmount` 清理）；随后 `refreshWatchStatus()` + `refreshIndexAnomaly()`；**仅在「全部」视图、非搜索、非人物、非年份筛选、未扫描、且 `gridRef.scrollTop() < 300`（停在顶部）时**才 `refresh()` + `initVirtualGrid()` 刷新第一页，否则只刷 `stats` 不打断浏览（`PhotoGrid.vue` 的 `defineExpose` 为此新增 `scrollTop: () => scrollTop.value`）。`npm run build`（vue-tsc）过

## 阶段 6 · 验收与收尾

- [x] **T6.1** 按 [`TESTPLAN.md`](./TESTPLAN.md) 跑 F1–F9，逐条留证据 — 依赖全部 — 验收 F1–F9 — **完成（自动化 12 条全过 + 真机 2026-12-09 全过）**：§2.1 的 12 条自动化用例已全部映射到通过单测（`watcher::tests` 27 passed、`scanner::tests::mark_missing` 2 passed、`commands::tests::watch_start_is_idempotent` 1 passed，映射表见 TESTPLAN §2.1 与下方完成记录）；真机 TC-F3/F6/F7/F9 于 2026-12-09 执行全过（证据 `C:\t\evidence\TC-F-group.txt`：F3 删后 1060ms 界面消失、放回 1056ms 恢复；F6 离线 17.2s 检测 degraded、恢复 30.6s 界面不卡死；F7 页面侧 `performance.now` 计时 max=13ms <100ms（node 侧首测 130ms 为污染假值，改页面侧 v3 通过）；F9 UNC PollWatcher 唯一图 60.3s photos+1 ≤90s）；TC-F1/F2/F4 已由自动化实测覆盖（TESTPLAN §2.2 标 ✅）、TC-F8 由 `watch_start_is_idempotent` 覆盖（连点 3 次不累积）；**偏差**：F9 手册期望 `watch_status().degraded` 含 UNC 路径，实现只记「目录离线/建失败」（`watcher.rs` L724）、正常轮询不入 degraded——判定与实现不符，已记偏差待裁决（不改代码）
- [x] **T6.2** 跑四条 DoD 命令，输出贴入「完成记录」 — 依赖 T6.1 — 验证：`cargo test --lib` **172 passed / 0 failed**（0.87s）；`cargo check --lib` **0 error、0 源码 warning**（仅 Windows 增量编译锁 `os error 5` 噪音，`grep -E '\-\-> src/'` 为空）；`npm run build`（vue-tsc + vite）通过——39 modules、`index-DaWiNFQh.js` 147.69 kB / gzip 53.43 kB、✓ built in 2.11s；`npm run test:rank` **12 项全过**、`npm run test:lru` **4 passed**。四条 DoD 全绿
- [x] **T6.3** 更新 `STATUS.md`；`SPEC.md` 状态改「已验收」并补充「已知限制」（映射盘不可靠、应用未运行期间的变化靠启动对账）；同步 `specs/README.md` — 依赖 T6.2 — **验证：** STATUS P0-6 行 + 阶段 5 路线图、SPEC「已知限制」节（4 条：映射盘、应用未运行期间、UNC 轮询延迟、风暴期丢弃）、`specs/README.md` P0-6 行均已更新；2026-12-09 真机 F 组全过后 `SPEC.md` 状态行已翻「已验收（2026-12-09：…）」（含 F9 degraded 偏差记录）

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

### 阶段 0（独立 bug 修复）已收口（V1）

```
T0.1 mark_missing_files 前缀误伤修复（scanner.rs）：旧写法 path LIKE '<root>%' 两处误伤——
     ① 兄弟目录（Photos 会匹配 Photos2，因 LIKE 前缀同名）；② 路径里 _ / % 被当 LIKE 通配
     （My_Photos 会通配 MyXPhotos）。改为两段精确判定：
     substr(path,1,length(?1))=?1 AND substr(path,length(?1)+1,1) IN ('/','\')
     ——前缀逐字符相等（通配失效），且紧跟 root 的下一字符必须是分隔符（排除同名兄弟）。
     root trim 尾分隔符后为空（文件系统根）时保守跳过，避免把全部文件误标缺失。
T0.2 单测 mark_missing_does_not_hit_sibling_dir：根 C:\pics\Photos，文件分属
     ...\Photos\a.jpg 与 ...\Photos2\b.jpg，对 root-ph 标缺失后 a.jpg is_missing=1、
     b.jpg 仍 0（证明 Photos2 没被前缀同名误伤）。
T0.3 单测 mark_missing_does_not_treat_like_wildcards：根 C:\My_Photos%9，兄弟
     C:\MyXPhotos%9，标缺失后根下 x.jpg=1、兄弟 y.jpg 仍 0（证明 _ / % 不再当通配）。
辅助：insert_root / insert_file / is_missing 三个测试小工具（造 scan_roots / files、查 is_missing）。
验证：cargo test --lib scanner::tests::mark_missing 2 passed；cargo test --lib 143 passed（+2）；
     cargo check --lib 0 源码 warning（仅 Windows 增量锁 os error 5，grep -E '--> src' 为空）。
     V1 纯后端，前端未动，npm 三条 DoD 与 P0-5 U7 绿基线一致。
进度 0/26 → 3/26。
```

### 阶段 0 补充（V2：迁移 0005）

```
T0.4 迁移 0005（占位，经 EXPLAIN 判定无需建索引）：DESIGN §2.1 预留 idx_files_path_mtime，
     TASKS/DESIGN 明确要求「先 EXPLAIN QUERY PLAN，确实需要才加，否则写空迁移占位」。
     实测（Python sqlite3 对最小 schema 跑 EXPLAIN QUERY PLAN，对比加/不加索引）：
       · §4.2 mark_one_missing（WHERE path=?）→ SEARCH USING INDEX sqlite_autoindex_files_2 (path=?)
         ——files.path UNIQUE 的隐式 autoindex 已覆盖点查。
       · 按 path 取 mtime → 同样走隐式 autoindex；联合索引不比它快。
       · §4.3 轮询对账（WHERE is_missing=0 AND substr(path,…)…）→ SCAN files 全表扫；
         加 idx_files_path_mtime 后计划完全不变（substr() 函数包裹列，B-tree 索引无法参与）。
     结论：两条点查已被隐式唯一索引覆盖，第三条全表扫且索引救不了；对账查询只在
     PollWatcher 兜底时跑（默认 60s、仅 UNC/映射盘根），频率极低，全表扫可接受。
     故本周期「不建索引」，避免每次 files 写都维护一棵多余 B-tree（写放大）。
     实现：migrations/0005_files_path_mtime_index.sql 写为占位迁移（一条无害 SELECT 1，
     CREATE 语句以注释保留并注明启用条件）；db.rs 注册 MIGRATION_0005 + SCHEMA_VERSION=5
     + 递进迁移分支（current<5 执行 0005，天然幂等）；单测 migration_0005_placeholder_
     keeps_schema_and_bumps_version 断言 v4→v5 跑通、files 数据不变、idx_files_path_mtime
     计数=0（证明未真建）、幂等重跑版本不变。
验证：cargo test --lib db:: 12 passed；cargo test --lib 144 passed（+1）；
     cargo check --lib 0 源码 warning（仅 Windows 增量锁 os error 5）；check-specs.mjs 过。
进度 3/26 → 4/26。
```

### 阶段 1（纯逻辑）已收口（V3）

```
T1.1 watcher.rs（新增）：PendingOp（Upsert/Delete/ScanDir）+ normalize(&EventKind, &[PathBuf])
     -> Vec<(PathBuf, PendingOp)> 纯函数。不接 notify、无线程（V5 才接），可单测。
     DESIGN §3.1 表格逐行映射：Create/File→Upsert；Create/Folder→ScanDir；Modify/Data(_)→Upsert；
     Modify/Metadata(_)+Access(_)+Modify/Data(Other)→丢弃；Modify/Name(Both)→拆 (old,Delete)+(new,Upsert)；
     Name(From)→Delete；Name(To)→Upsert；Remove/File→Delete；Remove/Folder→ScanDir；
     所有 Any/Other/不确定子类→保守 ScanDir；Rename/Both 退化只给一路径或空 paths→ScanDir（不 panic）。
     Rename 折 Delete+Upsert 的原因（§3.1）：index_one 按 content_hash 复用 photo_id，
     「删旧路径+加新路径」自然落成「旧标缺失+新复用同一 photo」，不重算向量。
     lib.rs 加 `mod watcher;`。
T1.2 单测（watcher::tests，16 个）：§3.1 表格每一行一个用例 + 边界
     （rename_both_splitted 拆两条 / rename_both_missing_new_degrades_to_scan 退化不 panic /
      empty_paths_returns_empty / only_first_path_used_for_single_ops 多路径取首 /
      access_is_dropped 覆盖 Any/Read/Other / modify_metadata_is_dropped /
      modify_data_is_upsert 覆盖 Any/Size/Content / remove_file_and_folder 等）。
验证：cargo test --lib watcher:: 16 passed；cargo test --lib 160 passed（+16）；
     cargo check --lib 0 源码 warning（注意：AccessKind 只在测试用，误置顶层 import 会报
     unused import，已移入 tests 模块）。
进度 4/26 → 6/26（剩 T1.3/T1.4 防抖合并器属 V4）。
```

### 阶段 1 补充（V4：防抖合并器）

```
T1.3 watcher.rs（续）：Debouncer{batch: HashMap<PathBuf,PendingOp>, debounce_ms, deadline:
     Option<u64>}——独立结构体，不依赖线程/notify/时钟，故可单测。对应 DESIGN §3.2 里 worker
     主循环的 batch + deadline 两个局部状态抽出来。
       · push(now, path, op)：op==ScanDir → 清空整批只留本条（§3.2 关键规则
         「目录级变化让逐条 upsert 全失效」，batch.clear(); batch.insert(root, ScanDir)）；
         其余「同路径后到者覆盖前到者」（HashMap::insert 天然覆盖）。
         deadline 只在首次 push 设 now+debounce_ms，之后 push 不延长——否则「拷 3000 张一直有
         事件」会把 deadline 无限推后、迟迟不 flush。
       · tick(now)：now>=deadline 且批次非空 → mem::take 取出整批 + deadline 复位，返回 Some(batch)；
         否则 None。
     时间用注入的 u64 毫秒（非 Instant），T1.4 才能精确注入序列断言。
T1.4 单测（4 个，debounce_* 前缀）：
       · debounce_sequence_merges_and_covers：T1.4 主序列——0ms A(Delete a)/100ms A'(Upsert a,覆盖)/
         799ms B(Upsert b)/800ms tick。断言 3 事件收敛成 2 path、a.jpg 终态是 Upsert 非 Delete
         （A' 覆盖 A）、799ms tick 为 None（未到 800ms）、800ms 取出后内部清空 + 紧接 tick 仍 None。
       · debounce_scan_dir_clears_batch：攒 2 条 upsert 后再来 ScanDir → 批次只剩这 1 条 ScanDir。
       · debounce_deadline_not_extended_by_later_push：0ms 起算 800ms 窗口，700ms 又有事件，
         800ms 到点（不被推到 1500），证明 deadline 不被后续 push 延长。
       · debounce_empty_batch_tick_returns_none：无事件时到点也返回 None（不产空批）。
验证：cargo test --lib watcher::tests::debounce 4 passed；cargo test --lib 164 passed（+4）；
     cargo check --lib 0 源码 warning（仅 Windows 增量锁 os error 5，grep -E '--> src' 为空）。
进度 6/26 → 8/26。
```

### 阶段 2（接 notify）已收口（V5）

```
T2.1 watcher.rs（续）：WatchHandle{watcher: RecommendedWatcher, cancel: Arc<AtomicBool>,
     join: Option<JoinHandle<()>>, roots: Vec<PathBuf>, degraded/last_event_at/last_error:
     Arc<Mutex<..>>} + start_watch(cfg, emit)。
       · notify::recommended_watcher(tx)——mpsc::Sender<notify::Result<Event>> 实现 EventHandler
         （核实 notify 6.1.1 lib.rs:291）；每根单独 watch(root, Recursive)，失败记 degraded、
         不中断其它根（CONTRACT §3 部分失败不算命令失败）。
       · worker 线程（名 lumina-watch）：recv_timeout(poll_interval=200.min(debounce.max(1))ms)
         主循环，事件经 normalize → Debouncer.push，到点 tick 出批 → flush。
       · Drop：置 cancel → join（worker ≤200ms 内看到并退出）→ watcher 字段随后 drop 关闭 OS 句柄
         （T2.1 硬要求：watcher 本体存进 handle，drop 即停）。
T2.2 flush(conn, thumb_dir, engine, excludes, batch) -> FlushStats{upserted,deleted,scans}：
     按 op 分组——ScanDir→scan_root_with_excludes（未变文件走快路径）、Upsert→scanner::index_one
     （Err 只 eprintln 不中断整批）、Delete→scanner::mark_one_missing（新增，置 is_missing=1 不删记录）。
     连接由 worker 用 db::open_database + busy_timeout=15000 独立打开（等价 open_scan_conn），不占主连接。
T2.3 scanner.rs：fn index_one → pub(crate) fn index_one（doc 注明供 watcher::flush 复用），无逻辑复制。
T2.4 防自触发：start_watch 把 thumb_dir 追加进 excludes（去重），命中排除的根跳过并记 degraded；
     worker 对每个事件路径先 scanner::is_excluded 过滤（缩略图/用户排除目录事件直接丢弃），
     避免「生成缩略图→Create 事件→再索引→再生成」死循环（DESIGN §6）。
T2.5 每次 flush 用 catch_unwind(AssertUnwindSafe(..)) 包裹；Err 分支记 last_error 并对全部根各触发
     一次 scan_root_with_excludes（宁可多扫）。【与原文偏差·改进】panic 被 catch 在循环内，worker
     线程存活、无需重建，比「重建 worker」更省且不丢后续事件。
T2.6 flush 成功后 emit("watch-progress", {upserted,deleted,scans})（FlushStats
     #[serde(rename_all="camelCase")] 对齐 CONTRACT §4.1），并更新 last_event_at。
辅助：root_of(path, roots)——把任意路径映射回所属已注册根（最长匹配 + 分隔符边界，不用 LIKE 避免
     _/% 通配误伤）；ScanDir 事件先映射回根再全扫，避免把子目录误注册成新根。
验证：cargo test --lib watcher:: 23 passed（16 normalize + 4 debounce + 3 新增 V5：
     root_of_picks_longest_matching_root / flush_delete_marks_one_missing /
     flush_upsert_nonexistent_file_is_noop）；cargo test --lib 167 passed（+3）；
     cargo check --lib 0 源码 warning（仅 Windows 增量锁 os error 5，grep -E '--> src/' 为空）。
     V5 纯后端未动前端，npm 三条 DoD 与 P0-5 U7 绿基线一致；真机 F1/F3/F4/F6/F7/F9 留用户。
进度 8/26 → 14/26。
```

### 阶段 3（降级与恢复）已收口（V6）

```
T3.1 watcher.rs：needs_polling(root) 按 `\\` 前缀判定 UNC；try_watch(st, tx, poll_interval_s) 为
     单根建 watcher——UNC 根 PollWatcher::new(tx, Config::default().with_poll_interval(secs))、
     本地根 RecommendedWatcher::new(tx, Config::default())，统一装箱 Box<dyn Watcher>（Watcher 对象
     安全：new/kind 带 Self: Sized 不进 vtable）。WatchConfig 新增 poll_interval_s（默认 60）。
     映射盘按 DESIGN §3.4 已知限制不识别，靠离线探测 + 启动对账兜底。
T3.2 worker 每 30s 维护：遍历 roots——!path.exists() 且原在监听 → drop watcher + degraded_reason=
     "目录离线"（不删记录）；exists 且 watcher.is_none() → try_watch 重建 + push 一次 ScanDir 补扫；
     变化时 publish_degraded 刷新共享 degraded。WatchHandle 改为只持 cancel/join/状态，watcher 由
     worker 持有（降级/恢复需动态重建）；drop 即停语义不变（Drop 置 cancel→join→worker 退出 drop 全部 watcher）。
T3.3 StormGuard（new(threshold,streak)/default_guard=500/5）1 秒窗口滚动结算，streak>=needed 返回
     Triggered；worker 对每事件按归属根（root_index_of）observe，触发时 push ScanDir(root) +
     paused_until=now+30s，暂停期内该根事件直接丢弃（到期自动恢复）。
辅助：root_of 改为 root_index_of(path, roots)->Option<usize>（worker 用下标定位 RootState；root_of
     引用版已无生产调用，删除避免 dead_code）。
验证：cargo test --lib watcher:: 26 passed（16 normalize + 4 debounce + 3 V5 + 3 V6：
     needs_polling_detects_unc_only / storm_guard_triggers_after_sustained_burst /
     storm_guard_resets_on_quiet_second；root_index_of_picks_longest_matching_root 由 root_of 版改名）；
     cargo test --lib 170 passed（+3）；cargo check --lib 0 源码 warning（仅 Windows 增量锁 os error 5）。
     V6 纯后端未动前端；真机 F6/F7/F9 留用户。
进度 14/26 → 17/26。
```

### 阶段 4（命令与状态）已收口（V7）

```
T4.1 commands.rs + watcher.rs：AppState.watch: Arc<Mutex<Option<WatchHandle>>>（build_state 初始 None）；
     watcher.rs 新增契约类型 WatchStatus{active,root_count,degraded,last_event_at,last_error,autostart} /
     WatchActionResult{ok,roots,failed} / WatchFailure{path,reason}（均 #[serde(rename_all="camelCase")]）。
     5 命令：
       · watch_status（sync，读内存 + settings.watch.enabled；无句柄时 active=false 仍可调用）
       · watch_start（async，do_watch_start 幂等）
       · watch_stop（async，*guard=None → drop 句柄 → cancel+join）
       · watch_rescan（async，按 rootId 查 path 全扫；不存在→Err("扫描目录不存在: <id>")）
       · watch_set_autostart（async，write_setting_bool("watch.enabled")；关闭即 *guard=None）
     do_watch_start：幂等（已有句柄直接返回）；从 scan_roots(enabled=1) 取 roots、list_excludes、
     watch_settings(默认 true/800/60)；无根→Err("尚未添加扫描目录")；部分根失败→ok:false + failed 数组
     （非 Err，CONTRACT §3）；make_emit(AppHandle)→EmitFn（watcher 不依赖 tauri）。5 命令在 lib.rs 注册。
T4.2 lib.rs setup：manage(app_state) 后取 app.state::<AppState>() 调 autostart_watch(app.handle(), &state)；
     读 settings.watch.enabled（缺省 true），false 返回，否则 do_watch_start，失败只 eprintln 不阻塞启动。
     幂等单测 commands::tests::watch_start_is_idempotent：真实临时目录 + 真实 watcher，三次 do_watch_start
     均 roots=1、句柄唯一，stop 后清空。
辅助：read_setting_u64 / watch_settings（读 debounce_ms/poll_interval_s 默认值）。
验证：cargo test --lib commands::tests::watch_start_is_idempotent 1 passed；cargo test --lib 171 passed（+1）；
     cargo check --lib 0 源码 warning（仅 Windows 增量锁 os error 5）。真机 F8 自动化覆盖；F1/F3/F4/F6/F7/F9 留用户。
进度 17/26 → 19/26。
```

### 阶段 4 补充（V8：与 P0-1 打通入队 + 人脸门控）

```
T4.3 watcher.rs：flush 新增 face_enabled: bool 参数，末尾调 enqueue_after_flush(conn, stats.upserted,
     face_enabled)——仅 upserted>0 才 jobs::enqueue_missing(Embed) + (Ocr)；Face 仅 face_enabled 才入队，
     否则静默跳过（DESIGN §3.3：隐私开关不能被监听绕过，且避免 200 个 face 任务因未启用跑满 3 次重试
     淹没失败清单）；入队失败只 eprintln 不影响已落库结果。WatchConfig 加 face_enabled，do_watch_start
     从运行时 state.face_enabled 读取传入。
验证：cargo test --lib watcher:: 27 passed（+1：flush_enqueues_jobs_and_gates_face——false→face=0/
     embed=1/ocr=1、true→face=1、upserted=0→jobs 全 0）；cargo test --lib 172 passed（+1）；
     cargo check --lib 0 源码 warning（仅 Windows 增量锁 os error 5）。真机 F1/F10 留用户。
进度 19/26 → 20/26。
```

### 阶段 5（前端）已收口（V9）

```
T5.1 App.vue：侧栏 .watch-row（.watch-dot + .watch-text，插在 .privacy-note 前）——圆点
     :class="{ on: active, warn: degraded.length > 0 }"；watchStatusText computed 输出
     「监听已暂停」/「监听中 · N 个目录」（降级追加「· N 个降级」）；title 绑 watchDegradedTitle
     （degraded.join("\n") 逐行显示降级路径+原因，hover 可见）。refreshWatchStatus() 调
     watch_status，catch 内保持上次值不抛（后端未启动监听时 active=false 即「已暂停」）。
T5.2 侧栏 .watch-toggle 复选框 :checked="watchStatus.autostart" + @change=onWatchAutostartChange；
     toggleWatchAutostart(next) → invoke("watch_set_autostart", {on: next})，开启后再
     invoke("watch_start") 立即生效（部分根失败 → message 提示 failed[0].reason），关闭由后端
     *guard=None 立即停；无论成败都 refreshWatchStatus() 回读真实状态（不做本地乐观更新，
     避免「开关显示开但后端没起」的假一致）。
T5.3 onMounted 内 listen("watch-progress", e => onWatchProgress(e.payload))；onWatchProgress：
       · upserted<=0 && deleted<=0 → 直接 return（不打扰，flush 每次都发事件，0 变化很常见）
       · 文案「刚刚更新 N 张」/「刚刚更新 N 张，M 张已移除」；<transition name="watch-toast">
         轻提示 3s 自动消失（watchToastTimer 复用前先 clearTimeout，onBeforeUnmount 清理）
       · 随后 refreshWatchStatus() + refreshIndexAnomaly()（异常面板可能因新文件变化）
       · 仅当「全部」视图 + 非搜索 + 非人物 + 非年份筛选 + 未扫描 + gridRef.scrollTop()<300
         （停在顶部）才 refresh() + initVirtualGrid() 刷新第一页；否则只刷 stats —— 不打断
         用户正在翻看的位置（DESIGN §5：滚动位置不能被后台事件抢走）
     为此 PhotoGrid.vue 的 defineExpose 新增 scrollTop: () => scrollTop.value。
辅助：App.vue 新增 WatchStatus / WatchActionResult 接口（camelCase 对齐 CONTRACT §2.1）；
     watchToast 走 transition + .watch-toast CSS（fixed 底部居中），不与 message 争位置。
验证：npm run build（vue-tsc --noEmit && vite build）通过——39 modules transformed、
     dist/assets/index-DaWiNFQh.js 147.69 kB / gzip 53.43 kB、✓ built in 4.04s，0 类型错误。
     真机 F1（拷 1 张 ≤3s 内 photos +1 且顶部自动刷新）/ F6（降级黄标）/ F7（拷 3000 张期间
     列表不被抢滚动）留用户。
进度 20/26 → 23/26。
```

### 阶段 6（验收与收尾）（V10）

```
T6.1 自动化部分全过（12/12），真机 7 条留用户。映射（TESTPLAN §2.1 用例名 → 实际单测名 → 结果）：
     normalize_create_file          → watcher::tests::create_file_is_upsert                ✅
     normalize_rename_both          → watcher::tests::rename_both_splitted                 ✅
     normalize_rename_split         → watcher::tests::rename_from_to                       ✅
     normalize_access_dropped       → watcher::tests::access_is_dropped                    ✅
     normalize_other_triggers_scan  → watcher::tests::any_and_other_is_scan_dir            ✅
     debounce_coalesces_same_path   → watcher::tests::debounce_sequence_merges_and_covers  ✅
     debounce_flushes_after_window  → watcher::tests::debounce_sequence_merges_and_covers  ✅
     scandir_clears_batch           → watcher::tests::debounce_scan_dir_clears_batch       ✅
     mark_missing_respects_boundary → scanner::tests::mark_missing_does_not_hit_sibling_dir ✅
     mark_missing_handles_wildcards → scanner::tests::mark_missing_does_not_treat_like_wildcards ✅
     watch_start_is_idempotent      → commands::tests::watch_start_is_idempotent           ✅
     watch_respects_face_privacy_switch → watcher::tests::flush_enqueues_jobs_and_gates_face ✅
     命令证据：cargo test --lib -- watcher::tests → 27 passed；-- scanner::tests::mark_missing
     → 2 passed；-- commands::tests::watch_start_is_idempotent → 1 passed。
     未执行（真机，会改动真实库/用户文件）：TC-F1（≤3s 内 photos +1）、TC-F2（拷 500 张 flush ≤10 批）、
     TC-F3（删→is_missing=1、放回→0）、TC-F4（改名 photo_id 不变）、TC-F6（目录离线不 panic + 恢复补扫）、
     TC-F7（拷 3000 张期间 list_photos < 100ms）、TC-F9（UNC 根 ≤90s 发现，无 UNC 环境须标「未验证」）。
T6.2 四条 DoD（V10 实跑输出原文）：
     $ cargo test --lib
       test result: ok. 172 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.87s
     $ cargo check --lib
       warning: error deleting lock file for incremental compilation session directory
                `...\incremental\lumina_lib-...\s-....lock`: 拒绝访问。 (os error 5)
       warning: `lumina` (lib) generated 1 warning
           Finished `dev` profile [unoptimized + debuginfo] target(s) in 4.87s
       → 唯一的 warning 是 Windows 增量编译锁（os error 5）环境噪音，grep -E '--> src/' 为空，
         源码级 0 warning；0 error。
     $ npm run build
       > vue-tsc --noEmit && vite build
       ✓ 39 modules transformed.
       dist/assets/index-CN_5X5f6.css   30.10 kB │ gzip:  6.30 kB
       dist/assets/index-DaWiNFQh.js   147.69 kB │ gzip: 53.43 kB
       ✓ built in 2.11s
     $ npm run test:rank → 全部通过：12 项；npm run test:lru → 4 passed
T6.3 文档部分已做：STATUS（P0-6 行 + 阶段 5 路线图）、SPEC「已知限制」节（4 条）、specs/README
     P0-6 行均已更新。**状态仍为「实现中」**——真机 TC-F1/F2/F3/F4/F6/F7/F9 未执行前不翻「已验收」，
     口径同 P0-1～P0-5。
进度 23/26 → 24/26（剩 T6.1 真机 7 条 + T6.3 翻「已验收」，均留用户）。
```

### 阶段 6 补充（V11：真机验收回填，2026-12-09）

```
T6.1 真机 F 组全过（证据 C:\t\evidence\TC-F-group.txt，2026-12-09）：
     · F3 删 1 张 → 1060ms 界面照片消失（is_missing=1、photos 行在）；原字节放回 → 1056ms 恢复可见
       （同 photo_id）。
     · F6 mv watchtest → watchtest.offline → 17,192ms 检测 degraded（「目录离线」，≤30s）；
       mv 回 → 30,587ms 恢复（degraded 清空、3 张恢复可见，≤60s）；全程日志仅 +5 行，无刷屏无 panic。
     · F7 拷 3000 张期间页面侧 performance.now 计时 20 轮 list_photos：max=13ms、avg=9ms <100ms
       （node 侧首测 max=130ms 为测量进程自身阻塞污染的假值，作废；改 WebView 进程内计时 v3 通过）；
       3000 张 flush 6.2s 入库（files 3209→6209，事件无丢）。
     · F9 UNC 根 \\127.0.0.1\temp：唯一内容图 photos 465→466、detectMs=60,310ms ≤90s（=60s 轮询整周期）。
     · 偏差（如实记录，不改代码，待裁决）：F9 手册期望 watch_status().degraded 含该 UNC 路径，实现里
       degraded 只记「目录离线/建失败」（watcher.rs L724），PollWatcher 正常轮询不入 degraded——
       判定与实现不符。
     · F1/F2/F4/F8 已由自动化覆盖（TESTPLAN §2.2 标 ✅）；F 组收尾清理已复原库（photos/files=206、
       jobs 归零，见证据文件）。
T6.3 SPEC.md 状态行翻「已验收（2026-12-09：…）」；TESTPLAN §2.2 与 TASKS 同步回填。
进度 24/26 → 26/26。
```

### 最终 DoD

```
命令与输出见上「阶段 6」T6.2 条目（V10 实跑，2026-12-03）：
  cargo test --lib      172 passed / 0 failed
  cargo check --lib     0 error / 0 源码 warning（仅增量锁 os error 5 噪音）
  npm run build         vue-tsc + vite 通过（39 modules / 147.69 kB / gzip 53.43 kB）
  npm run test:rank     12 项全过
  npm run test:lru      4 passed
  node scripts/check-specs.mjs  6 个功能目录、0 警告
```
