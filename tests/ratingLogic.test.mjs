// P1-10 星级纯逻辑测试（验收 Q3）。
// 运行：npm run test:rating
import test from "node:test";
import assert from "node:assert/strict";
import {
  MAX_RATING,
  clampRating,
  nextRating,
  starStates,
  ratingLabel,
  ratingBadge,
} from "../src/ratingLogic.ts";

// ---------- Q3：点星语义 ----------

test("TC-Q3a 点当前星级清零（toggle）", () => {
  assert.equal(nextRating(3, 3), 0);
  assert.equal(nextRating(5, 5), 0);
  assert.equal(nextRating(1, 1), 0);
  // 未评分时点第一颗是「设为 1」，不是「清零」
  assert.equal(nextRating(0, 1), 1);
});

test("TC-Q3b 点其他星级直接设值", () => {
  assert.equal(nextRating(3, 5), 5);
  assert.equal(nextRating(0, 2), 2);
  assert.equal(nextRating(5, 1), 1);
});

test("TC-Q3c 非法 clicked 不改动当前值", () => {
  assert.equal(nextRating(3, 0), 3);
  assert.equal(nextRating(3, 6), 3);
  assert.equal(nextRating(3, -1), 3);
  assert.equal(nextRating(3, 2.5), 3);
  assert.equal(nextRating(3, Number.NaN), 3);
});

// ---------- 夹取与展示 ----------

test("clampRating 把越界/非数收敛到 0..=5", () => {
  assert.equal(clampRating(0), 0);
  assert.equal(clampRating(5), 5);
  assert.equal(clampRating(-3), 0);
  assert.equal(clampRating(9), 5);
  assert.equal(clampRating(2.4), 2);
  assert.equal(clampRating(2.6), 3);
  assert.equal(clampRating(Number.NaN), 0);
  // 非有限值（NaN / ±Infinity）一律按「未评分」处理，不猜成 5 星
  assert.equal(clampRating(Number.POSITIVE_INFINITY), 0);
});

test("starStates 返回 5 颗且前 rating 颗点亮", () => {
  assert.deepEqual(starStates(0), ["off", "off", "off", "off", "off"]);
  assert.deepEqual(starStates(2), ["on", "on", "off", "off", "off"]);
  assert.deepEqual(starStates(5), ["on", "on", "on", "on", "on"]);
  // 越界按夹取后处理
  assert.deepEqual(starStates(9), ["on", "on", "on", "on", "on"]);
  assert.equal(starStates(3).length, MAX_RATING);
});

test("ratingLabel 中文文案", () => {
  assert.equal(ratingLabel(0), "未评分");
  assert.equal(ratingLabel(1), "1 星");
  assert.equal(ratingLabel(5), "5 星");
});

// ---------- P1-12 S3：网格角标文本 ----------

test("TC-S3a 1–5 星产出 ★N", () => {
  assert.equal(ratingBadge(1), "★1");
  assert.equal(ratingBadge(3), "★3");
  assert.equal(ratingBadge(5), "★5");
});

test("TC-S3b 0 星与 undefined 不渲染（空串）", () => {
  assert.equal(ratingBadge(0), "");
  // 旧后端不返回 rating 字段时是 undefined：应静默不显示，而不是 ★undefined
  assert.equal(ratingBadge(undefined), "");
});

test("TC-S3c 负数与 NaN 收敛为不渲染", () => {
  assert.equal(ratingBadge(-1), "");
  assert.equal(ratingBadge(-99), "");
  assert.equal(ratingBadge(Number.NaN), "");
  assert.equal(ratingBadge(Number.POSITIVE_INFINITY), "");
});

test("TC-S3d 越界脏数据夹到 5，绝不渲染 ★6", () => {
  // 库里若出现 6 星脏数据，宁可显示 ★5 也不要 ★6 或整条角标消失
  assert.equal(ratingBadge(6), "★5");
  assert.equal(ratingBadge(99), "★5");
  assert.equal(ratingBadge(2.6), "★3"); // 四舍五入与 clampRating 一致
});
