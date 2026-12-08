/**
 * 在线升级的纯逻辑（无 Tauri 依赖，node 单测可直接跑）。
 *
 * 为什么单独抽文件：版本比较、进度文案、错误翻译都是「输入→输出」的确定性逻辑，
 * 真机验证需要发布两个版本才能跑一遍，代价太高；抽出来后 0.1s 就能回归。
 * 副作用（check/downloadAndInstall/relaunch）留在 UpdatePanel.vue。
 */

/** 后端 latest.json 解析出的更新信息（只保留 UI 用到的字段）。 */
export interface UpdateInfo {
  /** 新版本号，如 "0.1.1"（可能带 v 前缀） */
  version: string;
  /** 更新说明（可空） */
  notes: string;
  /** 发布时间（可空，RFC 3339） */
  date: string;
}

/** 面板状态机：idle → checking → (uptodate | available) → downloading → installing → done | error */
export type UpdateStage =
  | "idle"
  | "checking"
  | "uptodate"
  | "available"
  | "downloading"
  | "installing"
  | "done"
  | "error";

/** 去掉前缀 v/V 并按 `-` 截掉预发布标记，返回数字数组；非法段落按 0 处理。 */
function numericParts(version: string): number[] {
  const core = String(version ?? "").trim().replace(/^[vV]/, "").split("-")[0];
  return core.split(".").map((seg) => {
    const n = Number.parseInt(seg, 10);
    return Number.isFinite(n) ? n : 0;
  });
}

/**
 * 语义化版本比较：`next` 比 `current` 新返回 true。
 * 只比数字段（0.1.10 > 0.1.9），不处理预发布优先级——本项目的版本号不玩 rc/beta。
 */
export function isNewer(current: string, next: string): boolean {
  const a = numericParts(current);
  const b = numericParts(next);
  const len = Math.max(a.length, b.length);
  for (let i = 0; i < len; i += 1) {
    const x = a[i] ?? 0;
    const y = b[i] ?? 0;
    if (y > x) return true;
    if (y < x) return false;
  }
  return false;
}

/** 人读的字节数：B / KB / MB / GB，保留一位小数。 */
export function formatBytes(bytes: number): string {
  const n = Number.isFinite(bytes) && bytes > 0 ? bytes : 0;
  if (n < 1024) return `${n} B`;
  const kb = n / 1024;
  if (kb < 1024) return `${kb.toFixed(1)} KB`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb.toFixed(1)} MB`;
  return `${(mb / 1024).toFixed(1)} GB`;
}

/**
 * 下载进度文案。`total <= 0` 表示服务端没给 Content-Length，此时只报已下载量，
 * 不要编一个百分比出来。
 */
export function progressText(downloaded: number, total: number): string {
  const got = Number.isFinite(downloaded) && downloaded > 0 ? downloaded : 0;
  if (!Number.isFinite(total) || total <= 0) return `已下载 ${formatBytes(got)}`;
  const pct = Math.min(100, Math.round((got / total) * 100));
  return `已下载 ${pct}%（${formatBytes(got)} / ${formatBytes(total)}）`;
}

/** 发现新版本时的标题文案。 */
export function updateTitle(current: string, info: UpdateInfo): string {
  return `发现新版本 v${String(info.version).replace(/^[vV]/, "")}（当前 v${String(current).replace(/^[vV]/, "")}）`;
}

/** 已是最新时的提示文案。 */
export function upToDateText(current: string): string {
  return `已是最新版本 v${String(current).replace(/^[vV]/, "")}`;
}

/**
 * 把插件的原始错误翻译成人能看懂的一句话。
 * 依据：插件在「拿不到 latest.json」时抛的是请求错误（含 status/网络串），
 * 签名不匹配抛的是 `signature`/`verify` 相关串（minisign）。
 */
export function friendlyUpdateError(raw: unknown): string {
  const msg = String(raw ?? "").trim();
  if (!msg) return "检查更新失败：未知原因（可查看日志）";
  const lower = msg.toLowerCase();
  if (lower.includes("signature") || lower.includes("verify") || lower.includes("minisign")) {
    return "更新包签名校验失败：包可能被篡改或签名密钥不匹配，已中止安装。";
  }
  if (
    lower.includes("404") ||
    lower.includes("not found") ||
    lower.includes("failed to fetch") ||
    lower.includes("dns") ||
    lower.includes("connect") ||
    lower.includes("timed out") ||
    lower.includes("timeout") ||
    lower.includes("network")
  ) {
    return "检查更新失败：连不上更新服务器（可能是网络问题，或该版本还没有发布 latest.json）。";
  }
  if (lower.includes("permission") || lower.includes("denied") || lower.includes("access")) {
    return "更新失败：没有写入权限（安装器需要写入安装目录，请检查是否被杀毒软件拦截）。";
  }
  return `检查更新失败：${msg}`;
}

/** 进度事件里「已下载总量」的累加：Progress 给的是本块长度，不是累计值。 */
export function accumulateChunk(downloaded: number, chunkLength: number): number {
  const base = Number.isFinite(downloaded) && downloaded > 0 ? downloaded : 0;
  const add = Number.isFinite(chunkLength) && chunkLength > 0 ? chunkLength : 0;
  return base + add;
}

/** 自动检查间隔：每半小时一次（用户 2026-12-08 明确要求）。 */
export const AUTO_CHECK_INTERVAL_MS = 30 * 60 * 1000;

/** 启动后到首次自动检查的延迟：让应用先跑起来，不在启动路径上卡网络。 */
export const FIRST_AUTO_CHECK_DELAY_MS = 60 * 1000;

/** localStorage 键：是否开启自动检查（默认开；用户可关）。 */
export const AUTO_CHECK_ENABLED_KEY = "lumina.update.autoCheck";

/** localStorage 键：发现新版本后是否自动下载并安装（默认关；用户可开）。 */
export const AUTO_DOWNLOAD_ENABLED_KEY = "lumina.update.autoDownload";

/** 读取本地偏好：只有显式存了 "off" 才关闭，缺省（首次运行）＝开启。 */
export function parseAutoCheckEnabled(stored: string | null | undefined): boolean {
  return String(stored ?? "").trim().toLowerCase() !== "off";
}

/**
 * 自动下载偏好：与自动检查相反，缺省（首次运行）＝关闭。
 * 只有显式存了 "on" 才开启——自动下载安装是副作用更强的行为，默认必须保守。
 */
export function parseAutoDownloadEnabled(stored: string | null | undefined): boolean {
  return String(stored ?? "").trim().toLowerCase() === "on";
}

/**
 * 自动检查的节流判定：距上次检查未满间隔就不重复发起。
 * `lastCheckAt` 为 0 表示从未检查过 → 允许立刻检查。
 */
export function shouldAutoCheckNow(now: number, lastCheckAt: number): boolean {
  if (!Number.isFinite(now)) return false;
  if (!Number.isFinite(lastCheckAt) || lastCheckAt <= 0) return true;
  return now - lastCheckAt >= AUTO_CHECK_INTERVAL_MS;
}

/** 侧栏入口上的「有新版本」角标文案。 */
export function updateBadgeText(hasUpdate: boolean): string {
  return hasUpdate ? "检查更新 · 有新版本" : "检查更新";
}

