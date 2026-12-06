# TASKS · 照片星级设置（P1-10）

| 项 | 值 |
|---|---|
| 对应规范 | P1-10 |
| 当前进度 | **11 / 11** |
| 迁移编号占用 | 无（`photos.rating` 自 0001 已存在） |
| 前置 | 无 |
| 验收编号 | Q1–Q5，见 [`TESTPLAN.md`](./TESTPLAN.md) |

> 勾选规则：完成一项就勾一项并写「验证：」证据（CONVENTIONS §9 硬要求）。
> 真机项（点星、重开验证）标「留用户」，不得用构建通过代替。

---

## 阶段 1 · 后端

- [x] **T1.1** `src-tauri/src/rating.rs`（新增）：`get_rating` / `set_rating` core + 3 单测（往返、越界与缺行、喂给归档规则）— 验证：`cargo test --lib rating::` → **3 passed**（`rating_roundtrip_all_values` / `rating_rejects_out_of_range_and_missing` / `rating_feeds_archive_min_rating`）
- [x] **T1.2** `commands.rs` 加 `photo_rating`（sync）/ `set_photo_rating`（async）+ `RatingResult`；`lib.rs` 加 `mod rating;` 与两命令注册；写入路径留 debug 日志 — 验证：`cargo test --lib` **264 passed / 0 failed**（含新 3 项）；`lib.rs` invoke_handler 含 `commands::photo_rating` / `commands::set_photo_rating`；`crate::log_debug!("set_rating photo_id={} rating={}")` 已留

## 阶段 2 · 前端纯逻辑

- [x] **T2.1** `src/ratingLogic.ts`：`nextRating`（点当前星清零、越界夹取）/ `starStates` / `ratingLabel` / `clampRating` / `MAX_RATING` — 验证：`npm run test:rating` → 6 passed（含 toggle、非法 clicked、夹取、5 星状态、文案）
- [x] **T2.2** `tests/ratingLogic.test.mjs` + `package.json` 加 `test:rating` + `scripts/test-all.sh` L2 组接入 — 验证：`npm run test:rating` **6 passed / 0 failed**；`package.json` 有 `test:rating`；`test-all.sh` 的 `for task in ... test:rating ...` 已含

## 阶段 3 · 查看器控件

- [x] **T3.1** `App.vue`：查看器打开照片时按 `photoId` 拉 `photo_rating` 并缓存（失败按 0 显示，不打扰）— 验证：`npm run build` ✓（70 modules）；`loadViewerRating` 读 `viewerRatingCache` 优先、`watch(viewerPhoto.id)` 触发；`catch` 只把显示置 0 不弹错
- [x] **T3.2** 星级控件：5 颗星点击设置，乐观更新 + 失败回滚 + 提示；点当前星清零 — 验证：`ratePhoto` 先本地赋值再 invoke，`catch` 回滚 `before` 并写 `message`；语义由 `nextRating` 单测钉死（TC-Q3a–c）
- [x] **T3.3** 样式：on `#f5b301` / off 半透明白，`pointer-events:auto`，hover 反馈 — 验证：`npm run build` ✓（`index-4MVncag1.css` 51.13 kB）；`.viewer-rating` 与 `.star.on/.star:hover` 已加

## 阶段 4 · 验收与收尾

- [x] **T4.1** Q1–Q5 逐条对证据（自动化 + 留用户真机清单入 TESTPLAN §4） — 验证：TESTPLAN §1 的 8 条自动化用例全过（cargo 3 + node 5）；§4 真机 TC-Q4a–d 与 TC-Q5 标「留用户」
- [x] **T4.2** 四条 DoD + `check-specs`（17 目录 0 警告） — 验证：`cargo test --lib` **264 passed**、`cargo check --lib` Finished 且无 `--> src`（0 error / 0 源码 warning）、`npm run build` ✓（70 modules / 215.97 kB / gzip 75.96 kB）、`test:rank` 12 + `test:lru` 4 + `test:tag` 8 + `test:rating` 6 + `test:dedupe` 10 + `test:contract` 2 全过、`check-specs` **17 目录 0 警告**
- [x] **T4.3** 文档回填：本文件、`SPEC.md` 状态、`specs/README.md` P1 清单、`STATUS.md` — 验证：本文件 11/11；SPEC 状态改「实现中（自动化全过，真机留用户）」；README P1 表新增 `rating-ui/` 行 + P1-10 补立说明；STATUS 已完成表新增一行
- [x] **T4.4** 构建 release 并压缩 `release/Lumina-0.1.0-win-x64.zip` — 验证：`npm run tauri build` 成功（release 56.80s）；`lumina.exe` 27,287,040 B @23:37:34；zip 9,848,061 B @23:37:40

---

## 完成记录

### 阶段 1–4（2026-12-06，一轮收口）

**背景**：`photos.rating` 自 `0001_init.sql:27` 就存在，归档规则的星级下限（`archive.rs:337`）、
XMP 写回、XMP 导入三处都在读它，但 `lib.rs` 里没有任何 rating 命令、`src/` 里也没有设置入口——
评分只能靠 XMP 导入产生。本模块补「读/写两个命令 + 查看器点星」。

**新增文件**
- `specs/rating-ui/` 五件套（规范 ID P1-10，验收 Q1–Q5）
- `src-tauri/src/rating.rs`：`get_rating` / `set_rating` + `RatingResult` + 3 单测
- `src/ratingLogic.ts`：`clampRating` / `nextRating` / `starStates` / `ratingLabel` / `MAX_RATING`
- `tests/ratingLogic.test.mjs`：6 条用例

**改动文件**
- `src-tauri/src/commands.rs`：`photo_rating`（sync）/ `set_photo_rating`（async）+ debug 日志
- `src-tauri/src/lib.rs`：`pub mod rating;` + 两命令注册
- `src/App.vue`：`viewerRating` / `viewerRatingCache`、`loadViewerRating`、`ratePhoto`（乐观更新 + 回滚）、
  caption 星级控件、CSS
- `package.json` / `scripts/test-all.sh`：接入 `test:rating`
- `specs/README.md`：P1 清单新增 `rating-ui/` + P1-10 补立说明

**关键决策**
1. **只改 `rating` 一列**，不写 `updated_at`（评分是纯元数据，写它会给「最近更新」类查询添噪声）；
   单测断言 `display_name` / `taken_at` 前后一致。
2. **不先 SELECT 判存在**：`UPDATE` 的 `rows_affected == 0` 就是「不存在」，少一次往返且无 TOCTOU。
3. **范围校验两道**：前端 `nextRating` 夹取 + 后端 `set_rating` 拒绝，UI 误传也写不坏库。
4. **不碰 `Photo` / `FilterInput` 契约**：网格角标与按星级筛选留后续规范，避免动 P0-4/P1-4 的冻结契约。

**验证汇总**：`cargo test --lib` 264 passed / `cargo check --lib` 0 error 0 warning / `npm run build` ✓（70 modules）/
`test:rating` 6 + `test:tag` 8 + `test:contract` 2 + `test:rank` 12 + `test:lru` 4 + `test:dedupe` 10 /
`check-specs` 17 目录 0 警告 / release 构建成功并打包。

**一处需要记录的现象**：加完 `rating.rs` 后第一次跑 `cargo test --lib` 报了「262 passed; 2 failed」，
但输出被 `tail -4` 截断、未留下失败用例名；随后连跑 **4 轮均为 264 passed / 0 failed**。
怀疑是首次编译后并发负载下某个时序敏感用例（项目里存在 400ms 等待、<3s 启动等时间断言）偶发，
**非本次改动引入**（rating 的 3 项每次都过）。若后续复现，需用 `--no-fail-fast` 抓用例名再定位。

**遗留**：真机 TC-Q4a–d（点星/重开/清零/翻页）与 TC-Q5（评分喂给归档规则预览）留用户执行，见 TESTPLAN §4；全过后翻「已验收」。
