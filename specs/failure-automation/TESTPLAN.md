# TESTPLAN · 失败可见真机用例自动化（P1-15）

> 对应 [`SPEC.md`](./SPEC.md) §7 / §8。上游真机见 [`../failure-visibility-and-retry/TESTPLAN.md`](../failure-visibility-and-retry/TESTPLAN.md) §2.3。

| 项 | 值 |
|---|---|
| 对应规范 | P1-15 |
| 用例总数 | 10（自动化 10 / 手工 0；本规范本身无真机用例） |
| 破坏性 | 无，内存库 + 临时坏图文件 |
| 最后更新 | 2026-12-09（真机回填：上游 B1–B6 全过，证据 `C:\t\evidence\TC-B3-B5-B6.txt`） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 11 x64 |
| 隔离 | 内存库 + 临时坏图文件；禁止触碰 `%APPDATA%` |
| 命令 | `npm run test:failure` / `cargo test --test failure_e2e` / `npm run test:contract` |

## 2. 用例表

### 2.1 X1 · 页面模型

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `failureBadgeAndPanelText` | X1 / B2 | 0/1/12 三种计数 | `失败 0/失败 1/失败 12`；`处理失败 (N)` |
| `failureTabsAndKindLabels` | X1 | 5 个 Tab + 4 个 kind | 标签逐字；face_backfill→人脸补漏；未知 kind→人脸 |
| `failureCountOfUsesCamelKey` | X1 | counts 含 faceBackfill=3 | `countOf(all)=total`、`countOf(face_backfill)=3`，不误读 snake_case |
| `failureTimeAndBenignRetry` | X1 | 空/带时间；两类良性错误串 | 空→空串、ISO→前 10 位；良性→true，其它→false |
| `failureConfirmTextUnchanged` | X1 | 取 `DISMISS_CONFIRM_TEXT` | 含「只是不再提示，不会删除照片」，逐字与组件一致 |

### 2.2 X2/X3/X4 · 后端 e2e

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `b1_decode_error_reaches_failure_list` | X2 / B1 | 真实 `load_image_guess` 造错 → settle Err×3 → `list_failures` | 1 行；`errorKind='decode'`；hint 逐字含「图片格式损坏」；`fileName` 为坏图名；`errorMsg` 未翻译 |
| `b2_decode_hint_text_is_exact` | X2 / B2 | `job_errors::hint_zh()` 逐字断言 | 等于「图片格式损坏或扩展名不符，修复文件后可重试」 |
| `b3_retry_closes_loop_with_embedding` | X3 / B3 | `retry_job` → settle Ok + 写 embedding | kind=Embed、status=pending、attempts=0、error_msg=NULL；`embeddings` +1；清单为空 |
| `b5_dismiss_is_reversible` | X4 / B5 | `dismiss_failed(None)` → 再 `enqueue_missing` 三类 | failed=0、cancelled=2、counts.total=0；Embed/Ocr 各补回 1；Face 补回 0 |

### 2.3 X5 · 回填

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `check_specs_no_warnings` | X5 | `node scripts/check-specs.mjs` | 22 目录 0 警告（21 + 本规范） |
| `upstream_testplan_annotated` | X5 | grep 上游 §2.3 / §7.2 | B1/B2/B3/B5 标「已自动化」，B6 保留真机；B5 文案按可逆口径统一 |

---

## 3. 真机复核（从上游继承，非本规范用例）

| 上游用例 | 自动化已覆盖 | 真机只需复核 | 真机结果（2026-12-09） |
|---|---|---|---|
| TC-B1 | 真实解码错误 → 清单分类与文件名 | 控制台调用命令的实际返回 | ✅ 通过（`C:\t\evidence\TC-B3-B5-B6.txt`：`errorKind='decode'`、attempts=3 锁死） |
| TC-B2 | 徽标/面板文案与后端 hint 逐字 | CDP 读 `.fail-badge` / `.jf-panel` 的实际 DOM | ✅ 通过（同上：徽标「失败 2」、面板 hint 逐字） |
| TC-B3 | 重试状态机 + embedding +1 | 点击按钮后的界面反馈与 10 秒等待 | ✅ 通过（同上，`b3-retry.mjs`/`b3-retry2.mjs`：行消失、级联清理 orphans=0、新照片 embedding=1） |
| TC-B5 | 忽略计数 + 可逆语义（FACE 例外） | 二次确认弹窗与点击流程 | ✅ 通过（同上，`b5-dismiss.mjs`：二次确认、计数归零、embed/ocr 可逆补回；文案按 §10「可逆」） |
| TC-B6 | 无 | 面板打开时搜索 ≤2s、切年份正常、面板不遮挡 | ✅ 通过（同上，`b6-search.mjs`：搜「猫」93ms、切年份 8ms、面板不遮挡） |

## 4. 证据留存

| 类型 | 位置 |
|---|---|
| node 测试输出 | 本规范 `TASKS.md`「完成记录」原文 |
| e2e 输出 | `cargo test --test failure_e2e -- --nocapture` 全文 |
| 日志数值 | 必须实际跑出来再写，禁止凭印象填写 |

**纪律**：`cargo test` 输出先 `> /tmp/xxx.log 2>&1` 再 grep，避免 `tail` 吃掉失败用例名。
