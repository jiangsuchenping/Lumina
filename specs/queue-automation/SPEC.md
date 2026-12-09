# SPEC · 任务队列真机用例自动化（P1-16）

| 项 | 值 |
|---|---|
| 对应规范 | P1-16 |
| 状态 | 已验收（2026-12-09：A 组真机全过——A1 不适用（embed 入口已改自动管线无按钮，幂等由 Y1 自动化覆盖）、A2 强杀续跑 PASS、A3 日志恰 3 次解码失败、A4 取消计时 PASS；A5 RSS 884MB 超 <300MB，用户裁决接受为环境偏差；证据 C:\t\evidence\TC-A2-C2.txt、a3.mjs、a4-cancel.mjs） |
| 上游 | [`../task-queue-and-resume/SPEC.md`](../task-queue-and-resume/SPEC.md)（P0-1，不改验收结论） |
| 前置 | P0-1 队列、P1-13 崩溃恢复 e2e、P1-15 失败 e2e |
| 验收编号 | Y1–Y5，见 [`TESTPLAN.md`](./TESTPLAN.md) |

---

## 1. 问题与证据

P0-1 的 [`TESTPLAN.md`](../task-queue-and-resume/TESTPLAN.md) §2.2 留了 5 条真机（TC-A1-ui/A2/A3-real/A4/A5），其中：

- **A1-ui 步骤已过时**：TESTPLAN 写「点两次『开始索引』」，但当前 `App.vue` 根本没有「开始索引」按钮（`:1427` 注明全自动），实际入口是 `runQueueKind`（`:205-214`）。后端 `enqueue_jobs`（`commands.rs:1450-1465`）会返回 `{inserted, backlog}`，但命令层返回形状从没被单测覆盖，只有底层 `jobs::enqueue_is_idempotent`。
- **A4 取消**：`jobs::cancel_pending`（`jobs.rs:499-508`）的 SQL 与单测已有，但「200 条 pending 取消后 `pending=0`、`cancelled=200`、`done` 不回退」的**整链路**没有 e2e；「≤2s」依赖真实 runner 结束当前任务，只能软上界 + 真机。
- **A2 强杀续跑**：主体已被 P1-13 `crash_recovery_e2e.rs` 覆盖（running=0、守恒 50、续跑 done=50），但**中断前 done 快照比较（不回退）**与「重启后无 locked」没有明确断言。
- **A3 坏图**：`attempts=3`/failed/decode 分类已被 P1-15 `failure_e2e.rs` 覆盖，独有缺口是「failed 后再 enqueue 不会自动重试」的库内断言，以及「随机字节 `.jpg`」造数变体。
- **A5 进程内存**：`<300MB` 必须由带模型的 `lumina.exe` 实测，库内造数脚本不可替代。

另外 `scripts/test-all.sh:89` 的 L2 组只跑前端纯逻辑，**前三轮新增的 3 个 Rust e2e（crash/pagination/failure）从未纳入统一测试入口**——本模块一并补齐。

## 2. 目标

1. 给 `enqueue_jobs` 抽出可测的内部函数，单测「首次 inserted>0、第二次 inserted=0、backlog 不变」的返回形状。
2. 修正 A1-ui 的过时步骤（改为 `runQueueKind` 入口 / 命令层调用）。
3. 新增 A4 取消 e2e：200 pending → cancel → pending=0、cancelled=200、done 不回退。
4. 在 P1-13/P1-15 的 e2e 上补 A2「done 不回退」与 A3「failed 不再自动重试」断言。
5. 把 3 个 Rust e2e 纳入 `scripts/test-all.sh`，回填 P0-1 TESTPLAN 的自动化覆盖，A5 保留完整真机。

## 3. 非目标

- 不自动化 A5 的 RSS 峰值、A4 的严格 ≤2s、A2 的真实 `taskkill`——必须真机。
- 不改 `queueSummary` 的既有中文文案（避免 UI 回归）。
- 不改 schema、不改命令签名、不碰用户真实库。

## 4. 用户故事

- 作为开发者，我希望「重复点开始索引不会重复入队」有命令层回归测试，不用真机点按钮。
- 作为开发者，我希望取消队列的计数守恒与 A2/A3 的独有判定都有断言，不必每次翻三份 TESTPLAN。
- 作为验收者，我希望 `test-all.sh` 真的跑完所有 e2e，不要漏掉新增的三套。

## 5. 设计

见 [`DESIGN.md`](./DESIGN.md) §3。

## 6. 红线与约束

- 单测用内存库；e2e 用 ULID 临时目录，测试后清理。
- `do_enqueue_jobs` 必须与命令共用同一实现，禁止测试里另写一套。
- 证据「验证：」写在 TASKS 勾选行同一行；日志数值必须实际跑出来。

## 7. 验收标准

| 编号 | 判定 |
|---|---|
| Y1 | `do_enqueue_jobs` 单测钉死 `{inserted, backlog}`：首次 >0、第二次 0、backlog 不变；上游 A1-ui 步骤改为真实入口 |
| Y2 | A4 e2e：200 pending 取消后 pending=0、cancelled=200、done 不回退；「≤2s」标注真机 |
| Y3 | A2 e2e 补 done 不回退断言；重启状态 ok 隐含无 locked；真实 taskkill 留真机 |
| Y4 | A3 e2e 补 failed 后 `enqueue_missing` 不产生同 photo 的新 pending；随机字节 `.jpg` 变体走 decode 分类 |
| Y5 | `test-all.sh` 纳入 3 个 Rust e2e；上游 TESTPLAN 标注覆盖；四条 DoD 与 `check-specs` 全绿；release 重打包 |

## 8. 测试计划

见 [`TESTPLAN.md`](./TESTPLAN.md)：自动化用例 Y1–Y4 与回填 Y5。

## 9. 任务拆分

见 [`TASKS.md`](./TASKS.md)，12 项，按阶段执行。

## 10. 风险与回滚

| 风险 | 处置 |
|---|---|
| 抽 `do_enqueue_jobs` 改变命令行为 | 命令体原样搬进内部函数，仅把 `State` 解引用后透传；`cargo check` + 单测兜底 |
| A4 取消与 runner 竞态 | e2e 只测库内计数（runner 未启动），真实cancel 时序留真机 |
| A3 随机字节不被归类为 decode | 只断言 `error_kind`/hint，不断言完整错误串；保留原 PNG 魔数用例 |
| test-all.sh 加 e2e 后变慢 | 只加 3 个轻量 e2e（合计 <5s），不动模型 E2E 组 |
| 回滚 | 不改 schema/命令签名；回滚只需还原函数名与 TESTPLAN 文案 |
