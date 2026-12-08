#!/usr/bin/env node
/**
 * 生成在线升级清单 latest.json（Tauri updater 静态清单格式）。
 *
 * 为什么需要它：updater 只认 latest.json 里的 {version, platforms[target].{signature,url}}，
 * 其中 signature 必须是 `.sig` 文件的**内容**（不是路径、不是 URL），手抄极易出错；
 * 本脚本从构建产物直接读，避免人肉复制。
 *
 * 用法：
 *   node scripts/gen-latest-json.mjs                     # 按 tauri.conf.json 的版本生成
 *   node scripts/gen-latest-json.mjs --notes "修复xxx"    # 带更新说明
 *   node scripts/gen-latest-json.mjs --version 0.1.2     # 指定版本（需与产物一致）
 *   node scripts/gen-latest-json.mjs --dry-run           # 只打印，不写文件
 *
 * 产物：release/latest.json（与 release/*.zip 同级，上传到 GitHub Release 的 latest 资产）
 *
 * 只读构建产物 + 只写 release/latest.json，不动源码。
 */

import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { join, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const NSIS_DIR = join(ROOT, "src-tauri", "target", "release", "bundle", "nsis");
const OUT = join(ROOT, "release", "latest.json");

function arg(name, fallback = null) {
  const i = process.argv.indexOf(`--${name}`);
  return i >= 0 && process.argv[i + 1] ? process.argv[i + 1] : fallback;
}
const DRY = process.argv.includes("--dry-run");

const confPath = join(ROOT, "src-tauri", "tauri.conf.json");
const conf = JSON.parse(readFileSync(confPath, "utf8"));
const version = (arg("version") || conf.version || "").replace(/^v/, "");
if (!version) {
  console.error("✗ 读不到版本号（tauri.conf.json 的 version 为空）");
  process.exit(1);
}

// NSIS 产物名由 Tauri 决定：Lumina_<version>_x64-setup.exe
const setupName = `Lumina_${version}_x64-setup.exe`;
const setupPath = join(NSIS_DIR, setupName);
const sigPath = `${setupPath}.sig`;

for (const p of [setupPath, sigPath]) {
  if (!existsSync(p)) {
    console.error(`✗ 找不到构建产物：${p}`);
    console.error("  先跑一次带签名的构建：");
    console.error('    export TAURI_SIGNING_PRIVATE_KEY="C:/Users/<你>/.tauri/lumina.key"');
    console.error("    npm run tauri build");
    process.exit(1);
  }
}

const signature = readFileSync(sigPath, "utf8").trim();
if (!signature) {
  console.error(`✗ 签名文件为空：${sigPath}`);
  process.exit(1);
}

const repo = arg("repo", "jiangsuchenping/Lumina");
const baseUrl = arg("base-url", `https://github.com/${repo}/releases/download/v${version}`);
const url = `${baseUrl}/${setupName}`;
const notes = arg("notes", "");

const manifest = {
  version,
  notes,
  pub_date: new Date().toISOString().replace(/\.\d{3}Z$/, "Z"),
  platforms: {
    "windows-x86_64": { signature, url },
  },
};

const text = `${JSON.stringify(manifest, null, 2)}\n`;
if (DRY) {
  console.log(text);
  console.log(`(dry-run，未写 ${OUT})`);
  process.exit(0);
}

writeFileSync(OUT, text, "utf8");
const size = (readFileSync(setupPath).length / 1024 / 1024).toFixed(1);
console.log(`✓ 已生成 ${OUT}`);
console.log(`  version : ${version}`);
console.log(`  installer: ${setupName}（${size} MB）`);
console.log(`  url     : ${url}`);
console.log(`  signature: ${signature.slice(0, 24)}…（${signature.length} 字符）`);
console.log("");
console.log("下一步（用户明确同意后再执行）：");
console.log(`  gh release create v${version} "release/${setupName}" "${setupName}.sig" "release/latest.json" --title "Lumina v${version}" --notes "<更新说明>"`);
console.log("  注意：latest.json 必须作为 release 资产上传（updater 走 /releases/latest/download/latest.json）");
