# SPEC · 网格星级角标（P1-12）

| 项 | 值 |
|---|---|
| 规范 ID | P1-12 |
| 状态 | 已验收（2026-12-07：TASKS 12/12，S1–S3 自动化全过 + 真机 TC-S4a～e/S5a/b 全过——★4 药丸角标/0星无角标/查看器 4→5 联动/筛选与搜索视图无 undefined/null/点角标开查看器/右键出菜单，见真机手册批次 2d） |
| 优先级 | P1（评分链可见性） |
| 依赖 | P1-10（星级写入）、P0-4（`list_photos_page`）、P1-4（`filter_photos` 同构 items） |
| 参考 | Lightroom / digiKam 网格视图的星级角标（只借鉴形态，不拷贝代码） |
| 影响模块 | `src-tauri/src/scanner.rs`、`src-tauri/src/filter.rs`、`src-tauri/tests/hardening.rs`、`src/App.vue`、`src/components/PhotoGrid.vue`、`src/ratingLogic.ts`、`tests/ratingLogic.test.mjs` |
| 迁移编号 | 无 |
| 验收编号 | S1–S5 |

---

## 1. 问题与证据

P1-10 补上了星级写入（`set_photo_rating`），P1-11 补上了按星级筛选（`minRating`），但**网格卡片上看不出
哪张打了几星**——三处列表查询的 item 里都没有 rating：

- `src-tauri/src/scanner.rs:428-436`（`list_photos`）
- `src-tauri/src/scanner.rs:504-512`（`list_photos_page`）
- `src-tauri/src/filter.rs:237-245`（`filter_photos`）

三处都是手写 `serde_json::json!`，键只有 7 个：`id/name/takenAt/width/height/thumbPath/filePath`。
前端两处 `interface Photo`（`src/App.vue:42-52`、`src/components/PhotoGrid.vue:16-21`）同样没有 rating，
`src-tauri/tests/hardening.rs:415-431` 的 `contract_snapshot_list_photos_item_keys` 把这 7 个键钉死。

后果：用户必须逐张点开查看器才知道星级；用「≥4 星」筛完之后，网格里也**无法核对**筛出来的到底是不是 4 星以上。

## 2. 目标

1. 三处列表查询的 item 增加 `rating`：整数 0–5，用 `COALESCE(p.rating, 0)`，**永不为 null**。
2. 前端 `Photo` 接口加 `rating: number`（必填，0 = 未评分）。
3. 网格卡片在缩略图右下角显示紧凑角标 `★N`，**仅 `rating >= 1` 时出现**。
4. 浏览模式（虚拟网格 `PhotoGrid.vue`）与搜索模式（`App.vue` 的 v-for 网格）表现一致。
5. 角标纯展示，不响应点击——点星仍在查看器里做，避免与「单击卡片打开查看器 / 右键菜单」冲突。

## 3. 非目标

- **不做网格内直接点星**：卡片单击已绑定「打开查看器」，右键绑定菜单，再加点击区会互相打架。
- **不做五颗星全显示**：`★★★★★` 在 160px 宽的小卡片上占 40px+，且 3 星与 5 星的视觉重量差不够明显；
  `★3` 更紧凑、读数更直接。
- 不做按星级排序（另立规范，要动 `ORDER BY` 与契约）。
- 不改 `filter_options` / `list_years`。
- 不做角标配色主题化或用户自定义。

## 4. 用户故事

- 我扫一眼网格，打了星的照片右下角有 `★4`，没打星的干干净净。
- 我用「≥4 星」筛完，网格里每张都带 `★4` 或 `★5`，一眼能确认筛选结果没跑偏。
- 我在查看器里把一张照片从 3 星改成 5 星，回到网格它显示 `★5`。
- 我点卡片空白处，仍然正常打开查看器（角标不会吃掉点击）。

## 5. 设计

### 5.1 数据模型

复用 `photos.rating`（`0001_init.sql:27`，`INTEGER`，可为 NULL）。无 schema 变更、无迁移。

### 5.2 接口

三处列表查询的 SELECT 追加一列 `COALESCE(p.rating, 0) AS rating`，JSON 追加一个键：

```rust
"rating": r.get::<_, i64>(7)?,
```

前端 `Photo` 接口（两处，必须同时改）：

```ts
export interface Photo {
  id: string;
  name: string;
  takenAt: string;
  width: number;
  height: number;
  thumbPath: string;
  filePath: string;
  rating: number;   // 新增：0–5，0 = 未评分
  score?: number;
}
```

### 5.3 流程

```
SQL (COALESCE rating) → item JSON "rating" → Photo.rating
      → ratingBadge(rating)  ← 纯函数，0/越界/NaN → ""
      → 模板 v-if="badge" <span class="rating-badge">{{ badge }}</span>
```

`ratingBadge` 放在已有的 `src/ratingLogic.ts`（P1-10 建立的星级纯逻辑模块），不新开文件。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| `photos.rating` 为 NULL | `COALESCE` → 0 → 不渲染角标 |
| 库里脏数据（<0 或 >5） | 前端 `clampRating` 先夹到 0–5；夹到 0 则不渲染，绝不出现 `★6` |
| 非整数 / NaN | 同上按 0 处理 |
| 旧后端（不返回 rating 字段） | `rating` 为 `undefined` → `ratingBadge` 返回 `""` → 不渲染（不报错、不显示 `★NaN`） |

## 6. 红线与约束

- **只读**：三处都是查询，不写库、不改任何数据。
- **纯增量契约**：只加键，不改既有 7 个键的名字与语义；旧前端忽略多余键不受影响。
- **角标必须 `pointer-events: none`**：绝不拦截卡片点击与右键。
- 前端两处 `interface Photo` 必须同步，`hardening.rs` 的键名快照必须同步——三者缺一即视为未完成。
- 不引入新依赖、不新增命令、不改 `PhotoPage` 结构。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| S1 | 三处列表查询（`list_photos` / `list_photos_page` / `filter_photos`）返回的 item 都含 `rating`，未评分照片为 0 | `rating_present_in_all_list_queries` |
| S2 | `list_photos` 键名快照含 `rating`，与前端 `interface Photo` 逐字一致 | `contract_snapshot_list_photos_item_keys` |
| S3 | `ratingBadge` 对 1–5 产出 `★N`，对 0 / 负数 / NaN / undefined 返回空串；正数越界夹到 5（不显示 `★6`） | `tests/ratingLogic.test.mjs` 新用例 |
| S4 | 浏览网格与搜索网格都渲染角标；0 星不渲染；改星后回到网格角标跟着变 | 真机 TC-S4 |
| S5 | 角标不拦截点击：点卡片仍打开查看器，右键仍出菜单 | 真机 TC-S5 |

## 8. 测试计划

- 后端：内存库造 3 张照片（rating 0 / 3 / 5），分别走三个查询，断言 `rating` 值正确且未评分为 0。
- 契约：`hardening.rs` 的键名快照加 `rating`（`keys_of` 是排序后比较，位置在 `name` 之后）。
- 前端：`ratingBadge` 的 6 条边界用例（1/5/0/-1/6/NaN/undefined）。
- 真机：网格角标显示与改星联动、角标不吃点击，见 TESTPLAN §4。

## 9. 任务拆分

1. 立规范（5 文档）+ `specs/README.md` 登记。
2. 后端三处 SELECT + JSON + 契约快照 + 单测。
3. 前端两处 interface + `ratingBadge` + 单测。
4. 两处模板 + 样式。
5. 验收、文档回填、打包。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 动了 P0-4 已验收的冻结契约 | 只加键不改键；S2 的键名快照 + S1 的值断言双向钉死 |
| 三处查询漏改一处 → 某视图 `★undefined` | S1 用同一条测试把三个查询都跑一遍 |
| 前端两处 interface 漏改一处 → vue-tsc 报错 | 两处都加必填 `rating: number`，漏改必编译失败（不是可选字段，避免静默 undefined） |
| 角标挡住点击 | `pointer-events: none` + 真机 TC-S5 |
| 回滚 | 删 `rating` 键与角标即可；数据库无变更，旧数据无影响 |

**已知限制**：只显示 `★N`，不显示五颗星；不支持网格内点星改星级（仍走查看器）；不支持按星级排序。
