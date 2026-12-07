// 契约交叉校验：前端 TS interface 的键名 ↔ Rust 契约快照的期望键名。
//
// 这是双向保险：
// - Rust 侧 hardening.rs 的 assert_keys 用「前端抄来的期望值」验证序列化结果；
// - 本测试反过来读前端 TS 源码，验证那些期望值没有和前端漂移。
//
// 任一端改了字段名而忘了同步另一端，测试立即失败——避免 serde 与手写 TS
// 接口不一致时 vue-tsc 查不出、只会在用户点按钮时静默拿到 undefined 的坑。
//
// 运行：node --experimental-strip-types tests/contract.test.mjs

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');

function read(rel) {
  return readFileSync(join(ROOT, rel), 'utf8');
}

/**
 * 从 TS 源码抓 `interface Name { ... }` 的顶层字段名。
 * 深度感知：内联对象 `{ path: string }` / 数组 `string[]` 里的字段不算顶层；
 * 按分号切段，支持一行多个字段（`photos: number; files: number;`）。
 */
function tsInterfaceKeys(src, name) {
  const m = src.match(new RegExp(`interface\\s+${name}\\s*\\{`));
  assert.ok(m, `前端找不到 interface ${name}`);
  let i = m.index + m[0].length; // 指向首个 '{' 之后
  let depth = 1;
  const start = i;
  while (i < src.length && depth > 0) {
    const c = src[i];
    if (c === '{') depth++;
    else if (c === '}') depth--;
    i++;
  }
  assert.equal(depth, 0, `interface ${name} 花括号未闭合`);
  const body = src.slice(start, i - 1)
    .replace(/\/\*[\s\S]*?\*\//g, '')  // 块注释
    .replace(/\/\/.*$/gm, '');          // 行注释

  const keys = [];
  let inner = 0;
  let seg = '';
  const take = (s) => {
    const fm = s.match(/^\s*([A-Za-z_$][\w$]*)\??\s*:/);
    if (fm) keys.push(fm[1]);
  };
  for (const c of body) {
    if (c === '{' || c === '[' || c === '(') inner++;
    else if (c === '}' || c === ']' || c === ')') inner--;
    if (c === ';' && inner === 0) {
      take(seg);
      seg = '';
    } else {
      seg += c;
    }
  }
  take(seg); // 末字段可能无分号
  return [...new Set(keys)].sort();
}

/** 从 Rust 测试源码抓 CONTRACT_SNAPSHOTS 的 ("Name", &["k", ...]) 条目。 */
function rustSnapshotKeys() {
  const src = read('src-tauri/tests/hardening.rs');
  const block = src.match(/CONTRACT_SNAPSHOT_BEGIN([\s\S]*?)CONTRACT_SNAPSHOT_END/);
  assert.ok(block, 'Rust 侧找不到 CONTRACT_SNAPSHOTS 块');
  const out = new Map();
  const re = /\("([A-Za-z]+)",\s*&\[([\s\S]*?)\]\)/g;
  let m;
  while ((m = re.exec(block[1])) !== null) {
    const name = m[1];
    const keys = [...m[2].matchAll(/"([^"]+)"/g)].map((x) => x[1]).sort();
    out.set(name, keys);
  }
  return out;
}

// 前端 interface 名 → [源文件, interface 名, Rust 快照类型名]
// 只列两端都有明确定义的类型；json! 手写返回（model_status 的 paths 等）不在快照内。
const PAIRS = [
  ['src/App.vue', 'RunnerState', 'RunnerState'],
  ['src/App.vue', 'QueueStats', 'JobStats'],
  ['src/failureModel.ts', 'FailureCounts', 'FailureCounts'],
  ['src/failureModel.ts', 'FailureRow', 'FailureRow'],
  ['src/App.vue', 'YearBucket', 'YearBucket'],
  ['src/App.vue', 'YearOffset', 'YearOffset'],
  ['src/App.vue', 'WatchStatus', 'WatchStatus'],
  ['src/App.vue', 'WatchActionResult', 'WatchActionResult'],
  ['src/components/IndexHealth.vue', 'IndexReport', 'IndexReport'],
  ['src/components/IndexHealth.vue', 'StorageUsage', 'StorageUsage'],
  ['src/components/IndexHealth.vue', 'ThumbVerifyResult', 'VerifyThumbs'],
  ['src/startupStatusModel.ts', 'StartupStatus', 'StartupStatus'],
  ['src/App.vue', 'SearchHit', 'SearchHit'],
  ['src/tagLogic.ts', 'TagInfo', 'TagInfo'],
  ['src/tagLogic.ts', 'TagChange', 'TagChange'],
  ['src/tagLogic.ts', 'DeleteTagResult', 'DeleteTagResult'],
  ['src/colorBackfillLogic.ts', 'ColorBackfillResult', 'ColorBackfillResult'],
  ['src/colorBackfillLogic.ts', 'ColorReport', 'ColorReport'],
  ['src/components/DuplicateFinder.vue', 'ExactGroup', 'DuplicateGroup'],
  ['src/components/DuplicateFinder.vue', 'DedupeApplyInput', 'DedupeApplyInput'],
  ['src/components/DuplicateFinder.vue', 'DedupeUndoInput', 'DedupeUndoInput'],
  ['src/components/DuplicateFinder.vue', 'DedupeTarget', 'DedupeTarget'],
  ['src/components/DuplicateFinder.vue', 'DedupeAction', 'DedupeAction'],
  ['src/components/DuplicateFinder.vue', 'DedupeApplyResult', 'DedupeApplyResult'],
  ['src/components/DuplicateFinder.vue', 'DedupeUndoResult', 'DedupeUndoResult'],
  ['src/filterLogic.ts', 'FilterInput', 'FilterInput'],
  ['src/filterLogic.ts', 'FilterOptions', 'FilterOptions'],
  // P1-5 人脸补漏（CONTRACT v2.1：Rust 类型带 Face 前缀）
  ['src/App.vue', 'FaceBackfillResult', 'FaceBackfillResult'],
  ['src/App.vue', 'FaceBackfillStatus', 'FaceBackfillStatus'],
  ['src/App.vue', 'CancelFaceBackfillResult', 'CancelFaceBackfillResult'],
  // P1-8 XMP sidecar（CONTRACT §2）
  ['src/components/XmpPanel.vue', 'XmpStatus', 'XmpStatus'],
  ['src/components/XmpPanel.vue', 'XmpWriteResult', 'XmpWriteResult'],
  ['src/components/XmpPanel.vue', 'XmpImportResult', 'XmpImportResult'],
  // P2-1 规则归档（CONTRACT §2）
  ['src/components/ArchivePanel.vue', 'ArchiveRule', 'ArchiveRule'],
  ['src/components/ArchivePanel.vue', 'ArchivePreviewItem', 'ArchivePreviewItem'],
  ['src/components/ArchivePanel.vue', 'ArchivePreview', 'ArchivePreview'],
  ['src/components/ArchivePanel.vue', 'ArchiveExecResult', 'ArchiveExecResult'],
  ['src/components/ArchivePanel.vue', 'ArchiveUndoResult', 'ArchiveUndoResult'],
  ['src/components/ArchivePanel.vue', 'ArchiveAction', 'ArchiveAction'],
  // PhotoPage 的 items 是 Photo[]，前端无顶层 interface，由 Rust 侧 list_photos 测试单独钉死
];

const cache = new Map();
function source(rel) {
  if (!cache.has(rel)) cache.set(rel, read(rel));
  return cache.get(rel);
}

test('前端 TS interface 键名与 Rust 契约快照逐字一致', () => {
  const snaps = rustSnapshotKeys();
  const problems = [];
  for (const [file, tsName, rustName] of PAIRS) {
    const tsKeys = tsInterfaceKeys(source(file), tsName);
    const rustKeys = snaps.get(rustName);
    assert.ok(rustKeys, `Rust 快照缺少 ${rustName}`);
    if (JSON.stringify(tsKeys) !== JSON.stringify(rustKeys)) {
      problems.push(
        `${tsName}(${file}) ↔ ${rustName}\n` +
        `  前端: ${JSON.stringify(tsKeys)}\n` +
        `  Rust: ${JSON.stringify(rustKeys)}`
      );
    }
  }
  assert.deepEqual(problems, [], `前后端字段契约漂移：\n${problems.join('\n')}`);
});

test('嵌套 interface 的键名也对齐', () => {
  // IndexReport 的嵌套对象：后端 Serialize 子结构 → 前端内联类型。
  // 这里抓前端内联字段，与 Rust 快照源码里子结构的字段声明交叉验证。
  const indexSrc = source('src/components/IndexHealth.vue');
  const report = tsInterfaceKeys(indexSrc, 'IndexReport');
  assert.deepEqual(report, [
    'embeddings', 'faces', 'files', 'filesMissing', 'jobs', 'lastScanAt',
    'modelDirOk', 'ocr', 'photos', 'storage', 'thumbs',
  ]);

  const rust = read('src-tauri/src/index_report.rs');
  // 后端子结构字段名（snake_case）→ camelCase 断言：防止子结构加字段后前端不知道
  const expectNested = {
    ThumbStats: ['records'],
    OcrStats: ['docs', 'activeDocs', 'engine'],
    FaceStats: ['total', 'excluded', 'persons', 'engine'],
    JobStatsLite: ['pending', 'running', 'failed'],
    StorageStats: ['dbBytes', 'walBytes'],
    EmbeddingGroup: ['version', 'count', 'active'],
  };
  const snake = (s) => s.replace(/[A-Z]/g, (c) => '_' + c.toLowerCase());
  for (const [struct, fields] of Object.entries(expectNested)) {
    const m = rust.match(new RegExp(`pub struct ${struct}\\s*\\{([\\s\\S]*?)\\n\\}`));
    assert.ok(m, `后端找不到 struct ${struct}`);
    const declared = [...m[1].matchAll(/pub\s+(\w+)\s*:/g)].map((x) => x[1])
      .map(snake).sort();
    const expected = fields.map(snake).sort();
    assert.deepEqual(
      declared, expected,
      `${struct} 字段漂移：后端=${JSON.stringify(declared)} 期望=${JSON.stringify(expected)}`
    );
  }
});
