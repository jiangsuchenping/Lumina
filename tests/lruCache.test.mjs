// P0-4 缩略图 LRU 单测（TASKS T2.2 / TESTPLAN §2.1 lru_evicts_oldest、lru_get_refreshes_order）。
// 运行：node --experimental-strip-types tests/lruCache.test.mjs
import assert from "node:assert/strict";
import { LruCache } from "../src/lruCache.ts";

let passed = 0;
function check(name, fn) {
  fn();
  passed++;
  console.log(`  ✓ ${name}`);
}

// 容量 3，插入 4 个 → 最旧的 a 被淘汰
check("lru_evicts_oldest", () => {
  const c = new LruCache(3);
  c.set("a", 1);
  c.set("b", 2);
  c.set("c", 3);
  c.set("d", 4); // 触发淘汰
  assert.equal(c.has("a"), false, "最旧的 a 应被淘汰");
  assert.equal(c.has("b"), true);
  assert.equal(c.has("c"), true);
  assert.equal(c.has("d"), true);
  assert.equal(c.size, 3);
});

// 容量 3 已满 a/b/c，get(a) 提升 a 为最新，再 set(d) 应淘汰 b 而非 a
check("lru_get_refreshes_order", () => {
  const c = new LruCache(3);
  c.set("a", 1);
  c.set("b", 2);
  c.set("c", 3);
  c.get("a"); // 顺序变 b,c,a
  c.set("d", 4); // 淘汰最旧的 b
  assert.equal(c.has("b"), false, "get(a) 后 a 被保鲜，应淘汰 b");
  assert.equal(c.has("a"), true, "a 刚被读过，不应淘汰");
  assert.equal(c.has("c"), true);
  assert.equal(c.has("d"), true);
  assert.equal(c.size, 3);
});

check("lru_get_missing_returns_undefined", () => {
  const c = new LruCache(3);
  assert.equal(c.get("nope"), undefined);
});

check("lru_set_existing_updates_value", () => {
  const c = new LruCache(3);
  c.set("a", "old");
  c.set("a", "new");
  assert.equal(c.size, 1);
  assert.equal(c.get("a"), "new");
});

console.log(`\n# lruCache: ${passed} passed`);
