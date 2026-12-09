# TESTPLAN · 任务队列与断点续跑

> 上游：[`SPEC.md`](./SPEC.md) §7 验收标准。本文件把"标准"落成"可执行的用例"。
> 验证命令统一见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P0-1 |
| 用例总数 | 18（自动化 13 / 手工 5；其中 4 项手工的判定环节已由 P1-16 自动化覆盖） |
| 最后更新 | 2026-12-09（真机 A1–A5 与 T5.4 暂停/继续回填） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（2026-12-02 实测路径；266 张照片 / 266 向量 / 266 OCR / 72 人脸） |
| 造数库 | 临时目录，`lumina.db` + 1 万条合成 `photos` 记录 |
| CLIP 模型 | `cn-clip-vit-b16-onnx-v2-preproc2` |
| 单测库 | `Connection::open_in_memory()`，**不加载任何模型** |

---

## 2. 用例表

### 2.1 单元测试（`src-tauri/src/jobs.rs` 内）

| 用例 | 对应验收 | 前置 | 步骤 | 期望结果 |
|---|---|---|---|---|
| `enqueue_is_idempotent` | A1 | 内存库，3 张照片无向量 | 连调 `enqueue_missing(Embed)` 两次 | 第一次 3，第二次 **0** |
| `enqueue_respects_active_unique` | A1 | 已有一条 embed pending | 再入队同照片 | 不新增；`jobs` 总行数不变 |
| `claim_is_atomic` | A6 | 5 条 pending | 单线程连调 `claim_next` 5 次 | 5 个**不同** id，第 6 次 `None` |
| `concurrent_claim_yields_one` | A6 | 1 条 pending | 两个线程各 `claim_next` 一次 | 恰一个拿到 `Some`，另一个 `None` |
| `settle_ok_marks_done` | A3 | 1 条 running | `settle(Ok(()))` | `status='done'`，`finished_at` 非空，`error_msg` NULL |
| `settle_retry_demotes_priority` | A3 | 1 条 running，priority=5 | `settle(Err("x"))` | `status='pending'`、`attempts=1`、**`priority=4`** |
| `settle_fails_after_three_attempts` | A3 | attempts=2 的 running | `settle(Err("x"))` | `status='failed'`、`attempts=3`，**不再回 pending** |
| `settle_truncates_error_msg` | — | 1 条 running | 传 2000 字符错误 | 入库 `length(error_msg) == 500` |
| `cancel_moves_pending_to_cancelled` | A4 | 10 条 pending | `cancel_pending` | 返回 10；pending=0、cancelled=10 |
| `retry_failed_resets_attempts_and_priority` | A4 | 2 条 failed（attempts=3, priority=3） | `retry_failed` | 2 条变 pending，attempts=0，priority=5 |
| `reset_stale_running_below_limit` | A2 | 1 条 running，attempts=1 | `reset_stale_running` | → pending，`started_at` NULL |
| `reset_stale_running_at_limit` | A2 | 1 条 running，attempts=3 | `reset_stale_running` | → failed，**不回 pending**（防无限重启） |
| `stats_sums_all_statuses` | A2 | 造 1/1/1/1/1 五种状态 | `stats` | 各计数 = 1，total = 5 |

### 2.2 集成 / 真机

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 / 阈值 | 已自动化覆盖（P1-16） | 真机结果（2026-12-09） |
|---|---|---|---|---|---|---|---|
| TC-A2 | A2 | 手工 | 真实库，先删掉 `embeddings` 中 50 条制造待办 | 1) `enqueue_jobs(embed)` 2) `run_jobs` 3) 跑 3 秒后 `taskkill /F /IM lumina.exe` 4) 重启 5) `job_stats` | 重启后 `pending+running` = 中断时剩余数；`done` **不小于**中断前的值（不回退）；无 `database is locked` | ✅ 守恒 / done 不回退 / 续跑完成：`crash_recovery_e2e::kill_simulated_restart_keeps_jobs_and_finishes`；真实 `taskkill`、无 locked、耗时留真机 | ✅ PASS（杀时 pending=90+running=1 → 重启恢复 91，sum=1608=total 守恒零丢失，全日志 locked=0/panic=0；证据 `C:\t\evidence\TC-A2-C2.txt`） |
| TC-A4 | A4 | 手工 | 队列中有 ≥200 条 pending | 1) 点「取消」 2) 用 `job_stats` 每秒查一次 | ≤2 秒内 `running=0` 且 `pending=0`；`cancelled` 等于取消时的 pending 数 | ✅ 计数守恒 / 幂等 / 不被 enqueue 复活：`queue_e2e`（2 条）；≤2s 计时与点击流程留真机 | ✅ PASS（取消计时；证据 `C:\t\evidence\a4-cancel.mjs`） |
| TC-A5 | A5 | 压测 | 造数库 1 万条 `photos`（无缩略图、无向量） | 1) `enqueue_jobs(embed)` 2) 任务管理器盯内存峰值 3) 跑 5 分钟 | 进程内存峰值 **< 300MB**；对比基线：改造前 `embed_photos` 全量 `Vec` 在 1 万条时实测（记录数值） | ⬜ 无：1 万条带模型推理的 GUI 进程 RSS 必须真机测 | 🟡 偏差已裁决（实测 RSS 884MB 超 <300MB，**用户裁决接受为环境偏差**；记录见 `docs/真机验收操作手册.md` §0.6 批次3） |
| TC-A3-real | A3 | 手工 | 真实库那 2 张「假扩展名」文件（`金价下跌原因及市场分析.jpeg` 实为 PNG、`4.png` 实为 JPEG）**若已修复则用新造的坏图** | 1) 放一张内容为随机字节的 `.jpg` 2) 入队并跑 3) 观察 `attempts` 与 `status` | 第 3 次后 `status='failed'`、`attempts=3`；日志中该文件只出现 3 次失败，**不再自动重试** | ✅ 三次耗尽 / failed 不被 runner 复活 / 显式 enqueue 可补队 / 随机字节 `.jpg` 归类：`failure_e2e`（A3 两条 + B1）；真实日志 3 次计数留真机 | ✅ PASS（日志恰 3 次解码失败 2026-12-09 15:48:23.025/.036/.049；证据 `C:\t\evidence\a3.mjs` + 应用日志 `lumina-2026-12-09.log`） |
| TC-A1-ui | A1 | 手工（入口已变更） | 索引已完成的库 | 1) 通过 `runQueueKind('embed')` 入口连续触发两次（**当前 UI 无「开始索引」按钮，索引全自动**） 2) 看 `job_stats.total` | 第二次 `inserted=0`，`total` 不变；命令层幂等已由 [`P1-16`](../queue-automation/TESTPLAN.md) 单测覆盖 | ✅ 命令层幂等返回形状：`commands::tests::enqueue_jobs_command_is_idempotent`；实际入口 UI 反馈留真机 | ✅ 不适用（embed 入口已改自动管线无按钮，幂等由自动化覆盖，见手册 §0.6 批次2） |

> **A3 口径澄清（P1-16）**：「不再自动重试」指 **runner 的 attempts 上限**——三次失败后任务停在 `failed`，`claim_next` 不再认领；它**不是**「用户显式补队也不生效」。后者与 P1-15 的「忽略可逆」一致：`enqueue_missing_reviving` 会为没有产物的照片新建 `pending`，原 `failed` 行保持不变。详见 [`../queue-automation/DESIGN.md`](../queue-automation/DESIGN.md) §3.4。
>
> **2026-12-07 补充（入队死循环修复）**：本条口径原本无法同时成立——「显式补队能复活 failed」与「自动补水不得复活 failed」共用同一个 `enqueue_missing`，真机因此刷出 12 万行垃圾任务。现按调用方拆分：自动路径（runner 低水位补水、watcher 对账、旧命令排空循环）用带闸门的 `enqueue_missing`，人触发的「补充入队」/「重建索引」用 `enqueue_missing_reviving`。**两份定稿口径均未改动**，只是各归其位；文件重新出现时 `scanner::index_one` / `reconcile_missing_files` 会调 `jobs::reset_abandoned_jobs` 清零 `attempts` 解除闸门（红线 2：索引必须能从原图重建）。
>
> **2026-12-09 真机补记（T5.4 暂停/继续）**：真机已过——`pause_jobs`/`resume_jobs`/`job_runner_states` 真实点击流程与「暂停后进度停、继续后恢复」复核通过，证据 `C:\t\evidence\face-pause.mjs`、`C:\t\evidence\runner-states.mjs`（批次3）。

---

## 3. 造数方法

### 3.1 1 万条合成照片（TC-A5 用）

```sql
-- 对临时库执行；不写 files 表（不产生真实文件 IO），只为压队列
WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n < 10000)
INSERT INTO photos (id, content_hash, display_name, taken_at, created_at, updated_at)
SELECT printf('fake-%05d', n), printf('hash-%05d', n), printf('p%05d.jpg', n),
       '2024-01-01T00:00:00+00:00', '2024-01-01T00:00:00+00:00', '2024-01-01T00:00:00+00:00'
FROM seq;
```

清理：

```sql
DELETE FROM photos WHERE id LIKE 'fake-%';
DELETE FROM jobs;
```

⚠️ 这些合成照片**没有** `files` 行，`process_one` 取不到文件路径，因此 TC-A5 期间 1 万条会**全部失败**并消耗重试次数。内存峰值仍可测，但**跑完必须执行上面的清理**（尤其 `DELETE FROM jobs`），否则后续用例会被 1 万条失败项污染。

⚠️ 合成照片**没有** `files` 行。若入队 SQL 依赖 `JOIN files`，这 1 万条会入不了队——压测前先确认入队 SQL 不强制 join（`DESIGN.md` §4.1 的 embed SQL 只 `FROM photos p`，满足）。若要更贴近真实，先补 `files` 行。

### 3.2 制造"待办"

```sql
-- 删 50 条向量，制造 50 个待办
DELETE FROM embeddings WHERE photo_id IN (SELECT id FROM photos LIMIT 50);
```

### 3.3 制造"stale running"（TC-A2 的前置，也可独立测）

```sql
UPDATE jobs SET status='running', started_at='2024-01-01T00:00:00+00:00' WHERE rowid <= 5;
```

---

## 4. 手工验证步骤（写清"点哪里、看什么、怎么计时"）

### TC-A2 断点续跑

1. 关闭 Lumina，备份 `lumina.db`（**必须**，后面要 `taskkill`）。
2. 用 3.2 的 SQL 删 50 条向量。
3. 启动，等自动流水线跑到 embed 阶段，状态栏出现「x/50」。
4. `taskkill /F /IM lumina.exe`（**强杀，不要正常关闭**）。
5. 重新启动，打开控制台跑 `job_stats('embed')`，记录 `pending/running/done`。
6. 判定：`pending + running` 等于中断瞬间的剩余数（允许 ±3，因为强杀瞬间正在处理的那张会回 pending）；`done` 不小于中断前。
7. 等队列跑完，`embeddings` 计数应回到 266。

### TC-A4 取消

1. 用 3.2 制造 200+ 待办。
2. 启动 `run_jobs`，状态栏开始计数。
3. 计时开始，点「取消」。
4. 每 200ms 跑一次 `job_stats`。
5. 判定：从点击到 `running=0 && pending=0` 的耗时 ≤ 2000ms。

### TC-A5 内存压测

1. 用 3.1 造 1 万条。
2. 启动，任务管理器 → 详细信息 → `lumina.exe` → 提交大小。
3. 通过 `runQueueKind('embed')` 入口触发入队（**当前 UI 无「开始索引」按钮，索引全自动**），每 30 秒记录一次峰值。
4. 判定：峰值 < 300MB。
5. 清理（3.1 的 DELETE）。

---

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| 语义搜索 | 搜「猫」仍返回 2 张（断崖截断未被破坏）；弱相关角标仍显示 |
| OCR 搜索 | 图内文字搜索仍能命中 |
| 人物相册 | 72 张人脸 / 0 个人物簇的计数口径不变；待确认区仍能排除与恢复 |
| 扫描 | 扫描期间切人物相册 ≤100ms 就绪（独立连接未被破坏） |
| 启动 | 冷启动到首屏 < 3 秒；窗口可立即最大化（异步命令未被破坏） |

---

## 6. 证据留存

| 类型 | 存放位置 | 命名 |
|---|---|---|
| 单测输出 | 贴进 `TASKS.md`「完成记录」 | 原文，不删减 |
| 真机日志 | `%APPDATA%\com.lumina.photo\logs\`（如有）或控制台复制 | `2026-12-02-TC-A2.txt` |
| CDP 读数 | 贴进 `TASKS.md` | 附 JS 表达式与返回值 |
| 内存峰值 | 手记数值 + 截图 | `2026-12-02-TC-A5.png` |

**禁止**：手写"测试通过"、编造数字、用旧截图冒充本次结果。证据必须来自本次真实运行。

---

## 7. 本次执行结果（2026-12-02）

| 用例 | 状态 | 证据 |
|---|---|---|
| `enqueue_is_idempotent` 等 13 项自动化用例 | ✅ 通过 | `cargo test --lib` 100 passed；逐条名称见 `TASKS.md` 完成记录 |
| 迁移幂等（真实库副本执行两遍） | ✅ 通过 | `migration_0004_twice_ok = True`；`sqlite_version = 3.53.1` |
| 1 万条分批入队（SQL 层） | ✅ 通过 | 10,002 条 / 0.755s / 造数脚本峰值 28.4MB；**不等于 GUI 进程峰值** |
| 旧命令返回键名契约 | ✅ 通过 | `commands::tests::legacy_command_results_keep_distinct_shapes` |
| TC-A1-ui / TC-A2 / TC-A3-real / TC-A4 / TC-A5 | ✅ 2026-12-09 | A1 不适用（无按钮，幂等由 P1-16 覆盖）；A2/A3/A4 PASS（`C:\t\evidence\TC-A2-C2.txt`、`a3.mjs`、`a4-cancel.mjs`）；A5 RSS 884MB 偏差，用户裁决接受为环境偏差（手册 §0.6 批次3） |
| 回归范围（搜「猫」/ OCR / 人物相册 / 扫描锁 / 启动响应） | 🟡 部分 2026-12-09 | 搜「猫」2 张 137ms + OCR 命中 ✅（`C:\t\evidence\TC-D5.txt`）、扫描 + 向量化 10 分钟并发 locked=0 ✅（`TC-C3.txt`）、人物相册计数随批次1 E1 面板/SQL 对照（手册 §0.6）；冷启动 <3s 未单独计时 |

⚠️ 2026-12-09 真机用例已全部执行完毕，P0-1 状态翻「已验收」。`A5` 的 28.4MB 只证明队列层没有把 1 万条读进 `Vec`；真机带模型进程峰值实测 **884MB**（超 <300MB 目标），**用户已裁决接受为环境偏差**。
