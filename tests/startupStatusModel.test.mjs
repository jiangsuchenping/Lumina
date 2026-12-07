// P1-13：启动错误页纯模型测试（TC-C1 / TC-C5 / TC-C6 的页面判定）。
// 运行：node --experimental-strip-types --test tests/startupStatusModel.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import {
  startupTitle,
  startupBody,
  startupButtons,
} from "../src/startupStatusModel.ts";

const base = {
  state: "dbOpenFailed",
  message: "无法打开索引库: boom",
  dataDir: "C:\\Users\\me\\AppData\\Roaming\\com.lumina.app",
  canRebuild: false,
  otherPid: null,
};
const st = (overrides = {}) => ({ ...base, ...overrides });

console.log("startupStatusModel — 启动错误页判定自动化（替代真机人眼检查）");

test("TC-T2a 五种状态的标题逐字匹配", () => {
  assert.equal(startupTitle(st({ state: "dbOpenFailed" })), "无法打开索引库");
  assert.equal(startupTitle(st({ state: "migrationFailed" })), "索引库升级失败");
  assert.equal(startupTitle(st({ state: "corrupted" })), "索引库损坏");
  assert.equal(startupTitle(st({ state: "locked" })), "已有一个 Lumina 在运行");
  assert.equal(startupTitle(st({ state: "ok" })), "启动失败");
});

test("TC-T2b 正文逐字匹配；corrupted 必须含「不影响原图」", () => {
  assert.equal(
    startupBody(st({ state: "dbOpenFailed" })),
    "索引目录不可写或被占用。Lumina 没有改动任何原图，请检查下面的数据目录后重试。"
  );
  assert.equal(
    startupBody(st({ state: "migrationFailed" })),
    "索引库结构升级失败。原图不受影响，请查看数据目录与下方错误详情。"
  );
  const corrupt = startupBody(st({ state: "corrupted", canRebuild: true }));
  assert.equal(corrupt, "索引库自检未通过。不影响原图，可重建索引；旧库会改名保留，不会直接删除。");
  assert.ok(corrupt.includes("不影响原图"), "TC-C5 期望页面文字含「不影响原图」");
  assert.equal(
    startupBody(st({ state: "locked" })),
    "另一个 Lumina 实例正在使用这个索引库。请切回那个窗口，本窗口不会改动任何数据。"
  );
  assert.equal(startupBody(st({ state: "ok" })), "启动时发生未知错误，原图不受影响。");
});

test("TC-T2c TC-C1：dbOpenFailed + 有目录 = 三个按钮（重试/打开目录/退出）", () => {
  assert.deepEqual(startupButtons(st()), ["retry", "openDataDir", "quit"]);
});

test("TC-T2d TC-C6：locked 只有退出，无「强制继续」、无重建、无打开目录", () => {
  const buttons = startupButtons(st({ state: "locked", dataDir: "D" }));
  assert.deepEqual(buttons, ["quit"]);
  assert.ok(!buttons.includes("rebuild"), "双开页不得提供重建入口");
  assert.ok(!buttons.includes("openDataDir"), "双开页不显示对方的数据目录");
});

test("TC-T2e TC-C5：重建按钮只在 corrupted 且 canRebuild 时出现", () => {
  assert.deepEqual(
    startupButtons(st({ state: "corrupted", canRebuild: true })),
    ["rebuild", "openDataDir", "quit"]
  );
  assert.deepEqual(
    startupButtons(st({ state: "corrupted", canRebuild: false })),
    ["openDataDir", "quit"]
  );
  assert.ok(!startupButtons(st({ state: "locked", canRebuild: true })).includes("rebuild"));
});

test("TC-T2f 空 dataDir 不显示打开目录按钮；quit 恒在末尾", () => {
  assert.deepEqual(startupButtons(st({ dataDir: "" })), ["retry", "quit"]);
  for (const state of ["ok", "dbOpenFailed", "migrationFailed", "corrupted", "locked"]) {
    const buttons = startupButtons(st({ state, canRebuild: true }));
    assert.equal(buttons.at(-1), "quit", `${state} 的末尾必须是退出按钮`);
  }
});
