# TESTPLAN · 网格星级角标（P1-12）

| 项 | 值 |
|---|---|
| 对应规范 | P1-12 |
| 验收编号 | S1–S5 |
| 自动化 | S1、S2、S3 |
| 留用户（真机） | S4、S5 |

---

## 1. 范围

本模块只改「读」：三处列表查询的 item 增加 `rating`，前端在网格卡片上渲染 `★N` 角标。
不涉及写库、不涉及迁移，因此测试集中在**值正确性**、**契约一致性**、**角标渲染边界**。

## 2. 自动化用例

| 编号 | 用例 | 断言 | 位置 |
|---|---|---|---|
| S1 | `rating_present_in_all_list_queries` | 内存库 3 张照片（rating 0 / 3 / 5）；`list_photos`、`list_photos_page`、`filter_photos_core` 三处返回的 `rating` 分别为 0/3/5，未评分为 **0 而非 null** | `src-tauri/src/scanner.rs` 的 `#[cfg(test)]`（跨模块调 `filter`） |
| S2 | `contract_snapshot_list_photos_item_keys` | 键名排序后为 `["filePath","height","id","name","rating","takenAt","thumbPath","width"]`，与前端 `interface Photo` 逐字一致 | `src-tauri/tests/hardening.rs` |
| S3 | `ratingBadge` 边界 | `1→"★1"`、`5→"★5"`、`0→""`、`-1→""`、`6→"★5"`（正数越界夹到 5，绝不显示 `★6`）、`NaN→""`、`undefined→""` | `tests/ratingLogic.test.mjs` |

> S3 的 `6` 需要写清语义：`clampRating(6)` 会夹到 5，因此 `ratingBadge(6) === "★5"`。
> 这是**有意的**：库里若出现越界脏数据，宁可显示 5 星也不要显示 `★6` 或整条角标消失。
> 用例同时断言 `ratingBadge(-1) === ""`（负数夹到 0 → 不渲染）。

## 3. 运行方式

```bash
# 后端（含 S1、S2）
cd src-tauri && export PATH="/c/Users/chenp/.cargo/bin:$PATH" && cargo test --lib rating_present && cargo test --test hardening

# 前端纯逻辑（S3）
npm run test:rating
```

## 4. 真机用例（留用户）

| 编号 | 验收项 | 步骤 | 预期 |
|---|---|---|---|
| TC-S4a | 浏览网格显示角标 | 给任意照片设 4 星 → 回到「全部」视图 | 该卡片缩略图右下角显示 `★4`（金色，深色药丸底） |
| TC-S4b | 0 星不显示 | 找一张未评分照片 | 卡片右下角无任何角标 |
| TC-S4c | 改星联动 | 在查看器把该照片从 4 星改成 5 星 → 关闭查看器 | 网格角标变为 `★5` |
| TC-S4d | 筛选视图一致 | 面板点「≥4 星」 | 网格里每张都带 `★4` 或 `★5`，无 `★undefined`、无 `★null` |
| TC-S4e | 搜索视图一致 | 搜索一张已打星照片的名字 | 搜索结果卡片同样显示角标（与浏览网格位置一致） |
| TC-S5a | 角标不吃点击 | 点击角标所在位置（卡片右下角） | 正常打开查看器（不是无响应） |
| TC-S5b | 角标不挡右键 | 在角标上点右键 | 正常弹出照片右键菜单 |

## 5. 未覆盖与理由

| 项 | 理由 |
|---|---|
| 角标像素级视觉走查（对比度/圆角） | 需人工判断，归 TC-S4a |
| 网格内点星改星级 | 明确非目标（SPEC §3） |
| 按星级排序 | 明确非目标 |
| 超大分页（500 张/页）的载荷增量 | 预算已在 DESIGN §6 估算（+约 12 B/张），不单独压测 |
