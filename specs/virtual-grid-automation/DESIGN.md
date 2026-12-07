# DESIGN · 虚拟滚动真机用例自动化（P1-14）

> 对应 [`SPEC.md`](./SPEC.md) §5。只设计与本模块新增/修改相关的细节。

## 1. 总体思路

与 P1-13 同口径：把每条真机用例拆成「判定逻辑」与「环境动作」。D1/D3/D4 的判定是纯计算，抽 `.ts` 用 node:test 覆盖；D2/D5/D6 依赖真实渲染与画面，保留完整真机步骤。

## 2. 影响面

| 文件 | 改动 |
|---|---|
| `src/virtualGridLogic.ts` | **新增**：网格几何 + 缓存淘汰 + 年份定位纯函数 |
| `src/components/PhotoGrid.vue` | `columns`/`rowHeight`/`totalRows`/`totalHeight`/区间/`scrollToIndex` 改薄调用 |
| `src/App.vue` | 修复 `thumbUrls` 淘汰死代码；dev 下挂 `window.__debugCacheSize` |
| `tests/virtualGridLogic.test.mjs` | **新增**：D1/D3/D4 判定测试 |
| `src-tauri/tests/pagination_scale_e2e.rs` | **新增**：2 万条分页 / 年份 offset 量级测试 |
| `package.json` / `scripts/test-all.sh` | 加 `test:virtual-grid` |
| `specs/virtual-scroll-and-paging/TESTPLAN.md` | §2.2 标注自动化覆盖 |
| `specs/README.md` / `STATUS.md` | 登记 P1-14 |

## 3. 各部分设计

### 3.1 W1 · 网格几何纯函数

`src/virtualGridLogic.ts`：

```ts
export const DEFAULT_LAYOUT = { cardH: 172, gap: 12, padX: 24, minW: 160 } as const;
export type GridLayout = { cardH: number; gap: number; padX: number; minW: number };

export function gridColumns(contentW: number, l: GridLayout = DEFAULT_LAYOUT): number {
  if (contentW <= 0) return 1;
  return Math.max(1, Math.floor((contentW - 2 * l.padX + l.gap) / (l.minW + l.gap)));
}
export function gridRowHeight(l: GridLayout): number { return l.cardH + l.gap; }
export function gridTotalRows(total: number, columns: number): number { return Math.ceil(total / columns); }
export function gridTotalHeight(totalRows: number, l: GridLayout): number {
  return Math.max(0, totalRows * gridRowHeight(l) - l.gap);
}
export function visibleRowRange(scrollTop: number, viewportH: number, totalRows: number, l: GridLayout, buffer = 2) {
  const rowH = gridRowHeight(l);
  // 与 PhotoGrid 一致：scrollTop 为负/clamp 不产生负行号，末行不超过 totalRows-1
  const firstRow = Math.max(0, Math.floor(scrollTop / rowH) - buffer);
  const lastRow = Math.min(totalRows - 1, Math.floor((scrollTop + viewportH) / rowH) + buffer);
  return { firstRow, lastRow };
}
export function renderedCardCount(total: number, columns: number, range): number { ... }
export function scrollTopForIndex(index: number, columns: number, l: GridLayout): number {
  const row = Math.max(0, Math.floor(index / columns));
  return row * gridRowHeight(l);
}
```

`PhotoGrid.vue` 只把 computed 体替换为调用，CSS 变量读取逻辑（`readLayoutVars`）不动。1440 窗口下 `contentW≈1240`、`columns=7`、`viewportH=900`、`buffer=2` → 约 9 行 × 7 列 = 63 张卡，远小于 300；2 万条 `totalHeight≈526000 > 100000`。

### 3.2 W2 · 缩略图缓存泄漏修复

现状（`App.vue:447-451`）：

```ts
thumbLru.set(id, url);
if (thumbLru.size > 300) { ... }   // 永假：set 内部已钳容量
```

改成**在 set 前**算淘汰：

```ts
const evicted = thumbEvictions(thumbLru, id);
thumbLru.set(id, url);
for (const k of evicted) delete thumbUrls.value[k];
```

纯函数：

```ts
export interface ThumbLruLike {
  readonly size: number;
  has(key: string): boolean;
  oldest(count: number): string[];
}
export function thumbEvictions(lru: ThumbLruLike, id: string, capacity = 300): string[] {
  const after = lru.size + (lru.has(id) ? 0 : 1);
  const count = Math.max(0, after - capacity);
  if (count === 0) return [];
  // 命中时 id 会被提升到最新， oldest 不含它；保险排除
  return lru.oldest(count).filter(k => k !== id);
}
```

测试用**真实 `LruCache`**（`src/lruCache.ts`，node 可直接 import）驱动 400 次 set，同步维护 `urls` 渲染源，断言 `Object.keys(urls).length <= 300`、`lru.size <= 300`、最早插入的 100 个 key 已不在渲染源、重复 set 不产生淘汰。

dev 调试接口：`App.vue` 在 `onMounted` 的 dev 分支挂
`(window as Window & { __debugCacheSize?: () => number }).__debugCacheSize = () => thumbLru.size`，
发布构建因 `import.meta.env.DEV` 被 tree-shake 掉。

### 3.3 W3 · 年份定位

`scrollTopForIndex` 与 `PhotoGrid.scrollToIndex` 共用同一实现；测试：

- `index=0/6/7` 在 7 列下分别落 row 0/0/1 → scrollTop 0/0/184
- 20000 条、某年 offset=3000 → row=428 → scrollTop=78752，且该行首 index ≤3000<行尾
- 负数与超大 index 不越界（clamp 到 0 / 末行）

<100ms 的 IPC + 渲染耗时仍留真机。

### 3.4 W4 · 2 万条后端量级测试

新文件 `src-tauri/tests/pagination_scale_e2e.rs`，内存库 + TESTPLAN §3.1 的递归 SQL 造 2 万条（年份 2005–2024）：

- 以 limit=500 连续取 40 页，合并 id 断言 20000 个无重无漏；记录总耗时并断言宽松上界（<5s）。
- `list_years` 返回 20 个年份、每项 `offset+count` 累加到 20000，且与 `photo_offset_for_year` 逐年一致。
- 断言 `taken_at DESC, id DESC` 排序在同年同秒下仍稳定（用 id 兜底）。

### 3.5 W5 · 回填

P0-4 TESTPLAN §2.2 六行加「已自动化覆盖」列，§2.1 追加 P1-14 索引；D2 的帧数据、D5 的截图对比、D6 的 266 张回归保持原样。

## 4. 红线

- 不改 schema、不改命令签名、不引入依赖。
- 纯函数必须与组件共用，禁止测试里复制第二套算法。
- 调试接口仅 dev 构建可见。
