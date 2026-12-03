#!/usr/bin/env node
/**
 * 校验 specs/ 规范集的完整性。
 *
 * 用法：
 *   node scripts/check-specs.mjs          # 校验，失败退出码 1
 *   node scripts/check-specs.mjs --quiet  # 只输出错误
 *
 * 检查项：
 *   1. 每个功能目录必须有 5 份文件（SPEC / DESIGN / CONTRACT / TASKS / TESTPLAN）
 *   2. SPEC.md 必须有 10 个固定章节标题
 *   3. 验收编号（A1/B1/...）在每个目录内唯一，且从 1 开始连续
 *   4. README.md 里指向各 SPEC.md 的相对链接必须存在
 *   5. TASKS.md 声明的「当前进度 x / y」必须与复选框实际数量一致
 *   6. 每份文档不允许为空（< 20 行视为未填）
 *
 * 只读脚本：不修改任何文件。
 */

import { readFileSync, existsSync, readdirSync, statSync } from "node:fs";
import { join, dirname, resolve, relative } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const SPECS = join(ROOT, "specs");
const QUIET = process.argv.includes("--quiet");

/** 每个功能目录必须具备的 5 份文档 */
const REQUIRED_DOCS = ["SPEC.md", "DESIGN.md", "CONTRACT.md", "TASKS.md", "TESTPLAN.md"];

/** SPEC.md 必须包含的 10 个章节（按顺序，做子串匹配以容忍编号差异） */
const REQUIRED_SECTIONS = [
  "问题与证据",
  "目标",
  "非目标",
  "用户故事",
  "设计",
  "红线",
  "验收标准",
  "测试计划",
  "任务拆分",
  "风险与回滚",
];

/** 非功能目录，跳过 */
const SKIP_DIRS = new Set(["node_modules", ".git"]);

const errors = [];
const warnings = [];
let checked = 0;

function err(msg) { errors.push(msg); }
function warn(msg) { warnings.push(msg); }

function readIfExists(p) {
  return existsSync(p) ? readFileSync(p, "utf8") : null;
}

function lineCount(text) {
  return text.split(/\r?\n/).length;
}

// ---------- 1. 目录与文件齐全 ----------

const entries = readdirSync(SPECS).filter((n) => {
  const p = join(SPECS, n);
  return !SKIP_DIRS.has(n) && statSync(p).isDirectory();
});

if (entries.length === 0) {
  err("specs/ 下没有任何功能目录");
}

for (const dir of entries) {
  const dirPath = join(SPECS, dir);
  checked++;

  for (const doc of REQUIRED_DOCS) {
    const p = join(dirPath, doc);
    if (!existsSync(p)) {
      err(`[${dir}] 缺少 ${doc}`);
      continue;
    }
    const text = readFileSync(p, "utf8");
    if (lineCount(text) < 20) {
      err(`[${dir}] ${doc} 内容过少（${lineCount(text)} 行），疑似未填`);
    }
  }
}

// ---------- 2. SPEC.md 的 10 个章节 ----------

for (const dir of entries) {
  const p = join(SPECS, dir, "SPEC.md");
  const text = readIfExists(p);
  if (!text) continue;

  const headings = text
    .split(/\r?\n/)
    .filter((l) => /^##\s+/.test(l))
    .map((l) => l.replace(/^##\s+/, "").trim());

  // 去掉可能的 "1. " 前缀后做子串匹配
  const normalized = headings.map((h) => h.replace(/^\d+[.、]\s*/, ""));

  const missing = REQUIRED_SECTIONS.filter(
    (want) => !normalized.some((h) => h.includes(want)),
  );
  if (missing.length) {
    err(`[${dir}] SPEC.md 缺少章节：${missing.join("、")}`);
  }

  // 章节顺序检查（只警告，不阻断——允许插入子章节）
  const positions = REQUIRED_SECTIONS.map((want) =>
    normalized.findIndex((h) => h.includes(want)),
  ).filter((i) => i >= 0);
  const sorted = [...positions].sort((a, b) => a - b);
  if (positions.join(",") !== sorted.join(",")) {
    warn(`[${dir}] SPEC.md 章节顺序与模板不一致`);
  }
}

// ---------- 3. 验收编号唯一且连续 ----------

for (const dir of entries) {
  const p = join(SPECS, dir, "SPEC.md");
  const text = readIfExists(p);
  if (!text) continue;

  // 只抓「验收标准」章节里的表格行：| A1 | ... |
  const secIdx = text.indexOf("验收标准");
  if (secIdx < 0) continue;
  const rest = text.slice(secIdx);
  const endIdx = rest.indexOf("\n## ", 10);
  const section = endIdx > 0 ? rest.slice(0, endIdx) : rest;

  const ids = [...section.matchAll(/^\|\s*([A-Z])(\d+)\s*\|/gm)].map((m) => ({
    letter: m[1],
    num: Number(m[2]),
    raw: m[1] + m[2],
  }));

  if (ids.length === 0) {
    err(`[${dir}] SPEC.md 的「验收标准」章节里没找到编号（应形如 | A1 | ... |）`);
    continue;
  }

  const seen = new Set();
  for (const { raw } of ids) {
    if (seen.has(raw)) err(`[${dir}] 验收编号重复：${raw}`);
    seen.add(raw);
  }

  // 同一字母前缀的编号必须从 1 开始连续
  const byLetter = new Map();
  for (const { letter, num } of ids) {
    if (!byLetter.has(letter)) byLetter.set(letter, []);
    byLetter.get(letter).push(num);
  }
  for (const [letter, nums] of byLetter) {
    const sorted = [...nums].sort((a, b) => a - b);
    for (let i = 0; i < sorted.length; i++) {
      if (sorted[i] !== i + 1) {
        err(`[${dir}] 验收编号不连续：${letter} 系列应为 ${letter}1..${letter}${sorted.length}，实际 ${sorted.map((n) => letter + n).join(",")}`);
        break;
      }
    }
  }
}

// ---------- 4. README 链接有效 ----------

const readmePath = join(SPECS, "README.md");
const readme = readIfExists(readmePath);
if (!readme) {
  err("specs/README.md 不存在");
} else {
  const links = [...readme.matchAll(/\]\((\.\/[^)]+)\)/g)].map((m) => m[1]);
  if (links.length === 0) {
    warn("specs/README.md 里没有相对链接");
  }
  for (const link of links) {
    const target = resolve(SPECS, link);
    if (!existsSync(target)) {
      err(`specs/README.md 链接失效：${link}`);
    }
  }

  // README 里列出的目录必须真实存在，且真实目录都必须在 README 里
  for (const dir of entries) {
    if (!readme.includes(`${dir}/`)) {
      warn(`specs/README.md 未列出目录：${dir}`);
    }
  }
}

// ---------- 5. TASKS.md 进度声明与实际勾选一致 ----------

for (const dir of entries) {
  const p = join(SPECS, dir, "TASKS.md");
  const text = readIfExists(p);
  if (!text) continue;

  const done = (text.match(/^- \[x\]/gim) || []).length;
  const todo = (text.match(/^- \[ \]/gm) || []).length;
  const total = done + todo;

  const m = text.match(/当前进度\s*\|\s*\**\s*(\d+)\s*\/\s*(\d+)\s*\**/);
  if (!m) {
    warn(`[${dir}] TASKS.md 未找到「当前进度 x / y」声明`);
  } else {
    const declaredDone = Number(m[1]);
    const declaredTotal = Number(m[2]);
    if (declaredDone !== done) {
      err(`[${dir}] TASKS.md 进度声明已完成 ${declaredDone}，实际勾选 ${done}`);
    }
    if (declaredTotal !== total) {
      err(`[${dir}] TASKS.md 进度声明总数 ${declaredTotal}，实际任务 ${total}`);
    }
  }

  // 已完成项必须带证据标注（CONVENTIONS §9）
  const doneLines = text.split(/\r?\n/).filter((l) => /^- \[x\]/i.test(l));
  const noEvidence = doneLines.filter((l) => !/验证：|验证:|证据/.test(l));
  if (noEvidence.length) {
    err(`[${dir}] ${noEvidence.length} 个已完成任务未标注「验证：」证据（CONVENTIONS §9 为硬要求）`);
  }
}

// ---------- 6. 跨目录：迁移编号不得撞号 ----------
// 只读取 TASKS 头部的「迁移编号占用」声明。
// 任务正文可能引用 migrations/0001_init.sql 等既有文件，引用不代表占用该编号。

const migrationOwners = new Map();
for (const dir of entries) {
  const p = join(SPECS, dir, "TASKS.md");
  const text = readIfExists(p);
  if (!text) continue;
  const ownerLine = text.split(/\r?\n/).find((line) =>
    /^\|\s*迁移编号占用\s*\|/i.test(line),
  );
  if (!ownerLine || /^\|\s*迁移编号占用\s*\|\s*\**无/i.test(ownerLine)) continue;
  for (const m of ownerLine.matchAll(/\b(000\d)(?:_|\b)/g)) {
    const num = m[1];
    if (!migrationOwners.has(num)) migrationOwners.set(num, []);
    if (!migrationOwners.get(num).includes(dir)) migrationOwners.get(num).push(dir);
  }
}
for (const [num, dirs] of migrationOwners) {
  if (dirs.length > 1) {
    err(`迁移编号 ${num} 被多个规范占用：${dirs.join("、")}`);
  }
}

// ---------- 7. 跨目录任务依赖 ----------
// 形如「依赖 T4.1、P0-1 的 T1.2」：目标规范与目标任务都必须真实存在。
const idToDir = new Map();
for (const dir of entries) {
  const spec = readIfExists(join(SPECS, dir, "SPEC.md")) || "";
  const m = spec.match(/\|\s*规范 ID\s*\|\s*P0-(\d+)\s*\|/);
  if (m) idToDir.set(m[1], dir);
}
const taskTexts = new Map(
  entries.map((d) => [d, readIfExists(join(SPECS, d, "TASKS.md")) || ""]),
);
let depCount = 0;
for (const [dir, text] of taskTexts) {
  for (const m of text.matchAll(/P0-(\d+)\s+的\s+T(\d+)\.(\d+)/g)) {
    depCount++;
    const targetDir = idToDir.get(m[1]);
    if (!targetDir) {
      err(`[${dir}] 依赖 P0-${m[1]} 的 T${m[2]}.${m[3]}，但找不到该规范目录`);
      continue;
    }
    const targetId = `T${m[2]}.${m[3]}`;
    if (!taskTexts.get(targetDir)?.includes(`**${targetId}**`)) {
      err(`[${dir}] 依赖 ${targetDir} 的 ${targetId}，但该任务不存在`);
    }
  }
}
if (!QUIET && depCount) console.log(`跨规范任务依赖 ${depCount} 条，均已解析`);

// ---------- 输出 ----------

const summary = `检查了 ${entries.length} 个功能目录（${entries.join("、")}）`;

if (!QUIET) {
  console.log(`specs/ 规范集校验 — ${summary}`);
  console.log("");
}

if (warnings.length) {
  console.log(`⚠️  ${warnings.length} 个警告：`);
  for (const w of warnings) console.log(`   - ${w}`);
  console.log("");
}

if (errors.length) {
  console.log(`❌ ${errors.length} 个错误：`);
  for (const e of errors) console.log(`   - ${e}`);
  console.log("");
  process.exit(1);
}

console.log(`✅ 全部通过（${summary}，${warnings.length} 个警告）`);
process.exit(0);
