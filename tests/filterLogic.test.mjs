// filterLogic.ts 纯逻辑单测（P1-4，TESTPLAN TC-J7c）。
// 运行：node --experimental-strip-types tests/filterLogic.test.mjs
import assert from "node:assert/strict";
import {
  BUCKET_ZH,
  buildFilterInput,
  emptyDraft,
  filterChips,
  isFilterActive,
  stripChip,
} from "../src/filterLogic.ts";

let passed = 0;
function check(name, fn) {
  fn();
  passed++;
  console.log(`  ✓ ${name}`);
}

console.log("filterLogic — 多维筛选纯逻辑（清空 / 日期 / chips）");

check("空草稿：非筛选态、无 chip、limit/offset 原样透传", () => {
  const d = emptyDraft();
  assert.equal(isFilterActive(d), false);
  assert.deepEqual(filterChips(d), []);
  const input = buildFilterInput(d, 200, 400);
  assert.equal(input.limit, 200);
  assert.equal(input.offset, 400);
  assert.deepEqual(Object.keys(input).sort(), ["limit", "offset"]);
});

check("buildFilterInput：trim + 空串丢弃 + tagIds 去重排序", () => {
  const input = buildFilterInput(
    {
      cameraMake: "  Sony  ",
      cameraModel: "",
      lensModel: "   ",
      colorBucket: "blue",
      tagIds: ["tB", "tA", "tB"],
      takenFrom: "2025-01-02",
      takenTo: "",
    },
    10,
    0
  );
  assert.equal(input.cameraMake, "Sony");
  assert.equal(input.cameraModel, undefined);
  assert.equal(input.lensModel, undefined);
  assert.equal(input.colorBucket, "blue");
  assert.deepEqual(input.tagIds, ["tA", "tB"]);
  assert.equal(input.takenFrom, "2025-01-02");
  assert.equal(input.takenTo, undefined);
});

check("每个条件都进筛选态（含日期、标签、年份）", () => {
  const drafts = [
    { year: 2025, tagIds: [] },
    { cameraMake: "Canon", tagIds: [] },
    { cameraModel: "A7", tagIds: [] },
    { lensModel: "FE 50mm", tagIds: [] },
    { colorBucket: "red", tagIds: [] },
    { tagIds: ["tA"] },
    { takenFrom: "2024-01-01", tagIds: [] },
    { takenTo: "2024-12-31", tagIds: [] },
  ];
  for (const d of drafts) assert.equal(isFilterActive(d), true, JSON.stringify(d));
  // 空白串不算条件
  assert.equal(isFilterActive({ cameraMake: "  ", tagIds: [] }), false);
  assert.equal(isFilterActive(null), false);
  assert.equal(isFilterActive(undefined), false);
});

check("filterChips：中文标签 + 日期 + 每个标签独立 chip", () => {
  const chips = filterChips(
    {
      year: 2025,
      cameraMake: "Sony",
      colorBucket: "blue",
      tagIds: ["tB", "tA"],
      takenFrom: "2025-03-01",
      takenTo: "2025-03-31",
    },
    { tA: "海边", tB: "家人" }
  );
  assert.deepEqual(
    chips.map((c) => c.label),
    [
      "2025 年",
      "相机 Sony",
      "色 蓝",
      "标签 海边",
      "标签 家人",
      "起 2025-03-01",
      "止 2025-03-31",
    ]
  );
  assert.deepEqual(
    chips.map((c) => c.key),
    ["year", "cameraMake", "colorBucket", "tag:tA", "tag:tB", "takenFrom", "takenTo"]
  );
  // 标签名缺失回退 id；色桶名走 BUCKETS 中文表
  const fallback = filterChips({ colorBucket: "purple", tagIds: ["zz"] });
  assert.equal(fallback[0].label, "色 紫");
  assert.equal(fallback[1].label, "标签 zz");
  assert.equal(BUCKET_ZH.monochrome, "黑白");
});

check("stripChip：逐条件移除 + 单标签移除 + 移除后可回到非筛选态", () => {
  const d = {
    year: 2025,
    cameraMake: "Sony",
    colorBucket: "red",
    tagIds: ["tA", "tB"],
    takenFrom: "2025-01-01",
  };
  const noYear = stripChip(d, "year");
  assert.equal(noYear.year, undefined);
  assert.equal(isFilterActive(noYear), true);
  assert.equal(d.year, 2025, "stripChip 不改原对象");

  const noTag = stripChip(d, "tag:tA");
  assert.deepEqual(noTag.tagIds, ["tB"]);
  assert.deepEqual(d.tagIds, ["tA", "tB"]);

  // 逐个剥光 → 非筛选态（= 清空恢复全量的判定路径）
  let cur = d;
  for (const key of ["year", "cameraMake", "colorBucket", "tag:tA", "tag:tB", "takenFrom"]) {
    cur = stripChip(cur, key);
  }
  assert.equal(isFilterActive(cur), false);
  assert.deepEqual(filterChips(cur), []);
});

// ===== P1-11 星级下限（验收 R5）=====

check("TC-R5a buildFilterInput：minRating 只在 1..=5 时写入", () => {
  assert.equal(buildFilterInput({ ...emptyDraft(), minRating: 3 }, 200, 0).minRating, 3);
  for (const bad of [0, 6, -1, 2.5, Number.NaN]) {
    const out = buildFilterInput({ ...emptyDraft(), minRating: bad }, 200, 0);
    assert.equal(out.minRating, undefined, `minRating=${bad} 不应写入`);
  }
});

check("TC-R5b isFilterActive：minRating 计入激活，0/undefined 不计", () => {
  assert.equal(isFilterActive({ ...emptyDraft(), minRating: 4 }), true);
  assert.equal(isFilterActive({ ...emptyDraft(), minRating: 0 }), false);
  assert.equal(isFilterActive({ ...emptyDraft(), minRating: undefined }), false);
  assert.equal(isFilterActive(emptyDraft()), false);
});

check("TC-R5c filterChips：星级 chip 文案与位置（颜色之后、标签之前）", () => {
  const chips = filterChips({ ...emptyDraft(), year: 2024, minRating: 4 });
  assert.deepEqual(chips.map((c) => c.key), ["year", "minRating"]);
  assert.equal(chips[1].label, "≥4 星");

  const withColorAndTag = filterChips({
    ...emptyDraft(),
    colorBucket: "red",
    minRating: 2,
    tagIds: ["tA"],
  });
  assert.deepEqual(withColorAndTag.map((c) => c.key), ["colorBucket", "minRating", "tag:tA"]);
});

check("TC-R5d stripChip：只删星级，其他条件保留，剥光后回到非筛选态", () => {
  const d = { ...emptyDraft(), year: 2024, minRating: 3, tagIds: ["tA"] };
  const next = stripChip(d, "minRating");
  assert.equal(next.minRating, undefined);
  assert.equal(next.year, 2024);
  assert.deepEqual(next.tagIds, ["tA"]);
  assert.equal(d.minRating, 3, "不改原对象");

  const cleared = stripChip(stripChip(stripChip(d, "minRating"), "year"), "tag:tA");
  assert.equal(isFilterActive(cleared), false);
});
