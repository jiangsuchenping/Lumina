# TESTPLAN · 崩溃恢复真机用例自动化（P1-13）

> 对应 [`SPEC.md`](./SPEC.md) §7 / §8。上游真机用例见 [`../crash-recovery-and-wal/TESTPLAN.md`](../crash-recovery-and-wal/TESTPLAN.md) §2.2。

| 项 | 值 |
|---|---|
| 对应规范 | P1-13 |
| 用例总数 | 10（自动化 10 / 手工 0；本规范本身无真机用例） |
| 破坏性 | 无，全部使用临时目录 + `Drop` 清理 |
| 最后更新 | 2026-12-09（C 组真机轻量复核回填） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 11 x64（与上游 P0-3 一致） |
| 隔离 | 每用例独立临时目录，ULID 命名；禁止触碰 `%APPDATA%` |
| 命令 | `cargo test --lib` / `cargo test --test crash_recovery_e2e` / `npm run test:startup-model` / `npm run test:contract` |

## 2. 用例表

### 2.1 T1 · C1 启动分类

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `try_init_reports_db_open_failed_when_data_dir_is_file` | T1 / C1 | 创建普通文件当 `data_dir` → `try_init` | `Err`，`state=dbOpenFailed`，message 含该路径，`canRebuild=false` |
| `try_init_reports_locked_when_lock_held`（既有） | T1 / C1 | 目录存在 + 持锁 → `try_init` | 仍归 `locked`，不受目录守卫影响 |

### 2.2 T2 · 页面模型

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `startupTitlesAndBodiesCoverFiveStates` | T2 / C1,C5,C6 | 5 种 state 逐一取标题/正文 | 中文文案逐字匹配；`corrupted` 正文含「不影响原图」 |
| `startupButtonsC1HasThree` | T2 / C1 | `dbOpenFailed` 且有 dataDir | `["retry","openDataDir","quit"]` |
| `startupButtonsC6HasNoForceContinue` | T2 / C6 | `locked` | `["quit"]`，无 `rebuild`、无 `openDataDir` |
| `startupButtonsCorruptedRequiresCanRebuild` | T2 / C5 | `corrupted` × `canRebuild` 两值 | true 时有 `rebuild`，false 时无 |
| `startupStatusContractKeysUnchanged` | T2 | `test:contract` | Rust 快照与 TS interface 5 键逐字一致 |

### 2.3 T3 · 中断续跑

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `kill_simulated_restart_keeps_jobs_and_finishes` | T3 / C2 | 50 任务中 3 条 claim 不 settle → drop 连接 → `try_init` → 续跑到空 | `running=0`；`pending+running=50`；最终 `done=50`、`failed=0` |

### 2.4 T4 · 并发与 WAL

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `concurrent_scan_and_index_without_lock_errors` | T4 / C3 | 8 线程混合 photos upsert + claim/settle，直到任务跑完 | 错误列表无 `database is locked`；任务无重复/丢失；photos 条数正确 |
| `startup_checkpoint_shrinks_wal_below_1mb` | T4 / C4 | 写 1000 行使 `-wal` >0 → `try_init` | `-wal` 大小 < 1MB |

### 2.5 T5 · 文档回填

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `check_specs_no_warnings` | T5 | `node scripts/check-specs.mjs` | 20 目录 0 警告（19 + 本规范） |
| `upstream_testplan_annotated` | T5 | grep 上游 TESTPLAN §2.2 | 6 行都标注「已自动化 / 真机复核」 |

---

## 3. 真机复核（从上游继承，非本规范用例）

| 上游用例 | 自动化已覆盖 | 真机只需复核 | 真机结果（2026-12-09） |
|---|---|---|---|
| TC-C1 | 错误分类 + 页面文案/按钮 | 窗口**真的出现**、无 panic 闪退 | ✅ PASS（窗口出现不闪退、os error 183 归 dbOpenFailed、三按钮；`C:\t\evidence\TC-C1.txt` + `TC-C1-error-page.png`） |
| TC-C2 | running 归零 + 守恒 + 续跑完成 | 真实 `taskkill /F` 后进程行为 | ✅ PASS（两次强杀重启正常，全日志 locked=0/panic=0；`C:\t\evidence\TC-A2-C2.txt`） |
| TC-C3 | 并发写零 locked（缩短版） | 真机 10 分钟 UI 并发 + stderr 全文 | ✅ PASS（10 分钟并发 locked=0、扫描+2000、embed+2000；`C:\t\evidence\TC-C3.txt`。**偏差**：dev stderr 被 npm 吞，改用应用文件日志口径，已如实记录） |
| TC-C4 | checkpoint 后 `-wal` <1MB | 真机启动后一眼确认 | ✅ PASS（批次3 执行，启动后 -wal < 1MB；`docs/真机验收操作手册.md` §0.6，无独立 TC 文件） |
| TC-C5 | 截断归类 + 重建改名 | 页面交互与重启流程 | ✅ PASS（损坏页含「不影响原图」→二次确认重建→corrupt=100 字节→还原一致；`C:\t\evidence\TC-C5.txt` + `TC-C5-1/2.png`） |
| TC-C6 | 锁互斥 + 页面无强制继续 | 真双进程窗口与 A 不受影响 | 🟡 PASS 带偏差（互斥生效、A 不受影响；**偏差：第二进程停错误页不自动退出，需手动 kill**；手册 §0.6 批次4） |

## 4. 证据留存

| 类型 | 位置 |
|---|---|
| 单测输出 | 本规范 `TASKS.md`「完成记录」原文 |
| e2e 输出 | `cargo test --test crash_recovery_e2e` 全文（失败必须抓用例名，禁用 `tail` 截断） |
| 页面模型输出 | `npm run test:startup-model` 全文 |

**纪律**：`cargo test` 输出先 `> /tmp/xxx.log 2>&1` 再 grep，避免 `tail` 吃掉失败用例名。
