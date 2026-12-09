# SPEC · 崩溃恢复真机用例自动化（P1-13）

| 项 | 值 |
|---|---|
| 对应规范 | P1-13 |
| 状态 | 已验收（2026-12-09：C 组真机轻量复核全过——C1 窗口不闪退三按钮、C2 两次强杀 locked=0/panic=0、C3 10 分钟并发 locked=0、C4 批次3、C5 损坏页+重建还原、C6 双开互斥；偏差注明：C6 第二进程不自动退出需手动 kill、C3 stderr 被 npm 吞改用应用文件日志；证据 C:\t\evidence\TC-*.txt） |
| 上游 | [`../crash-recovery-and-wal/SPEC.md`](../crash-recovery-and-wal/SPEC.md)（P0-3，不修改其验收结论） |
| 前置 | P0-3 启动自愈、P0-1 任务队列、P1-4 契约快照校验 |
| 验收编号 | T1–T5，见 [`TESTPLAN.md`](./TESTPLAN.md) |

---

## 1. 问题与证据

P0-3 的 [`TESTPLAN.md`](../crash-recovery-and-wal/TESTPLAN.md) §2.2 留了 6 条真机用例（TC-C1～C6），全部标注为**破坏性**：要改 `%APPDATA%\com.lumina.photo`（⚠️ 2026-12-07 更正：立规范时误写为 `com.lumina.app`，与 `tauri.conf.json` 的 `identifier` 不符）、截断真实库、强杀进程、双开窗口。§2.1 虽已有 8 条单测，但只覆盖 `_with_retry` / `quick_check` / `wal_checkpoint` / 锁互斥的**零件**，没有覆盖真机用例的判定环节：

- **C1 目录占位**：`startup.rs:105-111` 的 `is_lock_contention` 把所有 `AlreadyExists` 都归为「双开」。而 `acquire_lock:64` 的 `create_dir_all` 在数据目录被同名文件占位时**也会**返回 `AlreadyExists` → 用户看到的是双开页，不是 TESTPLAN §3.1 期望的「无法打开索引库」。这是可判定、可修复的真实缺陷，却一直只靠真机发现。
- **C2 强杀续跑**：`startup.rs:238` 会调 `jobs::reset_stale_running`，`startup.rs:339-366` 测了「1 条 running 复位」；但没有「pending+running 守恒」「重启后能继续 claim/settle 跑完」的断言，这恰是 TC-C2 的核心判定。
- **C3 并发写**：`hardening.rs:602-659` 的 40 线程测试只做 `claim_next`，不写 photos、不 `settle`，无法证明「扫描 + 向量化并发零 `database is locked`」。
- **C5/C6 页面**：截断库归类、重建改名、锁互斥的后端单测都有（`startup.rs:339-402`），但页面标题、正文、按钮可见性全写在 `StartupError.vue:18-45` 的 `<script setup>` 里，`node` 无法 import `.vue`，从没被自动化覆盖。C1 要求的「三个按钮」、C6 要求的「无强制继续按钮」因此只能靠人眼。

结论：C1–C6 里**大部分判定可以自动化**，真机只需复核「窗口真的出现/进程真的被杀/画面真的对」。

## 2. 目标

1. 修复 C1 场景的启动状态分类错误（目录占位 → `dbOpenFailed`，不是 `locked`），并用单测钉死。
2. 把 `StartupError.vue` 的标题、正文、按钮可见性抽成无 Vue 依赖的纯逻辑，用 `node --experimental-strip-types` 测全部 5 种状态。
3. 新增进程内 e2e：模拟强杀中断 → 重启 → `running=0`、任务数守恒、续跑到全部完成。
4. 新增并发写 e2e：多线程混合 `photos` upsert 与 `jobs` claim/settle，断言零 `database is locked`；补启动 checkpoint 后 `-wal` < 1MB 的断言。
5. 回填 P0-3 的 TESTPLAN：把 6 条真机用例缩成「自动化已覆盖 + 真机轻量复核」，削掉重复造数与破坏性步骤。

## 3. 非目标

- 不引入 `assert_cmd` / Playwright / CDP / Vitest 等新依赖；沿用 `node:test` + 库内直调。
- 不做真实 `taskkill /F`、不启动第二个真实进程、不跑满 10 分钟压测——这些留给真机轻量复核。
- 不改动 P0-3 的验收编号与结论；本规范只补自动化证据，不重定义 C1–C6。
- 不碰用户真实数据目录（`%APPDATA%`）；所有测试用临时目录并在 `Drop` 清理。

## 4. 用户故事

- 作为开发者，我希望**目录占位这类初始化失败能被单测抓到**，而不是等真机打开窗口才发现页面错了。
- 作为开发者，我希望**强杀续跑的守恒性有回归测试**，改队列代码时不会悄悄丢任务。
- 作为验收者，我希望真机清单里只剩「非自动化不可」的步骤，不用为已自动化的判定反复备份真实库。

## 5. 设计

见 [`DESIGN.md`](./DESIGN.md) §3：T1 分类修复、T2 页面模型抽取、T3 中断续跑 e2e、T4 并发/WAL e2e、T5 TESTPLAN 回填。

## 6. 红线与约束

- `try_init` 在任何失败路径都**不 panic**，仍返回结构化 `StartupError`（P0-3 设计红线）。
- `StartupStatus` 的序列化键名不变；`tests/contract.test.mjs` 的 `PAIRS` 同步指向新文件。
- 临时目录用 ULID/纳秒时间戳隔离，测试结束必须清理；主连接活到子线程结束（避免 WAL 竞态）。
- 并发测试时长控制在 30 秒内，避免拖慢 `cargo test --lib` / `cargo test --tests`。
- 证据「验证：」必须写在 TASKS 勾选行**同一行**（校验器逐行判定）。

## 7. 验收标准

| 编号 | 判定 |
|---|---|
| T1 | 数据目录被同名文件占位时，`try_init` 返回 `dbOpenFailed`，message 含目录路径，`canRebuild=false`；有单测，且修复不改变真正双开时的 `locked` 分类 |
| T2 | `StartupStatus` 与页面文案/按钮抽到 `src/startupStatusModel.ts`；5 种状态的标题/正文/按钮集合都有 node 测试；契约快照仍逐字一致 |
| T3 | 中断续跑 e2e：造 50 任务、3 条 running、重启后 `running=0` 且总数守恒、续跑后 `done=50`、`failed=0` |
| T4 | 并发写 e2e：零 `database is locked` 且任务无重复/丢失；启动 checkpoint 后 `-wal` < 1MB |
| T5 | P0-3 TESTPLAN §2.2 标注每条真机用例「已自动化覆盖的部分 / 真机仍需复核的部分」；`check-specs` 0 警告 |

## 8. 测试计划

见 [`TESTPLAN.md`](./TESTPLAN.md)：自动化用例 T1–T4 + 回填 T5，含命令与证据位置。

## 9. 任务拆分

见 [`TASKS.md`](./TASKS.md)，14 项，按阶段执行。

## 10. 风险与回滚

| 风险 | 处置 |
|---|---|
| 目录占位在 Windows 上 `create_dir_all` 的错误码与预期不同 | 单测打印实际 `state` 与 message；修复只加 `data_dir.is_dir()` 守卫，不改错误码映射 |
| 并发测试在慢机器上超时 | 用「任务跑完」而非固定时长作为退出条件；`busy_timeout=10000` + `db::with_retry` |
| 抽出页面模型后 `.vue` 模板渲染方式与以前不一致 | 模板只替换 `title`/`body`/`showX` 的计算来源，DOM 结构与中文文案逐字保留；`npm run build` 兜类型 |
| 契约测试因 interface 搬家失败 | 同步改 `tests/contract.test.mjs` 的 `PAIRS` 源文件路径，Rust 侧快照不动 |
| 回滚 | 本模块不改数据库 schema、不改命令签名；回滚只需还原 `startup.rs` 守卫与前端 import |
