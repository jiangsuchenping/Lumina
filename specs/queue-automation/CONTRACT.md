# CONTRACT · 任务队列真机用例自动化（P1-16）

> 上游：[`../task-queue-and-resume/CONTRACT.md`](../task-queue-and-resume/CONTRACT.md)。本模块**不改**命令签名与返回结构。

## 1. 既有契约（保持不变）

| 命令 | 返回 | 说明 |
|---|---|---|
| `enqueue_jobs(kind)` | `{ inserted: number, backlog: number }` | backlog = pending + running |
| `run_jobs(kind)` | `{ started: boolean }` | 模型未加载时返回可读错误 |
| `cancel_jobs(kind)` | `{ cancelled: number }` | 取消 pending；running 由 runner 标志处理 |
| `job_stats(kind)` | `JobStats` | pending/running/done/failed/cancelled/total |

前端 `EnqueueResult { inserted, backlog }`（`App.vue:132`）保持不变。

⚠️ 唯一变化：新增 `pub(crate) fn do_enqueue_jobs(&AppState, JobKind) -> Result<Value, String>` 供单测直接调用；`enqueue_jobs` 命令体改为薄调用，**返回 JSON 逐字不变**。

## 2. A1 幂等判定

| 调用 | inserted | backlog | job_stats.total |
|---|---|---|---|
| 第一次 `do_enqueue_jobs(state, Embed)`（1 张照片无 embedding） | 1 | 1 | 1 |
| 第二次（同一库） | 0 | 1 | 1（不回退、不重复） |

## 3. A4 取消判定

| 动作 | pending | running | cancelled | done |
|---|---|---|---|---|
| 初始（200 pending + 1 running + 2 done） | 200 | 1 | 0 | 2 |
| `cancel_pending(Embed)` 返回 200 | 0 | 1 | 200 | 2 |
| 再调一次 | 0 | 1 | 200 | 2（幂等） |

「≤2s」为进程级软目标，库内只测计数守恒；精确耗时留真机。显式 `enqueue_missing` 会为无产物的照片新建 pending（P1-15「可逆」口径），但不改原 cancelled 行；A4 只验取消瞬间 `pending=0`。

## 4. A2/A3 口径

- **A2 done 不回退**：强杀前 `done=N`，重启后 `done >= N`；最终 `done=50`、`failed=0`。真实 `taskkill` 留真机。
- **A3「不再自动重试」= runner 的 attempts 上限**：`settle(Err)` 三次后 `status='failed'`、`attempts=3`，runner 不再自动跑它；**显式 `enqueue_missing` 仍会补队**（用户主动重试，与 P1-15「忽略可逆」口径一致）。不清醒区分这两者会制造新的文档矛盾。

## 5. 测试约定

- 内存库造数；`build_state` 用 `pub(crate)`，命令层单测放在 `commands.rs` 的 `#[cfg(test)]` 模块内。
- 集成 e2e 用 ULID 临时目录，Drop 清理。
- `scripts/test-all.sh` L2 组新增 4 个轻量 Rust e2e（crash / pagination / failure / queue），合计 <5s。
