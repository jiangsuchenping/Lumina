# TASKS · 按星级筛选（P1-11）

| 项 | 值 |
|---|---|
| 对应规范 | P1-11 |
| 当前进度 | **12 / 12** |
| 迁移编号占用 | 无 |
| 前置 | P1-4（`filter_photos`）、P1-10（评分写入） |
| 验收编号 | R1–R5，见 [`TESTPLAN.md`](./TESTPLAN.md) |

> 勾选规则：完成一项就勾一项并写「验证：」证据（CONVENTIONS §9 硬要求）。
> 真机项（面板点星、chip 移除）标「留用户」，不得用构建通过代替。

---

## 阶段 1 · 后端

- [x] **T1.1** `filter.rs`：`FilterInput` 加 `min_rating: Option<i64>`；`normalize` 把 `Some(0)`/`None` 归一为 `None`，`1..=5` 通过，越界返回 `"星级下限只能是 1 到 5"` —— **验证：** 结构体加 `pub min_rating: Option<i64>`；`normalize` 内 `match input.min_rating { Some(0) | None => None, Some(r) if (1..=5).contains(&r) => Some(r), Some(_) => return Err("星级下限只能是 1 到 5".into()) }`；`cargo test --lib filter_min_rating_rejects_out_of_range` 覆盖 -1 / 6 / 99 三值均返回该串。
- [x] **T1.2** `filter_photos_core`：标签条件之后追加 `AND p.rating >= ?`，`vals` 成对推入 —— **验证：** `if let Some(r) = input.min_rating { wheres.push("p.rating >= ?".into()); vals.push(Value::Integer(r)); }`，位置在标签 `EXISTS` 之后、`ORDER BY` 之前；`cargo test --lib filter_min_rating_threshold` 通过（3 星 → p03/p04/p05、5 星 → p05、1 星 → 排除 p00）。
- [x] **T1.3** 4 条单测：阈值、缺省与 0 等价、越界拒绝、与年份 AND 组合 —— **验证：** `cargo test --lib filter_` → **13 passed / 0 failed**，新增 `filter_min_rating_threshold`、`filter_min_rating_absent_matches_baseline`（`None` 与 `Some(0)` 的 total 与 ids 与基线逐行一致，29 张）、`filter_min_rating_rejects_out_of_range`、`filter_min_rating_combines_with_other_conditions`（2024 + ≥4 星 → p04/p05；2025 + ≥2 星 → 0）。
- [x] **T1.4** `tests/hardening.rs`：`FilterInput` 快照键名加 `minRating`、结构体字面量加字段 —— **验证：** `("FilterInput", &[..., "minRating", ...])` 按字母序插在 `limit` 与 `offset` 之间，字面量补 `min_rating: Some(3)`；`cargo test --test hardening` → **16 passed / 0 failed**。

## 阶段 2 · 前端纯逻辑

- [x] **T2.1** `filterLogic.ts`：`FilterDraft`/`FilterInput` 加 `minRating`；`buildFilterInput`（仅 1..=5 写入）/ `isFilterActive` / `filterChips`（「≥N 星」）/ `stripChip` / `ChipKey` 加 `"minRating"` —— **验证：** 私有 `validMinRating` 只放行 1..=5 整数，`buildFilterInput` 仅在有效时写 `out.minRating`；`ChipKey` 联合类型加 `"minRating"`；chip 位置在色桶之后、标签之前，文案 `≥N 星`；`stripChip` 的 `case "minRating": delete next.minRating`。
- [x] **T2.2** `tests/filterLogic.test.mjs` 补 4 条用例（入参构造、激活判定、chip 文案、stripChip） —— **验证：** `npm run test:filter` → **9 条全过**，新增 TC-R5a（1..=5 写入、0/6/小数/undefined 不写入）、TC-R5b（0 与 undefined 不计入激活态）、TC-R5c（chip 文案与位置）、TC-R5d（只删星级、其余保留、剥光回非筛选态）。

## 阶段 3 · 筛选面板

- [x] **T3.1** `FilterPanel.vue`：「星级下限」5 星控件，点同一颗取消，即改即发 —— **验证：** 新增 `toggleRating(n)`（`draft.minRating === n ? delete : set`）；`draft` 是 reactive 对象，赋值与 `delete` 都触发既有 `watch(draft)` → `emit("change")`，无需额外 emit；模板 `v-for="n in 5"` + `:class="{ on: (draft.minRating ?? 0) >= n }"` + `:aria-pressed`；`grep -n` 回读核对 12 处标记全部落地。
- [x] **T3.2** 样式与既有控件一致（`.fp-rating` / `.fp-star`），空态显示「不限」 —— **验证：** `.fp-rating` 复用 `.fp-tags` 的分隔线与上边距；`.fp-star` 金色 `#f5b301`（与 P1-10 查看器一致）、off 为 `rgba(255,255,255,.28)`、hover `scale(1.15)`；`fp-star-hint` 未设渲染「不限」、设了渲染 `≥N 星`；`npm run build`（`vue-tsc --noEmit && vite build`）→ **70 modules，0 类型错误**。

## 阶段 4 · 验收与收尾

- [x] **T4.1** R1–R5 逐条对证据（自动化 + 留用户真机清单入 TESTPLAN §4） —— **验证：** R1→T1.2+T1.3、R2→T1.1+T1.3（`absent_matches_baseline`）、R3→T1.1+T1.3（`rejects_out_of_range`）、R4→T2.1+T2.2（TC-R5a～d）、R5→T3.1+T3.2；R6（面板点星改即发 / 再点取消 / chip 移除 / 清空筛选 / 与年份标签组合）已在 `TESTPLAN.md` §4 列为「留用户」，未用构建通过代替。
- [x] **T4.2** 四条 DoD + `check-specs`（18 目录 0 警告）+ `cargo test --test hardening` —— **验证：** `cargo test --lib` **268 passed / 0 failed**；`cargo check --lib` → `Finished` 且 `grep '\-\-> src'` 无输出（0 源码 warning）；`npm run build` ✓ 70 modules；`npm run test:filter` 9 passed、`test:contract` 2 passed；`cargo test --test hardening` 16 passed；`node scripts/check-specs.mjs` → 18 个功能目录、0 个警告。
- [x] **T4.3** 文档回填：本文件、`SPEC.md` 状态、`specs/README.md`、`STATUS.md`、`multi-filter/SPEC.md` 扩展记录 —— **验证：** 本文件 0/12 → 12/12 且每项内联「验证：」；`SPEC.md` 状态行改「实现中（2026-12-06：TASKS 12/12，R1–R5 自动化全过；真机 TC-R6a～e 留用户）」；`specs/README.md` 的 P1-11 补立段追加实现收口记录；`STATUS.md` 改「最后更新」、已完成表新增 P1-11 行、阶段 6 行补 `P1-11 rating-filter 12/12`（`grep -c "P1-11"` = 3 处，回读核对）；`multi-filter/SPEC.md` 已有 `## 11. 后续扩展记录` 声明 `minRating` 向后兼容、J1–J7 结论不受影响。
- [x] **T4.4** 构建 release 并压缩 `release/Lumina-0.1.0-win-x64.zip` —— **验证：** `npm run tauri build` → `Finished release profile in 2m 04s`，产出 `src-tauri/target/release/lumina.exe`（27,299,840 B）；`Compress-Archive -CompressionLevel Optimal -Force` 重打包 `release/Lumina-0.1.0-win-x64.zip` → **9,850,974 B** @ 2026-12-06 23:50；`unzip -l` 核对包内为根目录单个 `lumina.exe`（27,299,840 B），与旧包结构一致。

---

## 完成记录

### 2026-12-06 · 后端（阶段 1）

- `src-tauri/src/filter.rs`：`FilterInput` 新增 `min_rating: Option<i64>`；`normalize` 把 `Some(0)` 与 `None` 统一归为 `None`（0 与「不限」同义；前端不该依赖这层宽容，但后端仍兜住），`1..=5` 放行、越界返回「星级下限只能是 1 到 5」。
- SQL 侧在标签 `EXISTS` 之后追加 `p.rating >= ?`，`wheres`/`vals` 成对推入，保证占位符编号与参数顺序不错位。
- 测试辅助 `seed_ratings`：把 `p00..p05` 依次刷成 0..=5 星，其余照片保持 0（未评分），让阈值断言能精确到具体 id。
- 遇到一次编译错误 E0277：新单测用了 `.unwrap_err()`，而 `scanner::PhotoPage` 未实现 `Debug`。改为 `.err().expect("越界应报错")` 后通过。

### 2026-12-06 · 前端纯逻辑与面板（阶段 2–3）

- `src/filterLogic.ts`：`FilterInput`/`FilterDraft` 加可选 `minRating`；抽出私有 `validMinRating`（只认 1..=5 整数，0/越界/小数/NaN 一律当作「没设条件」），`buildFilterInput`、`isFilterActive`、`filterChips`、`stripChip`、`ChipKey` 五处同步。
- `src/components/FilterPanel.vue`：`.fp-grid` 之后、标签之前插入「星级下限」5 星控件；`toggleRating` 点同一颗取消。这里**刻意不额外 emit**——`draft` 是 reactive 对象，赋值和 `delete` 都会触发既有的 `watch(draft)` → `change`，与其它控件走同一条「即改即发」路径，避免出现两套提交时机。

### 2026-12-07 · 真机 TC-R6 执行与 bug 修复

- 真机（发布包 + CDP 9222）首次执行 R6a–e，**发现 bug**：点 ≥3 星后 topbar 计数恒 `266 张`、网格 36 张永久骨架、`initVirtualGrid 缓存页数=0`；手动 `invoke filter_photos` 复现 `missing field tagIds`。
- 根因：`buildFilterInput` 无标签条件时不输出 `tagIds` 键（条件输出），而 `FilterInput.tag_ids: Vec<String>` 无 `#[serde(default)]`（`Option` 缺失宽容、`Vec` 不宽容）→ IPC 反序列化报错 → `App.vue ensurePages` 静默 catch → 页 0 永不加载。三层自动化（Rust 直造结构体 / TS 只测输出键名 / 契约只测键名）全漏。
- 修复：`filter.rs` `tag_ids` 加 `#[serde(default)]` + 失败测试 `filter_input_json_without_tag_ids_deserializes`（先红后绿，错误信息与真机逐字一致）。
- 复验（重新打包后真机）：≥3 星 → `1 张` ✓、清条件 → `266` ✓、2026 年 + ≥3 交集 = `1 张` ✓、chip 逐个移除恢复 ✓、清空筛选 → `266` ✓（R6a–e 全过）。`cargo test --lib filter` 19 passed、test-all 23 组 0 失败。
- 纪律：同一文件的三处改动（脚本 / 模板 / 样式）分三条消息提交，改完 `grep -n` 回读核对 12 处标记全部落地，未只凭编辑成功提示判定。

### 2026-12-06 · 验收与打包（阶段 4）

- 证据：`cargo test --lib` 268 passed；`cargo check --lib` 0 源码 warning；`cargo test --test hardening` 16 passed；`npm run build` 70 modules；`npm run test:filter` 9 passed；`npm run test:contract` 2 passed；`node scripts/check-specs.mjs` 18 目录 0 警告。
- 打包：`npm run tauri build` → `Finished release profile in 2m 04s`，产出 `lumina.exe`（27,299,840 B）；重打包 `release/Lumina-0.1.0-win-x64.zip` → **9,850,974 B** @ 2026-12-06 23:50。
- 遗留：R6 五条真机用例（TC-R6a～e：面板点星即改即发、再点同一颗取消、chip 显示与移除、清空筛选回全库、与年份/标签 AND 组合）留用户执行；全过后本规范 SPEC 状态可翻「已验收」。
