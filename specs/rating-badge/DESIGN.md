# DESIGN · 网格星级角标（P1-12）

| 项 | 值 |
|---|---|
| 对应规范 | P1-12 |
| 设计依据 | [`SPEC.md`](./SPEC.md) §5 |
| 契约 | [`CONTRACT.md`](./CONTRACT.md)（`Photo` item 增量） |
| 涉及文件 | `src-tauri/src/scanner.rs`、`src-tauri/src/filter.rs`、`src-tauri/tests/hardening.rs`、`src/ratingLogic.ts`、`src/App.vue`、`src/components/PhotoGrid.vue`、`tests/ratingLogic.test.mjs` |

---

## 1. 模块划分

| 层 | 文件 | 职责 |
|---|---|---|
| 查询 | `scanner.rs`（`list_photos` / `list_photos_page`）、`filter.rs`（`filter_photos_core`） | SELECT 追加 `COALESCE(p.rating,0)`，item JSON 追加 `rating` |
| 契约 | `hardening.rs` | 键名快照加 `rating`；值断言覆盖三处查询 |
| 纯逻辑 | `src/ratingLogic.ts` | 新增 `ratingBadge(rating)`，零依赖、零 IO |
| 渲染 | `PhotoGrid.vue`（浏览模式）、`App.vue`（搜索模式） | 缩略图右下角 `<span class="rating-badge">` |
| 样式 | `App.vue` 的全局 `<style>` | `.rating-badge`（`PhotoGrid.vue` 复用同一份，不重复定义） |

## 2. 数据流

```
photos.rating (INTEGER, NULL 允许)
   │  COALESCE(p.rating, 0)
   ▼
item JSON  { id, name, takenAt, width, height, thumbPath, filePath, rating }
   │  invoke("list_photos_page" | "filter_photos" | "list_photos")
   ▼
Photo.rating: number
   │  ratingBadge(rating)   // clampRating → 0..=5；0 → ""
   ▼
<span v-if="badge" class="rating-badge">{{ badge }}</span>
```

三处查询共用同一种 item 形状（P1-4 的 J5 已要求 `filter_photos` 与 `list_photos_page` 同构），
所以**加一列必须三处一起加**，否则切到筛选视图会出现 `rating: undefined`。

## 3. SQL 改动（完整）

### 3.1 `scanner.rs::list_photos`

```sql
SELECT p.id, p.display_name, p.taken_at, p.width, p.height,
       (SELECT path FROM thumbnails WHERE photo_id=p.id AND size='medium') AS thumb_path,
       {file_path} AS file_path,
       COALESCE(p.rating, 0) AS rating          -- 新增，列序号 7
FROM photos p WHERE {visible}
ORDER BY p.taken_at DESC LIMIT ?1 OFFSET ?2
```

### 3.2 `scanner.rs::list_photos_page`

```sql
SELECT p.id, p.display_name, p.taken_at, p.width, p.height,
       (SELECT path FROM thumbnails WHERE photo_id=p.id AND size='medium') AS thumb_path,
       {file_path} AS file_path,
       COALESCE(p.rating, 0) AS rating          -- 新增
FROM photos p WHERE {visible}
ORDER BY p.taken_at DESC, p.id DESC LIMIT ?1 OFFSET ?2
```

### 3.3 `filter.rs::filter_photos_core`

```sql
SELECT p.id, p.display_name, p.taken_at, p.width, p.height,
       (SELECT path FROM thumbnails WHERE photo_id=p.id AND size='medium') AS thumb_path,
       {file_path} AS file_path,
       COALESCE(p.rating, 0) AS rating          -- 新增
{from_sql} WHERE {where_sql}
ORDER BY p.taken_at DESC, p.id DESC LIMIT ? OFFSET ?
```

**为什么用 `COALESCE` 而不是让 serde 输出 null**：前端 `Photo.rating` 是必填 `number`，
若后端给 `null`，`ratingBadge` 要额外处理 null，且 `★null` 这类显示事故只在运行时暴露。
在 SQL 层归一成 0，前端只面对 0–5 一种形态。

**为什么列放在最后**：三处 `r.get::<_, T>(i)` 用的是**列序号**，追加在末尾不必改动既有 0–6 的序号，
diff 最小、最不容易错位。

## 4. 纯逻辑（`src/ratingLogic.ts` 增量）

```ts
/** 网格角标文本：0 星/非法值返回空串（不渲染），1–5 返回 `★N`。 */
export function ratingBadge(rating: number | undefined): string {
  const r = clampRating(rating ?? 0);   // clampRating 已处理 NaN/±Infinity → 0
  return r > 0 ? `★${r}` : "";
}
```

复用 P1-10 的 `clampRating`：它已经把 `NaN` / `±Infinity` / 非整数统一按 0 处理，
所以 `ratingBadge` 只需判「是否 > 0」。**不引入第二个夹取实现**，避免两套边界行为。

## 5. 渲染

### 5.1 浏览模式（`PhotoGrid.vue`）

```vue
<div class="thumb-wrap">
  <img v-if="thumbUrls[p.id]" :src="thumbUrls[p.id]" :alt="p.name" />
  <div v-else class="thumb-placeholder">…</div>
  <span v-if="ratingBadge(p.rating)" class="rating-badge">{{ ratingBadge(p.rating) }}</span>
</div>
```

`ratingBadge` 需在 `<script setup>` 里 import 并暴露给模板。调用两次（`v-if` + 插值）是纯函数，
无副作用，不值得为它算 computed（虚拟网格每行只有几项，代价可忽略）。

### 5.2 搜索模式（`App.vue`）

同一段模板，插在既有 `.score-badge` **之后**（`score-badge` 在右上角，角标在右下角，不重叠）。

### 5.3 样式（`App.vue` 全局 style，两处共用）

```css
.rating-badge {
  position: absolute; right: 6px; bottom: 6px;
  padding: 1px 6px; border-radius: 9px;
  background: rgba(20, 22, 26, 0.72);
  color: #f5b301;                 /* 与查看器星级同色 */
  font-size: 11px; line-height: 1.5;
  pointer-events: none;           /* 红线：不拦截卡片点击/右键 */
  user-select: none;
}
```

`position: absolute` 依赖 `.thumb-wrap` 已是定位上下文——已确认 `App.vue:1865` 的 `.score-badge`
同样以 `.thumb-wrap` 为参照（`.thumb-wrap` 有 `position: relative`）。

## 6. 性能预算

| 项 | 预算 | 说明 |
|---|---|---|
| SQL 成本 | +0 | `p.rating` 是同表列，不产生 JOIN、不触发额外 IO |
| 单页载荷 | +约 12 B/张 | `"rating":4,` ≈ 12 字节；200 张/页 → +2.4 KB |
| 渲染 | +1 节点/有星照片 | `v-if` 为假时不产生节点 |

## 7. 测试策略

- **后端**：`rating_present_in_all_list_queries` —— 一张表 3 行（rating 0/3/5），
  分别走 `list_photos`、`list_photos_page`、`filter_photos_core`，断言每处都能读到正确值且 0 星为 0（不是 null）。
- **契约**：`contract_snapshot_list_photos_item_keys` 的期望键名数组加 `"rating"`（`keys_of` 排序后比较）。
- **前端**：`ratingBadge` 6 条边界（1 / 5 / 0 / -1 / 6 / NaN+undefined）。
- **真机**：网格角标显示、改星联动、角标不吃点击（TESTPLAN §4）。

## 8. 已知限制

- 不显示五颗星（只 `★N`），因此看不出「哪几颗亮」的细节——这是小卡片的取舍。
- 不支持网格内点星（单击已属于「打开查看器」）。
- 角标不参与无障碍朗读的语义化（`aria-hidden="true"`），星级信息由查看器提供。
