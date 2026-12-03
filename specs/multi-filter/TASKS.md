# TASKS · 多维筛选查询与面板（P1-4）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-4 |
| 当前进度 | **15 / 15** |
| 迁移编号占用 | 无 |
| 依赖 | P1-1/P1-2/P1-3/P1-6 |
| 最后更新 | 2026-12-04 |

---

## 阶段 0 · 前置

- [x] **T0.1** 确认 P1-1/2/3/6 已落地，颜色/标签/可见性可查 — `src-tauri/src/db.rs` — 验证：迁移 0006–0008 已注册（SCHEMA_VERSION=8），`cargo test --lib` 229 passed 含全部迁移测试
- [x] **T0.2** 复核 `PhotoPage`、`list_photos_page` 排序与 metadata 列 — `src-tauri/src/scanner.rs`、`migrations/0001_init.sql` — 验证：排序 `ORDER BY p.taken_at DESC, p.id DESC`；`metadata` 表含 `camera_make/camera_model/lens_model`（photo_id 主键，1:1）

## 阶段 1 · 后端 core

- [x] **T1.1** 建 `filter.rs`：FilterInput、normalize、返回结构 — `src-tauri/src/filter.rs` — 验收 J1/J7 — 验证：`cargo check --lib` 0 error 0 warning
- [x] **T1.2** `filter_photos_core`：metadata JOIN、日期子串、可见性 SQL、参数绑定 — `src-tauri/src/filter.rs` — 验收 J1/J2/J3/J5 — 验证：`cargo check --lib` 通过；动态 SQL 只拼占位符，值全参数绑定
- [x] **T1.3** J1/J2/J3 单测：year、相机+色桶、tag OR — `src-tauri/src/filter.rs` — 依赖 T1.2 — 验证：`cargo test --lib filter_` 9 passed（`filter_by_single_dimension` / `filter_combines_dimensions_with_and` / `filter_tag_ids_use_or_no_duplicates`）
- [x] **T1.4** J4/J5 单测：分页稳定、空条件等价、去重可见性 — `src-tauri/src/filter.rs` — 依赖 T1.2 — 验证：`filter_pagination_is_stable`、`filter_pagination_matches_list_photos_page_on_ties`、`empty_filter_equals_list_photos_page` 全过（29 张可见不重不漏、序列与 list_photos_page 逐张一致）
- [x] **T1.5** `filter_options_core`：5 条聚合 SQL — `src-tauri/src/filter.rs` — 验收 J6 — 验证：`cargo check --lib` 通过
- [x] **T1.6** J6/J7 日期单测：相机/镜头计数、当天两端包含 — `src-tauri/src/filter.rs` — 依赖 T1.5 — 验证：`filter_options_aggregates_metadata`、`filter_date_same_day_includes_both_ends`、`filter_normalize_rejects_invalid_input` 全过

## 阶段 2 · 命令与前端

- [x] **T2.1** `commands.rs` 2 命令 + `lib.rs` 注册 — `src-tauri/src/commands.rs`、`lib.rs` — 依赖 T1.5 — 验证：`cargo check --lib` 通过，`filter_photos`/`filter_options` 已进 invoke_handler
- [x] **T2.2** `FilterPanel.vue`：控件、chips、计数、清空 — `src/components/FilterPanel.vue` — 验收 J7 — 验证：`npm run build`（vue-tsc + vite）通过，54 modules
- [x] **T2.3** `App.vue` 接筛选态、重置分页、禁用年份尺、清空恢复 — `src/App.vue` — 依赖 T2.1/T2.2 — 验收 J7 — 验证：`npm run build` 通过；筛选态顶栏 chips 替代年份尺，ensurePages 按草稿分支走 filter_photos，清空走 initVirtualGrid 恢复
- [x] **T2.4** 抽纯逻辑到 `src/filterLogic.ts` 并加 Node 测试（清空/日期/chips） — `src/filterLogic.ts`、`tests/filterLogic.test.mjs` — 依赖 T2.2 — 验收 J7 — 验证：`node --experimental-strip-types tests/filterLogic.test.mjs` 5 项全过（`npm run test:filter`，已入 test-all.sh）

## 阶段 3 · 契约与验收

- [x] **T3.1** 前端 interface + contract/hardening — `src/`、`tests/contract.test.mjs`、`src-tauri/tests/hardening.rs` — 验收 J7 — 验证：`node tests/contract.test.mjs` 2/2 pass（+FilterInput/FilterOptions 2 对）、`cargo test --test hardening contract` 8 passed（+`contract_snapshot_filter_types`）
- [x] **T3.2** 真机 J7 留用户：隔离环境筛选→清空→DOM≤300 — 真机 — 依赖 T2.3 — 验证：**留用户未执行**（data_dir 固定无临时 profile，按 TESTPLAN §4 不冒充；不计入自动化）
- [x] **T3.3** 全量回归 + 规范校验 — 仓库根 — 依赖 T3.1 — 验证：Git Bash 跑 `scripts/test-all.sh` → **通过 13 组，失败 0 组（exit=0）**；`node scripts/check-specs.mjs` 14 目录 0 警告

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

> 实现时贴真实输出，禁止编造。

- **阶段 0（T0.1/T0.2）**：P1-1/2/3/6 全部落地（SCHEMA_VERSION=8）；`metadata` 表含 `camera_make/camera_model/lens_model`（`photo_id` 主键 1:1，LEFT JOIN 不放大行）；分页排序 `ORDER BY p.taken_at DESC, p.id DESC`。
- **阶段 1（T1.1–T1.6）**：`src-tauri/src/filter.rs` 落地 `FilterInput`/`normalize`（trim、tagIds 去重≤500、年份 1900..2100、色桶白名单、严格 `YYYY-MM-DD` 真日历校验、from≤to、limit clamp 1..500）、`filter_photos_core`（固定列名白名单 + 占位符 + 值全参数绑定，P1-6 可见性 SQL，total/items 同 WHERE）、`filter_options_core`（年份/相机/镜头/色桶/标签 5 条聚合）。
- **阶段 2（T2.1–T2.4）**：`filter_photos`/`filter_options` 两 async 命令注册；`FilterPanel.vue`（控件即改即发 change，日期独立 commit 防半截值查询，机型随品牌收窄自动清死条件）；`App.vue` ensurePages 按草稿分支、筛选态顶栏 chips 替代年份尺、清空恢复 `initVirtualGrid`；纯逻辑抽到 `src/filterLogic.ts`。
- **阶段 3（T3.1–T3.3）**：契约 `FilterInput`/`FilterOptions` 双向（`src/filterLogic.ts` ↔ hardening 快照 ↔ contract PAIRS）；真机 TC-J7e **留用户**。

真实命令输出（2026-12-04）：

```text
cargo test --lib filter_
test result: ok. 9 passed; 0 failed

cargo test --lib
test result: ok. 229 passed; 0 failed

cargo check --lib
Finished `dev` profile（0 error 0 warning）

node --experimental-strip-types tests/filterLogic.test.mjs
filterLogic — 多维筛选纯逻辑（清空 / 日期 / chips）
  ✓ 空草稿 / buildFilterInput / 筛选态判定 / filterChips / stripChip（5 项全过）

node tests/contract.test.mjs
# fail 0（2/2 pass，含 FilterInput/FilterOptions 2 对）

cargo test --test hardening contract
test result: ok. 8 passed; 0 failed

npm run build
✓ 54 modules transformed（vue-tsc 0 类型错误）

scripts/test-all.sh（Git Bash）
通过 13 组，失败 0 组
✅ 全功能自动化测试通过（exit=0）

node scripts/check-specs.mjs
✅ 全部通过（14 个功能目录，0 个警告）
```
