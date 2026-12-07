// P1-18 手动重扫目录纯逻辑测试（验收 U1–U4）。
// 运行：npm run test:watch-rescan
import test from "node:test";
import assert from "node:assert/strict";
import {
  rescanTitle,
  rescanFailureLines,
  rescanDisabledReason,
} from "../src/watchRescanLogic.ts";

const roots = [
  { id: "r1", path: "D:\\Photos\\2023", enabled: true, lastScanAt: "2026-12-07T08:00:00Z" },
  { id: "r2", path: "E:\\Vacation", enabled: false, lastScanAt: "2026-12-07T08:05:00Z" },
];
const label = (id) => roots.find((r) => r.id === id)?.path ?? id;

test("U1 成功重扫 → 标题带目录名", () => {
  const r = { ok: true, roots: 1, failed: [] };
  assert.equal(rescanTitle(r, label("r1")), "已重扫：D:\\Photos\\2023");
});

test("U1 部分失败 → 标题标注未完成", () => {
  const r = { ok: false, roots: 1, failed: [{ path: "E:\\Vacation", reason: "目录被占用" }] };
  assert.equal(rescanTitle(r, label("r2")), "重扫未完成：E:\\Vacation");
});

test("U2 失败明细逐行；成功时为空", () => {
  const okRes = { ok: true, roots: 1, failed: [] };
  assert.deepEqual(rescanFailureLines(okRes), []);
  const badRes = {
    ok: false,
    roots: 2,
    failed: [
      { path: "E:\\Vacation", reason: "目录被占用" },
      { path: "F:\\Deep", reason: "无权限" },
    ],
  };
  const lines = rescanFailureLines(badRes);
  assert.equal(lines.length, 2);
  assert.equal(lines[0].path, "E:\\Vacation");
  assert.equal(lines[0].reason, "目录被占用");
  assert.equal(lines[1].reason, "无权限");
});

test("U3 busy → 禁用", () => {
  assert.equal(rescanDisabledReason(roots, "r1", true), "正在重扫…");
});

test("U3 无目录 → 禁用", () => {
  assert.equal(rescanDisabledReason([], null, false), "暂无扫描目录");
});

test("U3 未选 → 禁用", () => {
  assert.equal(rescanDisabledReason(roots, null, false), "请先选择要重扫的目录");
});

test("U3 选中了已不存在的目录 → 禁用", () => {
  assert.equal(rescanDisabledReason(roots, "rX", false), "所选目录已不存在");
});

test("U3 合法选中 → 可点（监听未启动不阻断，见 U4）", () => {
  assert.equal(rescanDisabledReason(roots, "r2", false), "");
});
