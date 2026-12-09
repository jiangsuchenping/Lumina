# TASKS · 崩溃恢复与 WAL 自愈

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P0-3 |
| 当前进度 | **18 / 18** |
| 迁移编号占用 | **无**（只加 `PRAGMA` 调用） |
| 最后更新 | 2026-12-09 |

---

## 阶段 1 · `db.rs` 健壮性原语（零风险，可独立验证）

- [x] **T1.1** `with_retry<T>(FnMut) -> rusqlite::Result<T>`：仅 `BUSY`/`LOCKED` 重试，退避 50/150/400ms，其它错误立刻透传 — `src-tauri/src/db.rs` — 验收 C3 — 验证：`db::tests::with_retry_*` 三条 ok（输出见完成记录阶段 1–2）
- [x] **T1.2** `quick_check(conn) -> Result<bool>`（`PRAGMA quick_check(1)`，`'ok'` 为真）+ `wal_checkpoint(conn) -> Result<()>`（`TRUNCATE`） — `db.rs` — 验收 C4/C5 — 验证：`quick_check_ok_on_fresh_db`、`quick_check_fails_on_truncated_db`、`wal_checkpoint_truncates` 三条 ok
- [x] **T1.3** 单测：`with_retry` 用 mock 闭包（前 2 次返回 BUSY、第 3 次成功 → Ok；4 次全 BUSY → Err；非 BUSY 错误只调 1 次）；`quick_check` 在正常库为 true、截断库为 false — `db.rs` 内 — 依赖 T1.1/T1.2 — 验收 C3/C5 — 验证：同上三条单测 ok，`cargo test --lib` 113 passed

## 阶段 2 · 单实例锁

- [x] **T2.1** `startup::acquire_lock`：Windows 用 `OpenOptionsExt::share_mode(0)`，非 Windows 退回 `create_new` + PID；返回持有中的 `File`（**必须**把 `File` 存进状态，drop 即释放锁） — `src-tauri/src/startup.rs`、`lib.rs`（`mod startup;`） — 验收 C6 — 验证：`lock_is_exclusive` ok（第二次打开 raw_os_error==Some(32)）；`try_init_reports_locked_when_lock_held` ok（双开归 state=locked）
- [x] **T2.2** 单测：同一路径打开两次，第二次必失败；drop 第一个 `File` 后第三次可成功 — `startup.rs` 内 — 依赖 T2.1 — 验收 C6 — 验证：`lock_released_on_drop` ok

## 阶段 3 · 启动去 panic

- [x] **T3.1** `StartupStatus` + `StartupError` + `try_init(data_dir)`：按 `DESIGN.md` §3.1 的 8 步顺序实现；`corrupted` 时跳过第 5–7 步 — `startup.rs` — 依赖 T1.3、T2.2 — 验收 C1 — 验证：`try_init_resets_stale_running_and_checkpoints`、`try_init_classifies_truncated_db_as_corrupted`、`rebuild_marker_renames_old_db_on_next_start` 三条 ok
- [x] **T3.2** `lib.rs` 的 `.setup` 改为**永远返回 `Ok(())`**：成功 manage `AppState` + `StartupStatus::ok`，失败只 manage `StartupStatus` — `src-tauri/src/lib.rs` — 依赖 T3.1 — 验收 C1 — 验证：`cargo check --lib` 0 error 0 warning；`startup_status` 在任何状态下可调用（单测覆盖序列化键名）
- [x] **T3.3** 删掉 `.expect("Lumina 启动失败")` 与 `.expect("无法定位应用数据目录")`，改为 `eprintln!("[startup] ...")` + 状态暴露 — `lib.rs` — 依赖 T3.2 — 验收 C1 — 验证：`grep -n expect src-tauri/src/lib.rs` 无启动相关 expect
- [x] **T3.4** `startup_status` 命令（**sync**，只读 `Mutex<StartupStatus>`）+ `open_data_dir` 命令 — `commands.rs`、`lib.rs` — 依赖 T3.2 — 契约 §1.1 — 验证：`startup_status_serializes_camel_case` ok（dataDir/canRebuild/otherPid 键名）

## 阶段 4 · 整库重建（标记 + 下次启动执行）

- [x] **T4.1** `rebuild_index_db(confirm)`：`confirm=false` 返回 Err 且不写文件；`true` 则写 `data_dir/rebuild.pending`（内容为 RFC3339 时间戳），返回 `{ ok: true, needRestart: true }` — `startup.rs`、`commands.rs` — 依赖 T3.2 — 验收 C5 — 验证：`rebuild_marker_renames_old_db_on_next_start` 前半段 ok（false 不写标记）
- [x] **T4.2** 启动序列第 2 步之前处理标记：把 `lumina.db` / `-wal` / `-shm` 重命名为 `lumina.db.corrupt-<时间戳>`，删标记，再正常建库 — `startup.rs` — 依赖 T4.1 — 验收 C5 — 验证：`rebuild_marker_renames_old_db_on_next_start` 后半段 ok（旧库保留、标记消费、新库建成）；真机复测留 TC-C5

## 阶段 5 · 状态复位

- [x] **T5.1** `scanner::reset_stale_scan_state`：**当前为空操作**（`scan_state` 表从未被写入，P0-6 才启用），保留调用点并注明 — `src-tauri/src/scanner.rs` — 依赖 T3.1 — 说明见 `DESIGN.md` §7 — 验证：函数按 DESIGN §7 逐字实现；P0-6 落地时填实
- [x] **T5.2** 启动序列挂 `jobs::reset_stale_running`（P0-1 提供），位置在 checkpoint 之前、`quick_check` 之后 — `startup.rs` — 依赖 T5.1、P0-1 的 T1.6 — 验收 C2 — 验证：`try_init_resets_stale_running_and_checkpoints` ok（running→pending 且 -wal 归零）；真机复测留 TC-C2

## 阶段 6 · 前端

- [x] **T6.1** `StartupError.vue`：5 种状态各自的标题/正文/按钮；`corrupted` 页必须含「不影响原图」；`locked` 页**不得**有"强制继续" — `src/components/StartupError.vue` — 依赖 T3.4 — 契约 §2.3 — 验证：组件源码逐项对照契约 §2.3：corrupted 正文含「不影响原图」；locked 仅「退出」按钮；重建走 `rebuild_index_db(confirm:true)` + `getCurrentWindow().close()`；`npm run build` 通过
- [x] **T6.2** `App.vue` 启动时**第一个** invoke 是 `startup_status`；非 `ok` 则渲染 `StartupError` 并跳过全部自动流水线 — `src/App.vue` — 依赖 T6.1 — 验收 C1 — 验证：`npm run build` 通过；真机页面切换表现留 TC-C1/TC-C5 复测

## 阶段 7 · 验收与收尾

- [x] **T7.1** 按 [`TESTPLAN.md`](./TESTPLAN.md) 跑 C1–C6，逐条留证据 — 依赖全部 — 验收 C1–C6 — 验证：2026-12-09 真机全过——C1 目录占位错误页三按钮（`C:\t\evidence\TC-C1.txt` + `TC-C1-error-page.png`）、C2 两次强杀重启全日志 locked=0/panic=0（`TC-A2-C2.txt`）、C3 扫描+向量化 10 分钟并发 locked=0（`TC-C3.txt`，**偏差**：dev stderr 被 npm 吞改用应用文件日志口径）、C4 批次3 执行 -wal<1MB（手册 §0.6）、C5 截断 100 字节→损坏页→重建→还原 448,729,088 字节一致（`TC-C5.txt` + 截图）、C6 双开互斥生效（**偏差：第二进程停错误页不自动退出，需手动 kill**）
- [x] **T7.2** 跑四条 DoD 命令，输出贴入「完成记录」 — 依赖 T7.1（自动化部分先行执行，真机用例见 T7.1） — 验证：113 passed / 0 warning / build ✓ 3.45s / rank 12 项（输出见「最终 DoD」）
- [x] **T7.3** 更新 `STATUS.md`；`SPEC.md` 状态按实际进度同步为「实现中」（真机 C1–C6 未执行前**不得**写「已验收」）并同步 §5.5 单实例方案为 `share_mode(0)`；同步 `specs/README.md` — 依赖 T7.2 — 验证：`node scripts/check-specs.mjs` 复跑通过

---

## 验收映射

| 验收编号 | 标准摘要 | 对应任务 | 证据位置 |
|---|---|---|---|
| C1 | 初始化失败不再 panic，窗口显示可读错误 | T3.1–T3.4、T6.1–T6.2 | TC-C1（真机） |
| C2 | 强杀后重启，`running` 归零，任务继续 | T5.2 | TC-C2（真机） |
| C3 | 扫描 + 向量化并发 10 分钟无 `database is locked` | T1.1、T1.3 | `db::tests::with_retry_*` + TC-C3 |
| C4 | 启动后 `-wal` 回落到 < 1MB | T1.2、T3.1 | TC-C4（`ls -l`） |
| C5 | 截断 DB 后显示「索引库损坏」并提供重建 | T1.2、T4.1、T4.2、T6.1 | TC-C5（真机） |
| C6 | 双开第二个实例给出明确提示，不破坏数据 | T2.1、T2.2、T6.1 | `startup::tests::lock_*` + TC-C6 |

---

## 完成记录

### 阶段 1–2

```
2026-12-02
db::tests 11 项全过（含 P0-3 新增 6 项）：
  with_retry_succeeds_after_busy / with_retry_gives_up_after_backoff
  with_retry_does_not_retry_other_errors / quick_check_ok_on_fresh_db
  quick_check_fails_on_truncated_db / wal_checkpoint_truncates
startup::tests：
  lock_is_exclusive（第二次打开 raw_os_error==Some(32)）
  lock_released_on_drop（drop File 后第三次可获取）
另：jobs.rs 全部写操作（enqueue 三种 batch / claim_next / settle 两个分支 /
  cancel_pending / retry_failed / retry_job / reset_stale_running 两条 UPDATE）
  已统一接入 with_retry，复跑 cargo test --lib 全过。
```

### 阶段 3–5

```
2026-12-02
startup::tests：
  startup_status_serializes_camel_case（dataDir/canRebuild/otherPid 键名钉死）
  try_init_resets_stale_running_and_checkpoints（stale running→pending；-wal 归零）
  try_init_classifies_truncated_db_as_corrupted（100 字节截断库 → state=corrupted）
  rebuild_marker_renames_old_db_on_next_start（confirm=false 不写标记；
    confirm=true 后重启消费标记，旧库保留为 lumina.db.corrupt-<时间戳>）
  try_init_reports_locked_when_lock_held（双开 → state=locked，
    修复实施中发现的偏差：最初锁失败误归 dbOpenFailed）
lib.rs：setup 永远返回 Ok(())；成功 manage AppState+StartupStatus，
  失败仅 manage StartupStatus；.expect("Lumina 启动失败") 已删除。
命令：startup_status（sync）/ open_data_dir（async，explorer）/
  rebuild_index_db（async，仅 state=corrupted 时可调用）已注册。
scanner::reset_stale_scan_state 为空操作占位（scan_state 表 P0-6 才启用）。
启动序列实际顺序（含实施期修正）：锁 → rebuild.pending → open_database →
  quick_check → migrations → reset_stale_running → reset_stale_scan_state →
  checkpoint → build_state。quick_check 提前到迁移之前，避免截断库被误报为
  「升级失败」；打开/迁移阶段的 not-a-database/malformed 特征归类 corrupted。
cargo check --lib：0 error 0 warning。
```

### 阶段 6–7

```
2026-12-02
前端：
  StartupError.vue 新增，5 种状态齐全；corrupted 页含「不影响原图」；
  locked 页无「强制继续」；重建走 rebuild_index_db(confirm:true)，
  needRestart 后 getCurrentWindow().close()（不用 app.exit(0)）。
  App.vue onMounted 第一个 invoke 即 startup_status，非 ok 则渲染
  StartupError 并 return，跳过全部自动流水线。
npm run build 通过（✓ 29 modules transformed，✓ built in ~3s）。
npm run test:rank 12 项全过。
队列结束 TRUNCATE checkpoint 已挂入 run_loop 终态事件之前。
未完成：T7.1 真机用例 TC-C1～TC-C6（破坏性，须先备份数据目录），
  见 TESTPLAN.md §2.2/§3。执行完成前 SPEC 状态保持「实现中」。
```

### 最终 DoD

```
2026-12-02（自动化部分）：
1. bash scripts/run-cargo-tests.sh → 113 passed; 0 failed（startup 7 项 + db 11 项在内）
2. CARGO_INCREMENTAL=0 cargo check --lib → 0 error 0 warning
3. npm run build → vue-tsc 无错误，✓ built in 3.45s
4. npm run test:rank → 12 项全过
T7.1 真机 TC-C1–TC-C6 执行后在此补记截图与输出证据。
```

### 2026-12-09 · 真机 C1–C6（全过，进度 17/18 → 18/18）

C1 目录占位→错误页三按钮、完整还原（`C:\t\evidence\TC-C1.txt` + `TC-C1-error-page.png`）；C2 两次强杀重启正常、全日志 locked=0/panic=0（`TC-A2-C2.txt`）；C3 扫描+向量化 10 分钟并发 locked=0（`TC-C3.txt`，**偏差：dev stderr 被 npm 吞，改用应用文件日志口径，已如实记录**）；C4 批次3 执行，启动后 -wal<1MB（`docs/真机验收操作手册.md` §0.6）；C5 截断 100 字节→「索引库损坏」页含「不影响原图」→二次确认重建→`corrupt-时间戳`=100 字节→还原 448,729,088 字节一致（`TC-C5.txt` + `TC-C5-1/2.png`）；C6 双开互斥生效、A 不受影响（**偏差：第二进程停错误页不自动退出，需手动 kill**，手册 §0.6 批次4）。证据均在 `C:\t\evidence\`，`SPEC.md` 同日翻「已验收」。
