// P1-15：失败面板纯模型测试（TC-B2 徽标/面板文案判定）。
// 运行：node --experimental-strip-types --test tests/failureModel.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import {
  FAILURE_TABS,
  failureBadgeText,
  failurePanelTitle,
  kindLabel,
  countOf,
  shortTime,
  isBenignRetryError,
  DISMISS_CONFIRM_TEXT,
} from "../src/failureModel.ts";

const counts = { embed: 2, ocr: 1, face: 0, faceBackfill: 3, total: 6 };

console.log("failureModel — 失败徽标与面板判定自动化");

test("TC-X1a 状态栏徽标与面板标题逐字匹配", () => {
  assert.equal(failureBadgeText(0), "失败 0");
  assert.equal(failureBadgeText(1), "失败 1");
  assert.equal(failureBadgeText(12), "失败 12");
  assert.equal(failurePanelTitle(1), "处理失败 (1)");
  assert.equal(failurePanelTitle(6), "处理失败 (6)");
});

test("TC-X1b Tab 顺序与 kind 标签逐字匹配", () => {
  assert.deepEqual(
    FAILURE_TABS.map((t) => [t.key, t.label]),
    [
      ["all", "全部"],
      ["embed", "语义索引"],
      ["ocr", "文字识别"],
      ["face", "人脸"],
      ["face_backfill", "人脸补漏"],
    ]
  );
  assert.equal(kindLabel("embed"), "语义索引");
  assert.equal(kindLabel("ocr"), "文字识别");
  assert.equal(kindLabel("face_backfill"), "人脸补漏");
  assert.equal(kindLabel("unknown-kind"), "人脸", "未知 kind 兜底为人脸（与原 switch 一致）");
});

test("TC-X1c face_backfill 读 camelCase 键 faceBackfill，不误读 snake_case", () => {
  assert.equal(countOf(counts, "all"), 6);
  assert.equal(countOf(counts, "embed"), 2);
  assert.equal(countOf(counts, "ocr"), 1);
  assert.equal(countOf(counts, "face"), 0);
  assert.equal(countOf(counts, "face_backfill"), 3);
  assert.equal(counts.faceBackfill, 3);
});

test("TC-X1d 时间截断与重试竞态的良性错误判定", () => {
  assert.equal(shortTime(""), "");
  assert.equal(shortTime("2026-12-07T10:04:24+08:00"), "2026-12-07");
  assert.equal(isBenignRetryError("任务已不存在"), true);
  assert.equal(isBenignRetryError("任务不在失败状态"), true);
  assert.equal(isBenignRetryError("读取失败清单失败: boom"), false);
});

test("TC-X1e 忽略全部二次确认文案与组件逐字一致", () => {
  assert.equal(
    DISMISS_CONFIRM_TEXT,
    "确定忽略这些失败项吗？\n\n只是不再提示，不会删除照片或影响已建索引。"
  );
  assert.ok(DISMISS_CONFIRM_TEXT.includes("不会删除照片"), "二次确认必须说明不影响照片");
});
