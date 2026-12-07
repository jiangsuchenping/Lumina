// 主题 token 门禁：样式里不许再出现颜色字面量，var() 引用的 token 必须已定义。
// 唯一允许写色值的地方是 App.vue 的 :root / :root[data-theme="dark"] token 定义段。
import fs from "node:fs";
import path from "node:path";

const ROOT = path.resolve(import.meta.dirname, "..");
const COLOR = /#[0-9a-fA-F]{3,8}\b|\brgba?\(|\bhsla?\(/;
const VAR_REF = /var\((--[a-z0-9-]+)/g;
const APP = path.join(ROOT, "src", "App.vue");

const files = [];
(function walk(dir) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p);
    else if (e.name.endsWith(".vue")) files.push(p);
  }
})(path.join(ROOT, "src"));

function styleBlock(src) {
  const start = src.search(/<style[^>]*>/);
  if (start < 0) return null;
  const end = src.indexOf("</style>", start);
  return { from: src.slice(0, start).split("\n").length, text: src.slice(start, end < 0 ? undefined : end) };
}

// :root 段（全局 token）：App.vue 专用
const rootTokens = new Set();
for (const line of styleBlock(fs.readFileSync(APP, "utf8")).text.split("\n")) {
  const m = line.match(/^\s*(--[a-z0-9-]+)\s*:/);
  if (m) rootTokens.add(m[1]);
}

const problems = [];
for (const f of files) {
  const style = styleBlock(fs.readFileSync(f, "utf8"));
  if (!style) continue;
  const lines = style.text.split("\n");
  // 本文件内局部定义的变量（如 PhotoGrid 的布局变量）也算已定义
  const local = new Set();
  for (const l of lines) {
    const m = l.match(/^\s*(--[a-z0-9-]+)\s*:/);
    if (m) local.add(m[1]);
  }
  lines.forEach((line, i) => {
    const at = `${path.relative(ROOT, f)}:${style.from + i}`;
    const isDef = /^\s*--[a-z0-9-]+\s*:/.test(line);
    if (isDef && f === APP) return; // token 定义本体允许写色值
    for (const m of line.matchAll(VAR_REF)) {
      if (!rootTokens.has(m[1]) && !local.has(m[1])) {
        problems.push(`${at}: 未定义的 token var(${m[1]})`);
      }
    }
    if (COLOR.test(line)) {
      problems.push(`${at}: 颜色字面量应改用 token —— ${line.trim().slice(0, 72)}`);
    }
  });
}

if (problems.length) {
  console.error(`✗ 主题门禁未通过（${problems.length} 处）`);
  for (const p of problems) console.error("  " + p);
  process.exit(1);
}
console.log(`✓ 主题门禁通过：${files.length} 个 .vue / ${rootTokens.size} 个全局 token / 无裸色值`);
