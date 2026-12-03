# TASKS · 多维筛选查询与面板（P1-4）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-4 |
| 当前进度 | **0 / 15** |
| 迁移编号占用 | 无 |
| 依赖 | P1-1/P1-2/P1-3/P1-6 |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 确认 P1-1/2/3/6 已落地，颜色/标签/可见性可查 — `src-tauri/src/db.rs` — 验证：对应迁移测试通过
- [ ] **T0.2** 复核 `PhotoPage`、`list_photos_page` 排序与 metadata 列 — `src-tauri/src/scanner.rs`、`migrations/0001_init.sql` — 验证：贴出字段/SQL

## 阶段 1 · 后端 core

- [ ] **T1.1** 建 `filter.rs`：FilterInput、normalize、返回结构 — `src-tauri/src/filter.rs` — 验收 J1/J7 — 验证：`cargo check --lib`
- [ ] **T1.2** `filter_photos_core`：metadata JOIN、日期子串、可见性 SQL、参数绑定 — `src-tauri/src/filter.rs` — 验收 J1/J2/J3/J5 — 验证：`cargo check --lib`
- [ ] **T1.3** J1/J2/J3 单测：year、相机+色桶、tag OR — `src-tauri/src/filter.rs` — 依赖 T1.2 — 验证：`cargo test --lib filter_`
- [ ] **T1.4** J4/J5 单测：分页稳定、空条件等价、去重可见性 — `src-tauri/src/filter.rs` — 依赖 T1.2 — 验证：`filter_pagination_is_stable`、`empty_filter_equals_list_photos_page`
- [ ] **T1.5** `filter_options_core`：5 条聚合 SQL — `src-tauri/src/filter.rs` — 验收 J6 — 验证：`cargo check --lib`
- [ ] **T1.6** J6/J7 日期单测：相机/镜头计数、当天两端包含 — `src-tauri/src/filter.rs` — 依赖 T1.5 — 验证：`filter_options_aggregates_metadata`

## 阶段 2 · 命令与前端

- [ ] **T2.1** `commands.rs` 2 命令 + `lib.rs` 注册 — `src-tauri/src/commands.rs`、`lib.rs` — 依赖 T1.5 — 验证：`cargo check --lib`
- [ ] **T2.2** `FilterPanel.vue`：控件、chips、计数、清空 — `src/components/FilterPanel.vue` — 验收 J7 — 验证：`npm run build`
- [ ] **T2.3** `App.vue` 接筛选态、重置分页、禁用年份尺、清空恢复 — `src/App.vue` — 依赖 T2.1/T2.2 — 验收 J7 — 验证：`npm run build`
- [ ] **T2.4** 抽纯逻辑到 `src/filterLogic.ts` 并加 Node 测试（清空/日期/chips） — `src/filterLogic.ts`、`tests/filterLogic.test.mjs` — 依赖 T2.2 — 验收 J7 — 验证：`node --test tests/filterLogic.test.mjs`

## 阶段 3 · 契约与验收

- [ ] **T3.1** 前端 interface + contract/hardening — `src/`、`tests/contract.test.mjs`、`src-tauri/tests/hardening.rs` — 验收 J7 — 验证：契约测试通过
- [ ] **T3.2** 真机 J7 留用户：隔离环境筛选→清空→DOM≤300 — 真机 — 依赖 T2.3 — 验证：未执行则保持留用户，不得编造
- [ ] **T3.3** 全量回归 + 规范校验 — 仓库根 — 依赖 T3.1 — 验证：`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| J1 | T1.2/T1.3 | 单维测试 |
| J2 | T1.2/T1.3 | 多维 AND |
| J3 | T1.2/T1.3 | tag OR |
| J4 | T1.4 | 分页 |
| J5 | T1.2/T1.4 | 空条件/可见性 |
| J6 | T1.5/T1.6 | options |
| J7 | T1.1/T1.6/T2.2/T2.3/T2.4/T3.1/T3.2 | 日期/纯逻辑/契约/真机 |

## 完成记录

> 全部任务未开始。实现时贴真实输出，禁止编造。

（待填）
