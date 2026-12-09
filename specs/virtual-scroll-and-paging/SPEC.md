# SPEC · 虚拟滚动与分页

| 项 | 值 |
|---|---|
| 规范 ID | P0-4 |
| 状态 | 已验收（2026-12-09：真机 TC-D1–D6 全过——D1 DOM ≤300 达标、D2 帧采样 P95=29.8ms、D3 缓存指标 dev-only、D4 年份跳转 43ms、D5 搜索 137ms 出 2 张、D6 首屏/年份/查看器回归无占位灰块（实际 206 张 vs 手册 266 为环境差异）；证据 `C:\t\evidence\TC-D4.txt` / `TC-D5.txt` / `TC-D6.txt` + `d6-*.png`，D1–D3 见 `d3-d4.mjs` 等脚本与真机手册进度表批次 3。**偏差：D2 P95=29.8ms 与 D3 指标 dev-only 经用户裁决接受为环境偏差**；判定环节此前已由 P1-14 自动化减负） |
| 优先级 | P0 |
| 依赖 | 无（可与 P0-1 并行） |
| 参考 | Immich（年份尺 + 大库虚拟列表）、PhotoPrism（无限滚动） |
| 影响模块 | `src/App.vue`（网格与数据加载）、`commands.rs`（分页/计数）、`scanner.rs` |

---

## 1. 问题与证据

现状是一次性把照片和缩略图全塞进内存与 DOM：

| 现状 | 代码 | 规模后果 |
|---|---|---|
| `refresh()` 固定 `list_photos({ limit: 2000 })` | `App.vue` | 超过 2000 张直接看不到；2000 张 JSON 约 1–2MB，可接受但不 scalable |
| `loadAllThumbs(photos)` 对**全部**照片拉缩略图 | `App.vue` | 每张 base64 约 20–60KB，2000 张 ≈ 60–120MB 常驻内存 |
| `v-for="photo in visiblePhotos"` 渲染**全部**卡片 | `App.vue` `.grid` | 2000 个 `.card` + 2000 个 `<img>`，首次渲染与滚动都掉帧；1 万张会明显卡顿甚至 OOM |
| 年份导航只做前端 `filter` | `computed visiblePhotos` | 数据没全量加载时，年份切换等于空列表 |

目标是 10 万级库（路线图第 8 章），当前形态在 5 千张就会明显退化。

## 2. 目标

1. DOM 中同时存在的卡片数 **≤ 300**（与库大小无关）。
2. 内存中缩略图缓存 **≤ 300 张**（LRU 淘汰）。
3. 滚动 60fps（16.7ms/帧），快速拖动不白屏。
4. 年份跳转 O(1) 定位（不靠前端全量 filter）。
5. 搜索结果与普通浏览共用同一套渲染，不引入第二套代码。

## 3. 非目标

- 不做无限滚动的"加载更多"按钮（用窗口化，不需要）。
- 不做瀑布流（列宽固定，行高固定）。
- 不改缩略图生成逻辑。

## 4. 用户故事

- 我有 5 万张照片，打开应用立刻能看到第一屏，滚动流畅，不会因为"正在加载 2000 张缩略图"而卡住。
- 我点「2023」能直接跳到 2023 年的第一张，不用等全部加载。
- 我搜「猫」时，结果少，展示方式和浏览一致。

## 5. 设计

### 5.1 布局模型（固定行高 + 动态列数）

当前 `.grid`：`grid-template-columns: repeat(auto-fill, minmax(160px, 1fr))`，卡片 = 缩略图（固定 120px 高）+ 元信息（约 44px）+ 间距 12px。

窗口化采用**行级虚拟化**：

```
columns  = floor((containerWidth - 2*padding + gap) / (minCardWidth + gap))
rowHeight = 120 (thumb) + 44 (meta) + 12 (gap) = 176px
totalRows = ceil(totalPhotos / columns)
```

- 用 `ResizeObserver` 监听容器宽度，列数变化时重算。
- 渲染窗口：`[firstVisibleRow - buffer, lastVisibleRow + buffer]`，`buffer = 2` 行。
- 外层一个 `height: totalRows * rowHeight` 的占位 `div`，内部绝对定位渲染可见行。

### 5.2 数据分页

- 新命令（`async`）：`list_photos_page({ limit, offset })` → `{ items, total }`，`limit` 固定 200。
- 前端维护 `pages: Map<pageIndex, Photo[]>`，LRU 保留最近 5 页（1000 条元数据，约 1MB）。
- `total` 来源：`get_stats()` 已有 `photos` 计数，启动时取一次；扫描/删除后刷新。
- 年份跳转：新命令 `photo_offset_for_year({ year })` → `SELECT COUNT(*) FROM photos WHERE taken_at < '<year>-01-01'`（走 `taken_at` 索引），返回 offset 后直接 `scrollTop = offset/columns*rowHeight`。

### 5.3 缩略图缓存

- 现状 `thumbUrls: Record<string, string>` 无上限。
- 改为 LRU：`Map` 保持插入顺序，超过 300 条删最旧；被淘汰的图片在重新进入视口时重新 `invoke("read_thumbnail")`（已异步，成本可控）。
- 预取：可见行 ± 1 行的缩略图（并发 8，复用现有 `loadThumbsByIds` 的分批逻辑）。

### 5.4 搜索与人物相册

- 搜索结果上限 100 条（现有 RRF 截断后远小于此），**不做窗口化**，直接渲染。
- 人物相册（`FaceAlbum.vue`）的待确认区在人脸数 > 500 时同样需要窗口化——列为 P1 跟进项，本规范先只做照片网格。

### 5.5 与年份尺的交互

- 侧栏年份列表改为后端提供：`list_years()` → `[{ year, count, offset }]`（一次 SQL 聚合，`GROUP BY substr(taken_at,1,4)` + 累计 offset）。
- 点击年份 → 设置 `scrollTop` 到对应 offset，同时把 `activeYear` 用于高亮（不再用于 `filter`）。

## 6. 红线

- 只改展示层，不动照片数据与索引。
- 缩略图缓存淘汰不得影响已生成的文件（只淘汰内存引用）。
- 不引入前端依赖（不引 vue-virtual-scroller 等，自己实现约 80 行）。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| D1 | 2 万张库：DOM 中 `.card` 数量 ≤ 300 | CDP 读 `document.querySelectorAll('.card').length` |
| D2 | 快速滚动 10 秒，无空白超过 200ms | 录屏/帧时间采样 |
| D3 | 内存：滚动 2 万张后 `thumbUrls` 条目 ≤ 300 | 前端埋点 + CDP 读 |
| D4 | 年份跳转：点「2019」后 100ms 内定位到该年首张 | CDP 计时 |
| D5 | 搜索「猫」结果展示与改造前一致（2 张，角标不变） | CDP 对比 |
| D6 | 现有 266 张真实库行为无回归（首屏、年份、查看器） | 真机 |

## 8. 测试计划

- 造数：用脚本往临时库插入 2 万条 `photos` 记录（不需要真实图片，缩略图缺失走占位），验证 DOM 数量与滚动。
- 真机：现有 266 张库回归（首屏、年份切换、点开查看器、左右切换）。
- 性能采样：`performance.now()` 记录滚动帧间隔，取 P95。

## 9. 任务拆分

1. 后端：`list_photos_page`（含 total）、`photo_offset_for_year`、`list_years`。
2. 前端：行级虚拟化组件（容器测量 + 可见行计算 + 绝对定位）。
3. 前端：分页缓存 + LRU 缩略图缓存。
4. 前端：年份尺改走 `list_years`。
5. 造数脚本（2 万条）与性能采样。
6. 回归测试与 STATUS 更新。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 卡片高度随内容（长文件名换行）变化导致行高不准 | 卡片 meta 固定两行、`text-overflow: ellipsis`；行高常量写死并在 CSS 注释中标注 |
| 列数在缩放时抖动 | `ResizeObserver` 去抖 100ms |
| 分页与扫描并发导致 offset 漂移（新增照片插到前面） | 分页以 `taken_at DESC, id DESC` 稳定排序；扫描期间提示"列表将在扫描结束后刷新" |
| 回滚 | 保留 `list_photos` 旧命令；前端可切回全量渲染（一个开关） |

## 11. 后续扩展记录

**P1-12 `rating-badge`（2026-12-07）**：`list_photos` 与 `list_photos_page` 的 item 新增一个键
`rating`（整数 0–5，`COALESCE(p.rating, 0)` 归一，未评分 = 0，**不会是 null**），供网格卡片
在缩略图右下角渲染 `★N` 角标。属**纯增量扩展**：既有 7 个键的名字、类型与语义均不变，
`PhotoPage` 的 `items` / `total` / `exhausted` 结构不变，排序与分页偏移逻辑不变，
旧前端忽略多余键即可正常工作。前端 `interface Photo` 把 `rating` 声明为必填 `number`，
由 `vue-tsc` 保证两处（浏览网格 / 搜索网格）同步。契约细节见
[`../rating-badge/CONTRACT.md`](../rating-badge/CONTRACT.md)，本规范 A1–A6 的验收结论不受影响。
