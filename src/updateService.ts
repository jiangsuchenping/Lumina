/**
 * 在线升级的副作用层：插件调用 + 定时自动检查 + 共享状态。
 *
 * 分层约定：
 * - `updateLogic.ts`：纯函数（版本比较/文案/节流判定），node 单测直接跑；
 * - `updateService.ts`（本文件）：唯一持有插件 API 与定时器的地方，全应用共用一份状态；
 * - `UpdatePanel.vue`：只读状态 + 渲染 + 触发动作，不再自己调插件。
 *
 * 自动检查策略（用户 2026-12-08 要求）：每 30 分钟查一次清单；
 * **默认只查不装** —— 发现新版本只提示，下载与安装必须用户点；
 * 可选「发现新版本时自动下载安装」开关（默认关，用户 2026-12-08 追加）：
 * 开启后自动检查发现新版本会直接下载并安装（签名校验兜底），但**不自动重启**——
 * 重启会打断用户工作，重启保留手动按钮；
 * 自动检查失败静默（不弹错误），只有手动检查才提示原因。
 */

import { reactive } from "vue";
import { getVersion } from "@tauri-apps/api/app";
import { check } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import {
  isNewer,
  progressText,
  updateTitle,
  upToDateText,
  friendlyUpdateError,
  accumulateChunk,
  parseAutoCheckEnabled,
  parseAutoDownloadEnabled,
  shouldAutoCheckNow,
  AUTO_CHECK_INTERVAL_MS,
  AUTO_CHECK_ENABLED_KEY,
  AUTO_DOWNLOAD_ENABLED_KEY,
  FIRST_AUTO_CHECK_DELAY_MS,
  type UpdateStage,
  type UpdateInfo,
} from "./updateLogic";

/** 全应用共享的升级状态。 */
export const updateState = reactive({
  /** 当前阶段 */
  stage: "idle" as UpdateStage,
  /** 当前应用版本 */
  current: "",
  /** 发现的新版本信息 */
  info: null as UpdateInfo | null,
  /** 已下载字节 */
  downloaded: 0,
  /** 总字节（0 = 服务端没给 Content-Length） */
  total: 0,
  /** 错误文案（仅手动检查/安装失败时显示） */
  error: "",
  /** 侧栏角标是否显示「有新版本」 */
  hasUpdate: false,
  /** 自动检查是否开启 */
  autoCheckEnabled: true,
  /** 发现新版本后是否自动下载安装（默认关，重启仍需手动） */
  autoDownloadEnabled: false,
  /** 上次检查时间戳（ms） */
  lastCheckAt: 0,
  /** 自动检查发现新版本时的提示（两种视图都可见） */
  notice: "",
});

let intervalTimer: number | null = null;
let firstTimer: number | null = null;

/** 侧栏角标文案（纯逻辑在 updateLogic，这里只做状态取值）。 */
export function updateEntryText(): string {
  return updateState.hasUpdate ? "检查更新 · 有新版本" : "检查更新";
}

/** 面板标题文案。 */
export function currentTitleText(): string {
  if (updateState.stage === "uptodate") return upToDateText(updateState.current);
  if (updateState.info) return updateTitle(updateState.current, updateState.info);
  return "";
}

/** 下载进度文案。 */
export function currentProgressText(): string {
  return progressText(updateState.downloaded, updateState.total);
}

function loadAutoCheckPref(): boolean {
  try {
    const enabled = parseAutoCheckEnabled(localStorage.getItem(AUTO_CHECK_ENABLED_KEY));
    updateState.autoCheckEnabled = enabled;
    return enabled;
  } catch {
    return true;
  }
}

function saveAutoCheckPref(enabled: boolean): void {
  updateState.autoCheckEnabled = enabled;
  try {
    localStorage.setItem(AUTO_CHECK_ENABLED_KEY, enabled ? "on" : "off");
  } catch {
    /* 隐私模式等场景写不进去：内存状态仍然生效 */
  }
}

function loadAutoDownloadPref(): boolean {
  try {
    const enabled = parseAutoDownloadEnabled(localStorage.getItem(AUTO_DOWNLOAD_ENABLED_KEY));
    updateState.autoDownloadEnabled = enabled;
    return enabled;
  } catch {
    return false;
  }
}

function saveAutoDownloadPref(enabled: boolean): void {
  updateState.autoDownloadEnabled = enabled;
  try {
    localStorage.setItem(AUTO_DOWNLOAD_ENABLED_KEY, enabled ? "on" : "off");
  } catch {
    /* 隐私模式等场景写不进去：内存状态仍然生效 */
  }
}

/**
 * 检查更新。
 * @param manual 手动点击时为 true —— 失败要显示原因；自动检查失败静默。
 */
export async function checkForUpdate(manual: boolean): Promise<void> {
  if (updateState.stage === "checking" || updateState.stage === "downloading") return;
  updateState.stage = "checking";
  updateState.error = "";
  updateState.downloaded = 0;
  updateState.total = 0;
  try {
    const update = await check();
    updateState.lastCheckAt = Date.now();
    if (!update) {
      updateState.stage = "uptodate";
      updateState.info = null;
      updateState.hasUpdate = false;
      updateState.notice = "";
      return;
    }
    // 插件只在清单版本更高时才返回 update；这里再判一次，防止清单写了更旧的版本
    if (!isNewer(updateState.current, update.version)) {
      updateState.stage = "uptodate";
      updateState.info = null;
      updateState.hasUpdate = false;
      updateState.notice = "";
      return;
    }
    updateState.info = {
      version: update.version,
      notes: update.body ?? "",
      date: update.date ?? "",
    };
    updateState.stage = "available";
    updateState.hasUpdate = true;
    updateState.notice = `发现新版本 v${update.version.replace(/^[vV]/, "")}，点「检查更新」可下载安装`;
    // 自动检查（非手动）且开了「自动下载安装」→ 自动下载并安装（验签兜底）；
    // 不自动重启，重启保留给手动「重启」按钮。
    if (!manual && updateState.autoDownloadEnabled) {
      updateState.notice = `发现新版本 v${update.version.replace(/^[vV]/, "")}，正在自动下载安装…`;
      void installUpdate();
    }
  } catch (e) {
    updateState.lastCheckAt = Date.now();
    updateState.stage = "error";
    updateState.info = null;
    updateState.hasUpdate = false;
    if (manual) {
      updateState.error = friendlyUpdateError(e);
    } else {
      // 自动检查失败不打扰用户：只留错误文案供「检查更新」面板查看
      updateState.error = friendlyUpdateError(e);
    }
  }
}

/** 下载并安装（必须用户点击才走）。 */
export async function installUpdate(): Promise<void> {
  if (updateState.stage === "downloading" || updateState.stage === "installing") return;
  updateState.stage = "downloading";
  updateState.error = "";
  try {
    const update = await check();
    if (!update) {
      updateState.stage = "uptodate";
      updateState.hasUpdate = false;
      updateState.notice = "";
      return;
    }
    await update.downloadAndInstall((event) => {
      switch (event.event) {
        case "Started":
          updateState.total = event.data.contentLength ?? 0;
          updateState.downloaded = 0;
          break;
        case "Progress":
          updateState.downloaded = accumulateChunk(updateState.downloaded, event.data.chunkLength);
          break;
        case "Finished":
          updateState.stage = "installing";
          break;
        default:
          break;
      }
    });
    updateState.stage = "done";
    updateState.hasUpdate = false;
    updateState.notice = "";
  } catch (e) {
    updateState.error = friendlyUpdateError(e);
    updateState.stage = "error";
  }
}

/** 安装完成后重启应用。 */
export async function restartNow(): Promise<void> {
  try {
    await relaunch();
  } catch (e) {
    updateState.error = `重启失败，请手动关闭再打开：${e}`;
  }
}

/** 开关自动检查并持久化。 */
export function setAutoCheckEnabled(enabled: boolean): void {
  saveAutoCheckPref(enabled);
  if (enabled) {
    startAutoCheck();
  } else {
    stopAutoCheck();
  }
}

/** 开关「发现新版本自动下载安装」并持久化。 */
export function setAutoDownloadEnabled(enabled: boolean): void {
  saveAutoDownloadPref(enabled);
}

/** 启动定时器：启动后 60 秒首次检查，之后每 30 分钟一次。 */
export function startAutoCheck(): void {
  stopAutoCheck();
  if (!updateState.autoCheckEnabled) return;
  firstTimer = window.setTimeout(() => {
    void checkForUpdate(false);
    intervalTimer = window.setInterval(() => {
      // 节流：页面被挂起/休眠后定时器会堆积，这里按时间戳再判一次
      if (shouldAutoCheckNow(Date.now(), updateState.lastCheckAt)) {
        void checkForUpdate(false);
      }
    }, AUTO_CHECK_INTERVAL_MS);
  }, FIRST_AUTO_CHECK_DELAY_MS);
}

/** 停止定时器（组件卸载时调用）。 */
export function stopAutoCheck(): void {
  if (firstTimer !== null) {
    window.clearTimeout(firstTimer);
    firstTimer = null;
  }
  if (intervalTimer !== null) {
    window.clearInterval(intervalTimer);
    intervalTimer = null;
  }
}

/** 应用启动时调用：读版本号、读偏好、起定时器。 */
export async function initUpdateService(): Promise<void> {
  try {
    updateState.current = await getVersion();
  } catch {
    updateState.current = "未知";
  }
  loadAutoCheckPref();
  loadAutoDownloadPref();
  startAutoCheck();
}
