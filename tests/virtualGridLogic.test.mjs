// P1-14：虚拟网格判定自动化（TC-D1/D3/D4 的计算部分）。
// 运行：node --experimental-strip-types --test tests/virtualGridLogic.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import {
  gridColumns,
  gridRowHeight,
  gridTotalRows,
  gridTotalHeight,
  visibleRowRange,
  renderedCardCount,
  scrollTopForIndex,
  thumbEvictions,
} from "../src/virtualGridLogic.ts";
import { LruCache } from "../src/lruCache.ts";

console.log("virtualGridLogic — 虚拟滚动真机用例判定自动化");

test("TC-W1a D1：1440×900 / 2 万条渲染卡片 ≤300、总高 >100000", () => {
  const columns = gridColumns(1240);
  assert.equal(columns, 7, "1440 窗口扣除侧栏后 contentW=1240 应为 7 列");
  assert.equal(gridRowHeight(), 184);
  const rows = gridTotalRows(20000, columns);
  assert.equal(rows, 2858);
  assert.ok(gridTotalHeight(rows) > 100000, "2 万条占位高度必须远超 100000");

  let maxCards = 0;
  for (const top of [0, 184, 5000, 100000, 525860]) {
    const range = visibleRowRange(top, 900, rows);
    assert.ok(range.firstRow >= 0);
    assert.ok(range.lastRow < rows);
    const cards = renderedCardCount(20000, columns, range);
    maxCards = Math.max(maxCards, cards);
    assert.ok(cards > 0, `scrollTop=${top} 不应渲染空白`);
    assert.ok(cards <= 300, `scrollTop=${top} 渲染 ${cards} 张卡，超过 D1 上限 300`);
  }
  assert.ok(maxCards <= 100, `实际窗口约 ${maxCards} 张卡，应远小于 300`);
});

test("TC-W1b 边界：0 条 / 单行 / 末行 / 窄屏不越界", () => {
  assert.equal(gridTotalRows(0, 7), 0);
  assert.equal(gridTotalHeight(0), 0);
  const empty = visibleRowRange(0, 900, 0);
  assert.equal(renderedCardCount(0, 7, empty), 0);
  for (const total of [1, 6, 7]) {
    const rows = gridTotalRows(total, 7);
    const range = visibleRowRange(0, 900, rows);
    assert.equal(range.firstRow, 0);
    assert.equal(range.lastRow, 0);
    assert.equal(renderedCardCount(total, 7, range), total);
  }
  // 最后一页只渲染剩余项，不为 null 占位计满列
  const last = visibleRowRange(525860, 900, 2858);
  assert.equal(last.lastRow, 2857);
  // buffer=2 会带出前两行：7 + 7 + 末行 1 = 15
  assert.equal(renderedCardCount(20000, 7, last), 15);
});

test("TC-W1c 窄屏/非法宽度列数兜底为 1", () => {
  for (const w of [0, -100, 10, NaN, Infinity]) {
    assert.equal(gridColumns(w), 1);
  }
  assert.equal(gridColumns(172), 1);
  assert.equal(gridColumns(344), 1, "344 宽仍不足两列");
  assert.equal(gridColumns(400), 2);
});

test("TC-W2a D3：400 次 set 后渲染源与 LRU 都被钳到 300", () => {
  const lru = new LruCache(300);
  const urls = {};
  for (let i = 0; i < 400; i++) {
    const id = `p${i}`;
    const evicted = thumbEvictions(lru, id);
    lru.set(id, `u${i}`);
    for (const k of evicted) delete urls[k];
    urls[id] = `u${i}`;
  }
  assert.equal(lru.size, 300, "LRU 容量必须为 300");
  assert.equal(Object.keys(urls).length, 300, "thumbUrls 渲染源必须同步淘汰，不能无限增长");
  for (let i = 0; i < 100; i++) {
    assert.ok(!(Object.hasOwn(urls, `p${i}`)), `最早插入的 p${i} 应从渲染源删除`);
  }
  assert.ok(Object.hasOwn(urls, "p399"), "最新插入的项必须保留");
});

test("TC-W2b 已存在的 id 提升为最新，不产生淘汰；后续淘汰最旧而非热点", () => {
  const lru = new LruCache(3);
  for (const id of ["a", "b", "c"]) {
    assert.deepEqual(thumbEvictions(lru, id, 3), []);
    lru.set(id, id);
  }
  assert.deepEqual(thumbEvictions(lru, "a", 3), [], "命中不淘汰");
  lru.set("a", "a");
  assert.deepEqual(thumbEvictions(lru, "d", 3), ["b"], "被淘汰的应是 b，不是刚保鲜的 a");
  lru.set("d", "d");
  assert.equal(lru.has("a"), true);
  assert.equal(lru.has("b"), false);
});

test("TC-W2c 异常超容量一次钳回上限", () => {
  const fake = {
    size: 350,
    has: () => false,
    oldest: (n) => Array.from({ length: n }, (_, i) => `k${i}`),
  };
  const evicted = thumbEvictions(fake, "new", 300);
  assert.equal(evicted.length, 51);
  assert.deepEqual(evicted.slice(0, 2), ["k0", "k1"]);
});

test("TC-W3a D4：年份 offset→scrollTop 行边界正确", () => {
  assert.equal(scrollTopForIndex(0, 7), 0);
  assert.equal(scrollTopForIndex(6, 7), 0);
  assert.equal(scrollTopForIndex(7, 7), 184);
  assert.equal(scrollTopForIndex(14, 7), 368);
  assert.equal(scrollTopForIndex(-5, 7), 0);
  assert.equal(scrollTopForIndex(NaN, 7), 0);
});

test("TC-W3b D4：2 万条中某年 offset 落在首行，首行即该年", () => {
  const offset = 3000;
  const columns = 7;
  const top = scrollTopForIndex(offset, columns);
  assert.equal(top, 428 * 184);
  const rowStart = Math.floor(offset / columns) * columns;
  assert.ok(rowStart <= offset && offset < rowStart + columns, "offset 必须落在该行内");
  const range = visibleRowRange(top, 900, gridTotalRows(20000, columns));
  assert.equal(range.firstRow, 426, "buffer 上方的行也应渲染");
  assert.ok(range.lastRow >= 428, "目标行必须在渲染窗口内");
});
