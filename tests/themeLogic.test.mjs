// 界面主题纯逻辑测试（深色/浅色切换）。
// 运行：npm run test:theme
import test from "node:test";
import assert from "node:assert/strict";
import {
  DEFAULT_THEME,
  THEMES,
  THEME_KEY,
  applyTheme,
  nextTheme,
  normalizeTheme,
  readTheme,
  writeTheme,
} from "../src/themeLogic.ts";

function fakeStore(initial = {}) {
  const data = { ...initial };
  return {
    data,
    get: (k) => (k in data ? data[k] : null),
    set: (k, v) => {
      data[k] = v;
    },
  };
}

test("未设置过取默认亮色（产品口径：不跟随系统）", () => {
  const s = fakeStore();
  assert.equal(readTheme(s.get), "light");
  assert.equal(DEFAULT_THEME, "light");
});

test("已设置的主题原样读回", () => {
  const s = fakeStore({ [THEME_KEY]: "dark" });
  assert.equal(readTheme(s.get), "dark");
});

test("脏值降级为默认，不写脏枚举", () => {
  for (const bad of [null, undefined, "", "DARK", "system", "0", 1, {}, "[]"]) {
    assert.equal(normalizeTheme(bad), null, String(bad));
  }
  const s = fakeStore({ [THEME_KEY]: "sepia" });
  assert.equal(readTheme(s.get), "light");
});

test("写入只落约定 key", () => {
  const s = fakeStore();
  writeTheme(s.set, "dark");
  assert.deepEqual(s.data, { [THEME_KEY]: "dark" });
  assert.equal(readTheme(s.get), "dark");
});

test("两态来回切换不产生第三态", () => {
  assert.deepEqual([...THEMES], ["light", "dark"]);
  assert.equal(nextTheme("light"), "dark");
  assert.equal(nextTheme("dark"), "light");
});

test("applyTheme 只改 data-theme，不碰其他 dataset", () => {
  const root = { dataset: { theme: "light", other: "keep" } };
  applyTheme(root, "dark");
  assert.equal(root.dataset.theme, "dark");
  assert.equal(root.dataset.other, "keep");
});
