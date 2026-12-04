# TASKS · 规则归档与可撤销移动（P2-1）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P2-1 |
| 当前进度 | **18 / 18** |
| 迁移编号占用 | **0010**（独占） |
| 依赖 | P1-1/P1-2/P1-6/P0-6；**无新依赖** |
| 最后更新 | 2026-12-04 |

---

## 阶段 0 · 前置

- [x] **T0.1** 登记迁移 0010（`specs/README.md` + `specs/CONVENTIONS.md` 编号表）并复核 P1-6 可见性 SQL 导出点 — `specs/README.md`、`specs/CONVENTIONS.md`、`src-tauri/src/scanner.rs` — 验证：两表出现 `0010` 行（随 e9057c0 提交）；`photo_visible_where` = [dedupe.rs L272](file:///c:/Git/Lumina/src-tauri/src/dedupe.rs#L272)、`visible_file_path_select` = [dedupe.rs L283](file:///c:/Git/Lumina/src-tauri/src/dedupe.rs#L283)
- [x] **T0.2** 复核目标目录选择（tauri_plugin_dialog `open({directory:true})`）与 `ConfirmDialog` 复用点 — `src/App.vue`、`src/components/ConfirmDialog.vue` — 验证：既有例证 [App.vue L985](file:///c:/Git/Lumina/src/App.vue#L985)（索引根目录选择）与 L997（排除目录）；`ArchivePanel.vue` L5 `import { open as openDialog } from "@tauri-apps/plugin-dialog"`、L6/L477 复用 `ConfirmDialog`
- [x] **T0.3** 确认标签选择数据源可用（P1-2 `list_tags`） — `src-tauri/src/commands.rs` — 验证：`cargo test --lib tags::` → `8 passed; 0 failed; 253 filtered out`

## 阶段 1 · 迁移

- [x] **T1.1** 0010 三表 SQL + `db.rs` 五动作 + `SCHEMA_VERSION=10` — `migrations/0010_archive_rules.sql`、`src-tauri/src/db.rs` — 验收 O10 — 验证：`cargo test --lib migration` → `13 passed`（含 `migration_0010_upgrade_from_v9_keeps_data`：v9 升级后三表列结构断言通过）

## 阶段 2 · archive.rs core

- [x] **T2.1** 规则 CRUD core + 校验（名称/日期/星级/目标目录） — `src-tauri/src/archive.rs` — 验收 O1 — 验证：`archive_rule_validation` 通过（11 条冻结文案逐条断言）
- [x] **T2.2** `target_path_for` + `resolve`（可见性复用、日期/星级/标签条件、5000 上限） — `src-tauri/src/archive.rs` — 验收 O2/O3 — 验证：`archive_preview_matches_filters`、`archive_target_path_rules` 通过（tag_ids 按标签 ID 语义；含同名冲突不覆盖）
- [x] **T2.3** `move_one`（rename + copy 回退 + SHA256 校验 + 注入点）与 `execute_plan` 逐文件落库 + `files.path` 更新 — `src-tauri/src/archive.rs` — 验收 O5/O6/O8 — 验证：`archive_execute_moves_and_updates_index`、`archive_cross_device_move`、`archive_partial_failure_keeps_records` 通过（跨盘两分支：force_copy 成功 / tamper 保源）
- [x] **T2.4** `undo_action`（反向移回、undone_at 语义、幂等重试） — `src-tauri/src/archive.rs` — 验收 O7 — 验证：`archive_undo_restores_and_is_idempotent` 通过（占用→部分失败→重试→undone_at）
- [x] **T2.5** `archive_history` 聚合查询（targets 分组计数） — `src-tauri/src/archive.rs` — 验收 O9 — 验证：`archive_actions_record_paths` 通过（rule_name 快照 + src/dst 精确断言）
- [x] **T2.6** watcher 时序用例：移动后事件竞争下 `is_missing` 不误标 — `src-tauri/src/archive.rs` — 验收 O11 — 验证：`archive_watch_events_keep_index_consistent` 通过（真实 watcher：photo_count==3 → execute 3 moved → sleep 1200ms → dst 行 3 / is_missing 全 0 / files 3 行 / 无旧路径残留）；实现期决策：resolve 不过滤 `is_missing`（已写入 SPEC §5.3）

## 阶段 3 · 命令与事件

- [x] **T3.1** `commands.rs` 7 命令 + confirm 门槛 + `lib.rs` 注册 — `src-tauri/src/commands.rs`、`lib.rs` — 验收 O4 — 验证：`cargo check --lib` → exit 0 无警告（7 命令接线后）
- [x] **T3.2** `archive-progress` 事件（20 条/100ms 节流） — `src-tauri/src/archive.rs`、`commands.rs` — 验证：`archive_progress_throttle` 通过（21 张 → 断言 last=(21,21)，节流计数符合 20 条/100ms）
- [x] **T3.3** 未确认零副作用单测（execute/undo/delete） — `src-tauri/src/archive.rs` — 验收 O4 — 验证：`archive_commands_require_confirm` 通过（未 confirm → Err 且库零变化）

## 阶段 4 · 前端

- [x] **T4.1** `archiveLogic.ts` 纯函数（表单校验、进度/结果文案）+ node 单测 — `src/archiveLogic.ts`、`tests/archiveLogic.test.mjs` — 依赖 T3.1 — 验证：`node --experimental-strip-types tests/archiveLogic.test.mjs` → `6 passed, 0 failed`
- [x] **T4.2** `ArchivePanel.vue`（规则 CRUD + 目录选择 + 预览表 + 执行确认 + 历史撤销）+ `App.vue` 侧栏入口与挂载 — `src/components/ArchivePanel.vue`、`src/App.vue` — 依赖 T4.1 — 验证：`npm run build` → vue-tsc 0 错误 + `✓ built in 5.56s`（62 modules transformed）
- [x] **T4.3** 契约双向：hardening 快照 + `contract.test.mjs` PAIRS（6 类型） — `src-tauri/tests/hardening.rs`、`tests/contract.test.mjs` — 验收 O10 — 验证：`cargo test --test hardening` → `16 passed`（含 `contract_snapshot_archive_types`）；`node --experimental-strip-types tests/contract.test.mjs` → `pass 2 / fail 0`

## 阶段 5 · 收口

- [x] **T5.1** 全量回归 + 规范校验 — 仓库根 — 依赖 T4.3 — 验证：`bash scripts/test-all.sh` → **通过 15 组，失败 0 组**（lib 261 / hardening 16 / 启动性能 2 / 性能埋点 / 前端 7 项含 test:archive / 真实模型 E2E / 真机监听 3 / check-specs / doctor）；`node scripts/check-specs.mjs` ✅
- [x] **T5.2** 文档回填：本 TASKS 勾选 + SPEC 状态翻「已验收」+ STATUS 三处 — `specs/archive-rules/`、`STATUS.md` — 依赖 T5.1 — 验证：`node scripts/check-specs.mjs` → ✅（随 test-all 静态组通过）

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

> 实现期真实输出，禁止编造。

- **T1.1**：`cargo test --lib migration` → `13 passed`；`migration_0010_upgrade_from_v9_keeps_data` 断言 v9→v10 后 `archive_rules(target_root)` / `archive_actions(rule_name, undone_at)` / `archive_action_targets(dst_path)` 列齐全，旧数据保留。
- **阶段 2**：`cargo test --lib archive` → `test result: ok. 11 passed; 0 failed`（11 个用例：validation / preview / target_path / require_confirm / execute / cross_device / undo / partial_failure / record_paths / progress_throttle / watch_events）。
  - 实现期决策 1：`tag_ids` 语义 = 标签 ID（ULID），测试改用 `add_tag` 返回的 ID 后命中（诊断输出 `tags=2 photo_tags=4 raw_hit=3`）。
  - 实现期决策 2：O11 首跑 `missing=3`、批次 `(3,0,1)` → 根因 `scanner.rs::mark_missing_files` 扫描末尾无差别把根下文件标 missing（P0 既有语义）→ resolve 去掉 `is_missing=0` 过滤，由 `move_item` 按磁盘实况处理；改后 **11/11 全过**。
- **T3.1**：`cargo check --lib` → exit 0 无警告。
- **T4.1**：`archiveLogic — 6 passed, 0 failed`。
- **T4.3**：`cargo test --test hardening` → `16 passed`；`contract.test.mjs` → `# pass 2 / # fail 0`（PAIRS 新增 6 行）。
- **T5.1**：`scripts/test-all.sh` → `通过 15 组，失败 0 组 / ✅ 全功能自动化测试通过`（日志：`C:\Users\chenp\AppData\Local\Temp\lumina-p21-testall.log`）。
