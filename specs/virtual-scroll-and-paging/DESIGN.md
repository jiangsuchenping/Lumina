# DESIGN · 虚拟滚动与分页

> 上游：[`SPEC.md`](./SPEC.md)（P0-4）。本文件只写"怎么实现"，验收标准在 SPEC §7。
> 通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P0-4 |
| 设计版本 | v1（2026-12-02） |
| 新增文件 | `src/components/PhotoGrid.vue`、`src/lruCache.ts` |
| 修改文件 | `src/App.vue`、`src-tauri/src/commands.rs`、`scanner.rs` |
| 新增依赖 | **无**（不引 vue-virtual-scroller） |
| 数据库变更 | **无** |

---

## 0. 两个必须先解决的现实问题

### 0.1 `.card-hit` 会让卡片变高

现有卡片有两种高度：

| 场景 | 卡片内容 | 高度 |
|---|---|---|
| 浏览模式 | 缩略图 120 + 元信息两行 | ≈168px |
| 文字搜索命中 | 额外 `.card-hit`（`max-height: 42px`） | ≈210px |

**固定行高虚拟化要求同屏所有卡片等高**，混排必然错位。定稿：

- **虚拟化只用于浏览模式**（无搜索条件时）；
- 搜索结果仍走原 `v-for` 全量渲染（上限 100 条，SPEC §5.4 已定，不需要虚拟化）；
- 切换模式时重建网格容器（`key` 绑定模式名），避免残留滚动位置错乱。

### 0.2 行高不要靠"累加估算"

按 CSS 逐项累加（120 + padding 16 + 两行文字 + gap 12 …）算出来的值会随字体渲染、DPI 缩放、浏览器默认 `line-height` 漂移几像素。虚拟化里**行高差 2px × 200 行 = 400px 累计偏移**，表现为滚到底部时内容跳动。

定稿：**把卡片高度写死成 CSS 变量，JS 读同一个变量**，两侧唯一真相：

```css
.photo-grid { --card-h: 172px; --gap: 12px; --pad-x: 24px; --min-w: 160px; }
.photo-grid .card { height: var(--card-h); }
```

```ts
const styles = getComputedStyle(gridEl);
const cardH = parseFloat(styles.getPropertyValue("--card-h"));  // 172
const gap   = parseFloat(styles.getPropertyValue("--gap"));      // 12
```

`rowHeight = cardH + gap = 184`。

**并且加一个运行时自检**：渲染后取第一张卡片的 `getBoundingClientRect().height`，与 `--card-h` 相差 >1px 就在控制台警告。这样将来改 CSS 忘了改变量会立刻暴露，而不是等用户看到错位。

---

## 1. 模块划分

| 文件 | 职责 |
|---|---|
| `src/components/PhotoGrid.vue` | 行级虚拟化网格：容器测量、可见行计算、绝对定位渲染 |
| `src/lruCache.ts` | 缩略图 LRU（`Map` 实现，容量参数化，可单测） |
| `src/App.vue` | 数据分页、模式切换、年份尺；把 `photos` + `thumbUrls` 传给 `PhotoGrid` |
| `commands.rs` | 3 个新命令 |
| `scanner.rs` | 3 个查询函数 |

**为什么拆 `PhotoGrid.vue`**：虚拟化逻辑约 120 行（测量 + 计算 + 定位），塞进已经很大的 `App.vue` 会让它更难维护。组件对外只暴露 `photos` / `thumbUrls` / `total` / 滚动事件，内部细节不外泄。

---

## 2. 布局模型

```
columns  = max(1, floor((containerWidth - 2*padX + gap) / (minW + gap)))
rowHeight = cardH + gap                          // 184
totalRows = ceil(total / columns)
totalHeight = totalRows * rowHeight - gap        // 最后一行不留 gap

firstRow = floor(scrollTop / rowHeight)
lastRow  = min(totalRows-1, floor((scrollTop + viewportH) / rowHeight))
renderRows = [firstRow - BUFFER, lastRow + BUFFER]   // BUFFER = 2
```

容器结构：

```html
<div class="photo-grid" ref="scroller">        <!-- overflow-y: auto -->
  <div class="spacer" :style="{ height: totalHeight + 'px' }">   <!-- 占位，撑出滚动条 -->
    <div class="row" v-for="row in renderRows" :style="{ top: row*rowHeight + 'px' }">
      <div class="card" v-for="p in rowPhotos(row)" />
    </div>
  </div>
</div>
```

`.row` 用 `position: absolute; left: padX; right: padX; display: grid; grid-template-columns: repeat(columns, 1fr); gap: gap`。

**关键**：`.row` 内部仍用 grid 排 `columns` 张卡片，保证卡片宽度由 `1fr` 自适应，视觉上与现在的 `auto-fill` 完全一致。

---

## 3. 数据分页

### 3.1 前端页缓存

```ts
const PAGE = 200;
const pages = new Map<number, Photo[]>();   // pageIndex → 该页数据
const MAX_PAGES = 5;                        // 保留最近 5 页（1000 条元数据 ≈ 1MB）
```

- 需要 `photoAt(i)` 时算 `page = floor(i / PAGE)`，缺页就 `invoke("list_photos_page", { limit: PAGE, offset: page*PAGE })` 拉取。
- 拉取是异步的，**渲染时不能等**：缺失的位置先渲染占位骨架（灰色块），拿到后替换。这样快速拖动不会白屏。
- 淘汰：`Map` 的 key 是数字（页号），用 `Array.from(pages.keys())` 记录访问顺序，超过 5 页删最久未用的。

### 3.2 排序稳定性（必须）

```sql
ORDER BY taken_at DESC, id DESC
```

只按 `taken_at DESC` 时，同一秒拍摄的多张照片顺序不确定，分页会出现"第 1 页末尾和第 2 页开头重复或漏掉"。加 `id DESC` 做 tie-breaker。

⚠️ 现有 `list_photos` 是 `ORDER BY p.taken_at DESC`（无 tie-breaker）。新命令必须加，旧命令保持不动（避免影响未迁移的调用点）。

---

## 4. 缩略图 LRU

### 4.1 为什么不能用 `Record<string, string>`

`CONVENTIONS` 没规定，但实现上要注意：JS 对象对**整数样式的键**会特殊处理，按数值升序排列而非插入顺序。ULID 是 Crockford base32，理论上可能出现全数字 ID（如 `0123456789...`），一旦出现，`Object.keys()` 的顺序就不再是插入顺序，LRU 淘汰会淘汰错的项。

概率极低，但**用 `Map` 零成本避免**：

```ts
// src/lruCache.ts
export class LruCache<V> {
  private map = new Map<string, V>();
  constructor(private capacity: number) {}
  get(k: string): V | undefined {
    const v = this.map.get(k);
    if (v !== undefined) { this.map.delete(k); this.map.set(k, v); }  // 提升为最新
    return v;
  }
  set(k: string, v: V): void {
    if (this.map.has(k)) this.map.delete(k);
    this.map.set(k, v);
    while (this.map.size > this.capacity) {
      const oldest = this.map.keys().next().value!;
      this.map.delete(oldest);
    }
  }
  has(k: string): boolean { return this.map.has(k); }
  get size(): number { return this.map.size; }
}
```

容量 300（SPEC 目标）。`get` 会改变顺序——所以**渲染时读缓存也要走 `get`**，不能直接 `.has()`。

### 4.2 预取

可见行 ±1 行的照片，在渲染后异步拉缩略图，并发 8（复用现有 `loadThumbsByIds` 的分批逻辑）。拉取失败不重试，留空占位——重试会在网络盘/慢盘上放大问题。

---

## 5. 年份尺

### 5.1 后端

```sql
-- list_years：一次聚合出年份、数量、起始偏移
SELECT CAST(substr(taken_at, 1, 4) AS INTEGER) AS year,
       COUNT(*) AS count,
       SUM(COUNT(*)) OVER (ORDER BY substr(taken_at, 1, 4)) - COUNT(*) AS offset
FROM photos
WHERE taken_at IS NOT NULL
GROUP BY substr(taken_at, 1, 4)
ORDER BY year DESC;
```

`SUM(...) OVER (...)` 是窗口函数（SQLite ≥ 3.25，bundled 满足），比在 Rust 里累加少一轮遍历。

> **实施期偏差（2026-12-02）**：本节 SQL 原文写的是 `ORDER BY substr(taken_at,1,4)`（ASC 累计），
> 但 TESTPLAN §2.1 期望 `[2022(5,0), 2021(4,5), 2020(3,9)]` 是**越新的年 offset 越小**（DESC 累计，
> 顶部 = 最新年 = offset 0）。按 TESTPLAN 实现：窗口改 `ORDER BY substr(taken_at,1,4) DESC`，
> `photo_offset_for_year` 同步为"比该年**晚**（年号更大）的照片总数"。两条命令的 offset 语义保持一致。

⚠️ `WHERE taken_at IS NOT NULL`：现有数据 `taken_at` 由 `scanner` 用 `unwrap_or(&now)` 兜底，理论上非空；但历史库可能有 NULL，NULL 会单独成组并让年份显示成 `null`，必须排除。

### 5.2 前端

点击年份 → `scrollTop = offset / columns * rowHeight`。

**注意**：`offset` 是"该年第一张之前有多少张"，转成行要**向下取整**（`floor(offset/columns)`），否则会跳过该年第一行。滚到行首而不是精确到某一列。

---

## 6. 完整 SQL

```sql
-- 分页（新命令 list_photos_page）
SELECT p.id, p.display_name, p.taken_at, p.width, p.height,
       (SELECT path FROM thumbnails WHERE photo_id=p.id AND size='medium') AS thumb_path,
       (SELECT path FROM files WHERE photo_id=p.id AND role='primary' LIMIT 1) AS file_path
FROM photos p
ORDER BY p.taken_at DESC, p.id DESC
LIMIT ?1 OFFSET ?2;

-- 总数（可与上面的分页同事务，或复用 get_stats 的 photos 计数）
SELECT COUNT(*) FROM photos;

-- 年份
SELECT CAST(substr(taken_at,1,4) AS INTEGER) AS year, COUNT(*) AS count,
       SUM(COUNT(*)) OVER (ORDER BY substr(taken_at,1,4)) - COUNT(*) AS offset
FROM photos WHERE taken_at IS NOT NULL
GROUP BY substr(taken_at,1,4) ORDER BY year DESC;

-- 某年起始偏移（不需要 list_years 全量时用）
SELECT COUNT(*) FROM photos
WHERE taken_at IS NOT NULL AND taken_at < ?1;   -- ?1 = '<year>-01-01'
```

---

## 7. 性能预算

| 操作 | 目标 | 测量方式 |
|---|---|---|
| DOM `.card` 数量（2 万张库） | ≤ 300 | `document.querySelectorAll('.card').length` |
| 滚动帧间隔 P95 | ≤ 16.7ms | `requestAnimationFrame` 采样 |
| 快速滚动白屏 | 无 >200ms 空白 | 录屏 + 人工判定 |
| `thumbUrls` 条目数 | ≤ 300 | 组件暴露 `__debugCacheSize()` |
| 年份跳转 | < 100ms 定位完成 | `performance.now()` 前后差 |
| `list_photos_page` 单次 | < 15ms | 后端 `Instant` |
| `list_years` | < 20ms | 同上 |

---

## 8. 失败模式与处置

| 现象 | 检测点 | 处置 |
|---|---|---|
| 缩略图未加载 | `cache.get(id) === undefined` | 渲染灰色占位 + 预取 |
| 页数据未到 | `pages.get(page) === undefined` | 渲染骨架卡片，不阻塞滚动 |
| `total` 与实际不符（扫描中） | 分页返回空页但 `offset < total` | 停止请求，显示"列表将在扫描结束后刷新" |
| 容器宽度为 0（隐藏/折叠） | `ResizeObserver` 首次回调 | `columns` 至少 1，不做除零 |
| 年份跳转后 offset 超出 total | 计算越界 | `clamp(0, totalRows-1)` |
| 用户从搜索切回浏览 | 滚动位置残留 | `key` 绑定模式名，强制重建容器 |

---

## 9. 实现顺序建议

1. **后端 3 个命令 + 单测**（造数库验证排序稳定性、年份 offset 正确）—— 不依赖前端。
2. **`lruCache.ts` + 单测** —— 纯逻辑，可先测透淘汰顺序。
3. **`PhotoGrid.vue` 静态虚拟化**（用假数据、不接后端）—— 单独验证 DOM 数量与滚动流畅。
4. **接分页数据**（骨架占位 + 异步填）。
5. **接缩略图 LRU + 预取**。
6. **年份尺改走 `list_years`**。
7. **造数 2 万条压测**。

理由：第 3 步用假数据能把"虚拟化算错"和"数据没到"两类问题彻底分开——混在一起时，白屏既可能是算错也可能是没加载，排查成本翻倍。
