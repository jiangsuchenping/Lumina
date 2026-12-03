# TASKS · 多维筛选查询与面板（P1-4）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P1-4 |
| 当前进度 | **0 / 16** |
| 迁移编号占用 | 无 |
| 依赖 | P1-1（标签表）、P1-2（打标）、P1-3（主色） |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 确认 P1-1/2/3 已落地：`tags`/`photo_tags`/`color_bucket`/`dominant_color` 齐备，标签与主色可查 — `src-tauri/src/db.rs` — 验证：`cargo test --lib migration_0007_from_v6_adds_dominant_color` 通过
- [ ] **T0.2** 复核 `PhotoPage` 定义与 `list_photos_page` 的 ORDER BY，作为筛选复用的基准 — `src-tauri/src/scanner.rs` — 验证：贴出 `PhotoPage` 字段与排序 SQL 行号

## 阶段 1 · 后端 core（内存库可测）

- [ ] **T1.1** 建 `filter.rs`：`FilterInput` + `normalize`（trim/去重/范围/clamp）+ `FilterOptions` 及子结构 — `src-tauri/src/filter.rs` — 验收 J4 — 验证：`cargo check --lib` 通过
- [ ] **T1.2** 实现 `filter_photos_core`：动态 SQL（完备子句）+ 参数绑定 + total 计数 + 复用 `PhotoPage` — `filter.rs` — 验收 J1/J2/J3/J5 — 验证：`cargo check --lib` 通过
- [ ] **T1.3** 实现 `filter_options_core`：5 条聚合 SQL — `filter.rs` — 验收 J6 — 验证：`cargo check --lib` 通过
- [ ] **T1.4** 单测 J1：year 单维筛选，造 30 张覆盖 2 年 — `filter.rs` 测试模块 — 验收 J1 — 验证：`cargo test --lib filter_by_single_dimension` 通过
- [ ] **T1.5** 单测 J2：年 + 相机 + 色桶三条件 AND — `filter.rs` 测试模块 — 验收 J2 — 验证：`cargo test --lib filter_combines_dimensions_with_and` 通过
- [ ] **T1.6** 单测 J3：tagIds 内部 OR、无重复 — `filter.rs` 测试模块 — 验收 J3 — 验证：`cargo test --lib filter_tag_ids_use_or_no_duplicates` 通过
- [ ] **T1.7** 单测 J4/J5：分页稳定无重无漏；空条件等价于 `list_photos_page` — `filter.rs` 测试模块 — 验收 J4/J5 — 验证：`cargo test --lib filter_pagination_is_stable` 与 `empty_filter_equals_list_photos_page` 通过

## 阶段 2 · 命令与前端

- [ ] **T2.1** `commands.rs` 加 2 命令（async）+ `lib.rs` 注册 — `commands.rs`、`lib.rs` — 依赖 T1.3 — 验证：`cargo check --lib` 通过
- [ ] **T2.2** 建 `FilterPanel.vue`：维度控件 + 计数显示 + 一键清空 + emit change — `src/components/FilterPanel.vue` — 验收 J6 — 验证：`npm run build`（vue-tsc）通过
- [ ] **T2.3** `App.vue` 接筛选态：重置分页、调 `filter_photos`、与虚拟网格/年份尺协同（DESIGN §3.2 方案 A） — `src/App.vue` — 依赖 T2.1、T2.2 — 验收 J6 — 验证：`npm run build` 通过

## 阶段 3 · 契约与验收

- [ ] **T3.1** `contract.test.mjs` 加 `FilterOptions`/子结构 + `FilterInput` 前端 interface 断言 — `tests/contract.test.mjs` — 验收 J6 — 验证：`npm run test:contract` 通过
- [ ] **T3.2** `hardening.rs` 加 serde 键名快照 — `src-tauri/tests/hardening.rs` — 依赖 T3.1 — 验证：`cargo test --test hardening` 通过
- [ ] **T3.3** 真机 J6：临时造数库 + 面板筛选走查 + DOM ≤ 300 断言 — 真机（临时库） — 依赖 T2.3 — 验收 J6 — 验证：按 TESTPLAN §4 执行并记录
- [ ] **T3.4** 全量回归 `test-all.sh` + `check-specs` — 仓库根 — 依赖 T3.2、T3.3 — 验证：真实输出贴入完成记录

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| J1 | T1.4 | `cargo test --lib filter_by_single_dimension` |
| J2 | T1.5 | `cargo test --lib filter_combines_dimensions_with_and` |
| J3 | T1.6 | `cargo test --lib filter_tag_ids_use_or_no_duplicates` |
| J4 | T1.1、T1.7 | `cargo test --lib filter_pagination_is_stable` |
| J5 | T1.7 | `cargo test --lib empty_filter_equals_list_photos_page` |
| J6 | T2.2、T2.3、T3.1、T3.3 | 真机走查 + `npm run test:contract` |

## 完成记录

> 全部任务未开始（草案阶段）。实现时把真实命令输出贴在这里，禁止编造。

（待填）
