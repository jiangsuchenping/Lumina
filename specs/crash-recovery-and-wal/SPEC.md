# SPEC · 崩溃恢复与 WAL 自愈

| 项 | 值 |
|---|---|
| 规范 ID | P0-3 |
| 状态 | 已验收（2026-12-09：真机 C1–C6 全过，证据 C:\t\evidence\TC-C1.txt、TC-A2-C2.txt、TC-C3.txt、TC-C5.txt 及截图；偏差注明：C3 dev stderr 被 npm 吞改用应用文件日志口径、C6 第二进程停错误页不自动退出需手动 kill） |
| 优先级 | P0 |
| 依赖 | P0-1（需要 `jobs` 的 stale running 语义） |
| 参考 | Immich（任务恢复 / 一致性校验）、SQLite WAL 官方建议 |
| 影响模块 | `db.rs`、`startup.rs`、`lib.rs`、`jobs.rs`、`commands.rs`、`scanner.rs`、`StartupError.vue` |

---

## 1. 问题与证据

- `lib.rs` 启动时 `.expect("Lumina 启动失败")`：数据库损坏 / 被占用 / 迁移失败都会**直接 panic**，用户只看到进程闪退，没有任何可读信息。
- 异常退出（任务管理器结束、断电）后，`jobs` 里会残留 `status='running'` 的行；当前没有代码清理它们（因为 `jobs` 还没被使用，P0-1 落地后就会踩到）。
- `scan_state`（`root_id / last_path / last_mtime / pending_count`）同样建好未用，扫描中断后没有"从哪继续"的记录。
- 全项目只有 `open_database` 里一次性设置 `busy_timeout=5000`；没有统一的 BUSY 重试封装。扫描已改用独立连接（2026-12-02），两个连接并发写时**迟早**会遇到 `SQLITE_BUSY`。
- WAL 文件（`lumina.db-wal`）在异常退出后可能很大，没有 checkpoint 策略。

## 2. 目标

1. **启动不 panic**：任何初始化失败都转成可读错误 + 可操作提示（重试 / 打开日志 / 退出）。
2. **状态自愈**：启动时把 stale `running` 任务、stale 扫描状态复位，不需要用户干预。
3. **DB 访问健壮**：所有写操作走统一重试封装，`SQLITE_BUSY/LOCKED` 不再冒泡成用户可见错误。
4. **WAL 可控**：启动与任务结束后做 checkpoint，避免 `-wal` 无限增长。
5. **可诊断**：提供一次性自检（完整性 + 关键表计数），结果写日志并可查询。

## 3. 非目标

- 不做自动备份 / 自动修复损坏库（只检测 + 提示重建索引；原图永不触碰）。
- 不做多实例支持（单实例由锁文件保证，见 5.5）。

## 4. 用户故事

- 我在索引时强制关机，重启后应用正常打开，索引从断点继续，没有 `database is locked`。
- 如果库真的坏了，我看到的是「索引库损坏，可一键重建（不影响原图）」，而不是闪退。
- 我不需要知道 WAL 是什么，应用自己管好。

## 5. 设计

### 5.1 启动流程（`startup::try_init`，实现定稿 2026-12-02）

```
try_init(data_dir):
  1. acquire_lock（单实例锁，见 5.5）——失败归 locked/dbOpenFailed
  2. 处理 rebuild.pending 标记（把旧库改名保留后正常建库）
  3. open_database（失败 → 结构化错误，不 panic；
     报 "not a database"/"malformed" → 归 corrupted）
  4. quick_check(1) —— 放在迁移之前：截断库在迁移阶段会先报错，
     先迁移会把"库坏了"误报成"升级失败"
  5. run_migrations（失败 → migrationFailed；损坏特征仍归 corrupted）
  6. jobs::reset_stale_running()
  7. scanner::reset_stale_scan_state()
  8. wal_checkpoint(TRUNCATE)
  9. build_state 组装 AppState
```

- `setup` 中失败时：`app.manage(StartupStatus)`，窗口照常显示，前端第一个 invoke 必须是
  `startup_status()`，非 `ok` 则渲染「修复页」（重建索引 / 打开数据目录 / 退出）。
- 迁移失败属于不可自愈，但必须给出可读原因 + 数据目录路径。
- 自检失败（quick_check 非 ok 或打开阶段报损坏特征）**跳过 6–9 步**，
  绝不在损坏库上做任何写操作。

### 5.2 自愈规则

| 残留状态 | 复位动作 | 依据 |
|---|---|---|
| `jobs.status='running'` | → `pending`，`started_at=NULL` | 单进程模型，启动时不可能有活跃 worker |
| `jobs.status='running'` 且 `attempts>=3` | → `failed` | 避免无限重启循环 |
| `scan_state.pending_count>0` | 保留，扫描恢复时按 `last_path` 续 | 扫描本身幂等（按 mtime/size 快路径跳过） |
| `files.is_missing=1` 但文件又出现 | 下次扫描自动 `is_missing=0`（已有逻辑） | `scanner` 快路径已补 UPDATE |

### 5.3 DB 重试封装

```rust
// db.rs
pub fn with_retry<T>(f: impl FnMut() -> rusqlite::Result<T>) -> rusqlite::Result<T> {
    // SQLITE_BUSY / SQLITE_LOCKED 时退避重试 3 次：50ms / 150ms / 400ms
}
```

- 仅包装**写操作**与可能升级为写的读（`INSERT/UPDATE/DELETE`、`unchecked_transaction`）。
- 读操作在 WAL 下不会 BUSY，不需要包装。
- 重试耗尽后返回原始错误，由调用方转成可读消息。

### 5.4 WAL 管理

- `open_database` 已有 `journal_mode=WAL`、`synchronous=NORMAL`，保留。
- 新增：启动时 `PRAGMA wal_checkpoint(TRUNCATE)`；每个 job kind 队列跑完后同样执行一次。
- 不做定时 checkpoint（避免后台线程复杂度）；`-wal` 大小写入诊断报告（P0-5）便于观察。

### 5.5 单实例锁（实现定稿 2026-12-02，取代原「锁文件 + PID」草案）

- 现状：已实现，见 `startup::acquire_lock`。
- 方案：启动时以 `OpenOptionsExt::share_mode(0)` 打开 `data_dir/lumina.lock`——
  以**零共享**方式打开，第二个进程再打开必然拿到 `ERROR_SHARING_VIOLATION`（os error 32）。
- 关键性质：
  - 锁由**操作系统句柄**持有，不写 PID、不探测进程存活；
  - 进程以任何方式退出（正常 / 崩溃 / `taskkill /F`）句柄由内核关闭，锁**自动释放**；
  - 因此**不存在残留锁**：没有"点继续覆盖残留锁"的交互，也无需引入 `fs2`/`sysinfo` 依赖。
- 非 Windows 退回 `create_new(true)`（桌面端当前只发 Windows，保底路径）。
- 锁获取失败区分两类：os error 32 / AlreadyExists → `locked`（双开页，无强制继续）；
  其它（如目录不可写）→ `dbOpenFailed`。
- ⚠️ 代价：`share_mode(0)` 期间锁文件不能被任何程序（含杀软）打开；
  文件零字节且生命周期等于进程，无实际影响。

### 5.6 索引损坏的处置（实现定稿 2026-12-02）

- `quick_check` 失败或打开阶段报损坏特征 → `startup_status().state = "corrupted"`、`canRebuild = true`。
- 前端显示「索引库损坏」页，三个操作：
  1. **重建索引**（二次确认）→ `rebuild_index_db(confirm=true)` 只写 `rebuild.pending` 标记
     并返回 `{ ok, needRestart: true }`；前端提示后用 `getCurrentWindow().close()` 关窗
     （不用 `app.exit(0)`，未装 process 插件）。**下次启动**把 `lumina.db` / `-wal` / `-shm`
     改名为 `lumina.db.corrupt-<时间戳>`（保留可排查）后正常建库；
  2. **打开数据目录**；
  3. **退出**。
- 红线：绝不自动删除数据库文件，必须用户点确认；旧库只改名不删除。

## 6. 红线

- 原图永不触碰；损坏处理只针对索引库文件。
- 重建索引必须二次确认，且旧库改名保留（可人工排查），不直接删。
- 不引入新依赖（`fs2` / `sysinfo` 均不引入）。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| C1 | 初始化失败不再 panic：删掉数据目录权限后启动，窗口显示可读错误 | 真机 |
| C2 | 强杀进程后重启：`running` 归零、`pending` 正确，任务继续 | 真机（P0-1 联调） |
| C3 | 并发写：扫描（独立连接）+ 向量化同时跑 10 分钟，无 `database is locked` 冒泡 | 真机压测 |
| C4 | 启动后 `-wal` 文件被 checkpoint（大小回落到 < 1MB） | 真机 |
| C5 | 故意破坏 DB 文件（截断），启动显示「索引库损坏」并提供重建入口 | 真机 |
| C6 | 双开应用时第二个实例给出明确提示，不破坏数据 | 真机 |

## 8. 测试计划

- 单测：`with_retry` 的退避次数与最终错误透传（用 mock 闭包返回 BUSY）。
- 单测：`reset_stale_running`（含 attempts 上限分支）。
- 集成：临时库写入 `running` 行 → 调 `init_state` → 断言复位。
- 真机：强杀 / 断电模拟（`taskkill /F`）、双开、截断 DB 文件三种场景各跑一遍。

## 9. 任务拆分

1. `db.rs`：`with_retry`、`quick_check`、`wal_checkpoint`。
2. `jobs.rs::reset_stale_running`（P0-1 已列，此处联调）。
3. `scanner.rs::reset_stale_scan_state`。
4. `lib.rs`：启动流程改为返回 `StartupStatus`，不 panic；`startup_status()` 命令。
5. 单实例锁文件 + 前端提示。
6. 前端「索引库损坏 / 启动失败」页（含重建入口）。
7. 重建索引命令 `rebuild_index_db(confirm)`（与 P0-5 的 `rebuild_index(kind)` 区分：前者重建整库，后者重建某一类索引）。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 启动复位误伤正在运行的另一实例的任务 | 单实例锁先于复位执行；锁未拿到就跳过复位 |
| `quick_check` 在大库上耗时 | 用 `quick_check(1)`（只查前 1 页错误即返回）；10 万张库实测应在百毫秒级 |
| 重建索引误删用户数据 | 只重命名索引库，不删；二次确认；原图目录完全不在操作范围 |
| 回滚 | 各步骤独立可关：`with_retry` 无害；复位逻辑可注释；损坏页可隐藏 |
