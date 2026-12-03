# CONTRACT · 任务队列与断点续跑

> 前后端接口契约。**实现前冻结**，任何改动需双方确认并升版本号。
> 命名/错误/事件规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §2–§4。

| 项 | 值 |
|---|---|
| 对应规范 | P0-1 |
| 契约版本 | v1 |
| 冻结日期 | 2026-12-02 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §3–§4 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `job_stats` | **sync** | `kind: String` | `JobStats` | 是 |
| `enqueue_jobs` | async | `kind: String` | `EnqueueResult` | **是**（重复调用第二次返回 0） |
| `run_jobs` | async | `kind: String` | `RunResult` | 是（已在跑则 `started:false`） |
| `cancel_jobs` | async | `kind: String` | `CancelResult` | 是 |
| `retry_failed_jobs` | async | `kind: String` | `RetryResult` | 是（无失败项返回 0） |
| `pause_jobs` | sync | `kind: String` | `PauseResult` | 是（重复暂停仍 `paused:true`） |
| `resume_jobs` | sync | `kind: String` | `PauseResult` | 是（未暂停时调用返回 `paused:false`） |
| `job_runner_states` | sync | — | `RunnerState[]` | 是（纯内存读） |

`kind` 取值：`"embed"` / `"ocr"` / `"face"`。**大小写敏感**，其它值返回 `Err("未知任务类型: <kind>")`。

`job_stats` 保持同步：纯内存计数查询，实测亚毫秒，放主线程不会卡。其余四个都会写库或起线程，必须 async。

> **契约 v1.1 增补（2026-12-03，P0-1 T5.4）**：v1 冻结时未含暂停/继续，本轮按用户要求补齐
> `pause_jobs` / `resume_jobs` / `job_runner_states` 三个命令。它们**只读/只改内存标志**
> （`RunnerHandle.paused`），不写库、不起线程，故为 sync；语义见 §2.4。

---

## 2. 类型定义

### 2.1 Rust

```rust
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStats {
    pub kind: String,
    pub pending: i64,
    pub running: i64,
    pub done: i64,
    pub failed: i64,
    pub cancelled: i64,
    pub total: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnqueueResult {
    /// 本次新增入队条数（去重后）
    pub inserted: i64,
    /// 入队后该 kind 的 pending + running 总数，前端可直接显示"还剩 N"
    pub backlog: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    /// true = 本次真的起了线程；false = 已有 runner 在跑
    pub started: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelResult {
    pub cancelled: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryResult {
    pub retried: i64,
}
```

### 2.2 TypeScript

```ts
export type JobKind = "embed" | "ocr" | "face";

export interface JobStats {
  kind: JobKind;
  pending: number;
  running: number;
  done: number;
  failed: number;
  cancelled: number;
  total: number;
}

export interface EnqueueResult { inserted: number; backlog: number }
export interface RunResult     { started: boolean }
export interface CancelResult  { cancelled: number }
export interface RetryResult   { retried: number }

export interface JobProgressEvent {
  kind: JobKind;
  done: number;
  failed: number;
  pending: number;
  /** 当前正在处理的 photo_id，可用于显示缩略图；队列空时为 null */
  current: string | null;
  /** 仅终态事件为 true；前端收到后刷新一次 job_stats */
  finished?: boolean;
}
```

### 2.3 前端调用样例

```ts
import { invoke } from "@tauri-apps/api/core";

const stats = await invoke<JobStats>("job_stats", { kind: "embed" });
await invoke<EnqueueResult>("enqueue_jobs", { kind: "embed" });
const { started } = await invoke<RunResult>("run_jobs", { kind: "embed" });
await invoke<CancelResult>("cancel_jobs", { kind: "embed" });
await invoke<RetryResult>("retry_failed_jobs", { kind: "embed" });
await invoke<PauseResult>("pause_jobs", { kind: "embed" });   // v1.1
await invoke<PauseResult>("resume_jobs", { kind: "embed" });  // v1.1
const states = await invoke<RunnerState[]>("job_runner_states"); // v1.1
```

⚠️ 参数名必须 `kind`（与 Rust 形参同名），值必须是小写枚举串。

### 2.4 暂停 / 继续语义（v1.1，P0-1 T5.4）

```rust
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunnerState { pub kind: String, pub running: bool, pub paused: bool }

// pause_jobs / resume_jobs 的返回（JSON 对象，非强类型）
// { "paused": bool, "running": bool }
```

| 项 | 语义 |
|---|---|
| `paused` | 置位后 worker **不再 claim 新任务**；线程保持存活（100ms 空转），继续只需清标志 |
| 正在处理的那一张 | **不打断**，自然跑完再停（避免半成品向量 / OCR 记录） |
| `running` | 该 kind 当前是否有 worker 线程。`false` 时 `pause_jobs` 不报错、不凭空起线程，返回 `{paused:false, running:false}` |
| `resume_jobs` 在 `running=false` 时 | 同样返回 `{paused:false, running:false}`——**不自动起线程**（起线程要过模型检查，属 `run_jobs` 职责），前端提示「队列已结束，请重新开始」 |
| 与 `cancel_jobs` 的关系 | 取消优先：`run_loop` 先查 cancel 再查 paused，取消期间即使 paused 也退出线程 |
| 持久化 | **不持久化**（纯内存标志）。应用重启后队列不自动续跑，暂停状态自然消失 |

---

## 3. 错误返回

| 场景 | `Err(String)` 内容 | 前端处理 |
|---|---|---|
| `kind` 非法 | `未知任务类型: <kind>` | 开发期错误，不应出现；控制台报错 |
| 模型未加载 | `模型未加载，请先调用 load_model` | 自动先 `load_model` 再 `run_jobs` |
| OCR 模型未加载 | `OCR 模型未加载，请先调用 load_ocr_model` | 同上 |
| 人脸未启用 | `人脸识别未启用，请先在设置中确认启用` | 引导去设置，**不得**自动启用 |
| 人脸模型未加载 | `人脸模型未加载，请先调用 load_face_model` | 先加载 |
| 数据库错误 | `任务队列操作失败: <原始错误>` | 提示重试；`busy` 类应已被内部重试吸收 |

**约定**：模型未加载属于**调用方顺序错误**，不是队列错误。队列不负责加载模型——它拿不到模型就把任务退回 pending 并退出线程，避免把"没加载模型"记成照片的失败次数（那会白白消耗 3 次重试额度）。

---

## 4. 事件

### 4.1 新增 `job-progress`

| 项 | 值 |
|---|---|
| 事件名 | `job-progress` |
| 触发时机 | runner 每处理 20 条，或距上次 emit ≥ 100ms（先到者） |
| 结束时机 | 队列排空 / 取消时**必发一次**终态事件（`pending: 0`） |

payload：

```json
{ "kind": "embed", "done": 120, "failed": 2, "pending": 3200, "current": "01JCX..." }
```

字段语义：

| 字段 | 含义 | 说明 |
|---|---|---|
| `done` | 本次 runner 启动后成功的条数 | **不是**全库累计；全库累计查 `job_stats` |
| `failed` | 本次 runner 启动后失败的条数 | 同上 |
| `pending` | 当前剩余待处理条数 | 从 DB 实时查，用于"还剩 N" |
| `current` | 正在处理的 `photo_id` | 当前实现恒为 `null`（单条推理期间不额外查库） |
| `finished` | 仅终态事件携带 `true` | 前端收到后刷新一次 `job_stats` |

### 4.2 与旧事件的关系

| 旧事件 | 处置 |
|---|---|
| `embed-progress` | **删除**。它后端 emit 但前端从未监听（`CONVENTIONS.md` §3），已被 `job-progress` 取代 |
| `ocr-progress` | **删除**（2026-12-02 前端已切换到队列，emit 与监听一并移除） |
| `face-progress` | 保留（`FaceAlbum.vue` 在用，语义是人脸识别进度而非队列进度） |
| `scan-progress` | 不动（P0-6 会复用） |

前端只认 `job-progress` 一份队列进度来源；另有 1s `job_stats` 轮询兜底，避免监听建立前发出的事件丢失。

---

## 5. 向后兼容

现有三个命令的**签名与返回结构完全不变**，前端不改也能跑：

| 命令 | 现状返回 | 改造后 |
|---|---|---|
| `embed_photos(limit?)` | `{ processed, failed, total, vectorized }`（`commands.rs:560`） | 同结构；内部改为 `enqueue_missing` + 同步 drain |
| `ocr_photos(limit?)` | `{ processed, failed, total, withText, ocrDocs }`（`commands.rs:741`） | 同结构；比 embed **多**两个字段 |
| `face_photos(limit?)` | `{ processed, faces, rejected, failed, total }`（`commands.rs:1137`） | 同结构；**没有** `vectorized` / `withText` |

三者**不同构**。对照源是前端 `src/App.vue:163` / `:175` / `:220` 的三处 TypeScript 类型。薄封装必须各自保留原字段，否则前端读到 `undefined`——同类坑见 `ocr_store.rs` 关于 `rename_all` 的注释。

`limit` 语义保持"本次最多处理 N 张"：薄封装里把 `limit` 转成 `LIMIT` 传给入队 SQL。

**破坏性变更清单**：无。`jobs` 表不加列、不改列，只加一个部分唯一索引。

---

## 6. 契约自检清单（实现完成后逐条核）

- [x] 5 个命令的 Rust 形参与 TS 接口字段名一一对应，无拼写差异 — 验证：`commands.rs`/`lib.rs` 注册 + `vue-tsc --noEmit` 通过
- [x] 所有返回结构的 JSON key 是 `camelCase`（`backlog` 而非 `backlog_count`） — 验证：`JobStats` 带 `rename_all`，其余 `json!` 键名逐字核对 + 契约测试
- [x] `kind` 非法时返回中文错误，不是 panic — 验证：`jobs::tests::job_kind_parse_rejects_unknown` ok
- [x] `run_jobs` 连调两次，第二次 `started === false` 且不起新线程 — 验证：`start_runner` 先查 `runners` map 再占位（代码核）；真机连调并入 `T6.4`
- [x] `job-progress` 在队列排空时**确实**发了一次终态事件 — 验证：`run_loop` 末尾 emit `finished:true`，前端监听后刷新统计；`npm run build` 通过
- [x] 旧命令返回结构未变 — 验证：`commands::tests::legacy_command_results_keep_distinct_shapes` 钉死三套键名集合（真机响应快照对比并入 `T2.3`）
