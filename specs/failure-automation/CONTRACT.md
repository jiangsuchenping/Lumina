# CONTRACT · 失败可见真机用例自动化（P1-15）

> 上游：[`../failure-visibility-and-retry/CONTRACT.md`](../failure-visibility-and-retry/CONTRACT.md)。本模块**不改**命令签名与序列化契约。

## 1. 既有契约（保持不变）

| 命令 | 返回 | 说明 |
|---|---|---|
| `list_job_failures(kind?, limit, offset)` | `FailureRow[]` | limit 钳 1–200，`errorKind`/`errorHint` 现算 |
| `failure_counts()` | `FailureCounts` | embed/ocr/face/faceBackfill/total |
| `retry_job(jobId)` | `JobKind` | 成功后自动拉起 runner |
| `retry_failed_jobs(kind?)` | `{ retried }` | None=全部 |
| `dismiss_failures(kind?)` | `{ dismissed }` | failed → cancelled |

`FailureRow` 10 键、`FailureCounts` 5 键与 `hardening.rs` 快照逐字一致。

⚠️ 唯一变化：**TS interface 声明位置**从 `src/components/JobFailures.vue` 移到 `src/failureModel.ts`；`tests/contract.test.mjs` 的 `PAIRS` 源文件路径同步，Rust 快照不动。

## 2. 新增纯函数契约

| 符号 | 语义 |
|---|---|
| `failureBadgeText(total)` | `失败 N`（App.vue 状态栏 `.fail-badge`） |
| `failurePanelTitle(total)` | `处理失败 (N)`（面板标题） |
| `FAILURE_TABS` | 全部/语义索引/文字识别/人脸/人脸补漏，顺序即 DOM 顺序 |
| `kindLabel(k)` | embed→语义索引、ocr→文字识别、face_backfill→人脸补漏、其它→人脸 |
| `countOf(counts, k)` | all→total、face_backfill→faceBackfill、其余按 kind 取值 |
| `shortTime(iso)` | 前 10 位日期；空串返回空 |
| `isBenignRetryError(msg)` | 含「已不存在」或「不在失败状态」为 true（重试竞态，直接移行不报错） |
| `DISMISS_CONFIRM_TEXT` | 忽略全部二次确认文案，逐字沿用 |

**前端不持有 `errorKind → 中文提示` 映射**：`errorHint` 由后端 `job_errors::hint_zh()` 现算并随行返回，避免两套文案漂移。

## 3. 忽略语义（修正后的权威口径）

| 动作 | 结果 |
|---|---|
| `dismiss_failed(None)` | failed → cancelled，`failure_counts.total=0` |
| 之后 `enqueue_missing(Embed/Ocr)` | **会**重新入队（忽略可逆，SPEC §10；用户误点可恢复） |
| 之后 `enqueue_missing(Face)` | **不会**重新入队（P0-1「存在过 face 任务就不再自动入队」红线） |
| 之后 `retry_failed_jobs` | 只作用于 status=failed，已 cancelled 的不受影响 |

上游 TESTPLAN §2.3 原写「不会再自动重试（face 除外）」与 SPEC §10 相反，按本表修正文档；实现不动。

## 4. e2e 约定

- 内存库 + `db::run_migrations`；坏图用临时文件，Drop 清理。
- 真实错误串来自 `thumbnail::load_image_guess`（按魔数解码），不用手写假字符串替代产业链。
- embedding 用 `vector_store::upsert_embedding` 写固定 512 维零向量，不加载 CLIP 模型。
- 断言 `errorKind`/`errorHint` 而非完整 `errorMsg`（后者含临时路径，不稳定）。
