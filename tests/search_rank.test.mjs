// searchRank.ts 的单测：用真实库实测到的分数序列（264 张，CN-CLIP v2）验证
// 「该保留几张」的判定。
//
// 运行：node --experimental-strip-types tests/search_rank.test.mjs
// （Node 22 的类型剥离，无需额外构建依赖）

import assert from "node:assert/strict";
import { kneeCut, KNEE_MIN_GAP, WEAK_FALLBACK } from "../src/searchRank.ts";

let passed = 0;
function check(name, fn) {
  fn();
  passed++;
  console.log(`  ✓ ${name}`);
}

// 以下数组均为实测余弦（降序，取自真实库查询结果）
const MEASURED = {
  猫: [0.3972, 0.3748, 0.3726, 0.3668, 0.3667, 0.365, 0.3612, 0.3603, 0.3596, 0.3596, 0.3594, 0.3577],
  狗: [0.3649, 0.3642, 0.3619, 0.3614, 0.361, 0.3588, 0.3564, 0.3561, 0.3544, 0.3541, 0.3533, 0.3528],
  海边日落: [0.4505, 0.4403, 0.4368, 0.4349, 0.4344, 0.4292, 0.4283, 0.4256, 0.4207, 0.4117, 0.411, 0.3897],
  表格: [0.4066, 0.4025, 0.3934, 0.3759, 0.373, 0.3711, 0.3699, 0.3697, 0.3685, 0.3671, 0.367, 0.366],
  身份证: [0.43, 0.4291, 0.4262, 0.3929, 0.3896, 0.3885, 0.3779, 0.3742, 0.374, 0.3698, 0.3645, 0.3628],
  成绩单: [0.445, 0.4105, 0.4104, 0.4075, 0.4063, 0.4061, 0.4047, 0.403, 0.4029, 0.4003, 0.3995, 0.3952],
  风景: [0.4154, 0.4143, 0.4142, 0.4141, 0.41, 0.4095, 0.4089, 0.4084, 0.4067, 0.4062, 0.4055, 0.4026],
};

console.log("kneeCut — 真实查询判定");

// 有断崖：在断崖处截断，尾部噪声全部丢弃
check("「猫」只保留 1 张（唯一的猫），不返回 23 张噪声", () => {
  const r = kneeCut(MEASURED.猫);
  assert.equal(r.weak, false);
  assert.equal(r.count, 1);
  assert.equal(r.at, 0);
});

check("「成绩单」只保留 1 张", () => {
  const r = kneeCut(MEASURED.成绩单);
  assert.equal(r.weak, false);
  assert.equal(r.count, 1);
});

check("「身份证」保留 3 张（断崖在第 3→4 名）", () => {
  const r = kneeCut(MEASURED.身份证);
  assert.equal(r.weak, false);
  assert.equal(r.count, 3);
  assert.equal(r.at, 2);
});

check("「表格」保留 3 张", () => {
  const r = kneeCut(MEASURED.表格);
  assert.equal(r.weak, false);
  assert.equal(r.count, 3);
});

check("「海边日落」保留 11 张（大量同类照片，断崖靠后）", () => {
  const r = kneeCut(MEASURED.海边日落);
  assert.equal(r.weak, false);
  assert.equal(r.count, 11);
  assert.equal(r.at, 10);
});

// 无断崖：不硬切，退化为少量弱相关
check("「狗」（库里没有）无断崖 → 弱相关兜底，不伪装成匹配", () => {
  const r = kneeCut(MEASURED.狗);
  assert.equal(r.weak, true);
  assert.equal(r.count, WEAK_FALLBACK);
  assert.ok(r.gap < KNEE_MIN_GAP);
});

check("「风景」无清晰边界 → 弱相关兜底", () => {
  const r = kneeCut(MEASURED.风景);
  assert.equal(r.weak, true);
  assert.equal(r.count, WEAK_FALLBACK);
});

console.log("kneeCut — 边界情况");

check("空结果 → 0 张", () => {
  assert.deepEqual(kneeCut([]), { count: 0, weak: false, gap: 0, at: -1 });
});

check("只有 1 条 → 保留 1 条，不判弱相关", () => {
  assert.deepEqual(kneeCut([0.33]), { count: 1, weak: false, gap: 0, at: -1 });
});

check("结果数少于兜底上限时不会超出实际条数", () => {
  const r = kneeCut([0.33, 0.331, 0.332]); // 升序不是合法输入，但不应越界
  assert.ok(r.count <= 3);
});

check("断崖恰好等于阈值时视为有效断崖（>= 而非 >）", () => {
  const r = kneeCut([0.4, 0.4 - KNEE_MIN_GAP, 0.4 - KNEE_MIN_GAP - 0.001]);
  assert.equal(r.weak, false);
  assert.equal(r.count, 1);
});

check("只在前 20 名内找断崖（第 21 名之后的间隙不算）", () => {
  const scores = [];
  for (let i = 0; i < 40; i++) scores.push(0.4 - i * 0.001);
  // 人为在 25→26 名之间制造大间隙
  for (let i = 25; i < 40; i++) scores[i] -= 0.05;
  const r = kneeCut(scores);
  assert.equal(r.weak, true); // 窗口内没有断崖
});

console.log(`\n全部通过：${passed} 项`);
