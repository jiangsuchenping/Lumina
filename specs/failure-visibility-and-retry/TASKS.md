# TASKS · 失败可见与可重试

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P0-2 |
| 当前进度 | **0 / 17** |
| 迁移编号占用 | **无**（不改表结构） |
| 前置 | P0-1 的 `jobs::settle` 已能写入 `status='failed'` |
| 最后更新 | 2026-12-02 |

---

## 阶段 0 · 前置确认

- [ ] **T0.1** 确认 P0-1 已交付 `jobs` 表读写与 `settle` 的失败分支；未交付则本规范只能做前端展示，无法端到端验证 — 验证：`jobs.rs` 存在 `pub fn settle`
- [ ] **T0.2** 已回改 SPEC：§5.3 补 `failure_counts` 命令与 `errorHint` 字段（CONTRACT v1 的两处补充），避免验收时 SPEC 与 CONTRACT 不一致 — `specs/failure-visibility-and-retry/SPEC.md` — 验证：两处与 CONTRACT §7 变更记录一致

## 阶段 1 · 错误分类（零依赖，最先做）

- [ ] **T1.1** `job_errors.rs`：`ErrorKind` 枚举 + `classify(&str)` + `as_str()` + `hint_zh()`，取值与 `CONVENTIONS.md` §4.2 逐字对齐 — `src-tauri/src/job_errors.rs`、`lib.rs`（`mod job_errors;`） — 验收 B1
- [ ] **T1.2** 单测：6 类各 2 个真实样本 + 空串 + 无匹配兜底 + 大小写混合 — `job_errors.rs` 内 `#[cfg(test)]` — 依赖 T1.1 — 验收 B1

## 阶段 2 · 查询与状态转换

- [ ] **T2.1** `list_failures(conn, kind, limit, offset)`：`LEFT JOIN photos/files` 取文件名路径，`COALESCE` 兜空 — `src-tauri/src/jobs.rs` — 依赖 T0.1 — 验收 B1
- [ ] **T2.2** `retry_one` / `retry_failed` / `dismiss_failed`：均带 `AND status='failed'` 保证幂等；`retry_one` 区分"不存在"与"状态不对"两种错误 — `jobs.rs` — 依赖 T2.1 — 验收 B3/B5
- [ ] **T2.3** `counts_by_kind`：单条 `GROUP BY kind` — `jobs.rs` — 依赖 T0.1 — 验收 B2
- [ ] **T2.4** 单测：清单排序（`finished_at DESC`）、`kind` 过滤与全量、重试幂等、忽略后计数归零、`photo_id` 为 NULL 时不 panic — `jobs.rs` 内 — 依赖 T2.3 — 验收 B1/B3/B5

## 阶段 3 · 命令层

- [ ] **T3.1** 5 个命令 `list_job_failures`(async) / `failure_counts`(sync) / `retry_job` / `retry_failed_jobs` / `dismiss_failures`，注册进 `invoke_handler` — `src-tauri/src/commands.rs`、`lib.rs` — 依赖 T2.4 — 契约 §1

## 阶段 4 · 前端

- [ ] **T4.1** 状态栏失败计数徽标（`failed > 0` 才渲染，红色可点击），随 `job-progress` 刷新 `failure_counts` — `src/App.vue` — 依赖 T3.1 — 验收 B2
- [ ] **T4.2** `JobFailures.vue` 抽屉：kind 分组 Tab、行内重试、全部重试、忽略全部（二次确认）、原始错误折叠、空态文案 — `src/components/JobFailures.vue` — 依赖 T4.1 — 验收 B2/B3/B5
- [ ] **T4.3** 首屏提示条（搜索框下方，浅黄，可关闭，仅本次会话隐藏） — `src/App.vue` — 依赖 T3.1 — 验收 B2
- [ ] **T4.4** 面板分页：`limit=50` + 滚动加载下一页，不在启动时预加载 — `JobFailures.vue` — 依赖 T4.2 — 验收 B6

## 阶段 5 · 联调与验收

- [ ] **T5.1** 与 P0-1 runner 联调：单条失败不阻塞队列（10 条里 3 条失败，其余 7 条仍完成） — 真机 — 依赖 T4.2 — 验收 B6
- [ ] **T5.2** 按 [`TESTPLAN.md`](./TESTPLAN.md) 跑 B1–B6，逐条留证据 — 依赖全部 — 验收 B1–B6
- [ ] **T5.3** 跑四条 DoD 命令（`CONVENTIONS.md` §8），输出贴入「完成记录」 — 依赖 T5.2
- [ ] **T5.4** 更新 `STATUS.md`；`SPEC.md` 状态改「已验收」；同步 `specs/README.md` — 依赖 T5.3

---

## 验收映射

| 验收编号 | 标准摘要 | 对应任务 | 证据位置 |
|---|---|---|---|
| B1 | 1 张坏图 → 清单 1 条，`errorKind='decode'` | T1.1、T2.1、T2.4 | `job_errors::tests::classifies_decode_variants` + TC-B1 |
| B2 | 状态栏显示「失败 1」，点击打开面板看到文件名 | T4.1、T4.2、T4.3 | TC-B2（CDP 读 DOM） |
| B3 | 点重试后重新 pending，成功后从列表消失 | T2.2、T4.2 | `jobs::tests::retry_one_resets_state` + TC-B3 |
| B4 | 重试 3 次后不再自动重试 | T0.1（P0-1 的 settle）、T2.4 | `jobs::tests::settle_fails_after_three_attempts` |
| B5 | 忽略全部后计数归零且不再自动重试 | T2.2、T2.4、T4.2 | `jobs::tests::dismiss_moves_to_cancelled` + TC-B5 |
| B6 | 打开面板时搜索/浏览仍可用 | T4.4、T5.1 | TC-B6（真机） |

---

## 完成记录

### 阶段 1

```
（待填）
```

### 阶段 2–3

```
（待填）
```

### 阶段 4–5

```
（待填）
```

### 最终 DoD

```
（待填）
```
