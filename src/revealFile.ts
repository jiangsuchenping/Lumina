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
    const msg = String(e);
    // 原图已被删除/移动时后端返回「文件不存在: ...」，转成用户能理解的原因，
    // 而不是把原始错误直接抛给用户（配合列表已隐藏缺失照片，这里兜底旧数据/竞态）。
    if (msg.includes("文件不存在")) {
      return "原图已不存在（可能已被删除或移动）";
    }
    return msg;
  }
}
