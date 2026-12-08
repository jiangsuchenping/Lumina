// 在线升级纯逻辑测试（验收编号 T1–T4，见 specs/online-update/）。
// 运行：npm run test:update
import test from "node:test";
import assert from "node:assert/strict";
import {
  isNewer,
  formatBytes,
  progressText,
  updateTitle,
  upToDateText,
  friendlyUpdateError,
  accumulateChunk,
  AUTO_CHECK_INTERVAL_MS,
  FIRST_AUTO_CHECK_DELAY_MS,
  AUTO_CHECK_ENABLED_KEY,
  AUTO_DOWNLOAD_ENABLED_KEY,
  parseAutoCheckEnabled,
  parseAutoDownloadEnabled,
  shouldAutoCheckNow,
  updateBadgeText,
} from "../src/updateLogic.ts";

test("T1 版本比较：数字段逐位比，0.1.10 > 0.1.9（不是字符串比较）", () => {
  assert.equal(isNewer("0.1.0", "0.1.1"), true);
  assert.equal(isNewer("0.1.0", "0.2.0"), true);
  assert.equal(isNewer("0.1.9", "0.1.10"), true);
  assert.equal(isNewer("1.0.0", "1.0.0"), false, "同版本不算更新");
  assert.equal(isNewer("0.2.0", "0.1.9"), false, "更旧的不算更新");
  assert.equal(isNewer("v0.1.0", "v0.1.1"), true, "容忍 v 前缀");
  assert.equal(isNewer("0.1", "0.1.0"), false, "缺位补 0");
  assert.equal(isNewer("0.1.1-beta", "0.1.2"), true, "预发布后缀截掉再比");
  assert.equal(isNewer("0.1.0", "0.1.0-rc1"), false, "预发布同号不视为更新");
});

test("T2 字节与进度文案：无 Content-Length 时不编百分比", () => {
  assert.equal(formatBytes(0), "0 B");
  assert.equal(formatBytes(512), "512 B");
  assert.equal(formatBytes(1536), "1.5 KB");
  assert.equal(formatBytes(2.7 * 1024 * 1024), "2.7 MB");
  assert.equal(progressText(512 * 1024, 1024 * 1024), "已下载 50%（512.0 KB / 1.0 MB）");
  assert.equal(progressText(512 * 1024, 0), "已下载 512.0 KB", "total=0 只报已下载");
  assert.equal(progressText(-1, 100), "已下载 0%（0 B / 100 B）", "负值归零");
  assert.equal(progressText(2048, 1024), "已下载 100%（2.0 KB / 1.0 KB）", "超量截到 100%");
});

test("T2 Progress 事件是「本块长度」→ 必须累加，不能当累计值", () => {
  let got = 0;
  got = accumulateChunk(got, 1024);
  got = accumulateChunk(got, 2048);
  assert.equal(got, 3072);
  assert.equal(accumulateChunk(got, 0), 3072, "非法块长不改变累计");
  assert.equal(accumulateChunk(0, -5), 0);
});

test("T3 标题文案：带 v 前缀归一，已是最新单独一句", () => {
  const info = { version: "0.1.1", notes: "", date: "" };
  assert.equal(updateTitle("0.1.0", info), "发现新版本 v0.1.1（当前 v0.1.0）");
  assert.equal(updateTitle("v0.1.0", { ...info, version: "v0.2.0" }), "发现新版本 v0.2.0（当前 v0.1.0）");
  assert.equal(upToDateText("0.1.0"), "已是最新版本 v0.1.0");
});

test("T4 错误翻译：签名 / 网络 / 权限 / 未知四类，不把原始英文直接抛给用户", () => {
  assert.match(
    friendlyUpdateError("minisign: signature verification failed"),
    /签名校验失败/,
  );
  assert.match(friendlyUpdateError("HTTP status 404 Not Found"), /连不上更新服务器/);
  assert.match(friendlyUpdateError("request timed out"), /连不上更新服务器/);
  assert.match(friendlyUpdateError("Access is denied. (os error 5)"), /没有写入权限/);
  const unknown = friendlyUpdateError("boom");
  assert.match(unknown, /^检查更新失败：boom$/, "未知错误保留原文便于排查");
  assert.match(friendlyUpdateError(""), /未知原因/);
  assert.match(friendlyUpdateError(null), /未知原因/);
});

test("T8 自动检查：间隔 30 分钟、启动后 60 秒首查、偏好默认开启", () => {
  assert.equal(AUTO_CHECK_INTERVAL_MS, 30 * 60 * 1000);
  assert.equal(FIRST_AUTO_CHECK_DELAY_MS, 60 * 1000);
  assert.equal(AUTO_CHECK_ENABLED_KEY, "lumina.update.autoCheck");
  // 偏好：只有显式 "off" 才关闭
  assert.equal(parseAutoCheckEnabled(null), true, "首次运行默认开启");
  assert.equal(parseAutoCheckEnabled(""), true);
  assert.equal(parseAutoCheckEnabled("on"), true);
  assert.equal(parseAutoCheckEnabled("OFF"), false, "大小写不敏感");
  assert.equal(parseAutoCheckEnabled(" off "), false);
  // 节流：没检查过 → 立刻查；未满 30 分钟 → 不查；满 30 分钟 → 查
  assert.equal(shouldAutoCheckNow(1_000_000, 0), true, "从未检查过");
  assert.equal(shouldAutoCheckNow(1_000_000, 900_000), false, "距上次仅 100 秒");
  assert.equal(shouldAutoCheckNow(1_000_000, 1_000_000 - AUTO_CHECK_INTERVAL_MS), true, "正好满 30 分钟");
  assert.equal(shouldAutoCheckNow(10_000_000_000, 1), true, "上次检查在很久以前");
  assert.equal(shouldAutoCheckNow(1_000_000, 999_999), false, "距上次 1ms，不足 30 分钟");
});

test("T9 侧栏角标：有新版本时标题带「有新版本」", () => {
  assert.equal(updateBadgeText(false), "检查更新");
  assert.equal(updateBadgeText(true), "检查更新 · 有新版本");
});

test("T10 自动下载偏好：缺省关闭，只有显式 on 才开启（副作用更强必须保守）", () => {
  assert.equal(AUTO_DOWNLOAD_ENABLED_KEY, "lumina.update.autoDownload");
  assert.equal(parseAutoDownloadEnabled(null), false, "首次运行默认关闭");
  assert.equal(parseAutoDownloadEnabled(""), false);
  assert.equal(parseAutoDownloadEnabled("on"), true);
  assert.equal(parseAutoDownloadEnabled("ON"), true, "大小写不敏感");
  assert.equal(parseAutoDownloadEnabled(" on "), true);
  assert.equal(parseAutoDownloadEnabled("off"), false, "显式 off 关闭");
  assert.equal(parseAutoDownloadEnabled("1"), false, "非 on 一律视为关闭");
});
