# SPEC · 索引报告 10 万条量级自动化（P1-20）

| 项 | 值 |
|---|---|
| 编号 | P1-20 |
| 名称 | index-report-scale |
| 状态 | 已验收（2026-12-09：真机 TC-E6 含 Tauri IPC 计时 5 次中位数 23ms < 200ms，证据 `C:\t\evidence\TC-E6.txt`；R1/R2 自动化 10 万条中位数 11ms 保持全过） |
| 上游 | P0-5 `index-diagnostics-and-rebuild` |
| 验收编号 | R1–R2 |
| 迁移编号 | 无（不改 schema） |

## 1. 问题与证据

P0-5 `TESTPLAN.md` §2.2 的 TC-E6 要求：10 万条造数库，CDP 计时 `index_report`，测 5 次取中位数，期望 < 200ms。§2.1 自动化表里只有 E1（数字对照）、E2（缩略图）、E4（重建确认）的断言，**E6 的 10 万条计时从未自动化**。

`index_report` 真正的耗时来源是 SQLite 聚合查询（`build_index_report`，`index_report.rs:103`），CDP 计时只是外面加了一层 Tauri IPC 开销。用临时库直接跑聚合 5 次取中位数，能自动化验证「聚合查询 < 200ms」这一主要部分，真机 CDP 只需复核「加上 IPC 后仍达标」。

## 2. 目标

1. 新增 `index_report_scale_e2e.rs`：临时库造 10 万 photos + 10 万 embeddings，5 次 `build_index_report` 计时取中位数，断言 < 200ms。
2. 上游 P0-5 `TESTPLAN.md` §2.2 把 E6 标注为「聚合部分已自动化 / 真机只核 IPC 后总耗时」。
3. 纳入 `scripts/test-all.sh`。

## 3. 非目标

- 不改 `index_report` 实现、不改 schema、不改契约、不加命令。
- 不自动化 E3 重建语义索引闭环（需真实 CLIP 模型回填，重，留真机）。
- 不在用户真实库造 10 万条。

## 4. 用户故事

作为维护者，我希望 10 万条下 `index_report` 的聚合耗时能像 E1 数字对照一样在 CI 里可复跑，这样真机只需确认 IPC 开销没把总耗时推过 200ms。

## 5. 设计

1. `rusqlite::Connection::open_in_memory()` + `db::run_migrations`。
2. 用 P0-5 TESTPLAN §3.2 的造数 SQL：`WITH RECURSIVE seq` 造 10 万 photos，`randomblob(2048)` 造 10 万 embeddings（当前 CLIP 版本）。
3. 预热 1 次（不计），然后 5 次 `build_index_report(&conn, tmp_dir)`，记录每次 `elapsed`，排序取中位数（`times[2]`）。
4. 断言中位数 < 200ms；同时断言报告数字正确（photos=100000、embeddings 当前版本=100000）防止「查询被优化成空结果」的假达标。

## 6. 红线与约束

- 只在内存库造数，禁止触碰 `%APPDATA%` 与用户真实库。
- 计时用 `std::time::Instant`，中位数取排序后第 3 个（5 次）。
- 阈值与真机一致（< 200ms）；若中位数超标，用例失败并打印 5 次原始值。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| R1 | 10 万条下 `build_index_report` 5 次中位数 < 200ms | `cargo test --test index_report_scale_e2e` |
| R2 | 报告数字正确（photos=100000、embeddings=100000），不是空查询假达标 | 同上；上游 TESTPLAN §2.2 与真机手册标注自动化覆盖 |

## 8. 测试计划

见 [`TESTPLAN.md`](./TESTPLAN.md)。

## 9. 任务拆分

见 [`TASKS.md`](./TASKS.md)。

## 10. 风险与回滚

- CI 机器性能差异可能导致计时波动 → 打印 5 次原始值便于判断；阈值沿用真机 200ms 不放宽。
- 10 万条 `randomblob` 造数约 1–3 秒，可接受。
- 本模块不改生产代码，回滚 = 删除 e2e 文件与文档标注。
