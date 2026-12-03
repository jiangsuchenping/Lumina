# CONTRACT · 人脸聚类夜间补漏（P1-5）

> 前后端接口契约。**实现前冻结**，任何改动需双方确认并升版本号。
> 命名/错误/事件规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §2–§4。

| 项 | 值 |
|---|---|
| 对应规范 | P1-5 |
| 契约版本 | v1 |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `run_face_backfill` | async | — | `BackfillResult` | 是（重复调用时未分配项已被处理，`enqueued=0`） |
| `face_backfill_status` | sync | — | `BackfillStatus` | 是 |
| `cancel_face_backfill` | async | — | `{ cancelled: boolean }` | 是 |

- `run_face_backfill` 只**入队**，不阻塞等待执行；执行由 P0-1 的 runner 异步进行。
- 幂等说明：连续两次调用之间若 runner 已处理完未分配项，第二次 `enqueued=0`；若 runner 尚未处理，可能重复入队——由队列的 `idx_jobs_active` 唯一索引（P0-1 的 0004 迁移）保证同一 face 不重复执行。

## 2. 类型定义

### Rust

```rust
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillResult { pub enqueued: i64 }

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillStatus {
    pub pending: i64,
    pub running: i64,
    pub processed_total: i64,
    pub last_run_at: Option<String>,  // RFC3339 或 null
}
```

### TypeScript

```ts
export interface BackfillResult { enqueued: number }
export interface BackfillStatus {
  pending: number; running: number; processedTotal: number; lastRunAt: string | null;
}
```

## 3. 错误返回

| 场景 | `Err(String)` 内容 | 前端处理 |
|---|---|---|
| 人脸模型未加载 | `"请先加载人脸识别模型"` | 引导去加载模型 |
| 无未分配人脸 | 正常返回 `{ enqueued: 0 }`（非 Err） | 提示「没有需要补漏的人脸」 |
| 无簇心（未聚类过） | 正常返回 `{ enqueued: 0 }` | 提示「请先生成人物簇」 |
| 入队写库失败 | `"补漏入队失败: {原始错误}"` | 重试 |
| 单条推理失败 | 不返回 Err，计入 job 失败清单 | 任务中心显示失败数，可重试 |

## 4. 事件

| 事件名 | payload | 触发时机 | 节流 |
|---|---|---|---|
| `job-progress` | `{ kind: "FaceBackfill", done, failed, pending, current, finished? }` | 每处理 20 条 | 每 20 条 / 100ms（沿用 `CONVENTIONS.md` §3） |

⚠️ 复用 P0-2 的既有 `job-progress` 事件，**不新增事件名**。前端任务中心按 `kind === "FaceBackfill"` 显示「人脸补漏」标签。

## 5. 兼容性

- **JobKind 新增值**：`FaceBackfill` 是新增 kind 字符串，旧版本 runner 遇到未知 kind 会跳过（不破坏旧库）。
- **DB schema**：无变化；`jobs.kind` 列是 TEXT，容忍新值。若发现旧代码有 `CHECK (kind IN (...))` 约束，须在 DESIGN 里登记迁移编号（当前预计无）。
- **旧命令**：无对应旧命令。
- **破坏性变更**：无。
- **灰度开关**：手动触发本身就是开关（用户不点就不跑）。
