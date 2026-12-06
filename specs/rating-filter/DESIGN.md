# DESIGN · 按星级筛选（P1-11）

> 对 P1-4 的 `filter_photos` 做**向后兼容扩展**：只加一个可选字段，缺省行为不变。
> 无迁移、无新依赖、无新命令。

---

## 1. 模块划分

| 文件 | 改动 |
|---|---|
| `src-tauri/src/filter.rs` | `FilterInput.min_rating`、`normalize` 归一与校验、SQL 追加条件、4 单测 |
| `src-tauri/tests/hardening.rs` | `FilterInput` 快照键名加 `minRating`；结构体字面量加字段 |
| `src/filterLogic.ts` | `FilterDraft` / `FilterInput` 加 `minRating`；`buildFilterInput` / `isFilterActive` / `filterChips` / `stripChip` |
| `src/components/FilterPanel.vue` | 「星级下限」5 星控件 |
| `tests/filterLogic.test.mjs` | 4 条新用例 |

---

## 2. 后端

### 2.1 类型

```rust
pub struct FilterInput {
    // ...既有字段
    pub min_rating: Option<i64>, // 1..=5；0 归一为 None
}
```

字段放在 `taken_to` 之后、`limit` 之前（与 SQL 追加顺序一致，便于对照）。

### 2.2 归一化

```rust
// 0 与缺省同义（都不限），归一掉可以让 SQL 分支与结果都更简单
input.min_rating = match input.min_rating {
    Some(0) | None => None,
    Some(r) if (1..=5).contains(&r) => Some(r),
    Some(_) => return Err("星级下限只能是 1 到 5".into()),
};
```

### 2.3 SQL

在标签条件之后、`ORDER BY` 之前追加（与前端 chips 的显示顺序一致）：

```rust
if let Some(r) = input.min_rating {
    wheres.push("p.rating >= ?".into());
    vals.push(Value::Integer(r));
}
```

`total` 与 `items` 共用 `wheres` / `vals`，因此计数与列表必然一致（P1-4 的既有保证不变）。

### 2.4 单测（内存库，6 张照片 rating=0..5）

1. `filter_min_rating_threshold`：`minRating=3` → 只含 3/4/5；`minRating=5` → 只含 5。
2. `filter_min_rating_absent_matches_baseline`：`None` 与 `Some(0)` 的 items/total 与不传条件逐行一致。
3. `filter_min_rating_rejects_out_of_range`：`-1` / `6` 返回 `"星级下限只能是 1 到 5"`；
   同时断言一次合法查询仍正常（证明拒绝路径没有副作用）。
4. `filter_min_rating_combines_with_other_conditions`：`year=2024` + `minRating=4` → 只含 2024 年的 4/5 星。

---

## 3. 前端

### 3.1 纯逻辑

```ts
export interface FilterDraft {
  // ...既有
  minRating?: number; // 1–5
}

// buildFilterInput：只在 1..=5 时写入，避免把 0 / NaN / 越界传给后端
const mr = draft.minRating;
if (typeof mr === "number" && Number.isInteger(mr) && mr >= 1 && mr <= 5) out.minRating = mr;

// isFilterActive：计入
typeof draft.minRating === "number" && draft.minRating >= 1 && draft.minRating <= 5

// filterChips：{ key: "minRating", label: `≥${n} 星` }

// stripChip：case "minRating": delete next.minRating
```

`ChipKey` 联合类型加 `"minRating"`。

### 3.2 面板控件

放在「颜色」之后、「标签」之前（语义上属于「照片属性」而非「组织信息」）：

```vue
<div class="fp-rating">
  <div class="fp-tags-title">星级下限</div>
  <div class="fp-stars">
    <button v-for="n in 5" :key="n" class="fp-star"
            :class="{ on: (draft.minRating ?? 0) >= n }"
            :title="`${n} 星以上`"
            @click="toggleRating(n)">★</button>
    <span class="fp-star-hint">{{ draft.minRating ? `≥${draft.minRating} 星` : "不限" }}</span>
  </div>
</div>
```

`toggleRating(n)`：`draft.minRating === n ? delete : set n`，随后走既有 `emitChange()`（即改即发）。
点同一颗星取消，与 P1-10 查看器的 toggle 语义一致，用户不必找「清除」按钮。

### 3.3 chips

`filterChips` 已统一渲染，无需改模板；`stripChip` 支持 `minRating` 后，顶栏 ✕ 即可单独移除。

---

## 4. 兼容性

| 项 | 说明 |
|---|---|
| 旧前端 + 新后端 | 不传 `minRating` → `None` → 行为与改动前一致 |
| 新前端 + 旧后端 | 传了 `minRating` 会因未知字段被忽略（Tauri 反序列化按结构体字段，多余字段不报错）→ 退化为不筛星级 |
| 契约测试 | `FilterInput` 在 PAIRS 与 `hardening.rs` 快照里都断言键名集合，必须两端同步加 `minRating`，否则测试失败（这是有意的保护） |

---

## 5. 性能

`p.rating` 无索引，但筛选本来就要扫可见照片集合（`photo_visible_where` 已含 `NOT EXISTS` 子查询），
新增一个整数比较不改变复杂度；10 万张库的实测口径见 P0-4/P1-4 的既有预算（< 200ms），本改动不新增遍历。
若后续星级筛选成为高频路径，可加 `idx_photos_rating`（当前不建：选择性低，且会拖慢写入）。
