// P1-17 主色回填纯逻辑测试（验收 Z1）。
// 运行：npm run test:color-backfill
import test from "node:test";
import assert from "node:assert/strict";
import {
  DEFAULT_LIMIT,
  MAX_LIMIT,
  COLOR_BUCKETS,
  normalizeLimit,
  coveragePct,
  sortedBuckets,
  reportLine,
  backfillLine,
  backfillTitle,
} from "../src/colorBackfillLogic.ts";

const report = (over = {}) => ({
  total: 266,
  withColor: 12,
  remaining: 254,
  byBucket: {},
  ...over,
});
const result = (over = {}) => ({
  processed: 200,
  skipped: 3,
  failed: 0,
  cancelled: false,
  remaining: 54,
  ...over,
});

// ---------- Z1 · limit 校验 ----------

test("TC-Z1a limit 缺省与边界合法", () => {
  assert.equal(DEFAULT_LIMIT, 200);
  assert.equal(MAX_LIMIT, 2000);
  assert.equal(normalizeLimit(null), 200);
  assert.equal(normalizeLimit(undefined), 200);
  assert.equal(normalizeLimit(1), 1);
  assert.equal(normalizeLimit(2000), 2000);
});

test("TC-Z1b 非法 limit 返回 null", () => {
  for (const bad of [0, -1, 2001, 2.5, NaN, Infinity]) {
    assert.equal(normalizeLimit(bad), null, `${bad} 应非法`);
  }
});

// ---------- Z1 · 覆盖率 ----------

test("TC-Z1c coveragePct 正常与异常数据", () => {
  assert.equal(coveragePct(report()), 5); // 12/266 ≈ 4.5 → 5
  assert.equal(coveragePct(report({ total: 0 })), 0);
  assert.equal(coveragePct(report({ total: 100, withColor: 100 })), 100);
  assert.equal(coveragePct(report({ total: 100, withColor: 150 })), 100);
  assert.equal(coveragePct(report({ total: 100, withColor: -3 })), 0);
});

// ---------- Z1 · 色桶排序 ----------

test("TC-Z1d sortedBuckets 降序、同序按名、缺桶补零", () => {
  const rows = sortedBuckets({ green: 9, blue: 3, red: 3 });
  assert.equal(rows.length, COLOR_BUCKETS.length);
  assert.equal(rows.length, 8);
  // 契约第 8 桶必须与 dominant_color.rs BUCKETS 一致（真机 TC-Z2 曾漂移成 gray）
  assert.ok(COLOR_BUCKETS.includes("monochrome"), "第 8 桶应为 monochrome");
  assert.ok(!COLOR_BUCKETS.includes("gray"), "不应存在 gray 桶");
  assert.deepEqual(rows[0], ["green", 9]);
  assert.deepEqual(rows[1], ["blue", 3]);
  assert.deepEqual(rows[2], ["red", 3]);
  // 未出现的桶补 0，且总数守恒
  assert.equal(
    rows.reduce((s, [, n]) => s + n, 0),
    15,
  );
  assert.ok(rows.slice(3).every(([, n]) => n === 0));
});

// ---------- Z1 · 文案 ----------

test("TC-Z1e 报告与结果文案逐字", () => {
  assert.equal(reportLine(report()), "已上色 12 / 266（剩余 254）");
  assert.equal(reportLine(report({ total: 0 })), "暂无照片");
  assert.equal(backfillLine(result()), "处理 200 · 跳过 3 · 失败 0 · 剩余 54");
  assert.equal(
    backfillTitle(result()),
    "回填完成：处理 200 · 跳过 3 · 失败 0 · 剩余 54",
  );
  assert.equal(
    backfillTitle(result({ cancelled: true })),
    "已取消：处理 200 · 跳过 3 · 失败 0 · 剩余 54",
  );
});
