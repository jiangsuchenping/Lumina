# CONTRACT · 网格星级角标（P1-12）

> 本模块是**对 P0-4 `PhotoPage.items` / P1-4 `filter_photos` items 的纯增量扩展**：
> 只给 item 增加一个 `rating` 键，不改既有键名、不改 `PhotoPage` 结构、不新增命令。

| 项 | 值 |
|---|---|
| 对应规范 | P1-12 |
| 契约版本 | v1（2026-12-06） |
| 冻结日期 | 2026-12-06 |
| 上游契约 | [`../virtual-scroll-and-paging/CONTRACT.md`](../virtual-scroll-and-paging/CONTRACT.md)（P0-4）、[`../multi-filter/CONTRACT.md`](../multi-filter/CONTRACT.md)（P1-4） |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §3 |

---

## 1. 变更清单

| 命令 / 类型 | 变更 | 兼容性 |
|---|---|---|
| `list_photos` | item 新增 `rating: number` | 纯增量：旧前端忽略多余键 |
| `list_photos_page` | `items[]` 的每项新增 `rating: number` | 同上 |
| `filter_photos` | `items[]` 的每项新增 `rating: number` | 同上（P1-4 的 J5「与 `list_photos_page` 同构」保持不变） |
| `PhotoPage` | 无变更（`items` 仍是 `Vec<serde_json::Value>`） | — |

无新增命令、无删除字段、无既有键改名。

## 2. 类型定义

### Rust（三处手写 JSON，形状一致）

```rust
serde_json::json!({
    "id":        r.get::<_, String>(0)?,
    "name":      r.get::<_, Option<String>>(1)?.unwrap_or_default(),
    "takenAt":   r.get::<_, Option<String>>(2)?.unwrap_or_default(),
    "width":     r.get::<_, Option<i64>>(3)?.unwrap_or(0),
    "height":    r.get::<_, Option<i64>>(4)?.unwrap_or(0),
    "thumbPath": r.get::<_, Option<String>>(5)?.unwrap_or_default(),
    "filePath":  r.get::<_, Option<String>>(6)?.unwrap_or_default(),
    "rating":    r.get::<_, i64>(7)?,   // 新增：SQL 里已 COALESCE，必为 0..=5
})
```

### TypeScript（两处必须同时改）

```ts
// src/App.vue 与 src/components/PhotoGrid.vue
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

`rating` 是**必填**而非可选：后端三处查询都会返回它，声明成可选会让「某处漏改」在运行时静默变成
`★undefined`，而必填能让 `vue-tsc` 直接报错。

## 3. 语义

| 值 | 含义 |
|---|---|
| `0` | 未评分（`photos.rating` 为 NULL 或 0） |
| `1..=5` | 星级 |
| 其他（不该出现） | 前端 `clampRating` 夹到 0–5；夹到 0 则不渲染角标 |

**只读**：三处查询都不写库。

## 4. 错误返回

无新增错误。三处查询沿用各自既有错误文案（`list_photos` 返回空数组、`list_photos_page` /
`filter_photos` 返回 `Err("读取照片分页失败: …")` / `Err("筛选失败: …")`）。

## 5. 兼容性

- **旧前端 + 新后端**：多出的 `rating` 键被忽略，界面无变化（不显示角标）。
- **新前端 + 旧后端**：`rating` 为 `undefined` → `ratingBadge` 返回 `""` → 不渲染角标，不报错。
  （实际两者同版本发布，此条仅为理论兜底。）
- **筛选视图一致性**：`filter_photos` 与 `list_photos_page` 的 item 必须继续同构（P1-4 J5），
  本次两边同步加 `rating`，该约束不破。
- 数据库无变更，无需迁移。

## 6. 契约校验点

| 校验 | 位置 | 期望 |
|---|---|---|
| `list_photos` item 键名 | `hardening.rs::contract_snapshot_list_photos_item_keys` | `["filePath","height","id","name","rating","takenAt","thumbPath","width"]`（排序后） |
| 三处查询都带 rating | `hardening.rs::rating_present_in_all_list_queries` | 0 / 3 / 5 三值逐一命中 |
| 前端两处 interface 一致 | `vue-tsc --noEmit` | 两处都声明 `rating: number`，漏一处即编译失败 |
