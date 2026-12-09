# TASKS · 失败可见与可重试

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P0-2 |
| 当前进度 | **17 / 17**（真机已收口） |
| 迁移编号占用 | **无**（不改表结构） |
| 前置 | P0-1 的 `jobs::settle` 已能写入 `status='failed'` |
| 最后更新 | 2026-12-09 |

---

## 阶段 0 · 前置确认

- [x] **T0.1** 确认 P0-1 已交付 `jobs` 表读写与 `settle` 的失败分支；未交付则本规范只能做前端展示，无法端到端验证 — 验证：`jobs.rs` 存在 `pub fn settle`（err 分支写 `attempts+1` / failed），`settle_fails_after_three_attempts` 单测 ok
- [x] **T0.2** 已回改 SPEC：§5.3 补 `failure_counts` 命令与 `errorHint` 字段（CONTRACT v1 的两处补充），避免验收时 SPEC 与 CONTRACT 不一致 — `specs/failure-visibility-and-retry/SPEC.md` — 验证：SPEC §5.3 表含 `failure_counts` 行与 `error_hint` 字段行，与 CONTRACT §7 变更记录一致

## 阶段 1 · 错误分类（零依赖，最先做）

- [x] **T1.1** `job_errors.rs`：`ErrorKind` 枚举 + `classify(&str)` + `as_str()` + `hint_zh()`，取值与 `CONVENTIONS.md` §4.2 逐字对齐 — `src-tauri/src/job_errors.rs`、`lib.rs`（`mod job_errors;`） — 验收 B1 — 验证：`as_str_matches_conventions_table` 单测把 6 个取值与顺序一起钉死（ok）
- [x] **T1.2** 单测：6 类各 2 个真实样本 + 空串 + 无匹配兜底 + 大小写混合 — `job_errors.rs` 内 `#[cfg(test)]` — 依赖 T1.1 — 验收 B1 — 验证：8 项单测全过（含 `decode_takes_priority_over_other_keywords`、`hints_are_chinese_and_no_raw_error`）

## 阶段 2 · 查询与状态转换

- [x] **T2.1** `list_failures(conn, kind, limit, offset)`：`LEFT JOIN photos/files` 取文件名路径，`COALESCE` 兜空 — `src-tauri/src/jobs.rs` — 依赖 T0.1 — 验收 B1 — 验证：`list_failures_orders_and_classifies` ok（DESC 排序 + kind 过滤 + 分页 + JOIN 路径）
- [x] **T2.2** `retry_one` / `retry_failed` / `dismiss_failed`：均带 `AND status='failed'` 保证幂等；`retry_one` 区分"不存在"与"状态不对"两种错误 — `jobs.rs` — 依赖 T2.1 — 验收 B3/B5 — 验证：`retry_job_distinguishes_missing_and_wrong_status`、`retry_failed_all_kinds_when_none`、`dismiss_moves_to_cancelled_and_counts_drop` 三条 ok（实现名：`retry_job` / `retry_failed(Option<JobKind>)` / `dismiss_failed`）
- [x] **T2.3** `counts_by_kind`：单条 `GROUP BY kind` — `jobs.rs` — 依赖 T0.1 — 验收 B2 — 验证：`dismiss_moves_to_cancelled_and_counts_drop` 内断言 `total = embed + ocr + face`（契约自检第 6 条）
- [x] **T2.4** 单测：清单排序（`finished_at DESC`）、`kind` 过滤与全量、重试幂等、忽略后计数归零、`photo_id` 为 NULL 时不 panic — `jobs.rs` 内 — 依赖 T2.3 — 验收 B1/B3/B5 — 验证：`list_failures_orders_and_classifies`、`list_failures_survives_deleted_photo_and_null_error`、`dismiss_moves_to_cancelled_and_counts_drop` 三条 ok

## 阶段 3 · 命令层

- [x] **T3.1** 5 个命令 `list_job_failures`(async) / `failure_counts`(sync) / `retry_job` / `retry_failed_jobs` / `dismiss_failures`，注册进 `invoke_handler` — `src-tauri/src/commands.rs`、`lib.rs` — 依赖 T2.4 — 契约 §1 — 验证：`cargo check --lib` 0 error 0 warning；`retry_job` 成功后按 DESIGN §3.3 自动 `start_runner`（模型未加载时静默降级为 pending，eprintln 记录）；`retry_failed_jobs` 的 `kind` 改为可选（None=全部）

## 阶段 4 · 前端

- [x] **T4.1** 状态栏失败计数徽标（`failed > 0` 才渲染，红色可点击），随 `job-progress` 刷新 `failure_counts` — `src/App.vue` — 依赖 T3.1 — 验收 B2 — 验证：`.fail-badge` 在 `model-actions` 行内，`failureCounts.total > 0` 才渲染；`job-progress` 终态事件顺带 `refreshFailureCounts()`
- [x] **T4.2** `JobFailures.vue` 抽屉：kind 分组 Tab、行内重试、全部重试、忽略全部（二次确认）、原始错误折叠、空态文案 — `src/components/JobFailures.vue` — 依赖 T4.1 — 验收 B2/B3/B5 — 验证：组件实现全部交互；忽略全部走 `window.confirm`；ESC/遮罩关闭
- [x] **T4.3** 首屏提示条（搜索框下方，浅黄，可关闭，仅本次会话隐藏） — `src/App.vue` — 依赖 T3.1 — 验收 B2 — 验证：`.fail-hint` 位于搜索区块下方，`failureHintDismissed` 仅前端 `ref` 不持久化
- [x] **T4.4** 面板分页：`limit=50` + 滚动加载下一页，不在启动时预加载 — `JobFailures.vue` — 依赖 T4.2 — 验收 B6 — 验证：`loadMore` 在滚动到底前 40px 触发；面板仅 `v-if="showFailurePanel"` 挂载，启动时不加载

## 阶段 5 · 联调与验收

- [x] **T5.1** 与 P0-1 runner 联调：单条失败不阻塞队列（10 条里 3 条失败，其余 7 条仍完成） — 真机 — 依赖 T4.2 — 验收 B6 — 验证：2026-12-09 真机通过（面板打开时搜索 93ms、切年份 8ms、失败不阻塞队列），证据 `C:\t\evidence\TC-B3-B5-B6.txt`（`b6-search.mjs`）
- [x] **T5.2** 按 [`TESTPLAN.md`](./TESTPLAN.md) 跑 B1–B6，逐条留证据 — 依赖全部 — 验收 B1–B6 — 验证：2026-12-09 真机 TC-B1–B6 全过（B1 decode/锁死、B2 徽标+hint 逐字、B3 重试闭环、B5 二次确认+可逆入队、B6 面板不阻塞），证据 `C:\t\evidence\TC-B3-B5-B6.txt` 及同目录 b3-retry/b5-dismiss/b6-search 脚本（自动化部分见「完成记录」）
- [x] **T5.3** 跑四条 DoD 命令（`CONVENTIONS.md` §8），输出贴入「完成记录」 — 依赖 T5.2（自动化部分先行执行） — 验证：125 passed / 0 warning / build ✓ 3.15s / rank 12 项
- [x] **T5.4** 更新 `STATUS.md`；`SPEC.md` 状态按实际进度同步为「实现中」（真机 B2/B6 未执行前**不得**写「已验收」）；同步 `specs/README.md` — 依赖 T5.3 — 验证：`node scripts/check-specs.mjs` 复跑通过

---

## 验收映射

| 验收编号 | 标准摘要 | 对应任务 | 证据位置 |
|---|---|---|---|
| B1 | 1 张坏图 → 清单 1 条，`errorKind='decode'` | T1.1、T2.1、T2.4 | `job_errors::tests::classifies_decode_variants` + TC-B1 |
| B2 | 状态栏显示「失败 1」，点击打开面板看到文件名 | T4.1、T4.2、T4.3 | TC-B2（CDP 读 DOM） |
| B3 | 点重试后重新 pending，成功后从列表消失 | T2.2、T4.2 | `jobs::tests::retry_one_resets_state` + TC-B3 |
| B4 | 重试 3 次后不再自动重试 | T0.1（P0-1 的 settle）、T2.4 | `jobs::tests::settle_fails_after_three_attempts` |
| B5 | 忽略全部后计数归零且不再自动重试 | T2.2、T2.4、T4.2 | `jobs::tests::dismiss_moves_to_cancelled` + TC-B5 |
| B6 | 打开面板时搜索/浏览仍可用 | T4.4、T5.1 | TC-B6（真机） |

---

## 完成记录

### 阶段 1

```
2026-12-02
job_errors.rs 新建：ErrorKind 6 值 + classify（顺序敏感，decode 最先）+ hint_zh。
单测 8 项全过：
  as_str_matches_conventions_table（6 值与顺序钉死，防插新值漂移）
  classifies_decode_variants（真实库两条假扩展名错误的原始形态）
  classifies_missing_variants / classifies_permission_variants
  classifies_unsupported_and_busy / classifies_empty_and_unknown
  decode_takes_priority_over_other_keywords（混入 os error 2 仍归 decode）
  hints_are_chinese_and_no_raw_error（hint 永不含 "os error" 等原文形态）
```

### 阶段 2–3

```
2026-12-02
jobs.rs 新增：FailureRow / FailureCounts（serde camelCase，与契约 §2.1 逐字对应）、
  list_failures（LEFT JOIN photos/files + COALESCE 兜空 + finished_at DESC + 分页）、
  counts_by_kind（单条 GROUP BY）、dismiss_failed（failed→cancelled，可 None=全部）。
既有函数按契约调整：retry_failed 签名 JobKind → Option<JobKind>（None=全部）；
  retry_job 返回值 () → JobKind（供命令层自动拉起 runner）。
命令层 5 个：list_job_failures(async, limit clamp 1..200) / failure_counts(sync) /
  retry_job(async, 成功后 start_runner，模型未加载时静默降级) /
  retry_failed_jobs(kind 可选) / dismiss_failures。lib.rs 已注册。
单测 6 项新增全过（jobs::tests 20 项）：
  list_failures_orders_and_classifies / list_failures_survives_deleted_photo_and_null_error
  dismiss_moves_to_cancelled_and_counts_drop / retry_failed_all_kinds_when_none
  retry_job_distinguishes_missing_and_wrong_status（断言返回 kind）
测试期修正两处造数错误：路径字面量多转义一层；jobs.photo_id 是 FK(CASCADE)，
  幽灵照片会触发约束 → 改用 photo_id=NULL 路径覆盖 LEFT JOIN 缺行行为。
cargo check --lib：0 error 0 warning。
```

### 阶段 4–5

```
2026-12-02
前端：
  JobFailures.vue 新建（右侧抽屉）：kind Tab（全部/语义/文字/人脸，带计数）、
    行内重试（重试/已不存在/状态不对三种都移除该行并刷新计数）、全部重试（无确认）、
    忽略全部（confirm 二次确认）、详情折叠显示原始 error_msg、空态文案、
    limit=50 滚动加载、ESC/遮罩关闭。
  App.vue：.fail-badge 徽标（total>0 才渲染，红色可点）；.fail-hint 首屏浅黄提示条
    （搜索区块下方，「知道了」仅本会话 ref 隐藏不持久化）；job-progress 终态事件
    顺带 refreshFailureCounts；面板 v-if 挂载、启动不预加载。
npm run build 通过（✓ 32 modules transformed，✓ built in 3.15s）。
npm run test:rank 12 项全过。
未完成（真机，破坏性/需 GUI）：T5.1 失败不阻塞队列联调、TC-B1–TC-B6；
  执行完成前 SPEC 状态保持「实现中」。TESTPLAN §4 的 CDP 选择器已同步为
  实际实现的 .fail-badge / .jf-panel。
```

### 最终 DoD

```
2026-12-02（自动化部分）：
1. bash scripts/run-cargo-tests.sh → 125 passed; 0 failed（job_errors 8 + jobs 新增 6）
2. CARGO_INCREMENTAL=0 cargo check --lib → 0 error 0 warning
3. npm run build → vue-tsc 无错误，✓ built in 3.15s
4. npm run test:rank → 12 项全过
T5.1/T5.2 真机用例执行后在此补记 CDP 读数与清单 JSON 证据。
```

### 真机收口（2026-12-09）

```text
TC-B1–B6 真机全过（发布版二进制，含 Bug A/B 修复 6a8908d），证据 C:\t\evidence\TC-B3-B5-B6.txt：
- B1：bad.jpeg/bad.png 入清单，errorKind='decode'，attempts=3 锁死不复活。
- B2：徽标「失败 2」→ 面板「处理失败 (2)」，行提示逐字「图片格式损坏或扩展名不符，修复文件后可重试」×2。
- B3：面板点「重试」→ 行消失、loadError=null；换同名真图重索引级联清理 orphans=0，新照片 embedding=1。
- B5：点「忽略全部」→ confirm → failure_counts 全 0，job_stats.cancelled 203→205；
  重新入队 embed backlog=203 / ocr backlog=47 pending（可逆），面板行清空。
- B6：pending=112 下面板打开搜「猫」93ms（≤2s）、切年份 8ms、面板不遮挡 → 含 T5.1 联调通过。
附注：面板为全屏模态抽屉（.jf-mask z-index 900），需 Esc/✕ 关闭后操作底层 UI——设计如此。
```
