# CONTRACT · 虚拟滚动与分页

> 前后端接口契约。**实现前冻结**，任何改动需双方确认并升版本号。
> 命名/错误/事件规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §2–§4。

| 项 | 值 |
|---|---|
| 对应规范 | P0-4 |
| 契约版本 | v1 |
| 冻结日期 | 2026-12-02 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §3–§6 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `list_photos_page` | async | `limit?: number, offset?: number` | `PhotoPage` | 是 |
| `list_years` | async | — | `YearBucket[]` | 是 |
| `photo_offset_for_year` | **sync** | `year: number` | `YearOffset` | 是 |

`limit` 默认 200，上限 500（超过则截断到 500，不报错）。`offset` 默认 0，负数按 0 处理。

`photo_offset_for_year` 是单条 `COUNT(*)`，走 `idx_photos_taken_at`，亚毫秒，保持同步。

---

## 2. 类型定义

### 2.1 Rust

```rust
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoPage {
    pub items: Vec<serde_json::Value>,   // 与现有 list_photos 单项结构完全一致
    pub total: i64,
    /// true = 本次返回的 offset 已超出总数（前端应停止请求）
    pub exhausted: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct YearBucket {
    pub year: i64,
    pub count: i64,
    /// 该年份第一张照片在全库中的序号（0 基）
    pub offset: i64,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct YearOffset {
    pub offset: i64,
    /// 该年是否真的有照片（false 时前端应忽略跳转）
    pub exists: bool,
}
```

`items` 里每一项的 key 必须与现有 `list_photos` **逐字一致**（`id` / `name` / `takenAt` / `width` / `height` / `thumbPath` / `filePath`），否则前端 `Photo` 类型要分叉成两套。

### 2.2 TypeScript

```ts
export interface Photo {
  id: string; name: string; takenAt: string;
  width: number; height: number;
  thumbPath: string; filePath: string;
}

export interface PhotoPage {
  items: Photo[];
  total: number;
  exhausted: boolean;
}

export interface YearBucket { year: number; count: number; offset: number }
export interface YearOffset { offset: number; exists: boolean }
```

### 2.3 前端调用样例

```ts
const page = await invoke<PhotoPage>("list_photos_page", { limit: 200, offset: 0 });
const years = await invoke<YearBucket[]>("list_years");
const { offset } = await invoke<YearOffset>("photo_offset_for_year", { year: 2019 });
scroller.value.scrollTop = Math.floor(offset / columns.value) * rowHeight.value;
```

---

## 3. 错误返回

| 场景 | `Err(String)` 内容 | 前端处理 |
|---|---|---|
| `year` 非法（< 1900 或 > 2200） | `年份超出有效范围: <year>` | 忽略本次跳转，不弹提示 |
| 数据库错误 | `读取照片分页失败: <原始错误>` | 该页渲染为骨架，滚动时重试一次 |
| — | `list_years` 失败 | 年份尺隐藏，不影响主网格 |

**约定**：`list_photos_page` 在 `offset >= total` 时**不返回错误**，而是返回 `items: []` + `exhausted: true`。空页是正常状态（滚动到底、扫描后总数变少），不是异常。

---

## 4. 事件

**本规范不新增事件。**

分页是拉取式，不需要推送。扫描完成后的刷新由现有 `scan-progress` 驱动：前端收到 `scan-progress` 时把 `pages` 清空并重置 `total`，等用户滚回顶部时重新拉第 0 页。

---

## 5. 兼容性

| 命令 | 处置 |
|---|---|
| `list_photos(limit, offset)` | **保留不动**。现有 `refresh()` 还在用；P0-4 完成后前端切到 `list_photos_page`，旧命令留作回滚路径 |
| `get_stats` | 保留；`total` 优先用 `list_photos_page` 返回的值（更准） |

**回滚开关**：`App.vue` 里加一个常量 `USE_VIRTUAL_GRID = true`，改 `false` 即回到全量 `v-for` 渲染（旧代码路径保留到 P0-4 验收后一个月再删）。

---

## 6. 契约自检清单

- [ ] `PhotoPage.items[0]` 的 key 集合与 `list_photos` 返回值**完全相同**
- [ ] `offset >= total` 返回空数组 + `exhausted: true`，不是 Err
- [ ] `list_years` 的 `offset` 逐项累加后，最后一项 `offset + count === total`
- [ ] `photo_offset_for_year(2019)` 等于 `list_years` 里 2019 的 `offset`
- [ ] `limit` 传 10000 时被截断到 500，不报错也不返回 10000 条
- [ ] 同一秒拍摄的两张照片在连续两次分页中不重复、不丢失（排序稳定性）
