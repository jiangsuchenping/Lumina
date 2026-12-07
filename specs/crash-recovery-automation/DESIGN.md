# DESIGN · 崩溃恢复真机用例自动化（P1-13）

> 对应 [`SPEC.md`](./SPEC.md) §5。本文只设计与本模块新增/修改有关的细节。

## 1. 总体思路

把每条真机用例拆成两半：**判定逻辑**（状态分类、守恒性、无锁、页面文案）与**环境动作**（改真实目录、`taskkill`、双开窗口、肉眼看画面）。前者用单测/e2e 自动化，后者留在 TESTPLAN，标注「已自动化覆盖的部分」避免重复造数。

## 2. 影响面

| 文件 | 改动 |
|---|---|
| `src-tauri/src/startup.rs` | `try_init` 锁失败分支加目录守卫；新增 1 单测 |
| `src/startupStatusModel.ts` | **新增**：`StartupStatus` interface + 页面模型纯函数 |
| `src/components/StartupError.vue` | 删除内联 interface 与 5 个 computed，改为调用纯函数；模板不变 |
| `src/App.vue` | `StartupStatus` 类型改为从 `./startupStatusModel` 导入 |
| `tests/contract.test.mjs` | `PAIRS` 中 `StartupStatus` 源文件改为新 `.ts` |
| `tests/startupStatusModel.test.mjs` | **新增**：页面模型测试 |
| `src-tauri/tests/crash_recovery_e2e.rs` | **新增**：中断续跑 + 并发写 + WAL 三个用例 |
| `package.json` / `scripts/test-all.sh` | 新增 `test:startup-model`，加入 L2 组 |
| `specs/crash-recovery-and-wal/TESTPLAN.md` | §2.2 标注自动化覆盖；§2.1 追加新用例链接 |
| `specs/README.md` / `STATUS.md` | 登记 P1-13 |

## 3. 各部分设计

### 3.1 T1 · 目录占位的分类修复

现状：`is_lock_contention(e)` 只看错误码，`create_dir_all` 对「路径已存在但不是目录」返回 `AlreadyExists`，被误判为双开。

改成在 `try_init` 的 `map_err` 中增加目录守卫：

```rust
let lock = acquire_lock(&data_dir).map_err(|e| {
    // 数据目录被同名文件占位时 create_dir_all 也报 AlreadyExists，
    // 但那不是"另一个实例在跑"，必须归 dbOpenFailed，
    // 否则 C1 的错误页会显示成双开页（没有重试/打开目录按钮）。
    if data_dir.is_dir() && is_lock_contention(&e) {
        fail("locked", ...)
    } else {
        fail("dbOpenFailed", format!("无法创建数据目录或获取单实例锁 {}: {}", data_dir.display(), e), &data_dir)
    }
})?;
```

`is_lock_contention` 本身保持不变（仍供其他调用点使用），只是调用处加守卫。真正的双开场景目录**是**目录，仍归 `locked`，`try_init_reports_locked_when_lock_held` 不变。

单测：新建临时文件（不是目录）作为 `data_dir` → `try_init` 返回 `Err`，断言 `state == "dbOpenFailed"`、`message.contains(path)`、`!to_status().can_rebuild`。测试结束删文件。

### 3.2 T2 · 页面模型抽取

新文件 `src/startupStatusModel.ts`：

```ts
export interface StartupStatus {
  state: "ok" | "dbOpenFailed" | "migrationFailed" | "corrupted" | "locked";
  message: string | null;
  dataDir: string;
  canRebuild: boolean;
  otherPid: number | null;
}

export type StartupButton = "retry" | "rebuild" | "openDataDir" | "quit";

export function startupTitle(s: StartupStatus): string { /* 原 switch 逐字搬 */ }
export function startupBody(s: StartupStatus): string { /* 原 switch 逐字搬 */ }
export function startupButtons(s: StartupStatus): StartupButton[] {
  const out: StartupButton[] = [];
  if (s.state === "dbOpenFailed") out.push("retry");
  if (s.state === "corrupted" && s.canRebuild) out.push("rebuild");
  if (s.state !== "locked" && !!s.dataDir) out.push("openDataDir");
  out.push("quit");
  return out;
}
```

`StartupError.vue` 的 `showRetry/showRebuild/showDataDir` 改为 `startupButtons(props.status).includes(...)`，或直接保留 computed 但调用新函数——DOM 顺序与文案不变。

为什么用「按钮列表」而不是三个布尔：`startupButtons` 一次性钉死 C1「三个按钮」与 C6「无强制继续」的判定，测试断言数组即可，不会出现三个布尔各自正确但组合错误的情况。

`App.vue` 的 `import StartupError, { type StartupStatus } from "./components/StartupError.vue"` 拆成两行：组件从 `.vue`，类型从 `./startupStatusModel`。契约 `PAIRS` 同步改源文件。

### 3.3 T3 · 中断续跑 e2e

新文件 `src-tauri/tests/crash_recovery_e2e.rs`，复用 `startup_e2e.rs` 的 `TempData`（ULID + Drop 清理）：

1. `db::open_database` + `run_migrations`，插 50 张照片；
2. `jobs::enqueue_missing(&conn, JobKind::Embed)` → 50 pending；
3. 连续 `claim_next` 3 次，**不 settle**，模拟强杀时正在跑的 3 条；
4. 关闭连接（`drop(conn)`），模拟进程消失；
5. `startup::try_init(dir.clone())` → 重启；断言 `status.state == "ok"`；
6. 从 `init.app_state.conn` 读：`running == 0`、`pending + running == 50`；
7. 循环 `claim_next` + `settle(Ok(()))` 直到 `None`，断言处理 50 条、`done == 50`、`failed == 0`。

「不 settle + drop 连接」是进程内最接近 `taskkill` 的形态：没有走完正常收尾，但 OS 句柄释放后 WAL 仍在，靠启动自愈复位。

### 3.4 T4 · 并发写与 WAL

**并发写**：8 个线程共用同一临时库路径，主线程保持连接存活（避免 WAL 竞态）。每线程循环：

- `db::with_retry(|| conn.execute("INSERT INTO photos ... ON CONFLICT(id) DO UPDATE ...", ...))` 模拟扫描 upsert；
- `jobs::claim_next` + `settle` 模拟向量化消费。

收集 SQLite 错误文本到 `Arc<Mutex<Vec<String>>>`，断言其中没有 `database is locked`；任务全部 settle、photos 条数正确。退出条件是「任务跑完」而不是定时，避免慢机器误报。

**WAL**：另起用例，向临时库写 1000 行（WAL 模式），确认 `-wal` 文件存在且 > 0；`try_init` 后断言 `-wal` 大小 < 1MB（正常应为 0）。这把 TC-C4 的阈值从真机观察变成可重复断言。

### 3.5 T5 · TESTPLAN 回填

在 P0-3 TESTPLAN §2.1 增加新用例行（指向本规范 TESTPLAN），§2.2 每行的「步骤」前加一列「已自动化覆盖」，写明哪些判定已由 T1–T4 证明、真机只需复核什么。不改 §3 的具体命令——它们仍是真机复核的操作步骤。

## 4. 红线

- 所有测试用临时目录，禁止引用 `%APPDATA%`。
- 不修改数据库 schema、不新增迁移编号。
- 不改变 `StartupStatus` 的 JSON 键名与 `canRebuild` 的语义。
