# TASKS · 崩溃恢复真机用例自动化（P1-13）

| 项 | 值 |
|---|---|
| 对应规范 | P1-13 |
| 当前进度 | **14 / 14** |
| 迁移编号占用 | 无 |
| 前置 | P0-3 启动自愈、P0-1 队列、P1-4 契约快照 |
| 验收编号 | T1–T5，见 [`TESTPLAN.md`](./TESTPLAN.md) |

> 勾选规则：完成一项就勾一项并写「验证：」证据（CONVENTIONS §9 硬要求）。
> 证据必须与 `- [x]` **同一行**，写在缩进子项里校验器不认。

---

## 阶段 1 · T1 目录占位分类

- [x] **T1.1** `startup.rs` 锁失败分支加 `data_dir.is_dir()` 守卫：目录占位归 `dbOpenFailed`，真双开仍归 `locked` —— **验证：** `cargo test --lib startup::tests` 8 passed（含 `try_init_reports_locked_when_lock_held`，真双开仍归 locked）
- [x] **T1.2** 新增 `try_init_reports_db_open_failed_when_data_dir_is_file` 单测，断言 state/message/canRebuild —— **验证：** `cargo test --lib startup::tests try_init_reports_db_open_failed_when_data_dir_is_file ... ok`；断言 `state=dbOpenFailed`、message 含目录路径、`canRebuild=false`

## 阶段 2 · T2 页面模型抽取

- [x] **T2.1** 新增 `src/startupStatusModel.ts`：`StartupStatus` interface + `startupTitle`/`startupBody`/`startupButtons` —— **验证：** 文件已落地，`src/components/StartupError.vue` 三处 computed 全部改为薄调用
- [x] **T2.2** `StartupError.vue` 改用纯函数（模板 DOM 与中文文案不变），`App.vue` 类型 import 迁出 —— **验证：** `npm run build` vue-tsc 0 类型错误（见 T5.2 证据）
- [x] **T2.3** `tests/contract.test.mjs` 的 `PAIRS` 源文件路径改指新 `.ts`，`package.json`/`test-all.sh` 加 `test:startup-model` —— **验证：** `npm run test:contract` 2 passed（Rust 快照未改、TS interface 5 键逐字一致）
- [x] **T2.4** 新增 `tests/startupStatusModel.test.mjs`：5 状态文案 + C1 三按钮 + C6 无强制继续 + canRebuild 组合 —— **验证：** `npm run test:startup-model` 6 passed / 0 failed（TC-T2a～f 全绿）

## 阶段 3 · T3/T4 进程内 e2e

- [x] **T3.1** 新增 `src-tauri/tests/crash_recovery_e2e.rs` 与 `TempData` 辅助 —— **验证：** `cargo test --test crash_recovery_e2e` 3 passed / 0 failed（ULID 临时目录 + Drop 清理）
- [x] **T3.2** 中断续跑用例：50 任务 / 3 running 不 settle / drop / `try_init` / running=0 / 守恒 / 跑完 —— **验证：** `kill_simulated_restart_keeps_jobs_and_finishes ... ok`；日志 `[P1-13-KILL] running_after_restart=0 pending+running=50 settled=50`
- [x] **T4.1** 并发写用例：8 线程 upsert + claim/settle，零 `database is locked`，无重复丢失 —— **验证：** `concurrent_scan_and_index_without_lock_errors ... ok`；日志 `[P1-13-CONCURRENT] tasks=200 done=200 locked_errors=0`
- [x] **T4.2** WAL 用例：1000 行产生 WAL → `try_init` → `-wal` < 1MB —— **验证：** `startup_checkpoint_shrinks_wal_below_1mb ... ok`；日志 `[P1-13-WAL] before=770472 after=0`（`--nocapture`）

## 阶段 4 · T5 回填与收口

- [x] **T5.1** 上游 P0-3 `TESTPLAN.md` §2.2 六行加「已自动化 / 真机复核」标注，§2.1 追加新用例索引 —— **验证：** 上游 §2.2 现为 5 列表（新增「已自动化覆盖（P1-13）」列），§2.1 后追加 P1-13 索引段与减负说明
- [x] **T5.2** 四条 DoD + `check-specs` 全绿 —— **验证：** `cargo test --lib` 270 passed / 0 failed；`cargo check --lib` `Finished` 无 `--> src`；`cargo test --test hardening` 16 + `crash_recovery_e2e` 3 passed；`npm run build` ✓ built in 6.09s；node 组 startup-model 6 / contract 2 / rating 10 / filter 9 / tag 8 / rank 12 / lru 4 全过；`node scripts/check-specs.mjs` 20 目录 0 警告
- [x] **T5.3** `specs/README.md`、`STATUS.md`、当日日志回填 —— **验证：** SPEC/README/STATUS 三处状态行与 P1-13 记录已回读；当日日志 `.workbuddy-ai/memory/2026-12-07.md` 已追加
- [x] **T5.4** 构建 release 并重打包 `release/Lumina-0.1.0-win-x64.zip` —— **验证：** `npm run tauri build` exit=0（`lumina.exe` 27,302,400 B @10:04）；zip **9,852,485 B** @10:04:24；`unzip -l` 核对包内仅根目录 `lumina.exe`

---

## 完成记录

- **2026-12-07 · T1 目录占位分类**：自动化直接抓出 `is_lock_contention` 把「数据目录被同名文件占位」的 `AlreadyExists` 误判成双开（TC-C1 会显示无重试按钮的错误页）。在 `try_init` 的锁失败分支加 `data_dir.is_dir()` 守卫，真双开（`try_init_reports_locked_when_lock_held`）不受影响。`cargo test --lib startup::tests` 8 passed。
- **2026-12-07 · T2/T3/T4 判定自动化**：`StartupStatus` 与标题/正文/按钮判定抽到 `src/startupStatusModel.ts`，`StartupError.vue` 只做薄调用、模板 DOM 与文案逐字不变；contract `PAIRS` 源文件同步，`test:contract` 2 passed。`tests/startupStatusModel.test.mjs` 6 passed（含 C1 三按钮、C6 只有退出、C5 重建按钮门控）。新增 `crash_recovery_e2e.rs`：强杀模拟 `[P1-13-KILL] running_after_restart=0 pending+running=50 settled=50`、并发写 `[P1-13-CONCURRENT] tasks=200 done=200 locked_errors=0`、WAL `[P1-13-WAL] before=770472 after=0`（`--nocapture` 实录）。3/3 passed，0.56s。
- **2026-12-07 · T5 收口**：上游 P0-3 TESTPLAN §2.2 从 4 列改为 5 列，逐行标注「已自动化覆盖 / 真机复核」，§2.1 追加 P1-13 索引；四条 DoD + `cargo test --test hardening` 16 passed + `check-specs` 20 目录 0 警告。构建 release：`lumina.exe` 27,302,400 B，zip 9,852,485 B @10:04:24，包内结构核对一致。
- **2026-12-09 · C 组真机轻量复核（全过）**：C1 窗口不闪退+三按钮（`C:\t\evidence\TC-C1.txt` + `TC-C1-error-page.png`）、C2 两次强杀重启 locked=0/panic=0（`TC-A2-C2.txt`）、C3 10 分钟并发 locked=0（`TC-C3.txt`，**偏差：dev stderr 被 npm 吞改用应用文件日志口径**）、C4 批次3 -wal<1MB（手册 §0.6）、C5 损坏页→二次确认重建→corrupt=100 字节→还原 448,729,088 字节一致（`TC-C5.txt` + 截图）、C6 双开互斥生效（**偏差：第二进程停错误页不自动退出，需手动 kill**）。

**遗留**：~~C 组真机只做轻量复核（窗口真的出现 / 真实 `taskkill` / 页面画面 / 10 分钟 UI 并发），全过后 P0-3 与本规范才能翻「已验收」。~~ 2026-12-09 已复核全过，P0-3 与本规范 `SPEC.md` 同日均翻「已验收」。改动未提交、未推送，等用户明确指令。
