import { invoke } from "@tauri-apps/api/core";

/**
 * 在系统文件管理器中定位并选中文件/目录（2026-12-03）。
 * 返回 null 表示成功；否则返回可读错误文案，由调用方显示给用户。
 */
export async function revealFile(path: string): Promise<string | null> {
  if (!path) return "没有可定位的文件路径";
  try {
    await invoke("reveal_in_folder", { path });
    return null;
  } catch (e) {
    return String(e);
  }
}
