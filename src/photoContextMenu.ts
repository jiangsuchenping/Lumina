/**
 * 照片右键菜单的全局状态（2026-12-03）。
 *
 * 任意缩略图（浏览网格 / 搜索结果 / 人物相册 / 重复与相似面板 / 原图查看器）
 * 只需在 @contextmenu 里调 openPhotoMenu(event, { photoId?, path? })，
 * App.vue 挂载唯一的 PhotoContextMenu.vue 负责渲染与执行，
 * 避免每个列表各写一套菜单、各处理一遍关闭逻辑。
 */
import { reactive } from "vue";

export interface PhotoMenuTarget {
  photoId?: string;
  path?: string;
  label?: string;
}

interface MenuState {
  open: boolean;
  x: number;
  y: number;
  target: PhotoMenuTarget | null;
}

export const photoMenuState = reactive<MenuState>({
  open: false,
  x: 0,
  y: 0,
  target: null,
});

/** 打开菜单：按钮固定宽度约 150px，按视口边界收拢，避免右下角溢出。
 *  高度按两行菜单（定位 + 标签）留 96px，否则贴底时第二项被切掉。 */
export function openPhotoMenu(e: MouseEvent, target: PhotoMenuTarget): void {
  e.preventDefault();
  e.stopPropagation();
  photoMenuState.x = Math.max(4, Math.min(e.clientX, window.innerWidth - 166));
  photoMenuState.y = Math.max(4, Math.min(e.clientY, window.innerHeight - 96));
  photoMenuState.target = target;
  photoMenuState.open = true;
}

export function closePhotoMenu(): void {
  photoMenuState.open = false;
  photoMenuState.target = null;
}
