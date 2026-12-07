# DESIGN · 任务队列真机用例自动化（P1-16）

> 对应 [`SPEC.md`](./SPEC.md) §5。只设计与本模块新增/修改有关的细节。

## 1. 总体思路

P1-13/14/15 已完成 C/D/B 组判定自动化；本模块收口 P0-1 的剩余判定缺口，并补上统一测试入口漏掉的三个 e2e。A5 与严格时序继续留真机。

## 2. 影响面

| 文件 | 改动 |
|---|---|
| `src-tauri/src/commands.rs` | 抽出 `do_enqueue_jobs(&AppState, JobKind) -> Result<Value, String>`，命令改薄调用；加 1 单测 |
| `src-tauri/tests/queue_e2e.rs` | **新增**：A4 取消计数 e2e |
| `src-tauri/tests/crash_recovery_e2e.rs` | A2 用例补 done 不回退断言 |
| `src-tauri/tests/failure_e2e.rs` | A3 用例补「不再自动重试」+ 随机字节 `.jpg` 变体 |
| `scripts/test-all.sh` | L2 组纳入 3 个 Rust e2e（crash / pagination / failure，加 queue） |
| `specs/task-queue-and-resume/TESTPLAN.md` | §2.2 标注 A1/A2/A3/A4 的自动化覆盖，A1 步骤改真实入口 |
| `specs/README.md` / `STATUS.md` | 登记 P1-16 |

## 3. 各部分设计

### 3.1 Y1 · A1 命令层幂等

把 `commands.rs:1450-1465` 的 `enqueue_jobs` 命令体原样搬进：

```rust
pub(crate) fn do_enqueue_jobs(
    state: &AppState,
    kind: crate::jobs::JobKind,
) -> Result<serde_json::Value, String> {
    let inserted = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        crate::jobs::enqueue_missing(&conn, kind)?
    };
    let backlog = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let s = crate::jobs::stats(&conn, kind)?;
        s.pending + s.running
    };
    Ok(serde_json::json!({ "inserted": inserted, "backlog": backlog }))
}

#[tauri::command(async)]
pub fn enqueue_jobs(state: State<'_, AppState>, kind: String) -> Result<Value, String> {
    do_enqueue_jobs(&state, crate::jobs::JobKind::parse(&kind)?)
}
```

单测（`commands.rs` 的 `#[cfg(test)] mod tests`，可访问 `pub(crate)`）：内存库 + 1 张照片 + `build_state`（`:90`），调 `do_enqueue_jobs` 两次：

- 第一次 `inserted=1`、`backlog=1`；
- 第二次 `inserted=0`、`backlog=1`（不重复入队）；
- `job_stats.total` 不变。

上游 TESTPLAN 的 A1-ui 步骤改为「通过 `runQueueKind` 入口或直接调用 `enqueue_jobs` 两次」，并注明当前 UI 无「开始索引」按钮。

### 3.2 Y2 · A4 取消计数 e2e

`src-tauri/tests/queue_e2e.rs`：内存库造 200 条 embed pending + 1 条 embed running + 2 条 done（用于不回退断言）：

- `jobs::cancel_pending(&conn, JobKind::Embed)` == 200；
- `jobs::stats(&conn, Embed)`：pending=0、running=1（正在跑的那条由 runner 标志处理）、cancelled=200、done=2；
- 再调一次 `cancel_pending` == 0（幂等）；
- 取消后不主动补队时 `pending=0`；显式 `enqueue_missing(Embed)` 不改原 cancelled 行（仍为 cancelled），但会为无产物的照片**新建** pending（P1-15「可逆」口径，用户主动补队不被阻止）。A4 只测取消瞬间的计数守恒。

「≤2s」在 TESTPLAN 标注「真机复核，库内只测计数守恒」。

### 3.3 Y3 · A2 done 不回退

在 `crash_recovery_e2e.rs::kill_simulated_restart_keeps_jobs_and_finishes` 中：

- 强杀前先 settle 2 条 done，记 `done_before=2`；
- 重启后断言 `done_after >= done_before`；
- 最终 `done=50`、`failed=0` 不变。

真实 `taskkill` / 无 locked 的进程级观察留真机。

### 3.4 Y4 · A3 口径澄清与补强

A3 的「不再自动重试」指 **runner 的 attempts 上限**（`settle` 三次后 failed，runner 不会再跑它），已由 P1-15 的 `fail_three_times` 覆盖；它**不是**「显式再点索引不补队」——后者与 P1-15 的「忽略可逆」一致，`enqueue_missing` 会为没有产物的照片新建 pending。在 `failure_e2e.rs` 的 B1 用例后追加：

- failed 行仍存在、`attempts=3`、`status='failed'`，不会被 runner 自动复活；
- 显式 `enqueue_missing(Embed)` 会新增 1 条 pending（用户主动重试路径），原 failed 行保持不变；
- 增加一个随机字节 `.jpg` 变体：`load_image_guess` 的 Err 串经 `classify()` 的归类以真实结果为准写断言，不硬凑 `decode`。

### 3.5 Y5 · 工具链与回填

`scripts/test-all.sh` 的 L2 段增加：

```bash
(cd src-tauri && cargo test --test crash_recovery_e2e --test pagination_scale_e2e \
    --test failure_e2e --test queue_e2e > /tmp/lumina-pure-e2e.log 2>&1)
```

按既有 ok/bad 风格输出结果；不动模型 E2E 组。上游 TESTPLAN §2.2 加「已自动化覆盖」列，A1 步骤改真实入口，A5 保持完整真机。

## 4. 红线

- 不改 schema、不改命令签名（只加内部函数）。
- A5 / 严格时序不伪装自动化通过。
- 证据数字来自实际运行。
