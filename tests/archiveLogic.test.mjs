// archiveLogic.ts 纯逻辑单测（P2-1，TASKS T4.1）。
// 运行：node --experimental-strip-types tests/archiveLogic.test.mjs
import assert from "node:assert/strict";
import {
  emptyRuleForm,
  formatExecResult,
  formatPreviewSummary,
  formatProgress,
  formatUndoResult,
  isValidDate,
  toRulePayload,
  validateRuleForm,
} from "../src/archiveLogic.ts";

let passed = 0;
function check(name, fn) {
  fn();
  passed++;
  console.log(`  ✓ ${name}`);
}

console.log("archiveLogic — 规则归档纯逻辑（校验 / 载荷 / 文案）");

check("空表单：日期与星级合法但名称/目录必填", () => {
  const errs = validateRuleForm(emptyRuleForm());
  assert.deepEqual(errs, ["规则名称不能为空", "归档目标目录无效"]);
});

check("日期校验：格式与真实日历（挡 2024-02-31 / 2025-1-1）", () => {
  assert.equal(isValidDate("2024-05-17"), true);
  assert.equal(isValidDate("2024-02-29"), true); // 闰年
  assert.equal(isValidDate("2023-02-29"), false); // 平年
  assert.equal(isValidDate("2024-02-31"), false);
  assert.equal(isValidDate("2025-1-1"), false);
  assert.equal(isValidDate("garbage"), false);
  assert.equal(isValidDate(""), false);
});

check("from > to → 归档日期范围无效；星级越界 → 0-5", () => {
  const f = { ...emptyRuleForm(), name: "r", targetRoot: "C:/out", takenFrom: "2024-06-01", takenTo: "2024-01-01" };
  assert.deepEqual(validateRuleForm(f), ["归档日期范围无效"]);
  const f2 = { ...emptyRuleForm(), name: "r", targetRoot: "C:/out", minRating: 6 };
  assert.deepEqual(validateRuleForm(f2), ["星级取值范围为 0-5"]);
});

check("合法表单 → 零错误", () => {
  const f = {
    ...emptyRuleForm(),
    name: " 2023 前旧照 ",
    takenFrom: "2023-01-01",
    takenTo: "2023-12-31",
    minRating: 3,
    targetRoot: "D:/archive",
    tagIds: ["t1"],
  };
  assert.deepEqual(validateRuleForm(f), []);
});

check("toRulePayload：trim + 空日期转 null + 标签去重去空", () => {
  const p = toRulePayload(
    { ...emptyRuleForm(), name: " r ", takenFrom: "", targetRoot: " C:/out ", tagIds: ["a", " ", "a", "b"] },
    "id-1",
    "2026-12-04T00:00:00Z",
  );
  assert.equal(p.name, "r");
  assert.equal(p.takenFrom, null);
  assert.equal(p.takenTo, null);
  assert.equal(p.targetRoot, "C:/out");
  assert.deepEqual(p.tagIds, ["a", "b"]);
  assert.equal(p.id, "id-1");
  assert.equal(p.createdAt, "2026-12-04T00:00:00Z");
});

check("结果与进度文案", () => {
  assert.equal(formatProgress(10, 20), "归档中 10/20（50%）");
  assert.equal(formatExecResult({ moved: 3, skipped: 1, failed: 0 }), "归档完成：移动 3 · 跳过 1 · 失败 0");
  assert.equal(formatUndoResult({ restored: 3, skipped: 0, failed: 0 }), "撤销完成：还原 3 · 跳过 0 · 失败 0");
  assert.equal(formatPreviewSummary(0, "C:/out"), "没有匹配的照片");
  assert.equal(formatPreviewSummary(5, "C:/out"), "将归档 5 张到 C:/out");
});

console.log(`archiveLogic — ${passed} passed, 0 failed`);
if (passed !== 6) {
  console.error("用例数不符");
  process.exit(1);
}
