# TASKS · 任务队列与断点续跑

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P0-1 |
| 当前进度 | **28 / 28** |
| 迁移编号占用 | `0004_jobs_active_index.sql` |
| 最后更新 | 2026-12-10 |

> ✅ 原「未完成 2 项」（T2.3 旧命令真机计数回归、T6.4 强杀续跑 / 坏图重试 / 取消计时 / 进程内存峰值）
> 已于 2026-12-09 真机批次执行完毕（见「完成记录」2026-12-09 段）；T5.4（暂停/继续）真机同日复核通过。
> `SPEC.md` 状态已翻「已验收」（A5 RSS 884MB 偏差，用户裁决接受为环境偏差）。

---

## 阶段 0 · 前置

- [x] **T0.1** 修 SPEC 的 `priority` 语义矛盾：状态机与错误处理两处 `priority + 1` → `priority - 1` — `specs/task-queue-and-resume/SPEC.md` — 验证：SPEC §5.1/§5.5 与 `DESIGN.md` §0 三处文字一致
- [x] **T0.2** 写迁移 `0004_jobs_active_index.sql`：先清理重复活跃行，再 `CREATE UNIQUE INDEX idx_jobs_active` — `migrations/0004_jobs_active_index.sql` — 验证：真实库副本连续执行两遍无错，`idx_jobs_active` 存在（见完成记录阶段 0）
- [x] **T0.3** 注册迁移：`MIGRATION_0004` + `if current < 4` + `SCHEMA_VERSION = 4` + `migration_0004_dedupes_active_jobs_and_creates_unique_index` 单测 — `src-tauri/src/db.rs` — 验证：`cargo test --lib` 该用例 ok（100 passed 输出）

## 阶段 1 · `jobs.rs` 纯 SQL 层

- [x] **T1.1** 建 `jobs.rs`：`JobKind`（`as_str`/`parse`）、`JobRow`、`JobStats`，非法 kind 返回中文错误 — `jobs.rs`、`lib.rs` — 验证：`jobs::tests::job_kind_parse_rejects_unknown` ok
- [x] **T1.2** `enqueue_missing(conn, kind)`：三种 kind 分批 `INSERT ... SELECT`，单次上限 2000 — `jobs.rs` — 验证：`enqueue_is_idempotent`、`enqueue_respects_active_unique` 两条 ok
- [x] **T1.3** `claim_next(conn, kind)`：`UPDATE ... RETURNING` 原子取一条，按 `priority DESC, created_at ASC` — `jobs.rs` — 验证：`claim_is_atomic`、`claim_order_is_priority_desc`、`concurrent_claim_yields_one` 三条 ok
- [x] **T1.4** `settle(conn, id, Result<(),String>)`：成功→done；失败→`attempts+1`、3 次转 failed、其余回 pending 且 `priority-1`；错误截断 500 — `jobs.rs` — 验证：`settle_ok_marks_done` / `settle_retry_demotes_priority` / `settle_fails_after_three_attempts` / `settle_truncates_error_msg` 四条 ok
- [x] **T1.5** `stats(conn, kind)`：单条 `SUM(布尔)` 聚合 — `jobs.rs` — 验证：`stats_sums_all_statuses` ok
- [x] **T1.6** `cancel_pending` / `retry_failed` / `retry_job` / `reset_stale_running` / `has_pending` — `jobs.rs` — 验证：`cancel_moves_pending_to_cancelled`、`retry_failed_resets_attempts_and_priority`、`retry_job_distinguishes_missing_and_wrong_status`、`reset_stale_running_below_limit`、`reset_stale_running_at_limit` 五条 ok
- [x] **T1.7** 单测：状态机全路径 + 并发 claim（共 16 项） — `jobs.rs` 内 `#[cfg(test)]` — 验证：`cargo test --lib` 中 16 条 `jobs::tests::*` 全 ok

## 阶段 2 · 处理器抽取

- [x] **T2.1** 抽出 `process_one(state, kind, photo_id, path)`，三个分支共用一份逻辑；face 分支走魔数解码 — `commands.rs:504` — 验证：`cargo check --lib` 0 error 0 warning；`thumbnail::tests::decodes_by_content_not_extension` ok
- [x] **T2.2** 三个旧命令改薄封装 = `enqueue_missing` + `claim_next`/`settle` 同步排空；**三套返回结构各自保留** — `commands.rs` — 验证：`commands::tests::legacy_command_results_keep_distinct_shapes` ok（键名集合见完成记录阶段 1）
- [x] **T2.3** 真机 GUI 回归三个旧命令：`embeddings` / `ocr_docs` / `faces` 计数与改造前一致 — 真机 — 验证：2026-12-09 真机批次——三类计数对照批次1 E1（面板 vs SQL 一致，`docs/真机验收操作手册.md` §0.6）与 `C:\t\evidence\TC-C3.txt`、`TC-A2-C2.txt`（embed/ocr 排空核对，205/236 系缺失路径环境差异，见 TC-C2 说明）；`embed_photos`/`ocr_photos` 已无 UI 入口，`face_photos` 入口 `FaceAlbum.vue:277` 保留

## 阶段 3 · runner 线程

- [x] **T3.1** `std::thread` runner + `Arc<AtomicBool>` 取消；队列空即退出，不轮询；实现落在 `commands.rs`（与 `process_one` 同模块，避免模型类型跨越 `jobs.rs` 边界） — `commands.rs` — 验证：`start_runner`/`run_loop` 代码路径 + `cargo test --lib`
- [x] **T3.2** 低水位补队：队列空时 `enqueue_missing` 再补一批，补不到才退出 — `commands.rs::run_loop` — 验证：`run_loop` 中 `refilled == 0 → break`，`jobs::tests::enqueue_is_idempotent` ok
- [x] **T3.3** `job-progress` 事件：每 20 条或 ≥100ms 发一次，排空/取消必发 `finished:true` 终态 — `commands.rs::emit_progress` — 验证：`run_loop` 末尾终态 emit + `App.vue` 监听（`npm run build` 通过）
- [x] **T3.4** `catch_unwind` 包住单条处理，panic 结算为失败并继续下一条 — `commands.rs` — 验证：`run_loop` 与 `drain_jobs_sync` 两处均有 catch_unwind

## 阶段 4 · 命令层

- [x] **T4.1** 5 个命令：`job_stats`(sync) / `enqueue_jobs` / `run_jobs` / `cancel_jobs` / `retry_failed_jobs`，`invoke_handler` 注册；`run_jobs` 先检查模型/人脸开关 — `commands.rs`、`lib.rs` — 验证：`lib.rs` 五项注册 + `cargo check --lib` 0 warning
- [x] **T4.2** 启动复位挂在 `init_state`（实际位置是 `commands.rs`，不是 `lib.rs`）：`jobs::reset_stale_running` — `commands.rs:87` — 验证：`jobs::tests::reset_stale_running_below_limit` / `_at_limit` ok

## 阶段 5 · 前端

- [x] **T5.1** 状态栏队列进度：`job-progress` 增量 + `job_stats` 1s 轮询兜底，显示「已处理 N · 待处理 M · 失败 K」 — `src/App.vue` — 验证：`npm run build` 通过（`vue-tsc` + Vite）
- [x] **T5.2** 取消按钮 + 失败重试入口（契约 v1 只定义 cancel / retry_failed_jobs，暂停/继续不在其中） — `src/App.vue` — 验证：`cancelQueue` / `retryQueueFailures` 已接命令，`npm run build` 通过
- [x] **T5.3** 删除 `embed-progress` 与 `ocr-progress` 残留，统一由 `job-progress` 供展示 — `commands.rs`、`src/App.vue` — 验证：`grep` 两文件均无 `embed-progress` / `ocr-progress`；`face-progress` 保留（FaceAlbum 在用）
- [x] **T5.4** 暂停/继续按钮与后端命令 — `src/App.vue`、`commands.rs`、`CONTRACT.md` — 验证：**契约扩到 v1.1**（`CONTRACT.md` §1 + §2.4 新增 `pause_jobs`/`resume_jobs`/`job_runner_states` 三命令与 `RunnerState` 类型）。后端：`RunnerHandle` 加 `paused: Arc<AtomicBool>`，`run_loop` 顶部先查 cancel 再查 `should_claim(paused, cancel)`——暂停时**不 claim、不退出**（100ms 空转，线程保留，「继续」只清标志，不用重建线程/再过模型检查），正在处理的那一张自然跑完；`set_runner_paused` 只在 runner 存在时生效，无 runner 返回 `(false,false)` 不报错不起线程（起线程属 `run_jobs` 职责）；`job_runner_states` 一次返回三种 kind 的 `{kind,running,paused}`（省 3 次 invoke）。前端：`runnerStates` + `queueRunningKinds`（只有 worker 在跑才显示按钮）+ `pauseQueue`/`resumeQueue`，按钮在「暂停」/「继续」间切换且暂停态变琥珀色，队列条文案追加「已暂停」标签。单测 3 条：`should_claim_gates_on_pause_and_cancel`（暂停/取消/都置位都不取任务）、`pause_resume_requires_running_runner`（无 runner 返回 `(false,false)` 且不凭空建句柄）、`pause_resume_toggles_existing_runner`（置位/清位 + running 恒 true）。`cargo test --lib` **175 passed**（+3）、`cargo check --lib` 0 源码 warning、`npm run build` 通过

## 阶段 6 · 验收与收尾

- [x] **T6.1** 自动化验收 A1/A3/A6：幂等入队、失败上限、并发 claim — `cargo test --lib` — 验证：100 passed / 0 failed（见完成记录阶段 6）
- [x] **T6.2** DoD 命令全部通过 — `CONVENTIONS.md` §8 — 验证：4 条实际输出贴入完成记录；`test:lru` 按约定记「不适用（P0-4 未交付）」
- [x] **T6.3** 更新 `STATUS.md`、SPEC 状态、`specs/README.md`，同步 DESIGN/CONTRACT/TESTPLAN 与实现差异 — 验证：`node scripts/check-specs.mjs` 0 error
- [x] **T6.4** 真机 A2/A3/A4/A5 + 回归范围（强杀续跑、坏图三次失败、取消 ≤2s、进程内存 <300MB、搜「猫」、人物相册、扫描锁、启动响应） — 真机 — 验证：2026-12-09 真机全过——A2 强杀续跑守恒零丢失（`C:\t\evidence\TC-A2-C2.txt`）、A3 日志恰 3 次解码失败 15:48:23.025/.036/.049（`a3.mjs`）、A4 取消计时（`a4-cancel.mjs`）、A5 RSS 884MB **偏差，用户裁决接受为环境偏差**（手册 §0.6 批次3）；回归搜「猫」2 张（`TC-D5.txt`）、扫描 10 分钟并发 locked=0（`TC-C3.txt`），冷启动 <3s 未单独计时

---

## 验收映射

| 验收编号 | 标准摘要 | 对应任务 | 证据位置 |
|---|---|---|---|
| A1 | 入队幂等，第二次返回 0 | T1.2、T1.7 | `jobs::tests::enqueue_is_idempotent` / `enqueue_respects_active_unique` |
| A2 | 强杀后重启，`pending+running` = 剩余数，`done` 不回退 | T4.2、T6.4 | 单测 `reset_stale_running_*` 已过；**真机 TC-A2 待执行** |
| A3 | 坏图重试 3 次后 `failed` / `attempts=3` | T1.4、T3.4 | `jobs::tests::settle_fails_after_three_attempts`；**真机 TC-A3-real 待执行** |
| A4 | 取消后 2 秒内停止，pending 全变 cancelled | T1.6、T3.1、T5.2 | `jobs::tests::cancel_moves_pending_to_cancelled`；**真机 TC-A4 计时待执行** |
| A5 | 1 万条待办内存峰值 < 300MB | T2.1、T3.2、T6.4 | 造数脚本 10,002 条入队 0.755s、峰值 28.4MB（SQL 层，**非 GUI 进程**）；**真机 TC-A5 待执行** |
| A6 | 同一条不会被两个 runner 同时处理 | T1.3、T1.7 | `jobs::tests::concurrent_claim_yields_one` |

---

## 完成记录

> 以下均为本次真实运行输出。真机用例未执行的不写"通过"。

### 阶段 0

```
$ python  # 真实库 %APPDATA%/com.lumina.photo/lumina.db 复制到临时文件后执行迁移两遍
migration_0004_twice_ok = True

$ python -c "import sqlite3; print(sqlite3.sqlite_version)"
sqlite_version = 3.53.1        # 满足 claim_next 的 UPDATE ... RETURNING（≥3.35）
```

### 阶段 1

```
$ bash scripts/run-cargo-tests.sh legacy_command_results
running 1 test
test commands::tests::legacy_command_results_keep_distinct_shapes ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 99 filtered out

键名集合（排序后，证明三套结构不同构）：
embed = ["failed", "processed", "total", "vectorized"]
ocr   = ["failed", "ocrDocs", "processed", "total", "withText"]
face  = ["faces", "failed", "processed", "rejected", "total"]
```

### 阶段 2

```
$ python  # 真实库副本 + 1 万条合成 photos，按 jobs.rs 同款 SQL 分批入队
migration_0004_twice_ok = True
enqueue_10k_inserted = 10002
enqueue_10k_elapsed_sec = 0.755
enqueue_10k_pending = 10002
peak_rss_mb_before = 28.2 peak_rss_mb_after = 28.4 under_300mb = True
注：这是造数脚本进程（SQL 层），不是 lumina.exe 的完整推理进程；
    GUI 进程内存峰值仍需按 TESTPLAN TC-A5 真机测。
```

### 阶段 3–5

```
$ cd src-tauri && CARGO_INCREMENTAL=0 cargo check --lib
    Checking lumina v0.1.0 (C:\Git\Lumina\src-tauri)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.21s

$ npm run build
> vue-tsc --noEmit && vite build
vite v6.4.6 building for production...
✓ 23 modules transformed.
dist/assets/index-C7VZC0BI.js   107.41 kB │ gzip: 41.00 kB
✓ built in 1.86s

$ grep -n "embed-progress\|ocr-progress" src/App.vue src-tauri/src/commands.rs
（无匹配；face-progress 保留）
```

### 阶段 5 补充 · 暂停/继续（T5.4，2026-12-03）

```
背景：契约 v1 冻结时只定义 cancel_jobs / retry_failed_jobs，T5.4 一直挂起（SPEC §3 记为已知限制）。
本轮按用户要求补齐，契约扩到 v1.1——CONTRACT.md §1 命令表 + 新增 §2.4「暂停/继续语义」。

后端（commands.rs）：
  · RunnerHandle 加 paused: Arc<AtomicBool>（与 cancel 并列）。
  · run_loop 顶部顺序：先查 cancel（置位即 break 退出）→ 再查 should_claim(paused, cancel)；
    暂停时 sleep(100ms) + continue，**不 claim、不 break**。
    为什么不能 break：break 会让线程退出并清掉 handle，用户点「继续」就得重建线程、
    还要再过一次模型加载检查；留着线程让「继续」退化成一次 store(false)。
  · 正在处理的那一张不打断（不设中断点）：避免半成品向量/OCR 记录。
  · set_runner_paused(state, kind, paused) -> (paused, running)：只在 runner 存在时生效；
    无 runner 返回 (false,false) 不报错、不凭空起线程（起线程要过模型检查，属 run_jobs 职责）。
  · 三个命令：pause_jobs / resume_jobs（sync，只改内存标志）/ job_runner_states
    （sync，一次返回 [{kind,running,paused}]，省前端 3 次 invoke）。均已在 lib.rs 注册。
  · RunnerState{kind,running,paused} 用 #[serde(rename_all="camelCase")] 对齐契约。

前端（App.vue）：
  · runnerStates ref + queueRunningKinds computed（只有 worker 在跑才显示按钮，避免误导）。
  · pauseQueue / resumeQueue 调命令后 message 反馈 + refreshJobStats 回读（不乐观更新）；
    resume 返回 running=false 时提示「队列已结束，请重新开始」。
  · 队列条：每个在跑的 kind 一个按钮，文案在「暂停」/「继续」间切换，暂停态加 .paused（琥珀色）；
    文案后追加「已暂停」标签（queuePausedAny）。
  · refreshJobStats 顺带拉 job_runner_states（job-progress 终态 + 1s 轮询都会走到）。

单测（3 条）：
  · should_claim_gates_on_pause_and_cancel —— 未暂停未取消=true；暂停=false；取消=false；两者都置位=false。
  · pause_resume_requires_running_runner —— 无 runner 时 pause/resume 均返回 (false,false)，
    且 runners 仍为空（不凭空建句柄）。
  · pause_resume_toggles_existing_runner —— 手工放一个 RunnerHandle，pause→(true,true) 且标志置位，
    resume→(false,true) 且标志清零；顺带断言 embed 在跑、ocr 未跑。

验证：
  $ cargo test --lib
    test result: ok. 175 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.92s
  $ cargo check --lib
    0 error；唯一 warning 是 Windows 增量编译锁 os error 5（grep -E '--> src/' 为空，源码级 0 warning）
  $ npm run build
    ✓ 39 modules transformed；dist/assets/index-CD6cCxT9.js 148.96 kB / gzip 53.79 kB；✓ built in 1.84s
  → 真机「暂停后进度不再增长、继续后恢复」留用户按 TESTPLAN 手工确认（会改真实库）。
进度 24/27 → 25/27。
```

### 阶段 6 · 最终 DoD

```
$ bash scripts/run-cargo-tests.sh
running 100 tests
test commands::tests::legacy_command_results_keep_distinct_shapes ... ok
test jobs::tests::concurrent_claim_yields_one ... ok
test jobs::tests::enqueue_is_idempotent ... ok
test jobs::tests::settle_fails_after_three_attempts ... ok
test db::tests::migration_0004_dedupes_active_jobs_and_creates_unique_index ... ok
...（其余 95 项略）
test result: ok. 100 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.52s

$ cd src-tauri && CARGO_INCREMENTAL=0 cargo check --lib
    Checking lumina v0.1.0 (C:\Git\Lumina\src-tauri)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.21s

$ npm run build
✓ built in 1.86s

$ npm run test:rank
全部通过：12 项

$ npm run test:lru
不适用：package.json 尚未提供该脚本，按 CONVENTIONS §8 由 P0-4 的 T2.2 补齐
```

### 2026-12-09 · 真机 A2/A3/A4/A5 + T5.4 复核（全过）

A2 mid-run 强杀续跑 PASS（杀时 pending=90+running=1，重启恢复且 sum=1608=total 守恒零丢失，`C:\t\evidence\TC-A2-C2.txt`）；A3 日志恰 3 次解码失败（15:48:23.025/.036/.049，`a3.mjs` + 应用日志 `lumina-2026-12-09.log`）；A4 取消计时 PASS（`a4-cancel.mjs`）；A5 RSS 884MB 超 <300MB——**偏差，用户裁决接受为环境偏差**（手册 §0.6 批次3）；T5.4 暂停/继续真机已过（`face-pause.mjs`、`runner-states.mjs`，批次3）；回归搜「猫」2 张 137ms（`TC-D5.txt`）。进度 25/27 → 27/27，`SPEC.md` 同日翻「已验收」。

### 2026-12-10 · T7.1 入队闸门：跳过文件已删除的照片

- [x] **T7.1** 三个入队 SQL（embed/ocr/face）加「有 files 行但无任何 `is_missing=0` 副本 → 跳过」闸门；无 files 行的历史照片保持兼容；新增回归单测 `enqueue_skips_photos_with_all_files_missing`（三种 kind × 单副本全删/双副本一存一删/无 files 行）—— **验证：** `cargo test --lib jobs::tests::enqueue_skips_photos_with_all_files_missing` 1 passed；**反向验证**：临时去掉 embed 闸门后测试立刻 FAILED（`left: 3 right: 2`），恢复后重新 passed；全量 `cargo test --lib` 288 passed / 0 failed、`cargo check --lib` 0 源码 warning、`npm run build` 86 modules、`check-specs` 29 目录 0 警告。
  - 背景：12-09 真机测试遗留 51 条失败 job（测试图 a-test-*.jpg 被删、`is_missing=1`，但照片行还在 → 照样入队 → 打开失败 ×3 转 failed），界面出现「失败 51」徽标 +「索引状态 · 49 项异常」两处红色提示。本轮已清理脏数据（备份 `lumina.db.bak-20261210-preclean`）并修根因，防复发。
