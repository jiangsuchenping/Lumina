# CONTRACT · 虚拟滚动真机用例自动化（P1-14）

> 上游：[`../virtual-scroll-and-paging/CONTRACT.md`](../virtual-scroll-and-paging/CONTRACT.md)。本模块**不改动**任何既有命令与序列化契约。

## 1. 既有契约（保持不变）

- `list_photos_page` 返回 `{ items, total, exhausted }`，排序 `taken_at DESC, id DESC`。
- `list_years` 返回 `{ year, count, offset }[]`，按年份降序，末项 `offset + count == total`。
- `photo_offset_for_year(year)` 返回 `{ offset, exists }`，越界年份报错。
- `Photo` / `PhotoPage` / `YearBucket` / `YearOffset` 的 JSON 键名与 `hardening.rs` 快照逐字一致。

## 2. 新增的纯函数契约（仅前端内部）

`src/virtualGridLogic.ts` 导出：

| 符号 | 签名 | 语义 |
|---|---|---|
| `DEFAULT_LAYOUT` | `{cardH:172,gap:12,padX:24,minW:160}` | 与 `PhotoGrid.vue` CSS 变量默认值同源 |
| `gridColumns` | `(contentW:number, layout?) => number` | `max(1, floor((w-2*padX+gap)/(minW+gap)))`，w≤0 返回 1 |
| `gridRowHeight` | `(layout?) => number` | `cardH + gap`（默认 184） |
| `gridTotalRows` | `(total, columns) => number` | `ceil(total/columns)` |
| `gridTotalHeight` | `(totalRows, layout?) => number` | `max(0, rows*rowHeight - gap)` |
| `visibleRowRange` | `(scrollTop, viewportH, totalRows, layout?, buffer?) => {firstRow,lastRow}` | 与 P0-4 `firstRow`/`lastRow` 逐字等价 |
| `renderedCardCount` | `(total, columns, range) => number` | 渲染窗口内卡片数上界（含 null 占位） |
| `scrollTopForIndex` | `(index, columns, layout?) => number` | `max(0,floor(index/columns))*rowHeight` |
| `thumbEvictions` | `(lru:ThumbLruLike, id:string, capacity=300) => string[]` | 本次 set 后须从渲染源删除的 key |

`ThumbLruLike` 只需 `size` / `has(key)` / `oldest(count)`，`LruCache` 天然满足。

## 3. 缓存上限判定

| 场景 | `thumbEvictions` | set 后 `thumbUrls` 数量 |
|---|---|---|
| `size=299`、新 id | `[]` | 300 |
| `size=300`、新 id | `[最旧 1 个]` | 300 |
| `size=300`、已存在 id | `[]`（提升为最新，size 不变） | 300 |
| `size=350`（异常态）、新 id | `[最旧 51 个]` | 300 |

## 4. 调试接口

- dev 构建：`window.__debugCacheSize()` 返回 `thumbLru.size`（TESTPLAN §4.4 的 CDP 脚本使用）。
- 发布构建：该挂载被 `import.meta.env.DEV` 分支移除，不暴露内部状态。

## 5. 量级测试约定

- 2 万条用 TESTPLAN §3.1 的递归 SQL，在**内存库**造数，不写 files/thumbnails。
- 分页以 `limit=500` 连续取 40 页；断言 20000 个 id 无重无漏。
- 耗时断言只做宽松上界（5 秒），防止慢机器误报；精确数值写入完成记录但不当断言。
