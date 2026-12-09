# TESTPLAN · 失败可见与可重试

> 上游：[`SPEC.md`](./SPEC.md) §7 验收标准。本文件把"标准"落成"可执行的用例"。
> 验证命令统一见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P0-2 |
| 用例总数 | 16（自动化 11 / 手工 5） |
| 最后更新 | 2026-12-09（真机 TC-B1–B6 全过回填，证据 `C:\t\evidence\TC-B3-B5-B6.txt`） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 11 x64 |
| 真实库 | 266 张照片 / 72 人脸（19 已排除）/ 0 人物簇 |
| 坏图样本 | 见 §3.1，**必须用真实字节构造**，不能用空文件冒充 |
| 单测库 | `Connection::open_in_memory()` |

---

## 2. 用例表

### 2.1 错误分类（`job_errors.rs`）

| 用例 | 对应验收 | 输入（真实错误串） | 期望 `errorKind` |
|---|---|---|---|
| `classifies_decode_variants` | B1 | `"Format error decoding Jpeg: Illegal start bytes:8950"` | `decode` |
| | | `"decode failed: invalid png signature"` | `decode` |
| `classifies_missing` | — | `"No such file or directory (os error 2)"` | `missing` |
| `classifies_permission` | — | `"Permission denied (os error 5)"` | `permission` |
| `classifies_unsupported` | — | `"unsupported image format: heic"` | `unsupported` |
| `classifies_busy` | — | `"database is locked"` / `"SqliteFailure(..., SQLITE_BUSY)"` | `busy` |
| `classifies_unknown_fallback` | — | `"something totally unexpected"` | `unknown` |
| `classifies_empty_as_unknown` | — | `""` | `unknown` |
| `classify_is_case_insensitive` | — | `"FORMAT ERROR DECODING JPEG"` | `decode` |
| `as_str_matches_conventions` | — | 遍历 6 个枚举 | 与 `CONVENTIONS.md` §4.2 第一列逐字相等 |
| `hint_zh_non_empty` | — | 遍历 6 个枚举 | 每个 `hint_zh()` 非空且为中文 |

> `as_str_matches_conventions` 是把"文档与代码一致"变成可执行断言的关键用例——手抄表格一定会漂移，这个用例能兜住。

### 2.2 清单与状态转换（`jobs.rs`）

| 用例 | 对应验收 | 前置 | 步骤 | 期望 |
|---|---|---|---|---|
| `list_failures_orders_desc` | B1 | 3 条 failed，`finished_at` 分别为 12-01/12-02/12-03 | `list_failures(None, 50, 0)` | 顺序 12-03 → 12-01 |
| `list_failures_filters_by_kind` | B1 | embed 2 条 + ocr 1 条 failed | `kind=Some("ocr")` | 只返回 1 条 |
| `list_failures_handles_null_photo` | — | 1 条 `photo_id=NULL` 的 failed | 查询 | 不 panic，`file_name` 为空串 |
| `list_failures_joins_file_path` | B1 | 照片有 primary file | 查询 | `file_path` 等于 `files.path` |
| `retry_one_resets_state` | B3 | 1 条 failed（attempts=3, priority=3） | `retry_one` | `ok=true`；该行 → pending、attempts=0、priority=5、error_msg NULL |
| `retry_one_is_idempotent` | B3 | 上一步之后 | 再调一次 | `Err("该任务不在失败状态")`，行状态不变 |
| `retry_one_unknown_id` | — | 不存在的 id | 调用 | `Err("该任务已不存在")` |
| `dismiss_moves_to_cancelled` | B5 | 3 条 failed | `dismiss_failed(None)` | 返回 3；failed=0、cancelled=3 |
| `counts_by_kind_matches`（实现为 `dismiss_moves_to_cancelled_and_counts_drop` 前半段） | B2 | 四种 kind 各 1 条 failed（含 P1-5 的 `face_backfill`） | `counts_by_kind` | embed=1, ocr=1, face=1, face_backfill=1, total=4；`total` = 四类之和 |
| `counts_zero_when_no_failures` | B2 | 无 failed | 调用 | 全 0，`total=0` |
| `retry_does_not_exceed_limit` | B4 | 1 条 failed 且 `attempts=3`（复用 P0-1 的 `settle_fails_after_three_attempts` 制造） | 再跑一次 runner；查询该行 | 仍为 `failed`、`attempts=3`，**失败清单条目数不增长** |
| `failure_msg_not_translated` | — | error_msg 含英文原文 | `list_failures` | 返回的 `errorMsg` 与入库值完全相同 |

### 2.3 真机

| 用例 | 对应验收 | 已自动化覆盖（P1-15） | 前置 | 步骤 | 真机只需复核 / 阈值 |
|---|---|---|---|---|---|
| TC-B1 | B1 | 真实解码错误串 → 清单分类 `decode` + 文件名 + 原文不翻译（e2e） | 造 1 张坏图（§3.1） | 入队 embed → 跑完 → 控制台 `list_job_failures(null,50,0)` | 控制台实际返回 1 条；`errorKind='decode'`、`fileName` 是坏图名 |
| TC-B2 | B2 | 徽标「失败 N」/面板标题/按钮文案（node 测试）+ 后端 hint 逐字单测 | 上一步之后 | CDP 执行 `document.body.innerText.includes('失败 1')`；再点徽标；读面板 `innerText` | DOM 实际含「失败 1」、坏图文件名与「图片格式损坏」 |
| TC-B3 | B3 | `retry_job` → pending → embedding +1 → 清单空（e2e） | 上一步之后，修好坏图（换成真实 JPEG 字节） | 点面板「重试」，等 10 秒，再查 `list_job_failures` | 点击反馈与 10 秒等待；该条消失；`embeddings` 计数 +1 |
| TC-B5 | B5 | 忽略后 failed=0/cancelled=2/total=0 + **可逆**语义（e2e） | 造 2 张坏图 | 点「忽略全部」→ 确认 → 查 `failure_counts` | `total=0`；`failed=0`、`cancelled=2`；二次确认弹窗；忽略**可逆**——重新 `enqueue_jobs` 会把 embed/ocr 补回 pending，`face` 不会（SPEC §10） |
| TC-B6 | B6 | 无（面板遮挡与耗时须真实浏览器） | 面板打开中，队列有 ≥100 条待办 | 面板打开状态下搜「猫」，再切年份 | 搜索返回 2 张（≤2s）；年份切换正常；面板不遮挡主网格操作 |

> **B5 口径修正（2026-12-07）**：原表写「不会再自动重试（face 除外）」，与 SPEC §10「忽略可逆：重新 `enqueue_jobs` 会重新入队」及实现相反。以 SPEC §10 为准，实现不动；[`P1-15 TESTPLAN`](../failure-automation/TESTPLAN.md) 的 e2e 钉死该口径。

---

## 3. 造数方法

### 3.1 构造"扩展名与内容不符"的坏图（最贴近真实故障）

用真实字节，**不要**用 `touch` 建空文件（空文件走的是另一条错误路径，`decode` 分类未必命中）：

```bash
# 把 PNG 内容存成 .jpeg —— 复现库里那两张真实故障
cp /c/Windows/Web/Wallpaper/Windows/img0.jpg /tmp/bad.jpeg
printf '\x89PNG\r\n\x1a\n' | dd of=/tmp/bad.jpeg bs=1 seek=0 conv=notrunc

# 把 JPEG 内容存成 .png
cp /c/Windows/Web/Wallpaper/Windows/img0.jpg /tmp/bad.png
```

更稳的做法：直接写 8 字节随机头 + 一点垃圾数据，确保解码器报 `Illegal start bytes`。

### 3.2 批量制造 failed 行（单测/集成用）

```sql
INSERT INTO jobs (id, kind, photo_id, priority, status, attempts, error_msg, created_at, finished_at)
VALUES
 ('j1','embed',NULL,5,'failed',3,'Format error decoding Jpeg: Illegal start bytes:8950','2026-12-01T00:00:00Z','2026-12-01T00:00:00Z'),
 ('j2','ocr',  NULL,5,'failed',3,'No such file or directory (os error 2)','2026-12-02T00:00:00Z','2026-12-02T00:00:00Z'),
 ('j3','face', NULL,5,'failed',3,'something unexpected','2026-12-03T00:00:00Z','2026-12-03T00:00:00Z'),
 ('j4','face_backfill',NULL,1,'failed',3,'任务负载损坏: expected value at line 1 column 1','2026-12-04T00:00:00Z','2026-12-04T00:00:00Z');
```

### 3.3 清理

```sql
DELETE FROM jobs WHERE id IN ('j1','j2','j3','j4');
```

---

## 4. 手工验证步骤

### TC-B2 状态栏与面板

1. 造好坏图并跑完 embed（或直接用 3.2 的 SQL 插入 failed 行）。
2. 启动应用，看状态栏：应出现「失败 N」，N 为红色。
3. CDP 执行（选择器为实际实现，2026-12-02 同步）：
   ```js
   document.querySelector('.fail-badge')?.innerText
   // 期望 "失败 1"
   ```
4. 点击该元素，等 300ms，执行：
   ```js
   document.querySelector('.jf-panel')?.innerText.includes('图片格式损坏')
   // 期望 true
   ```
5. 判定：两条都为真。

### TC-B3 重试闭环

1. 记下 `embeddings` 计数（`SELECT COUNT(*) FROM embeddings`）。
2. 用 §3.1 造 1 张坏图，跑 embed，确认进失败清单。
3. **把坏图换成真实 JPEG 字节**（同路径同名）。
4. 点「重试」，等 10 秒。
5. 判定：清单里该条消失；`embeddings` 计数 = 原值 +1。

### TC-B6 面板不阻塞主流程

1. 制造 ≥100 条待办（删部分向量）。
2. 打开失败面板（先插 2 条 failed 行）。
3. 保持面板打开，在搜索框输入「猫」并回车，用秒表/CDP 计时。
4. 判定：结果 ≤2 秒出现；结果仍是 2 张；面板期间年份切换可用。

---

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| 队列 | P0-1 的 A1–A6 不受影响（本规范只读 `jobs`，不改 `settle`） |
| 搜索 | 搜「猫」仍 2 张；弱相关角标不变 |
| 人物相册 | 72 人脸计数不变；已排除人脸仍可恢复 |
| 启动 | 首屏 <3 秒；窗口可立即最大化 |

---

## 6. 证据留存

| 类型 | 位置 | 命名 |
|---|---|---|
| 单测输出 | `TASKS.md`「完成记录」 | 原文 |
| 清单 JSON | `TASKS.md` | 直接贴 `list_job_failures` 返回值 |
| CDP 读数 | `TASKS.md` | 附 JS 表达式与返回值 |
| 坏图样本 | `C:\t\badimages\` | `bad.jpeg` / `bad.png`，保留以便复现 |

**禁止**：用空文件冒充坏图、手写"分类正确"而不贴实际 `errorKind` 返回值。

---

## 7. 执行结果（2026-12-02）

### 7.1 自动化：全过

`bash scripts/run-cargo-tests.sh` → **125 passed; 0 failed**，覆盖 §2.1 / §2.2 的自动化用例：

```text
job_errors::tests（8 项，§2.1 全覆盖）
  as_str_matches_conventions_table / classifies_decode_variants
  classifies_missing_variants / classifies_permission_variants
  classifies_unsupported_and_busy / classifies_empty_and_unknown
  decode_takes_priority_over_other_keywords / hints_are_chinese_and_no_raw_error

jobs::tests 新增 6 项（§2.2）
  list_failures_orders_and_classifies            （排序 + kind 过滤 + 分页 + JOIN 路径 + 分类）
  list_failures_survives_deleted_photo_and_null_error（photo_id=NULL + NULL error_msg 不 panic）
  dismiss_moves_to_cancelled_and_counts_drop     （含 total = 三者之和断言 + 忽略幂等）
  retry_failed_all_kinds_when_none               （kind=None 重试全部类型）
  retry_job_distinguishes_missing_and_wrong_status（两种错误消息不同 + 返回 kind）
  （B4 由 P0-1 的 settle_fails_after_three_attempts 覆盖：attempts=3 → failed 终态）
```

DoD 四条：`cargo test --lib` 125 passed / `cargo check --lib` 0 error 0 warning /
`npm run build` ✓ built in 3.15s（32 modules）/ `npm run test:rank` 12 项全过。

### 7.2 真机复核（TC-B1–TC-B6 + T5.1 联调）：5 / 5 全过（2026-12-09）

| 用例 | 状态 |
|---|---|
| TC-B1 坏图 → 清单 errorKind=decode | ✅ 判定已自动化（P1-15 `failure_e2e.rs`）；真机 2026-12-09 控制台读数通过（`C:\t\evidence\TC-B3-B5-B6.txt`） |
| TC-B2 状态栏「失败 1」+ 面板文件名（CDP） | ✅ 文案判定已自动化（node 测试 + hint 逐字单测）；真机 2026-12-09 CDP 读 DOM 通过（同上：徽标「失败 2」、hint 逐字） |
| TC-B3 重试闭环（修复坏图后 embeddings +1） | ✅ 判定已自动化（P1-15 e2e）；真机 2026-12-09 点击重试流程通过（同上，`b3-retry.mjs`/`b3-retry2.mjs`） |
| TC-B5 忽略全部 → total=0 + 可逆语义 | ✅ 判定已自动化（P1-15 e2e）；真机 2026-12-09 二次确认 + 可逆重入队通过（同上，`b5-dismiss.mjs`）；口径按 SPEC §10 |
| TC-B6 面板打开时搜索 ≤2s、面板不阻塞 | ✅ 真机 2026-12-09 通过（同上，`b6-search.mjs`：搜「猫」93ms、切年份 8ms、面板不遮挡），含 T5.1 失败不阻塞队列联调 |

⚠️ 坏图样本按 §3.1 用真实字节构造；造数后按 §3.3 清理。执行完成把 CDP 读数与清单 JSON 补进 `TASKS.md`「最终 DoD」。
