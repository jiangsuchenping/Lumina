# CONTRACT · 失败可见与可重试

> 前后端接口契约。**实现前冻结**，任何改动需双方确认并升版本号。
> 命名/错误/事件规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §2–§4。

| 项 | 值 |
|---|---|
| 对应规范 | P0-2 |
| 契约版本 | v1 |
| 冻结日期 | 2026-12-02 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§4 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `list_job_failures` | async | `kind?: string, limit?: number, offset?: number` | `FailureRow[]` | 是 |
| `failure_counts` | **sync** | — | `FailureCounts` | 是 |
| `retry_job` | async | `jobId: string` | `RetryOneResult` | 是（第二次影响 0 行→报错） |
| `retry_failed_jobs` | async | `kind?: string` | `RetryResult` | 是 |
| `dismiss_failures` | async | `kind?: string` | `DismissResult` | 是 |

`kind` 省略或传 `null` = 全部类型。取值 `"embed" | "ocr" | "face"`。

`list_job_failures` 必须 async：50 行 × 两次 JOIN + 逐行分类，实测可能 >5ms；且失败项可能上千。`failure_counts` 是单条 `GROUP BY`，亚毫秒，保持同步。

---

## 2. 类型定义

### 2.1 Rust

```rust
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailureRow {
    pub job_id: String,
    pub kind: String,
    pub photo_id: Option<String>,
    pub file_name: String,
    pub file_path: String,
    /// 取值见 CONVENTIONS §4.2：decode/missing/permission/unsupported/busy/unknown
    pub error_kind: String,
    /// 中文提示，由 ErrorKind::hint_zh() 提供
    pub error_hint: String,
    /// 原始错误，未翻译，供「详情」展开
    pub error_msg: String,
    pub attempts: i64,
    pub finished_at: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailureCounts {
    pub embed: i64,
    pub ocr: i64,
    pub face: i64,
    /// P1-5 契约扩展（v2）：人脸补漏失败计数
    pub face_backfill: i64,
    pub total: i64,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryOneResult { pub ok: bool }

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DismissResult { pub dismissed: i64 }
```

`RetryResult` 复用 P0-1 的定义（`{ retried: number }`），不重复声明。

### 2.2 TypeScript

```ts
export type JobKind = "embed" | "ocr" | "face" | "face_backfill";
export type ErrorKind =
  | "decode" | "missing" | "permission" | "unsupported" | "busy" | "unknown";

export interface FailureRow {
  jobId: string;
  kind: JobKind;
  photoId: string | null;
  fileName: string;
  filePath: string;
  errorKind: ErrorKind;
  errorHint: string;
  errorMsg: string;
  attempts: number;
  finishedAt: string;
}

export interface FailureCounts { embed: number; ocr: number; face: number; faceBackfill: number; total: number }
export interface RetryOneResult { ok: boolean }
export interface DismissResult  { dismissed: number }
```

### 2.3 前端调用样例

```ts
import { invoke } from "@tauri-apps/api/core";

const counts = await invoke<FailureCounts>("failure_counts");
const rows = await invoke<FailureRow[]>("list_job_failures", {
  kind: null, limit: 50, offset: 0,
});
await invoke<RetryOneResult>("retry_job", { jobId: rows[0].jobId });
await invoke<RetryResult>("retry_failed_jobs", { kind: "embed" });
await invoke<DismissResult>("dismiss_failures", { kind: null });
```

⚠️ `kind` 传 `undefined` 时 Tauri 会当作"参数缺失"，Rust 侧 `Option<String>` 收 `None`——与传 `null` 等价，两种都可以。

---

## 3. 错误返回

| 场景 | `Err(String)` 内容 | 前端处理 |
|---|---|---|
| `jobId` 不存在 | `该任务已不存在` | 从列表移除该行，轻提示 |
| `jobId` 不在 failed 状态 | `该任务不在失败状态` | 从列表移除该行（已被别处重试过） |
| `kind` 非法 | `未知任务类型: <kind>` | 控制台报错（开发期问题） |
| 数据库错误 | `读取失败清单失败: <原始错误>` | 面板显示错误态 + 重试按钮 |

**注意**：`retry_job` 对"不存在"与"状态不对"返回**不同**消息，前端据此决定是"移除"还是"提示异常"。不要合并成一句，那会丢掉"已被别处重试"这个正常情况。

---

## 4. 事件

**本规范不新增事件。**

失败清单的变化靠命令查询，不靠推送。理由：

- 失败是低频事件（一小时内可能就 2 条），推送的复杂度不值得；
- 失败清单需要"用户主动打开时才加载"，推送会导致面板在后台频繁刷新；
- 队列进度已有 P0-1 的 `job-progress`，其中的 `failed` 字段足以驱动状态栏计数变化。

状态栏刷新策略：`job-progress` 到达时顺带更新 `failure_counts`（一次同步命令，亚毫秒），不额外订阅。

---

## 5. 与 P0-1 的边界

| 职责 | 归属 |
|---|---|
| 写 `status='failed'`、`error_msg`、`attempts` | P0-1（`jobs::settle` 的 err 分支） |
| 读、展示、重试、忽略 | P0-2（本契约） |

本契约**不定义**任何写入失败状态的接口——那由 P0-1 的 `settle` 独占，避免两处写同一个字段产生不一致。

---

## 6. 契约自检清单

- [ ] `errorKind` 的取值集合与 `CONVENTIONS.md` §4.2 第一列**逐字一致**（大小写、拼写）
- [ ] `errorMsg` 是原始错误（含 `Format error decoding...` 这类英文），**没有被翻译覆盖**
- [ ] `errorHint` 是中文，且不含原始错误（原始错误在 `errorMsg`）
- [ ] `list_job_failures` 不传 `kind` 时返回全部三种类型
- [ ] `retry_job` 连调两次，第二次返回 `Err("该任务不在失败状态")` 而不是静默成功
- [ ] `failure_counts.total` 等于 `embed + ocr + face + faceBackfill`

---

## 7. 变更记录

| 版本 | 日期 | 变更 | 原因 |
|---|---|---|---|
| v1 | 2026-12-02 | 新增 `failure_counts`（SPEC §5.3 只列了 4 个命令） | 状态栏徽标需要跨 kind 总数，否则要连调 3 次 `job_stats`；单条 `GROUP BY` 更省 |
| v1 | 2026-12-02 | `FailureRow` 增加 `errorHint` 字段（SPEC 未列） | 中文提示放后端，避免前端维护一份与 `CONVENTIONS §4.2` 重复的映射表 |
| v2 | 2026-12-04 | `JobKind` 增加 `face_backfill`，`FailureCounts` 增加 `face_backfill`/`faceBackfill`（P1-5） | 夜间补漏成为第 4 类任务，失败需独立计数与分组，否则徽标 total 与清单 kind 对不上 |
