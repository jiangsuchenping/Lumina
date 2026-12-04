# TASKS · 规则归档与可撤销移动（P2-1）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P2-1 |
| 当前进度 | **0 / 18** |
| 迁移编号占用 | **0010**（独占） |
| 依赖 | P1-1/P1-2/P1-6/P0-6；**无新依赖** |
| 最后更新 | 2026-12-04 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 登记迁移 0010（`specs/README.md` + `specs/CONVENTIONS.md` 编号表）并复核 P1-6 可见性 SQL 导出点 — `specs/README.md`、`specs/CONVENTIONS.md`、`src-tauri/src/scanner.rs` — 验证：两表出现 `0010` 行，贴出 `photo_visible_where`/`visible_file_path_select` 所在行号
- [ ] **T0.2** 复核目标目录选择（tauri_plugin_dialog `open({directory:true})`）与 `ConfirmDialog` 复用点 — `src/App.vue`、`src/components/ConfirmDialog.vue` — 验证：贴出现有调用例证
- [ ] **T0.3** 确认标签选择数据源可用（P1-2 `list_tags`） — `src-tauri/src/commands.rs` — 验证：`cargo test --lib tags::` 8 passed

## 阶段 1 · 迁移

- [ ] **T1.1** 0010 三表 SQL + `db.rs` 五动作 + `SCHEMA_VERSION=10` — `migrations/0010_archive_rules.sql`、`src-tauri/src/db.rs` — 验收 O10 — 验证：`migration_0010_upgrade_from_v9_keeps_data` 通过

## 阶段 2 · archive.rs core

- [ ] **T2.1** 规则 CRUD core + 校验（名称/日期/星级/目标目录） — `src-tauri/src/archive.rs` — 验收 O1 — 验证：`archive_rule_validation`
- [ ] **T2.2** `target_path_for` + `resolve`（可见性复用、日期/星级/标签条件、5000 上限） — `src-tauri/src/archive.rs` — 验收 O2/O3 — 验证：`archive_preview_matches_filters`、`archive_target_path_rules`
- [ ] **T2.3** `move_one`（rename + copy 回退 + SHA256 校验 + 注入点）与 `execute_plan` 逐文件落库 + `files.path` 更新 — `src-tauri/src/archive.rs` — 验收 O5/O6/O8 — 验证：`archive_execute_moves_and_updates_index`、`archive_cross_device_move`、`archive_partial_failure_keeps_records`
- [ ] **T2.4** `undo_action`（反向移回、undone_at 语义、幂等重试） — `src-tauri/src/archive.rs` — 验收 O7 — 验证：`archive_undo_restores_and_is_idempotent`
- [ ] **T2.5** `archive_history` 聚合查询（targets 分组计数） — `src-tauri/src/archive.rs` — 验收 O9 — 验证：`archive_actions_record_paths`
- [ ] **T2.6** watcher 时序用例：移动后事件竞争下 `is_missing` 不误标 — `src-tauri/src/archive.rs` 或 `tests/` — 验收 O11 — 验证：`archive_watch_events_keep_index_consistent`

## 阶段 3 · 命令与事件

- [ ] **T3.1** `commands.rs` 7 命令 + confirm 门槛 + `lib.rs` 注册 — `src-tauri/src/commands.rs`、`lib.rs` — 验收 O4 — 验证：`cargo check --lib` exit 0
- [ ] **T3.2** `archive-progress` 事件（20 条/100ms 节流） — `src-tauri/src/archive.rs`、`commands.rs` — 验证：节流单测或 execute 全程事件计数断言
- [ ] **T3.3** 未确认零副作用单测（execute/undo/delete） — `src-tauri/src/archive.rs` — 验收 O4 — 验证：`archive_commands_require_confirm`

## 阶段 4 · 前端

- [ ] **T4.1** `archiveLogic.ts` 纯函数（表单校验、进度/结果文案）+ node 单测 — `src/archiveLogic.ts`、`tests/archiveLogic.test.mjs` — 依赖 T3.1 — 验证：`node --test tests/archiveLogic.test.mjs`
- [ ] **T4.2** `ArchivePanel.vue`（规则 CRUD + 目录选择 + 预览表 + 执行确认 + 历史撤销）+ `App.vue` 侧栏入口与挂载 — `src/components/ArchivePanel.vue`、`src/App.vue` — 依赖 T4.1 — 验证：`npm run build`
- [ ] **T4.3** 契约双向：hardening 快照 + `contract.test.mjs` PAIRS（6 类型） — `src-tauri/tests/hardening.rs`、`tests/contract.test.mjs` — 验收 O10 — 验证：`cargo test --test hardening` + `node --experimental-strip-types tests/contract.test.mjs`

## 阶段 5 · 收口

- [ ] **T5.1** 全量回归 + 规范校验 — 仓库根 — 依赖 T4.3 — 验证：`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`
- [ ] **T5.2** 文档回填：本 TASKS 勾选 + SPEC 状态翻「已验收」+ STATUS 三处 — `specs/archive-rules/`、`STATUS.md` — 依赖 T5.1 — 验证：`node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| O1 | T2.1 | 规则校验单测 |
| O2 | T2.2 | 预览匹配单测 |
| O3 | T2.2 | 路径与冲突单测 |
| O4 | T3.1/T3.3 | confirm 零副作用 |
| O5 | T2.3 | 执行 + 索引一致 |
| O6 | T2.3 | 跨盘注入 |
| O7 | T2.4 | 撤销幂等 |
| O8 | T2.3 | 部分失败记录 |
| O9 | T2.5 | actions 记录 |
| O10 | T1.1/T4.3 | 迁移幂等 + 契约 |
| O11 | T2.6 | watcher 时序 |

## 完成记录

> 全部任务未开始。实现时贴真实输出，禁止编造。

（待填）
