/**
 * 启动错误页的纯逻辑（P1-13）。
 *
 * 为什么抽出来：标题、正文和按钮可见性原本写在 StartupError.vue 的
 * <script setup> 里，node 无法 import .vue，导致 P0-3 的真机用例
 * TC-C1（三个按钮）、TC-C5（含「不影响原图」）、TC-C6（无强制继续）
 * 从没有自动化覆盖。抽成无 Vue 依赖的 .ts 后用 node:test 直接测。
 *
 * 所有中文文案与按钮顺序与抽取前逐字一致。
 */

/** 与 Rust `StartupStatus` 的 5 个序列化键逐字一致（契约快照由 hardening.rs 钉死）。 */
export interface StartupStatus {
  state: "ok" | "dbOpenFailed" | "migrationFailed" | "corrupted" | "locked";
  message: string | null;
  dataDir: string;
  canRebuild: boolean;
  otherPid: number | null;
}

/** 错误页可能出现的按钮 id，数组顺序即 DOM 顺序。 */
export type StartupButton = "retry" | "rebuild" | "openDataDir" | "quit";

/** 标题：逐字沿用原 StartupError.vue 的 switch。 */
export function startupTitle(s: StartupStatus): string {
  switch (s.state) {
    case "dbOpenFailed": return "无法打开索引库";
    case "migrationFailed": return "索引库升级失败";
    case "corrupted": return "索引库损坏";
    case "locked": return "已有一个 Lumina 在运行";
    default: return "启动失败";
  }
}

/** 正文：逐字沿用原 StartupError.vue 的 switch。 */
export function startupBody(s: StartupStatus): string {
  switch (s.state) {
    case "dbOpenFailed":
      return "索引目录不可写或被占用。Lumina 没有改动任何原图，请检查下面的数据目录后重试。";
    case "migrationFailed":
      return "索引库结构升级失败。原图不受影响，请查看数据目录与下方错误详情。";
    case "corrupted":
      return "索引库自检未通过。不影响原图，可重建索引；旧库会改名保留，不会直接删除。";
    case "locked":
      return "另一个 Lumina 实例正在使用这个索引库。请切回那个窗口，本窗口不会改动任何数据。";
    default:
      return "启动时发生未知错误，原图不受影响。";
  }
}

/**
 * 按钮列表：一次性钉死按钮的**组合**，避免三个布尔各自正确但组合错误。
 * C1（dbOpenFailed + 有目录）= 三个按钮；C6（locked）= 只有退出。
 */
export function startupButtons(s: StartupStatus): StartupButton[] {
  const out: StartupButton[] = [];
  if (s.state === "dbOpenFailed") out.push("retry");
  if (s.state === "corrupted" && s.canRebuild) out.push("rebuild");
  if (s.state !== "locked" && !!s.dataDir) out.push("openDataDir");
  out.push("quit");
  return out;
}
