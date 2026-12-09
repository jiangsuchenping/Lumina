# TESTPLAN · 任务队列真机用例自动化（P1-16）

> 对应 [`SPEC.md`](./SPEC.md) §7 / §8。上游真机见 [`../task-queue-and-resume/TESTPLAN.md`](../task-queue-and-resume/TESTPLAN.md) §2.2。

| 项 | 值 |
|---|---|
| 对应规范 | P1-16 |
| 用例总数 | 7（自动化 7 / 手工 0；本规范本身无真机用例） |
| 破坏性 | 无，内存库 + 临时目录 |
| 最后更新 | 2026-12-09（A 组真机复核回填：A1 不适用，A2/A3/A4 PASS，A5 环境偏差已裁决接受） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 11 x64 |
| 隔离 | 内存库 / ULID 临时目录；禁止触碰 `%APPDATA%` |
| 命令 | `cargo test --lib commands::tests` / `cargo test --test queue_e2e --test crash_recovery_e2e --test failure_e2e` / `bash scripts/test-all.sh` |

## 2. 用例表

### 2.1 Y1 · A1 幂等

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `enqueue_jobs_command_is_idempotent` | Y1 / A1 | `build_state` + 1 张照片，连续两次 `do_enqueue_jobs` | 首次 `{inserted:1,backlog:1}`；再次 `{inserted:0,backlog:1}`；`total` 不变 |
| `upstream_a1_step_matches_current_ui` | Y1 / A1 | grep 上游 TESTPLAN A1-ui 步骤 | 不含已删除的「开始索引」按钮，改为 `runQueueKind` / 命令层调用 |

### 2.2 Y2 · A4 取消

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `a4_cancel_counts_are_conserved` | Y2 / A4 | 200 pending + 1 running + 2 done → `cancel_pending` | cancelled=200、pending=0、running=1、done=2；再次调用返回 0 |
| `a4_cancelled_not_requeued_by_enqueue` | Y2 / A4 | 取消后 `enqueue_missing(Embed)` | 各照片已有 job 行，cancelled 数不被自动改回 pending |

### 2.3 Y3/Y4 · A2/A3 补强

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `a2_done_never_regresses_after_restart` | Y3 / A2 | 强杀前 settle 2 条 done → 重启 → 续跑 | `done_after >= 2`；最终 done=50、failed=0、status=ok |
| `a3_failed_stays_failed_until_explicit_retry` | Y4 / A3 | 三次失败 → `enqueue_missing(Embed)` | failed 行 attempts=3 不被 runner 复活；显式补队新增 1 条 pending |
| `a3_random_byte_jpg_classified_by_real_message` | Y4 / A3 | 随机字节 `.jpg` → `load_image_guess` → `classify` | 按真实错误串归类，断言与实现一致（不硬凑 decode） |

### 2.4 Y5 · 回填

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `test_all_includes_pure_e2e` | Y5 | grep `scripts/test-all.sh` | crash/pagination/failure/queue 四个 e2e 都在 L2 组 |
| `check_specs_no_warnings` | Y5 | `node scripts/check-specs.mjs` | 23 目录 0 警告（22 + 本规范） |

---

## 3. 真机复核（从上游继承，非本规范用例）

| 上游用例 | 自动化已覆盖 | 真机只需复核 | 真机结果（2026-12-09） |
|---|---|---|---|
| TC-A1-ui | 命令层幂等返回形状 | 实际入口（`runQueueKind`）连点后的 UI 反馈 | ✅ 不适用（embed 入口已改自动管线无按钮，幂等由自动化覆盖，见手册 §0.6 批次2） |
| TC-A2 | 守恒、done 不回退、续跑完成 | 真实 `taskkill /F`、进程级无 locked、`embeddings` 回到 266 | ✅ PASS（mid-run 强杀 pending=90+running=1 → 重启恢复，sum=1608=total 守恒零丢失，全日志 locked=0/panic=0；证据 `C:\t\evidence\TC-A2-C2.txt`） |
| TC-A3-real | 三次耗尽、failed 状态、显式补队口径 | 随机字节 `.jpg` 的真实日志 3 次计数 | ✅ PASS（日志恰 3 次解码失败 2026-12-09 15:48:23.025/.036/.049；证据 `C:\t\evidence\a3.mjs` + 应用日志 `lumina-2026-12-09.log`） |
| TC-A4 | 取消计数守恒、幂等 | ≤2s 实测、点击流程与 runner 当前任务停止 | ✅ PASS（取消计时；证据 `C:\t\evidence\a4-cancel.mjs`） |
| TC-A5 | 无 | 1 万条带模型 RSS <300MB、5 分钟压测 | 🟡 偏差已裁决（实测 RSS 884MB 超 <300MB，**用户裁决接受为环境偏差**；记录见 `docs/真机验收操作手册.md` §0.6 批次3） |

## 4. 证据留存

| 类型 | 位置 |
|---|---|
| 单测/e2e 输出 | 本规范 `TASKS.md`「完成记录」原文 |
| 日志数值 | 必须 `--nocapture` 实际跑出来再写 |

**纪律**：`cargo test` 输出先 `> /tmp/xxx.log 2>&1` 再 grep，避免 `tail` 吃掉失败用例名。
