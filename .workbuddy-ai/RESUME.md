# RESUME · P0-5 / P0-6 续跑手册（临时文档，防中断）

> ⚠️ **这是临时续跑文档**，放在 `.workbuddy-ai/`（本目录排除 git，不污染仓库）。
> 目的：把未开工的 P0-5（0/21）、P0-6（0/26）切成"每个单元可独立编译/单测/提交收口"的最小粒度，
> 留一个**当前游标**，让额度耗尽后任何模型/会话读一眼顶部就能无缝接手。全部 P0 完成后此文件可删。
>
> **续跑协议**：
> 1. 接手先读「当前游标」定位，跳到对应单元。
> 2. 每个单元独立收口：改列出的文件 → 满足「完成判据」（具体到命令输出）→ 更新「当前游标」→ 提交。
> 3. 完成判据没过**不许**进下一单元；单元间有依赖，必须按序。
> 4. 每个单元收口后按「约定 1」同步文档（STATUS/TASKS/README + check-specs + 当日日志）。
> 5. 环境铁律见 `.workbuddy-ai/memory/MEMORY.md`（编译验证走 `C:\tmp\wsbuild.cmd`，不 `env` 注入；四条 DoD；`grep -E '\-\-> src'` 确认无源码 warning）。

## 当前游标（每次收口后更新这一行）

- **位置**：全部 P0 单元收口并已提交（至 `656389d`；P0-1～P0-6 代码 + 自动化验收完成，P1-1～P1-18 与 P2-1 亦已收口）；**剩真机用例留用户**——统一按 `docs/真机验收操作手册.md` 4 批次执行，真机全过后把各「实现中」SPEC 翻「已验收」并删除本文件。
- **上一个完成单元**：P0-1 · T5.4（暂停/继续，用户明确指令「补P0-1」）：契约扩到 **v1.1**（`CONTRACT.md` §1 + 新增 §2.4 定义 `pause_jobs`/`resume_jobs`/`job_runner_states` + `RunnerState`）；后端 `commands.rs` 的 `RunnerHandle` 加 `paused: Arc<AtomicBool>`、`run_loop` 顶部先查 cancel 再查 `should_claim(paused, cancel)`（暂停不 claim、不 break，100ms 空转，线程保留，继续只清标志；正在处理的那张不打断）、`set_runner_paused` 只在 runner 存在时生效（无 runner 返回 `(false,false)` 不凭空起线程）、3 命令在 `lib.rs` 注册；前端 `App.vue` 加 `runnerStates`/`queueRunningKinds`/`pauseQueue`/`resumeQueue`，队列条显示「暂停/继续」切换按钮 + 「已暂停」标签；3 单测（`should_claim_gates_on_pause_and_cancel` / `pause_resume_requires_running_runner` / `pause_resume_toggles_existing_runner`）。已收口未提交；`cargo test --lib` **175 passed**（+3）、`cargo check --lib` 0 源码 warning、`npm run build` ✓（39 modules / 148.96 kB / gzip 53.79 kB / 1.84s）、`check-specs.mjs` 6 目录 0 警告，P0-1 TASKS **25/27**。
-
- **上一个完成单元（再往前）**：P0-6 · V10（T6.1–T6.3 验收与收尾：① TESTPLAN §2.1 的 **12 条自动化用例全过**——`cargo test --lib -- watcher::tests` 27 passed、`-- scanner::tests::mark_missing` 2 passed、`-- commands::tests::watch_start_is_idempotent` 1 passed，用例名→单测名映射表已写入 TESTPLAN §2.1；② 四条 DoD 实跑——`cargo test --lib` **172 passed / 0 failed**、`cargo check --lib` **0 error / 0 源码 warning**（仅增量锁 `os error 5` 噪音）、`npm run build` ✓（39 modules / 147.69 kB / gzip 53.43 kB / 2.11s）、`npm run test:rank` 12 + `npm run test:lru` 4；③ `check-specs.mjs` 6 目录 0 警告；④ 文档回填 TASKS（T6.2 勾选、阶段 6 + 最终 DoD 记录、24/26）、TESTPLAN（§2.1 执行结果 + §2.2 未执行说明）、SPEC（已知限制 4 条 + 状态说明）、STATUS、specs/README。**SPEC 状态仍「实现中」**——真机 TC-F1/F2/F3/F4/F6/F7/F9 未执行前不翻「已验收」，口径同 P0-1～P0-5）
- **剩余（全部留用户，需真机/造数/破坏性操作）**：
  - P0-1：A2–A5 + T2.3（旧命令真机计数回归）+ T6.4；P0-2：B2/B6；P0-3：C1–C6；P0-4：D1–D6；P0-5：TC-E1/E2/E3/E5/E6 + T6.3 翻「已验收」；P0-6：TC-F1/F2/F3/F4/F6/F7/F9 + T6.3 翻「已验收」。
  - 真机全过后统一把各 SPEC 状态改「已验收」，再删除本 RESUME.md（临时文档使命结束）。
- **本文件是否可删**：代码与自动化部分已全部收口；保留是因为真机用例清单与「已知坑速查」仍是接手时的有效索引。真机跑完再删。

---

# P0-5 索引诊断与手动重建（0/21 → 拆成 9 个可独立收口单元）

> 规范目录：`specs/index-diagnostics-and-rebuild/`（SPEC/DESIGN/CONTRACT/TASKS/TESTPLAN 五件套已齐，直接读）。
> 主线：T0.1 修订 → 阶段1 只读聚合 → 阶段2 OCR 删除 → 阶段3 缩略图 → 阶段4 重建/导出 → 阶段5 前端 → 阶段6 验收。
> 每单元 = 一个可编译 + 可单测 + 可独立 commit 的最小闭环。

## U1 · T0.1 + T1.1：SPEC 修订 + IndexReport 只读聚合
- **改文件**：`specs/index-diagnostics-and-rebuild/SPEC.md`（T0.1 修订）、`src-tauri/src/index_report.rs`（新增）、`src-tauri/src/lib.rs`（加 `mod index_report;`）
- **做什么**：
  1. T0.1：按 DESIGN §0.1/§0.2 修 SPEC——`storage.thumbBytes` 从 `index_report` 拆到独立 `storage_usage`；§7 的 E6 改为「`index_report` < 200ms」；§5.2 `ocr_store::rewrite` 更正为 `write_ocr_doc` / 新增 `delete_ocr_docs_by_engine`。
  2. T1.1：`index_report.rs` 定义 `IndexReport` 结构 + 11 条聚合 SQL，**只读不写**、不调 `wal_checkpoint`。
- **完成判据**：`cargo check --lib` 0 源码 warning（`grep -E '\-\-> src'` 为空）；`node scripts/check-specs.mjs` 过（SPEC 修订后无校验器报错）。
- **可独立提交**：是（"P0-5 U1：SPEC 修订 + IndexReport 只读聚合骨架"）。

## U2 · T1.2 + T1.3 + T1.4：storage_usage + 只读聚合单测
- **改文件**：`src-tauri/src/index_report.rs`
- **做什么**：
  1. T1.2：`storage_usage` 遍历 `thumb_dir` 累加 `metadata().len()`，返回 `{thumbBytes, thumbFiles, elapsedMs}`。
  2. T1.3：内存库造数（3 照片 / 2 向量含两版本 / 2 OCR / 3 人脸含 1 排除 / 1 空壳 person），逐字段断言。
  3. T1.4：`faces.persons` **不**统计空壳簇（造无成员 `persons` 行，断言 persons=0）。
- **完成判据**：`cargo test --lib index_report::` 全过（新增 2 单测）；`cargo test --lib` 总数 ≥ 134。
- **可独立提交**：是（"P0-5 U2：storage_usage + 只读聚合单测"）。

## U3 · T2.1 + T2.2 + T2.3：OCR 按引擎删除 + 往返单测（最易错，隔离）
- **改文件**：`src-tauri/src/ocr_store.rs`
- **做什么**：
  1. T2.1：`delete_ocr_docs_by_engine(conn, engine_version)`——逐行 `INSERT INTO ocr_fts(ocr_fts,rowid,text) VALUES('delete',?,?)` **带 bigram 文本**，再 `DELETE FROM ocr_docs`；每 500 行一个事务。
  2. T2.2：往返单测（必须）：写 2 条 OCR → 搜到 → 按引擎删 → 搜不到 → 再写 1 条 → 又搜到。
  3. T2.3：反例断言——确认实现**没有**用 `INSERT INTO ocr_fts(ocr_fts) VALUES('rebuild')`（会破坏 bigram 索引）。
- **完成判据**：`cargo test --lib ocr_store::` 全过（含往返）；`cargo check --lib` 0 源码 warning。
- **可独立提交**：是（"P0-5 U3：OCR 按引擎删除 + 往返单测"）。

## U4 · T3.1 + T3.2 + T3.3：缩略图检查与补生成
- **改文件**：`src-tauri/src/index_report.rs`（verify_thumbnails）、`src-tauri/src/commands.rs`（regenerate_thumbs）
- **做什么**：
  1. T3.1：`verify_thumbnails(limit, offset)` 分页检查 `Path::exists()`，返回缺失 `photo_id` + `has_more`。
  2. T3.2：`regenerate_thumbs(photo_ids)` 跳过 `is_missing=1`，逐张 `RustThumbnailer.generate`，部分失败返回 `{ok, failed}` 而非 Err。
  3. T3.3：单测——临时目录建 3 个缩略图记录但只留 1 个文件，verify 返回 2 缺失；regenerate 后缺失归零。
- **完成判据**：`cargo test --lib` 过（含 T3.3）；`cargo check --lib` 0 源码 warning。
- **可独立提交**：是（"P0-5 U4：缩略图检查与补生成"）。

## U5 · T4.1 + T4.2 + T4.3：重建 + 导出（依赖 P0-1 的入队）
- **改文件**：`src-tauri/src/commands.rs`、`src-tauri/src/lib.rs`（注册命令）
- **做什么**：
  1. T4.1：`rebuild_index(kind, confirm)`——`confirm=false` → Err 且零副作用；`kind="face"` → Err 且零副作用；`embed` → 删当前版本 + 入队；`ocr` → 调 U3 的 `delete_ocr_docs_by_engine` + 入队。
  2. T4.2：单测——`confirm=false` 后 `embeddings` 行数不变；`kind="face"` 后 `faces`/`face_person` 行数不变。
  3. T4.3：`export_index_report`——`IndexReport` 转纯文本（默认不含文件路径），返回 `{text}`。
- **完成判据**：`cargo test --lib commands::` 过（rebuild_requires_confirm）；`cargo check --lib` 0 源码 warning；三条新命令在 `lib.rs` 注册。
- **可独立提交**：是（"P0-5 U5：rebuild_index + export_index_report"）。

## U6 · T5.1 + T5.2 + T5.3 + T5.4：前端诊断面板
- **改文件**：`src/components/IndexHealth.vue`（新增）、`src/App.vue`（侧栏入口 + 订阅 job-progress）
- **做什么**：
  1. T5.1：`IndexHealth.vue` 抽屉——概览卡片 / 版本区（旧版本折叠）/ 异常区 / 操作区；打开时**先渲染 `index_report`**，`storage_usage` 异步补位。
  2. T5.2：侧栏入口「索引状态 · 正常 / N 项异常」，异常数 = `filesMissing + jobs.failed + (modelDirOk ? 0 : 1)`。
  3. T5.3：操作区三按钮各带二次确认与影响说明；**人脸不提供重建按钮**，改一行说明文字。
  4. T5.4：重建后订阅 `job-progress`（按 kind 过滤）显示进度；完成后刷新 `index_report`。
- **完成判据**：`npm run build`（vue-tsc）过；`cargo test --lib` 不变绿。
- **可独立提交**：是（"P0-5 U6：索引健康面板 + 侧栏入口"）。

## U7 · T6.1 + T6.2 + T6.3：验收 + 文档回填
- **做什么**：跑 TESTPLAN E1–E6（**E2/E3/E5 真机留用户**，自动化部分自跑）；跑四条 DoD；回填 TASKS/TESTPLAN/SPEC（状态→已验收）/STATUS/README。
- **完成判据**：`check-specs.mjs` 过；四条 DoD 全绿（`cargo test --lib` / `cargo check --lib` / `npm run build` / `test:rank`）；STATUS 加 P0-5 行。
- **可独立提交**：是（"P0-5 收尾：自动化验收 + 文档回填"）。
- **注**：真机 E2/E3/E5 未过则 SPEC 不标「已验收」，标「实现中」并记 TASKS 剩余项。

## P0-5 完成后
- 更新「当前游标」→ P0-6 · U1；在 memory/MEMORY.md 快照表把 P0-5 改「实现中/已验收」。

---

# P0-6 文件监听与自动增量索引（0/26 → 拆成 10 个可独立收口单元）

> 规范目录：`specs/file-watcher-incremental-index/`（五件套已齐，直接读）。依赖 P0-1（监听只入队，推理交给队列）。
> 主线：T0 bug 修复（独立先上）→ 阶段1 纯逻辑（可单测）→ 阶段2 接 notify → 阶段3 降级/风暴 → 阶段4 命令/状态 → 阶段5 前端 → 阶段6 验收。

## V1 · T0.1 + T0.2 + T0.3：mark_missing_files 前缀误伤修复（独立 bug，先上）
- **改文件**：`src-tauri/src/scanner.rs`
- **做什么**：
  1. T0.1：`mark_missing_files` 的 `LIKE ?1%` 改 `substr(path,1,length(?1))=?1 AND substr(path,length(?1)+1,1) IN ('/','\')`（修前缀误伤：`Photos` 不应误伤 `Photos2`）。
  2. T0.2：单测——临时目录建 `Photos` 与 `Photos2` 各 1 文件入 `files`，对 `Photos` 标缺失后断言 `Photos2` 文件 `is_missing` 仍为 0。
  3. T0.3：单测——路径含 `_`/`%` 的根（如 `C:\My_Photos`）不误伤 `C:\MyXPhotos`。
- **完成判据**：`cargo test --lib scanner::tests::mark_missing` 全过（含 2 新单测）。
- **可独立提交**：是（"P0-6 V1：mark_missing 前缀误伤修复 + 单测"，与监听无关可先合入）。

## V2 · T0.4：迁移 0005（性能，视 EXPLAIN 决定）
- **改文件**：`migrations/0005_files_path_mtime_index.sql`（视情况）、`src-tauri/src/db.rs`
- **做什么**：先 `EXPLAIN QUERY PLAN` 看现有隐式唯一索引是否已覆盖；**确实需要**才加 `idx_files_path_mtime`，注册迁移常量 + `SCHEMA_VERSION=5` + 迁移单测；不需要就写空迁移占位。
- **完成判据**：`cargo test --lib db::` 过（含迁移单测）；`CARGO_INCREMENTAL=0 cargo check --lib` 0 warning。
- **可独立提交**：是（"P0-6 V2：迁移 0005（或占位）"）。

## V3 · T1.1 + T1.2：事件归一化纯逻辑（不接 notify）
- **改文件**：`src-tauri/src/watcher.rs`（新增）、`src-tauri/src/lib.rs`（`mod watcher;`）
- **做什么**：
  1. T1.1：`PendingOp` + `normalize(EventKind, &[PathBuf])`，实现 DESIGN §3.1 表格每一行（`Access` 丢弃、`Rename::Both` 拆两条、`Other`→`ScanDir`）。
  2. T1.2：单测——DESIGN §3.1 每行一个用例。
- **完成判据**：`cargo test --lib watcher::tests::normalize` 全过。
- **可独立提交**：是（"P0-6 V3：事件归一化 + 单测"）。

## V4 · T1.3 + T1.4：防抖合并器（独立结构体）
- **改文件**：`src-tauri/src/watcher.rs`
- **做什么**：
  1. T1.3：独立 `Debouncer`（不依赖线程）：`push(path, op)` + `tick(now) -> Option<Batch>`；`ScanDir` 出现清空整批。
  2. T1.4：单测——注入时间序列（0ms A、100ms A'、799ms B、800ms tick），断言合并结果 + `A'` 覆盖 `A`。
- **完成判据**：`cargo test --lib watcher::tests::debounce` 全过。
- **可独立提交**：是（"P0-6 V4：防抖合并器 + 单测"）。

## V5 · T2.1–T2.6：接 notify（WatchHandle + worker + flush）
- **改文件**：`src-tauri/src/watcher.rs`、`src-tauri/src/scanner.rs`（T2.3 `index_one` 改 `pub(crate)`）
- **做什么**：
  1. T2.1：`WatchHandle` + worker 线程 + `recv_timeout` 主循环；**watcher 本体存进 handle**（drop 即停监听）。
  2. T2.2：`flush(batch)`：`Upsert`→`scanner::index_one`、`Delete`→`mark_one_missing`、`ScanDir`→`scan_root_with_excludes`；用独立连接 `open_scan_conn`。
  3. T2.3：`index_one` 从私有改 `pub(crate)`（复用不复制）。
  4. T2.4：建 watch 前复用 `scan_root_with_excludes` 的排除列表（含 `thumb_dir`），否则缩略图自触发成死循环。
  5. T2.5：`catch_unwind` 包 flush；panic 后重建 worker + 触发一次 `ScanDir`。
  6. T2.6：`watch-progress` 事件（每次 flush 后发一次）。
- **完成判据**：`cargo check --lib` 0 源码 warning；能编译（真机 F1 留用户）。
- **可独立提交**：是（"P0-6 V5：接 notify + flush + 事件"）。

## V6 · T3.1 + T3.2 + T3.3：降级与风暴保护
- **改文件**：`src-tauri/src/watcher.rs`
- **做什么**：
  1. T3.1：UNC 路径（`\\` 前缀）改走 `PollWatcher`（间隔 `settings.watch.poll_interval_s`，默认 60s）。
  2. T3.2：离线检测与恢复——每 30s 探测 `degraded` 根，恢复后重建 watch + `ScanDir`。
  3. T3.3：事件风暴保护——>500 事件/秒持续 5s → 升级 `ScanDir` + 暂停该根 30s。
- **完成判据**：`cargo check --lib` 0 源码 warning。
- **可独立提交**：是（"P0-6 V6：降级/离线恢复/风暴保护"）。

## V7 · T4.1 + T4.2：命令与状态（含幂等）
- **改文件**：`src-tauri/src/commands.rs`、`src-tauri/src/lib.rs`
- **做什么**：
  1. T4.1：`AppState` 加 `watch: Mutex<Option<WatchHandle>>`；5 命令 `watch_status`(sync)/`watch_start`/`watch_stop`/`watch_rescan`/`watch_set_autostart`。
  2. T4.2：启动时按 `settings.watch.enabled`（默认 true）自动 `watch_start`。
- **完成判据**：`cargo test --lib commands::tests::watch_start_is_idempotent`（F8：三次 start 不累积）；`cargo check --lib` 0 源码 warning；5 命令注册。
- **可独立提交**：是（"P0-6 V7：监听命令 + 幂等 + 自启动"）。

## V8 · T4.3：与 P0-1 打通入队（含人脸门控）
- **改文件**：`src-tauri/src/watcher.rs`
- **做什么**：flush 里新增照片后调 `jobs::enqueue_missing(Embed / Ocr)`；`Face` **仅当** `settings.face_enabled=true` 才入队，否则静默跳过（DESIGN §3.3）。单测：造 `face_enabled=false` 的库，拷入新图后断言 `jobs WHERE kind='face'` 为 0。
- **完成判据**：`cargo test --lib watcher::` 过（人脸门控单测）；`cargo check --lib` 0 源码 warning。
- **可独立提交**：是（"P0-6 V8：监听入队 + 人脸门控"）。

## V9 · T5.1 + T5.2 + T5.3：前端监听 UI
- **改文件**：`src/App.vue`
- **做什么**：
  1. T5.1：状态栏监听状态「监听中 · N 个目录」/「已暂停」/降级黄标（hover 显示 `degraded` 路径）。
  2. T5.2：设置加「自动监听目录变化」开关，接 `watch_set_autostart`。
  3. T5.3：订阅 `watch-progress`：轻提示「刚刚更新 N 张」，在列表顶部则刷新第一页（依赖 P0-4 的页缓存）。
- **完成判据**：`npm run build`（vue-tsc）过；`cargo test --lib` 不变绿。
- **可独立提交**：是（"P0-6 V9：监听 UI + 开关 + watch-progress"）。

## V10 · T6.1 + T6.2 + T6.3：验收 + 文档回填
- **做什么**：跑 TESTPLAN F1–F9（**F1/F3/F4/F6/F7/F9 真机留用户**，自动化部分自跑）；跑四条 DoD；回填 TASKS/TESTPLAN/SPEC（状态→已验收，并补「已知限制」：映射盘不可靠、应用未运行期间变化靠启动对账）/STATUS/README。
- **完成判据**：`check-specs.mjs` 过；四条 DoD 全绿；STATUS 加 P0-6 行。
- **可独立提交**：是（"P0-6 收尾：自动化验收 + 文档回填"）。

## P0-6 完成后（= 全部 P0 代码完成）
- 更新「当前游标」→ 全部 P0 单元完成；删除本 RESUME.md（临时文档使命结束）。
- memory/MEMORY.md 快照表把 P0-6 改「实现中/已验收」，"P0-5/P0-6 未开工"那行删除。

---

# 已知坑速查（跨模型接手必读）

1. **`jobs.photo_id` 是 FK(CASCADE)**：照片被删时任务行也 CASCADE 删，"无照片"常态是 `photo_id=NULL`，造数别用幽灵 ID（会 `FOREIGN KEY constraint failed`）。
2. **`dismiss_failed` 用 `cancelled`** 而非新状态（不改 P0-1 状态机与 `stats`）。
3. **`retry_job` 返回 `JobKind`**：供命令层 `start_runner`；模型未加载静默降级 eprintln。
4. **P0-4 的 `list_photos_page` 已加 `id DESC` tie-breaker**；旧 `list_photos` 保持不动（回滚路径）。
5. **DESIGN §5.1 偏差**：`list_years`/`photo_offset_for_year` 用 **DESC** 累计（越新年 offset 越小），非原文 ASC；单测按此钉死。
6. **P0-5 OCR 删除严禁 `INSERT INTO ocr_fts(ocr_fts) VALUES('rebuild')`**（破坏 bigram 索引）——T2.3 专门断言没有它。
7. **P0-6 建 watch 前必须排除 `thumb_dir`**（否则缩略图生成自触发 → 死循环）。
8. **P0-6 人脸入队必须门控 `face_enabled`**，否则隐私开关被监听绕过。
9. **编译验证**：`C:\tmp\wsbuild.cmd Debug`（wrapper 内部 set 好 ProgramFiles(x86)）；`cargo` 在 `src-tauri/` 直接跑可用；唯一 warning 噪音是 Windows 增量编译锁 `os error 5`，`grep -E '\-\-> src'` 确认无源码级 warning 即可。

# 单元 → 规范任务映射（快速定位）

| P0-5 单元 | 规范任务 | | P0-6 单元 | 规范任务 |
|---|---|---|---|---|
| U1 | T0.1, T1.1 | | V1 | T0.1, T0.2, T0.3 |
| U2 | T1.2, T1.3, T1.4 | | V2 | T0.4 |
| U3 | T2.1, T2.2, T2.3 | | V3 | T1.1, T1.2 |
| U4 | T3.1, T3.2, T3.3 | | V4 | T1.3, T1.4 |
| U5 | T4.1, T4.2, T4.3 | | V5 | T2.1–T2.6 |
| U6 | T5.1, T5.2, T5.3, T5.4 | | V6 | T3.1, T3.2, T3.3 |
| U7 | T6.1, T6.2, T6.3 | | V7 | T4.1, T4.2 |
| | | | V8 | T4.3 |
| | | | V9 | T5.1, T5.2, T5.3 |
| | | | V10 | T6.1, T6.2, T6.3 |
