# CONTRACT · 按星级筛选（P1-11）

> 本模块是**对 P1-4 `filter_photos` 的向后兼容扩展**：只增加一个可选入参字段，
> 不新增命令、不改返回类型、不改 `filter_options`。

| 项 | 值 |
|---|---|
| 对应规范 | P1-11 |
| 契约版本 | v1（2026-12-06） |
| 冻结日期 | 2026-12-06 |
| 上游契约 | [`../multi-filter/CONTRACT.md`](../multi-filter/CONTRACT.md)（P1-4，本次为增量扩展） |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2 |

---

## 1. 变更清单

| 命令 | 变更 | 兼容性 |
|---|---|---|
| `filter_photos` | 入参 `FilterInput` 新增可选 `minRating?: number`（1–5） | 向后兼容：缺省/0 = 不限，行为与改动前一致 |
| `filter_options` | 无变更 | — |

无新增命令、无删除字段、无返回类型变化。

## 2. 类型定义

### Rust

```rust
pub struct FilterInput {
    pub year: Option<i32>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub color_bucket: Option<String>,
    pub tag_ids: Vec<String>,
    pub taken_from: Option<String>,
    pub taken_to: Option<String>,
    pub min_rating: Option<i64>,   // 新增：1..=5；0 归一为 None
    pub limit: i64,
    pub offset: i64,
}
```

序列化为 camelCase，键名 `minRating`。

### TypeScript

```ts
export interface FilterInput {
  year?: number;
  cameraMake?: string;
  cameraModel?: string;
  lensModel?: string;
  colorBucket?: string;
  tagIds?: string[];
  takenFrom?: string;
  takenTo?: string;
  minRating?: number; // 新增：1–5
  limit: number;
  offset: number;
}
```

> 该类型在 `tests/contract.test.mjs` 的 PAIRS 中（源文件 `src/filterLogic.ts`），
> 与 `src-tauri/tests/hardening.rs` 的键名快照双向校验——**两端必须同时加 `minRating`**。

## 3. 语义

| 入参 | 行为 |
|---|---|
| 不传 / `null` | 不限（与改动前完全一致） |
| `0` | 归一为不限（不报错） |
| `1..=5` | `p.rating >= N` |
| 其他（负数、>5、非整数） | `Err("星级下限只能是 1 到 5")`，零副作用 |

与其他条件（年份/相机/机型/镜头/色桶/标签/日期）按 **AND** 组合；`total` 与 `items` 用同一 WHERE。

## 4. 错误返回

| 场景 | `Err(String)` |
|---|---|
| `minRating` 越界（<0 或 >5，且非 0 的合法「不限」） | `"星级下限只能是 1 到 5"` |
| 其余错误 | 沿用 P1-4 既有文案（年份/色桶/日期/标签上限） |

## 5. 兼容性

- **旧前端 + 新后端**：不传字段 → `None` → 结果不变。
- **新前端 + 旧后端**：多传字段被忽略 → 退化为不按星级筛（不报错）。
- 不改 `Photo` 列表 JSON（网格不显示星级角标）。
- 不改 `filter_options`（面板不显示每档星级的数量）。
