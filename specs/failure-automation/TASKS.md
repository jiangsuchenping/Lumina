# TASKS · 失败可见真机用例自动化（P1-15）

| 项 | 值 |
|---|---|
| 对应规范 | P1-15 |
| 当前进度 | **12 / 12** |
| 迁移编号占用 | 无 |
| 前置 | P0-2 失败可见、P0-1 队列、P1-13/P1-14 纯逻辑范式 |
| 验收编号 | X1–X5，见 [`TESTPLAN.md`](./TESTPLAN.md) |

> 勾选规则：完成一项就勾一项并写「验证：」证据（CONVENTIONS §9 硬要求）。
> 证据必须与 `- [x]` **同一行**，写在缩进子项里校验器不认。

---

## 阶段 1 · X1 页面模型

- [x] **X1.1** 新增 `src/failureModel.ts`：两个契约类型 + 徽标/标题/Tab/kind/计数/时间/良性错误/确认文案 —— **验证：** 文件已落地；`errorHint` 仍由后端现算，前端不复制分类映射
- [x] **X1.2** `JobFailures.vue` 类型与 5 处内联函数改薄调用，`App.vue` 徽标改纯函数（模板与文案不变）—— **验证：** `npm run build` ✓ built in 4.08s，vue-tsc 0 类型错误；面板 DOM 与中文文案逐字保留
- [x] **X1.3** `tests/contract.test.mjs` 的 `PAIRS` 源文件改指新 `.ts`，`package.json`/`test-all.sh` 加 `test:failure` —— **验证：** `npm run test:contract` 2 passed（Rust 快照 10/5 键未改）
- [x] **X1.4** 新增 `tests/failureModel.test.mjs`：X1 五组页面判定 —— **验证：** `npm run test:failure` 5 passed / 0 failed（徽标、标题、Tab、faceBackfill 计数、良性错误、确认文案）

## 阶段 2 · X2/X3/X4 后端 e2e

- [x] **X2.1** 新增 `src-tauri/tests/failure_e2e.rs` 与内存库/临时坏图 harness —— **验证：** ULID 临时坏图 + `Drop` 清理；`fail_three_times` 辅助显式重新认领（`settle(Err)` 会把任务退回 pending，不重新 claim 就测不到三次耗尽）
- [x] **X2.2** B1 e2e：真实解码错误串 → 清单 `decode` + hint + fileName；B2 hint 逐字单测 —— **验证：** `b1_decode_error_reaches_failure_list ... ok`；`[P1-15-B1] error_kind=decode file=<临时坏图>.png hint=图片格式损坏或扩展名不符，修复文件后可重试`；`b2_decode_hint_text_is_exact ... ok`
- [x] **X3.1** B3 e2e：`retry_job` → pending → 写 embedding → settle Ok → 清单空 —— **验证：** `b3_retry_closes_loop_with_embedding ... ok`；`[P1-15-B3] embeddings 0→1 failures=0`；断言 attempts=0、error_msg=NULL
- [x] **X4.1** B5 e2e：忽略后计数归零 + `enqueue_missing` 的 Face/Embed/Ocr 例外口径 —— **验证：** `b5_dismiss_is_reversible ... ok`；`[P1-15-B5] failed=0 cancelled=2 requeued embed=2 ocr=2 face=0`（`cargo test --test failure_e2e -- --nocapture` 4 passed）

## 阶段 3 · X5 回填与收口

- [x] **X5.1** 上游 TESTPLAN §2.3 标注覆盖、§7.2 状态行；B5 按 SPEC §10「可逆」修正文案，SPEC §7 补注 —— **验证：** 上游 §2.3 改为 6 列并加口径修正段 + P1-15 TESTPLAN 链接；§7.2 四条标「判定已自动化」、B6 留真机；SPEC §7 B5 行同步「可逆」口径
- [x] **X5.2** 四条 DoD + `cargo test --test failure_e2e` + `check-specs` 全绿 —— **验证：** `cargo test --lib` 270 passed；集成 hardening 16 + crash 3 + pagination 2 + failure 4 passed；`cargo check --lib` Finished 无 `--> src`；`npm run build` ✓ built in 2.53s；node 组 failure 5 + virtual-grid 8 + startup-model 6 + contract 2 + rating 10 + filter 9 + tag 8 + rank 12 + lru 4 全过；`check-specs` 22 目录 0 警告
- [x] **X5.3** `specs/README.md`、`STATUS.md`、当日日志与长期记忆回填 —— **验证：** SPEC/README/STATUS 已回读；日志 `.workbuddy-ai/memory/2026-12-07.md` 与 `MEMORY.md` 已追加
- [x] **X5.4** 构建 release 并重打包 `release/Lumina-0.1.0-win-x64.zip` —— **验证：** `npm run tauri build` exit=0（`lumina.exe` 27,302,912 B @11:08）；zip **9,852,260 B** @11:08:31；`unzip -l` 核对包内仅根目录 `lumina.exe`

---

## 完成记录

- **2026-12-07 · X1 页面模型**：`src/failureModel.ts` 抽出 `FailureCounts`/`FailureRow` 与徽标「失败 N」、面板标题、Tab、kind 标签、faceBackfill 计数、时间截断、良性重试错误、确认文案；`JobFailures.vue`/`App.vue` 改薄调用，模板 DOM 与文案逐字保留。`errorHint` 仍由后端 `job_errors::hint_zh()` 现算并随行返回，前端不复制映射。`npm run test:failure` 5 passed、`test:contract` 2 passed、`npm run build` ✓ built in 4.08s。
- **2026-12-07 · X2/X3/X4 后端 e2e**：新增 `failure_e2e.rs` 4 条全过。B1 用真实 `thumbnail::load_image_guess` 错误串走 settle→failed→清单，断言 `error_kind=decode`、hint 逐字、文件名为坏图名、原文未翻译；B2 hint 逐字单测；B3 重试后 attempts=0/error_msg=NULL、embedding 0→1、清单空；B5 忽略后 failed=0/cancelled=2、embed/ocr 各补回 2、face=0。**踩坑**：`settle(Err)` 每次把任务退回 pending，下一次 settle 要求 running，必须用 `fail_three_times` 逐轮重新认领，否则三次耗尽根本没发生。
- **2026-12-07 · X5 口径统一与收口**：上游 TESTPLAN §2.3 改 6 列并加口径修正段、§7.2 四条标「判定已自动化」（B6 留真机），SPEC §7 B5 同步「可逆」口径——**实现未改**，因为 SPEC §10 与代码一致，是 TESTPLAN 原文写反。`cargo test --lib` 270 passed；集成 hardening 16 + crash 3 + pagination 2 + failure 4 passed；`cargo check --lib` 0 源码 warning；`npm run build` ✓ built in 2.53s；node 组 failure 5 + virtual-grid 8 + startup-model 6 + contract 2 + rating 10 + filter 9 + tag 8 + rank 12 + lru 4 全过；`check-specs` 22 目录 0 警告。release：`lumina.exe` 27,302,912 B @11:08、zip 9,852,260 B @11:08:31。

- **2026-12-09 · 真机 B1–B6 执行**：B1 坏图入清单（`errorKind=decode`、attempts=3 锁死）、B2 徽标「失败 2」+ 面板「处理失败 (2)」+ hint 逐字、B3 换同名真图重试闭环（失败行消失、watcher 级联清理 orphans=0、新照片 embedding=1）、B5 忽略全部二次确认 → 计数归零 + embed/ocr 可逆补回、B6 面板打开搜「猫」93ms / 切年份 8ms / 不遮挡，全过；证据 `C:\t\evidence\TC-B3-B5-B6.txt` 及同目录 `b3-retry.mjs`/`b3-retry2.mjs`/`b5-dismiss.mjs`/`b6-search.mjs`。期间发现并修复 Bug A（scanner `index_one` 同路径覆盖不重指 file 行 → 孤儿照片 + 永久失败任务）与 Bug B（jobs `retry_job` 撞 `idx_jobs_active` UNIQUE 泄漏内部错误到面板），提交 6a8908d，均补单测（`cargo test --lib` 287 passed），修复后 B3 全步骤真机复验通过。

**遗留**：~~B6 面板打开时搜索/切年份/不遮挡，以及 B1/B2/B3/B5 的 DOM 读数与点击流程复核留用户，全过后 P0-2 与本规范才能翻「已验收」~~ → 2026-12-09 真机 B1–B6 全过（证据 `C:\t\evidence\TC-B3-B5-B6.txt`），P0-2 与本规范 `SPEC.md` 状态均已翻「已验收」。~~改动未提交、未推送，等明确指令~~ → 已随 6a8908d / 0fd383b 提交并发布 v0.1.4。
