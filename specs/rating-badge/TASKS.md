# TASKS · 网格星级角标（P1-12）

| 项 | 值 |
|---|---|
| 对应规范 | P1-12 |
| 当前进度 | **12 / 12** |
| 迁移编号占用 | 无 |
| 前置 | P1-10（评分写入）、P0-4（`list_photos_page`）、P1-4（`filter_photos`） |
| 验收编号 | S1–S5，见 [`TESTPLAN.md`](./TESTPLAN.md) |

> 勾选规则：完成一项就勾一项并写「验证：」证据（CONVENTIONS §9 硬要求）。
> 证据必须与 `- [x]` **同一行**，写在缩进子项里校验器不认。
> 真机项（角标显示、改星联动、角标不吃点击）标「留用户」，不得用构建通过代替。

---

## 阶段 1 · 后端

- [x] **T1.1** `scanner.rs` 两处（`list_photos` / `list_photos_page`）SELECT 追加 `COALESCE(p.rating, 0) AS rating`，JSON 追加 `"rating": r.get::<_, i64>(7)?` —— **验证：** 两处 SELECT 均加 `COALESCE(p.rating, 0) AS rating`（列序号 7，追加在末尾不动既有 0–6），两处 JSON 均加 `"rating": r.get::<_, i64>(7)?`；`grep -n '"rating"' src-tauri/src/scanner.rs` 命中 2 处 JSON + 1 处测试断言。
- [x] **T1.2** `filter.rs::filter_photos_core` 同样追加（P1-4 的 J5 同构约束不能破） —— **验证：** SELECT 加 `COALESCE(p.rating, 0) AS rating`，JSON 加 `"rating": r.get::<_, i64>(7)?`；S1 单测第三段直接断言 `filter_photos` 的 items 与分页逐行同构。
- [x] **T1.3** 单测 `rating_present_in_all_list_queries`：内存库 3 张（rating 0/3/5），三处查询逐一断言，未评分为 0 而非 null —— **验证：** `cargo test --lib rating_present_in_all_list_queries` → **1 passed**；三处（`list_photos` / `list_photos_page` / `filter_photos_core`）都断言 `(id, rating)` 排序后为 `[(p0,0),(p3,3),(p5,5)]`，`rating` 用 `as_i64()` 取值，null 会直接 panic。
- [x] **T1.4** `tests/hardening.rs` 的 `contract_snapshot_list_photos_item_keys` 期望键名加 `rating` —— **验证：** 期望数组改为 `["filePath","height","id","name","rating","takenAt","thumbPath","width"]`（`keys_of` 排序后比较），并补断言 `rows[0]["rating"].as_i64() == Some(0)`；`cargo test --test hardening` → **16 passed / 0 failed**。

## 阶段 2 · 前端

- [x] **T2.1** `src/ratingLogic.ts` 新增 `ratingBadge(rating)`（复用 `clampRating`，0/NaN/undefined → `""`） —— **验证：** `ratingBadge(rating: number | undefined)` 内 `clampRating(rating ?? 0)` 后 `r > 0 ? "★"+r : ""`；`undefined` 单独兜住以兼容「旧后端不返回 rating」的静默降级。
- [x] **T2.2** `tests/ratingLogic.test.mjs` 补 6 条边界用例（1 / 5 / 0 / -1 / 6 / NaN+undefined） —— **验证：** `npm run test:rating` → **10 passed / 0 failed**，新增 TC-S3a（1/3/5 → `★1`/`★3`/`★5`）、TC-S3b（0 与 undefined → 空串）、TC-S3c（-1/-99/NaN/Infinity → 空串）、TC-S3d（6/99 → `★5`、2.6 → `★3`，夹取与 `clampRating` 一致）。
- [x] **T2.3** 两处 `interface Photo` 加必填 `rating: number`（`App.vue`、`PhotoGrid.vue`） —— **验证：** 两处都加 `rating: number`（必填，漏一处 `vue-tsc` 直接报错）；`npm run build` 的 `vue-tsc --noEmit` 阶段 0 类型错误。
- [x] **T2.4** 两处模板加角标：`PhotoGrid.vue` 浏览网格、`App.vue` 搜索网格；样式 `.rating-badge` 写进 `App.vue` 全局 style（`pointer-events: none`） —— **验证：** 两处均 `<span v-if="ratingBadge(...)" class="rating-badge" aria-hidden="true">`；样式定义在 `App.vue:1888`（`.thumb-wrap` 已有 `position: relative` 作定位上下文，`overflow: hidden` 不影响内嵌角标），`PhotoGrid.vue` 复用同一份全局样式不重复定义；`grep` 核对 4 处标记（两处 import + 两处模板）全部落地；`npm run build` → **70 modules，CSS 51.88 kB（+0.24）、JS 217.13 kB（+0.30）**。

## 阶段 3 · 验收与收尾

- [x] **T3.1** S1–S5 逐条对证据（自动化 + 留用户真机清单入 TESTPLAN §4） —— **验证：** S1→T1.3、S2→T1.4、S3→T2.2、S4→真机 TC-S4a～e、S5→真机 TC-S5a/b；TESTPLAN §4 已列 7 条真机用例（显示 / 0 星不显示 / 改星联动 / 筛选视图一致 / 搜索视图一致 / 角标不吃点击 / 不挡右键），未用构建通过代替。
- [x] **T3.2** 四条 DoD + `check-specs`（19 目录 0 警告）+ `cargo test --test hardening` —— **验证：** `cargo test --lib` **269 passed / 0 failed**；`cargo check --lib` → `Finished`，`grep '\-\-> src'` 无输出（0 源码 warning）；`npm run build` ✓ 70 modules；`test:rating` 10 + `test:filter` 9 + `test:tag` 8 + `test:contract` 2 + `test:rank` 12 + `test:lru` 4 全过；`cargo test --test hardening` 16 passed；`check-specs` → **19 个功能目录、0 个警告**。
- [x] **T3.3** 文档回填：本文件、`SPEC.md` 状态、`specs/README.md`、`STATUS.md`、`virtual-scroll-and-paging/SPEC.md` 与 `multi-filter/SPEC.md` 的扩展记录 —— **验证：** 本文件 0/12 → 12/12 且每项内联「验证：」；`SPEC.md` 状态改「实现中（TASKS 12/12，S1–S3 自动化全过；真机 TC-S4/S5 留用户）」；`specs/README.md` P1-12 段追加实现收口；`STATUS.md` 三处（最后更新 / 已完成表新增行 / 阶段 6）；两个上游规范的 SPEC 各追加「后续扩展记录」声明 `rating` 为纯增量键、J1–J7 与 P0-4 结论不受影响。
- [x] **T3.4** 构建 release 并压缩 `release/Lumina-0.1.0-win-x64.zip` —— **验证：** `npm run tauri build` → `Finished release profile in 5m 11s`，产出 `src-tauri/target/release/lumina.exe`（27,302,400 B @00:15）；`Compress-Archive -CompressionLevel Optimal -Force` 重打包 → **9,851,629 B** @ 2026-12-07 00:15；`unzip -l` 核对包内为根目录单个 `lumina.exe`（27,302,400 B），与旧包结构一致。

---

## 完成记录

### 2026-12-06 · 后端（阶段 1）

- 三处列表查询（`list_photos` / `list_photos_page` / `filter_photos_core`）的 SELECT 末尾追加 `COALESCE(p.rating, 0) AS rating`，JSON 追加 `"rating"`。
- **为什么用 `COALESCE` 而不是让 serde 输出 null**：前端 `Photo.rating` 声明成必填 `number`，后端给 null 会让 `ratingBadge` 多一条 null 分支，且事故只在运行时暴露（`★null`）。SQL 层归一成 0，前端只面对 0–5 一种形态。
- **为什么列加在最后**：三处都用 `r.get::<_, T>(i)` 的列序号取值，追加在末尾不必改动既有 0–6，diff 最小、最不易错位。
- **踩坑 1（值得记）**：第一次用 `replace_all: true` 想一次改两处 JSON，但两处缩进不同（`}))` 一个 8 空格、一个 12 空格），**只命中了一处**，编辑工具仍报成功。测试立刻炸了：`rating 必须是整数…实际整行 = {"filePath":"","height":0,...}` —— 整行里根本没有 `rating` 键。教训：`replace_all` 的「全部」只对**逐字相同**的片段成立，缩进差一格就不算；改完必须 `grep` 数出现次数。
- **踩坑 2**：断言最初用 `.expect(...)` 只报一句文案，看不出是哪处查询、返回了什么。改成 `unwrap_or_else(|| panic!("...实际整行 = {r}"))` 后一眼定位。

### 2026-12-06 · 前端（阶段 2）

- `src/ratingLogic.ts` 加 `ratingBadge`，**复用** P1-10 的 `clampRating` 做边界收敛，不写第二套夹取逻辑。
- `undefined` 单独兜住：旧后端不返回 rating 时应静默不显示角标，而不是 `★undefined`。
- 两处 `interface Photo` 加**必填** `rating: number`（不是可选）——可选会让「某处漏改」在运行时静默变成 undefined，必填能让 `vue-tsc` 直接报错。实际加完两处后 `vue-tsc` 0 错误，说明没有别处字面量构造 `Photo`。
- 角标 `pointer-events: none` + `aria-hidden="true"`；定位右下角（右上角已被搜索匹配度 `.score-badge` 占用）。
- **环境坑**：`npm run build` 连续两次失败在 `vite` 清空 `dist/` 的 `emptyDir` → `[safe-delete] spawnSync ... ETIMEDOUT`，与代码无关（`vue-tsc` 阶段早已通过）。手动 `rm -rf dist` 后构建正常。

### 2026-12-06 · 验收与打包（阶段 3）

- 证据：`cargo test --lib` 269 passed；`cargo check --lib` 0 源码 warning；`cargo test --test hardening` 16 passed；`npm run build` 70 modules（CSS 51.88 kB / JS 217.13 kB）；`test:rating` 10 + `test:filter` 9 + `test:tag` 8 + `test:contract` 2 + `test:rank` 12 + `test:lru` 4；`check-specs` 19 目录 0 警告。
- 打包：`npm run tauri build` → `Finished release profile in 5m 11s`，`lumina.exe` **27,302,400 B** @00:15；`Compress-Archive` 重打包 zip **9,851,629 B** @2026-12-07 00:15；`unzip -l` 核对包内为根目录单个 `lumina.exe`。
- 遗留：TC-S4a～e（角标显示 / 0 星不显示 / 改星联动 / 筛选视图一致 / 搜索视图一致）与 TC-S5a/b（角标不吃点击 / 不挡右键）留用户；全过后本规范 SPEC 状态可翻「已验收」。
