# CONTRACT · 人脸聚类夜间补漏（P1-5）

> 前后端接口契约。通用规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-5 |
| 契约版本 | v2（2026-12-03） |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `run_face_backfill` | async | `{ limit?: number }` | `BackfillResult` | 是；活跃任务不重复入队 |
| `face_backfill_status` | sync | — | `BackfillStatus` | 是 |
| `cancel_face_backfill` | async | — | `{ cancelled: boolean }` | 是 |

`limit` 是照片数，默认 500、上限 2000。命令只入队并启动 runner，不等待完成。

## 2. 类型定义

### Rust

```rust
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillResult { pub enqueued_jobs: i64, pub candidate_faces: i64 }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillStatus {
    pub pending_jobs: i64,
    pub running_jobs: i64,
    pub candidate_faces: i64,
    pub last_run_at: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelBackfillResult { pub cancelled: bool }
```

### TypeScript

```ts
export interface BackfillResult { enqueuedJobs: number; candidateFaces: number }
export interface BackfillStatus {
  pendingJobs: number; runningJobs: number; candidateFaces: number; lastRunAt: string | null;
}
export interface CancelBackfillResult { cancelled: boolean }
```

### P0-2 契约联动

```ts
export interface FailureCounts {
  embed: number; ocr: number; face: number; faceBackfill: number; total: number;
}
```

`total` 必须等于前四项之和。P0-2 的 SPEC/CONTRACT/TESTPLAN 必须同步增加该字段与用例。

## 3. 错误返回

| 场景 | `Err(String)` |
|---|---|
| 人脸功能未启用 | `"人脸识别未启用，请先在设置中确认启用"` |
| limit 非正或超限 | `"limit 必须在 1 到 2000 之间"` |
| 入队写库失败 | `"补漏入队失败: {原始错误}"` |
| 单任务失败 | 不返回命令 Err，进入 P0-2 失败清单 |

无候选脸、无可用簇心均正常返回 `enqueuedJobs=0`。

## 4. 事件

| 事件名 | payload | 触发时机 | 节流 |
|---|---|---|---|
| `job-progress` | `{ kind:"face_backfill", done, failed, pending, current, finished? }` | 每 20 张脸或 100ms | 先到者 |

`done` 表示已处理脸数，不是任务数；payload 必须能区分二者，前端标签显示“人脸补漏”。

## 5. 兼容性

- 新 kind 字符串 `face_backfill`；旧 runner 遇到未知 kind 不处理。
- 新命令均为增量。
- `FailureCounts` 新增字段为向后兼容扩展，但 `total` 语义扩展为四种 kind。
- 本模块无 schema 迁移、无原图写入、无模型推理。
