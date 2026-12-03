// P1-7 去重前端纯逻辑测试（验收 M2 / TC-M1a、M2a、M2b）。
// 运行：node --test tests/dedupeLogic.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import {
  buildApplyInput,
  buildSimilarApplyInput,
  paginate,
  pageCount,
  visiblePhotoIds,
  GROUP_PAGE_SIZE,
  FILE_PAGE_SIZE,
} from "../src/dedupeLogic.ts";

const exactGroup = {
  contentHash: "abc123",
  photoId: "p1",
  name: "IMG_001.jpg",
  paths: ["C:/a/IMG_001.jpg", "C:/b/IMG_001.jpg", "C:/c/IMG_001.jpg"],
  files: [
    { fileId: "f1", path: "C:/a/IMG_001.jpg" },
    { fileId: "f2", path: "C:/b/IMG_001.jpg" },
    { fileId: "f3", path: "C:/c/IMG_001.jpg" },
  ],
  count: 3,
};

const similarGroup = {
  photoId: "p10",
  name: "beach.jpg",
  path: "C:/a/beach.jpg",
  matches: [
    { photoId: "p11", name: "beach2.jpg", path: "C:/a/beach2.jpg", distance: 4 },
    { photoId: "p12", name: "beach3.jpg", path: "C:/a/beach3.jpg", distance: 7 },
  ],
};

// ---------- TC-M2a：exact 只生成 fileId ----------

test("exact apply 只含 fileId，0 个 photoId 字段", () => {
  const input = buildApplyInput(exactGroup, "f1");
  assert.ok(input, "选中保留项后应能构造入参");
  assert.equal(input.kind, "exact");
  assert.equal(input.groupKey, "exact:abc123");
  assert.equal(input.keepFileId, "f1");
  assert.equal(input.keepPhotoId, undefined, "exact 不得出现 keepPhotoId");
  assert.equal(input.removePhotoIds.length, 0, "removePhotoIds 必须为空数组");
  assert.deepEqual(input.removeFileIds, ["f2", "f3"]);
  assert.equal(input.confirm, true, "confirm 必须为 true（只在确认回调调用）");
});

test("exact 保留项不会进入 remove 列表", () => {
  const input = buildApplyInput(exactGroup, "f2");
  assert.deepEqual(input.removeFileIds, ["f1", "f3"]);
  assert.ok(!input.removeFileIds.includes("f2"), "保留的 f2 不能被移除");
});

// ---------- TC-M2b：similar 只生成 photoId，groupKey 含 threshold ----------

test("similar apply 只含 photoId，groupKey 带加载时的 threshold", () => {
  const input = buildSimilarApplyInput(similarGroup, 6, "p10");
  assert.ok(input);
  assert.equal(input.kind, "similar");
  assert.equal(input.groupKey, "similar:v1:6:p10", "groupKey 必须含 threshold=6");
  assert.equal(input.keepPhotoId, "p10");
  assert.equal(input.keepFileId, undefined, "similar 不得出现 keepFileId");
  assert.equal(input.removeFileIds.length, 0, "removeFileIds 必须为空数组");
  assert.deepEqual(input.removePhotoIds, ["p11", "p12"]);
  assert.equal(input.confirm, true);
});

test("similar threshold 不同则 groupKey 不同（禁止默认猜 8）", () => {
  const a = buildSimilarApplyInput(similarGroup, 4, "p10");
  const b = buildSimilarApplyInput(similarGroup, 12, "p10");
  assert.notEqual(a.groupKey, b.groupKey);
  assert.match(a.groupKey, /:4:/);
  assert.match(b.groupKey, /:12:/);
});

test("similar 保留匹配项时组头进 remove 列表", () => {
  const input = buildSimilarApplyInput(similarGroup, 8, "p11");
  assert.ok(input);
  assert.equal(input.keepPhotoId, "p11");
  assert.ok(!input.removePhotoIds.includes("p11"));
  assert.deepEqual(input.removePhotoIds.sort(), ["p10", "p12"]);
});

// ---------- 空选择 / 非法选择 → null（组件置 disabled） ----------

test("未选保留项返回 null（按钮禁用）", () => {
  assert.equal(buildApplyInput(exactGroup, null), null);
  assert.equal(buildApplyInput(exactGroup, ""), null);
  assert.equal(buildSimilarApplyInput(similarGroup, 8, null), null);
  assert.equal(buildSimilarApplyInput(similarGroup, 8, undefined), null);
});

test("保留项不在组内返回 null（组已变化，拒绝构造）", () => {
  assert.equal(buildApplyInput(exactGroup, "f999"), null);
  assert.equal(buildSimilarApplyInput(similarGroup, 8, "p999"), null);
});

// ---------- 分页不越界（TC-M1a） ----------

test("paginate 切片不越界且页码收敛", () => {
  const items = Array.from({ length: 45 }, (_, i) => i);
  assert.deepEqual(paginate(items, 0, 20), items.slice(0, 20));
  assert.deepEqual(paginate(items, 2, 20), items.slice(40, 45), "最后一页只到 45");
  assert.equal(paginate(items, 99, 20).length, 5, "超界页收敛到最后一页");
  assert.deepEqual(paginate(items, -3, 20), items.slice(0, 20), "负页码收敛到第 0 页");
  assert.deepEqual(paginate([], 0, 20), [], "空列表返回空");
  assert.equal(paginate(items, 0, 0).length, 0, "非法 pageSize 返回空不抛错");
});

test("pageCount 至少 1 页", () => {
  assert.equal(pageCount(0, GROUP_PAGE_SIZE), 1);
  assert.equal(pageCount(45, GROUP_PAGE_SIZE), 3);
  assert.equal(pageCount(50, FILE_PAGE_SIZE), 1);
  assert.equal(pageCount(51, FILE_PAGE_SIZE), 2);
});

// ---------- 可见项缩略图收集（TC-M1a） ----------

test("visiblePhotoIds 只收集给定组的 photoId 并去重", () => {
  const page = [exactGroup, { ...exactGroup, photoId: "p1" }, { ...exactGroup, photoId: "p2" }];
  assert.deepEqual(visiblePhotoIds(page), ["p1", "p2"]);
  assert.deepEqual(visiblePhotoIds([]), []);
});
