# TASKS · 崩溃恢复与 WAL 自愈

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P0-3 |
| 当前进度 | **0 / 18** |
| 迁移编号占用 | **无**（只加 `PRAGMA` 调用） |
| 最后更新 | 2026-12-02 |

---

## 阶段 1 · `db.rs` 健壮性原语（零风险，可独立验证）

- [ ] **T1.1** `with_retry<T>(FnMut) -> rusqlite::Result<T>`：仅 `BUSY`/`LOCKED` 重试，退避 50/150/400ms，其它错误立刻透传 — `src-tauri/src/db.rs` — 验收 C3
- [ ] **T1.2** `quick_check(conn) -> Result<bool>`（`PRAGMA quick_check(1)`，`'ok'` 为真）+ `wal_checkpoint(conn) -> Result<()>`（`TRUNCATE`） — `db.rs` — 验收 C4/C5
- [ ] **T1.3** 单测：`with_retry` 用 mock 闭包（前 2 次返回 BUSY、第 3 次成功 → Ok；4 次全 BUSY → Err；非 BUSY 错误只调 1 次）；`quick_check` 在正常库为 true、截断库为 false — `db.rs` 内 — 依赖 T1.1/T1.2 — 验收 C3/C5

## 阶段 2 · 单实例锁

- [ ] **T2.1** `startup::acquire_lock`：Windows 用 `OpenOptionsExt::share_mode(0)`，非 Windows 退回 `create_new` + PID；返回持有中的 `File`（**必须**把 `File` 存进状态，drop 即释放锁） — `src-tauri/src/startup.rs`、`lib.rs`（`mod startup;`） — 验收 C6
- [ ] **T2.2** 单测：同一路径打开两次，第二次必失败；drop 第一个 `File` 后第三次可成功 — `startup.rs` 内 — 依赖 T2.1 — 验收 C6

## 阶段 3 · 启动去 panic

- [ ] **T3.1** `StartupStatus` + `StartupError` + `try_init(data_dir)`：按 `DESIGN.md` §3.1 的 8 步顺序实现；`corrupted` 时跳过第 5–7 步 — `startup.rs` — 依赖 T1.3、T2.2 — 验收 C1
- [ ] **T3.2** `lib.rs` 的 `.setup` 改为**永远返回 `Ok(())`**：成功 manage `AppState` + `StartupStatus::ok`，失败只 manage `StartupStatus` — `src-tauri/src/lib.rs` — 依赖 T3.1 — 验收 C1
- [ ] **T3.3** 删掉 `.expect("Lumina 启动失败")` 与 `.expect("无法定位应用数据目录")`，改为 `eprintln!("[startup] ...")` + 状态暴露 — `lib.rs` — 依赖 T3.2 — 验收 C1
- [ ] **T3.4** `startup_status` 命令（**sync**，只读 `Mutex<StartupStatus>`）+ `open_data_dir` 命令 — `commands.rs`、`lib.rs` — 依赖 T3.2 — 契约 §1.1

## 阶段 4 · 整库重建（标记 + 下次启动执行）

- [ ] **T4.1** `rebuild_index_db(confirm)`：`confirm=false` 返回 Err 且不写文件；`true` 则写 `data_dir/rebuild.pending`（内容为 RFC3339 时间戳），返回 `{ ok: true, needRestart: true }` — `startup.rs`、`commands.rs` — 依赖 T3.2 — 验收 C5
- [ ] **T4.2** 启动序列第 2 步之前处理标记：把 `lumina.db` / `-wal` / `-shm` 重命名为 `lumina.db.corrupt-<时间戳>`，删标记，再正常建库 — `startup.rs` — 依赖 T4.1 — 验收 C5

## 阶段 5 · 状态复位

- [ ] **T5.1** `scanner::reset_stale_scan_state`：**当前为空操作**（`scan_state` 表从未被写入，P0-6 才启用），保留调用点并注明 — `src-tauri/src/scanner.rs` — 依赖 T3.1 — 说明见 `DESIGN.md` §7
- [ ] **T5.2** 启动序列挂 `jobs::reset_stale_running`（P0-1 提供），位置在 checkpoint 之前、`quick_check` 之后 — `startup.rs` — 依赖 T5.1、P0-1 的 T1.6 — 验收 C2

## 阶段 6 · 前端

- [ ] **T6.1** `StartupError.vue`：5 种状态各自的标题/正文/按钮；`corrupted` 页必须含「不影响原图」；`locked` 页**不得**有"强制继续" — `src/components/StartupError.vue` — 依赖 T3.4 — 契约 §2.3
- [ ] **T6.2** `App.vue` 启动时**第一个** invoke 是 `startup_status`；非 `ok` 则渲染 `StartupError` 并跳过全部自动流水线 — `src/App.vue` — 依赖 T6.1 — 验收 C1

## 阶段 7 · 验收与收尾

- [ ] **T7.1** 按 [`TESTPLAN.md`](./TESTPLAN.md) 跑 C1–C6，逐条留证据 — 依赖全部 — 验收 C1–C6
- [ ] **T7.2** 跑四条 DoD 命令，输出贴入「完成记录」 — 依赖 T7.1
- [ ] **T7.3** 更新 `STATUS.md`；`SPEC.md` 状态改「已验收」并同步 §5.5 单实例方案为 `share_mode(0)`；同步 `specs/README.md` — 依赖 T7.2

---

## 验收映射

| 验收编号 | 标准摘要 | 对应任务 | 证据位置 |
|---|---|---|---|
| C1 | 初始化失败不再 panic，窗口显示可读错误 | T3.1–T3.4、T6.1–T6.2 | TC-C1（真机） |
| C2 | 强杀后重启，`running` 归零，任务继续 | T5.2 | TC-C2（真机） |
| C3 | 扫描 + 向量化并发 10 分钟无 `database is locked` | T1.1、T1.3 | `db::tests::with_retry_*` + TC-C3 |
| C4 | 启动后 `-wal` 回落到 < 1MB | T1.2、T3.1 | TC-C4（`ls -l`） |
| C5 | 截断 DB 后显示「索引库损坏」并提供重建 | T1.2、T4.1、T4.2、T6.1 | TC-C5（真机） |
| C6 | 双开第二个实例给出明确提示，不破坏数据 | T2.1、T2.2、T6.1 | `startup::tests::lock_*` + TC-C6 |

---

## 完成记录

### 阶段 1–2

```
（待填）
```

### 阶段 3–5

```
（待填）
```

### 阶段 6–7

```
（待填）
```

### 最终 DoD

```
（待填）
```
