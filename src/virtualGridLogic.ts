/**
 * 虚拟网格的纯判定逻辑（P1-14）。
 *
 * 这些计算原本嵌在 PhotoGrid.vue 的 <script setup> 与 App.vue 的缓存写入路径里，
 * 只能靠 CDP 打开真机窗口数 DOM 才能验证，且缩略图淘汰还有永假分支的泄漏缺陷。
 * 抽成无 Vue 依赖的 .ts 后，node:test 直接覆盖 D1/D3/D4 的判定，
 * 组件与 App 只做薄调用，避免"测试里另写一套算法"。
 */

/** 与 PhotoGrid.vue 的 CSS 变量默认值同源（readLayoutVars 仍从 CSS 读取实际值）。 */
export const DEFAULT_LAYOUT = { cardH: 172, gap: 12, padX: 24, minW: 160 } as const;
export type GridLayout = { cardH: number; gap: number; padX: number; minW: number };
export type RowRange = { firstRow: number; lastRow: number };

/** 列数：max(1, floor((w - 2*padX + gap) / (minW + gap)))；w<=0 兜底 1。 */
export function gridColumns(contentW: number, l: GridLayout = DEFAULT_LAYOUT): number {
  if (!Number.isFinite(contentW) || contentW <= 0) return 1;
  const c = Math.floor((contentW - 2 * l.padX + l.gap) / (l.minW + l.gap));
  return Math.max(1, c);
}

/** 行高 = 卡片高 + 间距（默认 184）。 */
export function gridRowHeight(l: GridLayout = DEFAULT_LAYOUT): number {
  return l.cardH + l.gap;
}

/** 总行数；0 条或非法列数返回 0。 */
export function gridTotalRows(total: number, columns: number): number {
  if (!Number.isFinite(total) || total <= 0 || columns <= 0) return 0;
  return Math.ceil(total / columns);
}

/** 占位总高 = 行数 * 行高 - 最后一行多余的 gap；0 行时为 0。 */
export function gridTotalHeight(totalRows: number, l: GridLayout = DEFAULT_LAYOUT): number {
  if (totalRows <= 0) return 0;
  return Math.max(0, totalRows * gridRowHeight(l) - l.gap);
}

/** 渲染窗口（含上下 buffer 行），与 P0-4 的 firstRow/lastRow 逐字等价。 */
export function visibleRowRange(
  scrollTop: number,
  viewportH: number,
  totalRows: number,
  l: GridLayout = DEFAULT_LAYOUT,
  buffer = 2
): RowRange {
  const rowH = gridRowHeight(l);
  const top = Number.isFinite(scrollTop) ? Math.max(0, scrollTop) : 0;
  const view = Number.isFinite(viewportH) ? Math.max(0, viewportH) : 0;
  return {
    firstRow: Math.max(0, Math.floor(top / rowH) - buffer),
    lastRow: Math.min(totalRows - 1, Math.floor((top + view) / rowH) + buffer),
  };
}

/** 渲染窗口内实际卡片数（含 null 占位），末行只算剩余项。 */
export function renderedCardCount(total: number, columns: number, range: RowRange): number {
  if (columns <= 0 || total <= 0 || range.lastRow < range.firstRow) return 0;
  let count = 0;
  for (let r = range.firstRow; r <= range.lastRow; r++) {
    count += Math.min(columns, Math.max(0, total - r * columns));
  }
  return count;
}

/** 第 index 张照片所在行的 scrollTop（年份跳转定位，DESIGN §5.2）。 */
export function scrollTopForIndex(index: number, columns: number, l: GridLayout = DEFAULT_LAYOUT): number {
  if (!Number.isFinite(index) || columns <= 0) return 0;
  const row = Math.max(0, Math.floor(index / columns));
  return row * gridRowHeight(l);
}

/** LruCache 的最小接口；真实 `LruCache` 天然满足。 */
export interface ThumbLruLike {
  readonly size: number;
  has(key: string): boolean;
  oldest(count: number): string[];
}

/**
 * 本次 `set(id)` 之后必须从渲染源 thumbUrls 删除的 key。
 *
 * 关键：`LruCache.set` 内部已把 size 钳到 capacity，所以必须在 **set 之前**
 * 计算淘汰量；原实现写在 set 之后判 `size > 300`，恒为假，导致渲染源无限增长。
 * 命中已有 id 时 set 只把它提升为最新、size 不变，不产生淘汰。
 */
export function thumbEvictions(lru: ThumbLruLike, id: string, capacity = 300): string[] {
  const after = lru.size + (lru.has(id) ? 0 : 1);
  const count = Math.max(0, after - capacity);
  if (count === 0) return [];
  // 命中的 id 会被提升到最新，不会出现在 oldest 里；保险起见排除。
  return lru.oldest(count).filter((k) => k !== id);
}
