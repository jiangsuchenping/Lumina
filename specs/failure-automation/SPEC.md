# SPEC · 失败可见真机用例自动化（P1-15）

| 项 | 值 |
|---|---|
| 对应规范 | P1-15 |
| 状态 | 已验收（2026-12-09：真机 B1–B6 全过，证据 `C:\t\evidence\TC-B3-B5-B6.txt` 及同目录 b3-retry/b5-dismiss/b6-search 脚本；X1–X5 自动化全过、B5 文案按 §10「可逆」统一已验；期间发现并修复 scanner index_one 同路径覆盖与 jobs retry_job 撞 UNIQUE 两处 Bug（6a8908d）） |
| 上游 | [`../failure-visibility-and-retry/SPEC.md`](../failure-visibility-and-retry/SPEC.md)（P0-2，不改验收结论） |
| 前置 | P0-2 失败可见、P0-1 队列、P1-13/P1-14 纯逻辑范式 |
| 验收编号 | X1–X5，见 [`TESTPLAN.md`](./TESTPLAN.md) |

---

## 1. 问题与证据

P0-2 的 [`TESTPLAN.md`](../failure-visibility-and-retry/TESTPLAN.md) §2.3 留了 5 条真机（TC-B1/B2/B3/B5/B6），但其中 4 条的判定并不依赖真实 GUI：

- **B1**：坏图错误 `error_msg` → `job_errors::classify` → `list_failures` 的 `errorKind`/`errorHint`/`fileName`。这条链路全在库内，`jobs.rs:422-464` 现算分类，完全可用内存库驱动。现有单测只测分类函数本身，没有「真实解码错误串 → 清单行」的端到端断言；`job_errors.rs:137-153` 也只断言 hint 非空，没有钉死 B2 面板要显示的「图片格式损坏」逐字文案。
- **B2**：徽标「失败 N」在 `App.vue:1437-1442` 内联，面板标题/标签/计数/时间/良性重试错误判定在 `JobFailures.vue:53-69,122-174` 内联，node 无法 import `.vue`，从未自动化。
- **B3**：`retry_job` → pending → settle Ok → `embeddings` +1 → 清单条目消失，`jobs.rs:539` 与 `vector_store.rs:247` 都有现成 API，无需加载模型。
- **B5**：`dismiss_failed` → `failure_counts.total=0`、`job_stats` cancelled/failed 计数，全可库内断言。但 TESTPLAN §2.3 写「再跑 `enqueue_jobs` 不会自动重试（face 除外）」，与 **SPEC §10「忽略可逆：重新 enqueue_jobs 会重新入队」** 及 `jobs.rs:539` 注释、`enqueue_embed_batch` 的活跃任务判定**直接矛盾**。实现符合设计意图，是 TESTPLAN 文案写反了——自动化应钉死「可逆」口径并修正文档，而不是反改实现。
- **B6**：面板打开时搜索 ≤2s、切年份、不遮挡——渲染与交互时序，只有真机可测。

## 2. 目标

1. 把 `FailureCounts`/`FailureRow` 与徽标、面板标题、kind 标签、计数、时间、良性错误判定抽成无 Vue 依赖的 `src/failureModel.ts`，node:test 覆盖。
2. 后端 e2e：用真实 `thumbnail::load_image_guess` 制造解码错误串走完整 settle → failed → 清单分类链路，断言 `errorKind='decode'`、hint 逐字含「图片格式损坏」、`fileName` 正确（B1/B2 后端）。
3. 后端 e2e：单条重试闭环（B3）与忽略全部的可逆语义（B5）。
4. 修正上游 TESTPLAN/SPEC 中 B5 的自相矛盾文案，以 SPEC §10 的「忽略可逆」为权威口径。
5. 回填 P0-2 TESTPLAN：B1/B2/B3/B5 标「已自动化覆盖」，只留 B6 完整真机。

## 3. 非目标

- 不引入 CDP / Playwright / Vitest 等新依赖；沿用 `node:test` + 内存库直调。
- 不自动化 B6 的遮挡/耗时/交互时序——必须真实浏览器画面。
- **不改动** `dismiss_failed` / `enqueue_*` 的行为：实现已符合 SPEC §10，改实现会破坏「误点忽略可恢复」的设计意图。
- 不改数据库 schema、不改命令签名、不碰用户真实库。

## 4. 用户故事

- 作为开发者，我希望坏图从解码到失败面板文案的整条链路有回归测试，不用每次造坏图开真机。
- 作为验收者，我希望「忽略全部」的语义在文档里只有一种口径，自动化与真机不会互相打脸。
- 作为用户，误点「忽略全部」后重新索引仍应能把照片补回来（可逆），这条不能被错误文档改成不可逆。

## 5. 设计

见 [`DESIGN.md`](./DESIGN.md) §3：X1 页面模型、X2 三条 e2e、X3 文档口径与回填。

## 6. 红线与约束

- `error_hint` 的唯一权威源是后端 `job_errors::hint_zh()`，前端**不复制**映射表，只透传。
- 契约 `FailureCounts` / `FailureRow` 的字段逐字不变；`tests/contract.test.mjs` 的 `PAIRS` 源文件同步改指新 `.ts`。
- 造数用内存库 + ULID/临时文件，禁止触碰 `%APPDATA%`；测试结束清理临时坏图文件。
- 证据「验证：」必须写在 TASKS 勾选行同一行；日志数值必须实际跑出来再写。

## 7. 验收标准

| 编号 | 判定 |
|---|---|
| X1 | `src/failureModel.ts` 提供类型与纯函数；`JobFailures.vue`/`App.vue` 薄调用；node 测试覆盖徽标「失败 N」、面板标题、kind 标签、face_backfill 计数、良性错误判定 |
| X2 | B1 e2e：真实解码错误串 → `errorKind='decode'`、`errorHint` 含「图片格式损坏」、`fileName` 为坏图名；后端单测逐字钉死该 hint |
| X3 | B3 e2e：`retry_job` → pending → settle Ok → `embeddings` +1 → 清单为空；`attempts`/`error_msg` 已清 |
| X4 | B5 e2e：忽略后 failed=0、cancelled=2、`counts.total=0`；重新 `enqueue_missing(Embed/Ocr)` **会**补回任务，`Face` 不会（SPEC §10 可逆口径），上游 TESTPLAN/SPEC 文案已统一 |
| X5 | P0-2 TESTPLAN §2.3 标注自动化覆盖；B6 保留完整真机；四条 DoD 与 `check-specs` 全绿；release 重打包 |

## 8. 测试计划

见 [`TESTPLAN.md`](./TESTPLAN.md)：自动化用例 X1–X4 与回填 X5。

## 9. 任务拆分

见 [`TASKS.md`](./TASKS.md)，12 项，按阶段执行。

## 10. 风险与回滚

| 风险 | 处置 |
|---|---|
| 抽取后 `.vue` 模板渲染差异 | 模板 DOM 与中文文案逐字保留，只替换计算来源；`npm run build` 兜类型 |
| 真实解码错误串因 image crate 版本变化 | 断言 `errorKind`/hint 而非完整 errorMsg；逐字 hint 由后端 `hint_zh()` 单测钉死 |
| B5 口径争议 | 以 SPEC §10「忽略可逆」为准，TESTPLAN 与 SPEC §7 同步补注；不改实现 |
| 契约测试因 interface 搬家失败 | 同步改 `PAIRS` 源文件路径，Rust 快照不动 |
| 回滚 | 不改 schema/命令；回滚只需还原 import 与上游文档文案 |
