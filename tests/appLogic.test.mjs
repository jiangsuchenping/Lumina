// appLogic.ts 纯逻辑单测：年份尺过滤 / 队列摘要 / 搜索融合。
// 运行：node --experimental-strip-types tests/appLogic.test.mjs
import assert from "node:assert/strict";
import {
  buildYears,
  queueSummary,
  decideSemanticUse,
  fuseHits,
  rankFused,
} from "../src/appLogic.ts";

let passed = 0;
function check(name, fn) {
  fn();
  passed++;
  console.log(`  ✓ ${name}`);
}

console.log("appLogic — 前端内联逻辑抽取后的自动化覆盖");

// ===== 年份尺（EXIF 脏数据红线：上一轮 \"202 脏 tab 的来源）=====
check("年份尺过滤 EXIF 脏时间戳，只留 4 位数字", () => {
  const years = buildYears([
    "2026-03-01T10:00:00",
    '"2026-03-0T 11:14:3', // 真实踩到的脏值：带引号 + 残缺
    "2013-02-23T08:00:00",
    "",
    null,
    undefined,
    "abcd-01-01T00:00:00",
  ]);
  assert.deepEqual(years, ["全部", "2026", "2013"]);
});

check("年份尺去重 + 降序（含空输入）", () => {
  assert.deepEqual(buildYears([]), ["全部"]);
  assert.deepEqual(
    buildYears(["2020-01-01", "2024-01-01", "2020-06-01", "1999-01-01"]),
    ["全部", "2024", "2020", "1999"]
  );
});

// ===== 队列摘要（阶段 5 P0-1）=====
const kinds = ["embed", "ocr", "face"];
check("队列摘要跳过空闲 kind", () => {
  assert.equal(queueSummary(kinds, {}), "");
  assert.equal(
    queueSummary(kinds, {
      embed: { pending: 0, running: 0, done: 3, failed: 0 },
      ocr: { pending: 0, running: 0, done: 0, failed: 0 },
    }),
    ""
  );
});

check("队列摘要中文文案 + 失败数 + 多 kind 分隔", () => {
  const s = queueSummary(kinds, {
    embed: { pending: 2, running: 1, done: 10, failed: 1 },
    ocr: { pending: 0, running: 0, done: 5, failed: 0 },
    face: { pending: 0, running: 0, done: 0, failed: 2 },
  });
  assert.equal(
    s,
    "语义索引 已处理 10 · 待处理 3 · 失败 1 ｜ 人脸识别 已处理 0 · 待处理 0 · 失败 2"
  );
});

// ===== 语义断崖判定（searchRank 的下游决策）=====
check("断崖清晰：按 count 截断语义命中", () => {
  const sem = [
    { photoId: "a", score: 0.45 },
    { photoId: "b", score: 0.44 },
    { photoId: "c", score: 0.2 },
  ];
  const d = decideSemanticUse(sem, { count: 2, weak: false }, 0);
  assert.equal(d.semWeak, false);
  assert.equal(d.semWeakDropped, false);
  assert.deepEqual(d.semList.map((h) => h.photoId), ["a", "b"]);
});

check("弱相关 + 有文字强证据：语义整段丢弃（防无关图混入）", () => {
  const sem = [
    { photoId: "a", score: 0.4 },
    { photoId: "b", score: 0.39 },
  ];
  const d = decideSemanticUse(sem, { count: 2, weak: true }, 1);
  assert.equal(d.semWeakDropped, true);
  assert.equal(d.semWeak, false);
  assert.deepEqual(d.semList, []);
});

check("弱相关 + 无强证据：保留并标弱相关", () => {
  const sem = [{ photoId: "a", score: 0.4 }];
  const d = decideSemanticUse(sem, { count: 1, weak: true }, 0);
  assert.equal(d.semWeak, true);
  assert.equal(d.semWeakDropped, false);
  assert.deepEqual(d.semList, [{ photoId: "a", score: 0.4 }]);
});

// ===== RRF 融合 + 归一化 =====
check("RRF 权重：文件名 > 文字主词 > 语义 > 扩展，同图多路叠加", () => {
  const fused = fuseHits({
    semList: [{ photoId: "x", score: 0.5 }],
    textHits: [{ photoId: "x", snippet: "发票", score: 1 }],
    nameHits: [{ photoId: "x" }],
    extGroups: [{ word: "票据", hits: [{ photoId: "x", snippet: "票据", score: 1 }] }],
  });
  const e = fused.get("x");
  const expected = 1 / 61 + 1.2 / 61 + 1.5 / 61 + 0.5 / 61;
  assert.ok(Math.abs(e.score - expected) < 1e-9, `score=${e.score} expected=${expected}`);
  assert.deepEqual([...e.sources].sort(), ["扩展", "文字", "文件名", "语义"].sort());
  assert.equal(e.snippet, "发票", "主词片段优先于扩展片段");
});

check("榜首归一化 100%（四舍五入），缺失照片被丢弃，弱标记仅单一弱语义源", () => {
  const fused = fuseHits({
    semList: [
      { photoId: "a", score: 0.45 },
      { photoId: "b", score: 0.40 },
      { photoId: "ghost", score: 0.35 },
    ],
    textHits: [],
    nameHits: [],
    extGroups: [],
  });
  const ranked = rankFused(
    fused,
    new Set(["a", "b"]), // ghost 不在已知照片里 → 丢弃
    new Set(["a", "b"]) // 都是弱语义
  );
  assert.equal(ranked.length, 2, "ghost 应被丢弃");
  assert.equal(ranked[0].photoId, "a");
  assert.equal(ranked[0].pct, 100, "榜首 100%");
  assert.equal(ranked[1].pct, Math.round((1 / 62) / (1 / 61) * 100), "按相对比例");
  assert.equal(ranked[0].weak, true, "单一弱语义源 → 弱相关");
});

check("同时有文字命中的照片不算弱相关（sources.size>1）", () => {
  const fused = fuseHits({
    semList: [{ photoId: "a", score: 0.4 }],
    textHits: [{ photoId: "a", snippet: "猫", score: 1 }],
    nameHits: [],
    extGroups: [],
  });
  const ranked = rankFused(fused, new Set(["a"]), new Set(["a"]));
  assert.equal(ranked[0].weak, false, "文字+语义双源命中不算弱");
  assert.deepEqual(ranked[0].sources.slice().sort(), ["文字", "语义"].sort());
});

console.log(`\n${passed} 项通过`);
