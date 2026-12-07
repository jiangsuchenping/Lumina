# SPEC · 按星级筛选（P1-11）

| 项 | 值 |
|---|---|
| 规范 ID | P1-11 |
| 状态 | 已验收（2026-12-07：TASKS 12/12，R1–R5 自动化全过 + 真机 TC-R6a～e 全过——期间发现并修复 `missing field tagIds`（`tag_ids` 补 `serde(default)`），修复后 ≥3→1 张/交集/chip 移除/清空→266 全过，见 TASKS 完成记录与真机手册批次 2c） |
| 优先级 | P1（评分链闭环） |
| 依赖 | P1-4（`filter_photos`）、P1-10（评分写入） |
| 参考 | digiKam / Lightroom 的星级过滤（只借鉴交互，不拷贝代码） |
| 影响模块 | `src-tauri/src/filter.rs`、`src-tauri/tests/hardening.rs`、`src/filterLogic.ts`、`src/components/FilterPanel.vue`、`tests/filterLogic.test.mjs` |
| 迁移编号 | 无 |
| 验收编号 | R1–R5 |

---

## 1. 问题与证据

P1-10 补上了星级写入（`set_photo_rating`），P1-4 的多维筛选已支持年份 / 相机 / 机型 / 镜头 / 色桶 /
标签 / 拍摄日期区间，但**没有星级条件**：`src/filterLogic.ts:8` 的 `FilterInput` 与
`src-tauri/src/filter.rs:28` 的 `FilterInput` 都没有 rating 字段。

后果：用户设了星级之后，只能靠归档规则（P2-1）间接使用，无法在浏览界面「只看 4 星以上的照片」。
评分链（设置 → 筛选 → 归档）在筛选这一环是断的。

## 2. 目标

1. `filter_photos` 增加可选 `minRating`（1–5），语义为「星级 ≥ N」。
2. 缺省或 0 表示不限，**与不传该条件的结果完全一致**（向后兼容）。
3. 前端筛选面板增加「星级下限」控件（5 颗星，点同一颗取消），即改即发。
4. 顶栏 chips 显示「≥4 星」并可单独移除；`isFilterActive` 能识别该条件。
5. 与既有条件（年份/相机/标签/日期）按 AND 组合，`total` 与 `items` 用同一 WHERE。

## 3. 非目标

- 不做「恰好 N 星」或区间（如 2–4 星）——只做下限，够用且语义简单。
- 不做 `filter_options` 的星级分布统计（面板不显示每档数量）。
- 不改网格卡片（不显示星级角标；那会动 `list_photos_page` 的 JSON 契约）。
- 不改归档规则（它已有独立的 `min_rating`）。
- 不做「未评分」单独筛选（0 星与缺省同义）。

## 4. 用户故事

- 我打开筛选面板点第 4 颗星，网格只剩 4 星和 5 星的照片。
- 我点同一颗星，条件取消，回到全部照片。
- 我同时选「2024 年」和「≥3 星」，结果是两者的交集。
- 顶栏出现「≥3 星」chip，点 ✕ 只移除星级条件，年份条件保留。

## 5. 设计

### 5.1 数据模型

复用 `photos.rating`，无 schema 变更、无迁移。

### 5.2 接口

`filter_photos` 入参新增可选字段（其余不变）：

```ts
interface FilterInput {
  // ...既有字段
  minRating?: number; // 1–5；0 或缺省 = 不限
}
```

`filter_options` 不变。

### 5.3 流程

**后端**：`normalize` 把 `Some(0)` 归一为 `None`，`Some(r)` 校验 `1..=5`（越界报 `"星级下限只能是 1 到 5"`）；
SQL 在既有条件后追加 `AND p.rating >= ?`，绑定顺序与 `vals` 推入顺序一致。

**前端**：草稿 `FilterDraft` 加 `minRating?: number`；`buildFilterInput` 仅在 `1..=5` 时写入；
`isFilterActive` 计入该条件；`filterChips` 产出 `{key:"minRating", label:"≥N 星"}`；`stripChip` 删除该键。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| minRating < 0 或 > 5 | 后端 `"星级下限只能是 1 到 5"`；前端控件只产生 1–5 |
| minRating = 0 | 归一为不限，不报错 |
| 无匹配照片 | 沿用既有空态文案（「没有符合条件的照片」） |

## 6. 红线与约束

- 只读查询：`filter_photos` 不写库、不改任何数据。
- 向后兼容：不传 `minRating` 时 SQL 与结果必须与改动前逐行一致（用测试钉死）。
- 不引入新依赖、不改 `Photo` 列表 JSON、不改 `filter_options`。
- 前端控件只产生 1–5 或 undefined，不产生 0（0 只作为后端的「不限」归一值）。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| R1 | `minRating=3` 只返回 rating ≥ 3 的照片 | `filter_min_rating_threshold` |
| R2 | 缺省与 `minRating=0` 的结果与不传该条件逐行一致（向后兼容） | `filter_min_rating_absent_matches_baseline` |
| R3 | 越界（-1、6）被拒且零副作用；无匹配时返回空页 | `filter_min_rating_rejects_out_of_range` |
| R4 | 与年份/标签条件 AND 组合正确 | `filter_min_rating_combines_with_other_conditions` |
| R5 | 前端 `buildFilterInput` / `isFilterActive` / `filterChips` / `stripChip` 对 minRating 行为正确 | `filterLogic.test.mjs` 新用例 |

## 8. 测试计划

- 后端：内存库 6 张照片（rating 0/1/2/3/4/5），断言阈值筛选、缺省等价、越界、AND 组合。
- 前端：`tests/filterLogic.test.mjs` 补 4 条（入参构造、激活判定、chip 文案、stripChip）。
- 契约：`FilterInput` 的键名快照（`hardening.rs` + `contract.test.mjs` PAIRS）双向同步。
- 真机（面板点星 → 网格收敛 → chip 移除）留用户，见 TESTPLAN §4。

## 9. 任务拆分

1. 立规范 + multi-filter 扩展记录。
2. 后端字段/校验/SQL + 4 单测 + 契约快照。
3. 前端纯逻辑 + 测试。
4. 面板控件 + chips 展示。
5. 验收、文档、打包。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 改动 P1-4 已验收的契约 | 只加**可选**字段，缺省行为用 R2 测试钉死；PAIRS 与快照同步更新 |
| 绑定参数顺序错位 | SQL 与 `vals` 在同一分支内成对推入，单测覆盖 AND 组合 |
| 前端把 0 当条件导致「全不匹配」 | 前端不产生 0；后端把 0 归一为不限 |
| 回滚 | 删字段与控件即可；数据库无变更，旧数据无影响 |

**已知限制**：只支持「≥ N 星」下限，不支持区间与「未评分」单独筛选；`filter_options` 不显示星级分布。
