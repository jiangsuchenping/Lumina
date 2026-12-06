// P1-9 标签 UI 纯逻辑测试（验收 P1 / P2 / P4 / P5）。
// 运行：npm run test:tag
import test from "node:test";
import assert from "node:assert/strict";
import {
  normalizeTagName,
  validateTagName,
  sortTags,
  diffTagSelection,
  canSaveTagSelection,
  deleteTagLines,
  tagKindLabel,
} from "../src/tagLogic.ts";

const t = (id, name, photoCount, kind = "manual") => ({
  id,
  name,
  kind,
  color: null,
  photoCount,
});

// ---------- P2：归一化与校验 ----------

test("TC-P2a normalizeTagName 去前后空白并折叠内部连续空白", () => {
  assert.equal(normalizeTagName("  海边  "), "海边");
  assert.equal(normalizeTagName("海边   旅行"), "海边 旅行");
  assert.equal(normalizeTagName("   "), null);
  assert.equal(normalizeTagName(""), null);
});

test("TC-P2b 空名与重名被拒，重命名排除自身", () => {
  const tags = [t("t1", "海边", 3), t("t2", "旅行", 1)];

  assert.equal(validateTagName("   ", tags), "标签名不能为空");
  assert.equal(validateTagName("海边", tags), "标签「海边」已存在");
  // 前后空格归一化后仍判重名
  assert.equal(validateTagName("  海边 ", tags), "标签「海边」已存在");
  // 重命名自己：不算重名
  assert.equal(validateTagName("海边", tags, "t1"), null);
  // 新名字不冲突
  assert.equal(validateTagName("海滩", tags), null);
});

test("TC-P2c 重名判定大小写敏感（与后端 UNIQUE 一致）", () => {
  const tags = [t("t1", "Tag", 1)];
  assert.equal(validateTagName("tag", tags), null);
  assert.equal(validateTagName("Tag", tags), "标签「Tag」已存在");
});

// ---------- P1：排序 ----------

test("TC-P1a sortTags 照片数降序 → 名称 → id，且不改入参", () => {
  const input = [t("c", "家人", 2), t("a", "海边", 9), t("b", "旅行", 2)];
  const sorted = sortTags(input);

  assert.deepEqual(
    sorted.map((x) => x.id),
    // 照片数相同（2）时按中文名称排序：家(jiā) 在 旅(lǚ) 之前
    ["a", "c", "b"],
  );
  // 入参数组顺序不变（纯函数）
  assert.deepEqual(
    input.map((x) => x.id),
    ["c", "a", "b"],
  );

  // 同数同名时按 id 稳定
  const tie = sortTags([t("z", "同名", 1), t("y", "同名", 1)]);
  assert.deepEqual(
    tie.map((x) => x.id),
    ["y", "z"],
  );
});

// ---------- P5：勾选差异 ----------

test("TC-P5a diffTagSelection 只返回变化项且保持入参顺序", () => {
  assert.deepEqual(diffTagSelection(["a", "b"], ["b", "c"]), {
    toAdd: ["c"],
    toRemove: ["a"],
  });
  assert.deepEqual(diffTagSelection([], ["x", "y"]), {
    toAdd: ["x", "y"],
    toRemove: [],
  });
  assert.deepEqual(diffTagSelection(["a"], []), { toAdd: [], toRemove: ["a"] });
  assert.deepEqual(diffTagSelection(["a", "b"], ["a", "b"]), {
    toAdd: [],
    toRemove: [],
  });
});

test("TC-P5b 无差异时保存按钮禁用", () => {
  assert.equal(canSaveTagSelection(["a"], ["a"]), false);
  assert.equal(canSaveTagSelection([], []), false);
  assert.equal(canSaveTagSelection(["a"], ["a", "b"]), true);
  assert.equal(canSaveTagSelection(["a"], []), true);
});

// ---------- P4：删除确认文案 ----------

test("TC-P4a 删除文案含标签名、关联数与「原图不受影响」", () => {
  const lines = deleteTagLines(t("t1", "海边", 12)).join("\n");
  assert.ok(lines.includes("海边"));
  assert.ok(lines.includes("12"));
  assert.ok(lines.includes("原图不受影响"));
  assert.ok(lines.includes("不可撤销"));

  // 0 关联时不提「移除关联」，但仍提示原图/标签行为
  const empty = deleteTagLines(t("t2", "空标签", 0)).join("\n");
  assert.ok(empty.includes("空标签"));
  assert.ok(!empty.includes("移除这些照片"));
});

// ---------- 徽标文案 ----------

test("tagKindLabel 中英映射稳定", () => {
  assert.equal(tagKindLabel("manual"), "人工");
  assert.equal(tagKindLabel("auto"), "自动");
});
