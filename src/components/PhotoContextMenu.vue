<script setup lang="ts">
/**
 * 全局照片右键菜单（2026-12-03，P1-9 增补「标签…」）。
 *
 * 所有图片/文件图标统一从这里提供：
 * - 「打开文件位置」：只有 photoId 时（人物相册人脸）先查库解析路径；
 * - 「标签…」：只在有 photoId 时出现（没有可靠的反查命令，不猜路径）；
 *   点击后把 photoId 交给 App.vue 打开 TagPicker。
 *
 * 人脸隐私：本组件不输出 console、不把人脸图片或特征写入日志；
 * 只把用户的定位结果通过 notice 事件交给 App.vue 提示。
 */
import { onMounted, onBeforeUnmount } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { photoMenuState, closePhotoMenu } from "../photoContextMenu";
import { revealFile } from "../revealFile";

const emit = defineEmits<{
  (e: "notice", message: string): void;
  (e: "tag", photoId: string): void;
}>();

async function locate(): Promise<void> {
  const target = photoMenuState.target;
  closePhotoMenu();
  if (!target) return;

  let path = target.path ?? "";
  if (!path && target.photoId) {
    try {
      path = await invoke<string>("photo_path_by_id", { photoId: target.photoId });
    } catch (e) {
      emit("notice", `定位文件失败: ${e}`);
      return;
    }
  }
  if (!path) {
    emit("notice", "定位文件失败: 没有可用的原图路径");
    return;
  }
  const err = await revealFile(path);
  emit("notice", err ? `定位文件失败: ${err}` : `已定位到: ${path}`);
}

/** 先取出 photoId 再关菜单（关菜单会清空 target）。 */
function tagPhoto(): void {
  const photoId = photoMenuState.target?.photoId;
  closePhotoMenu();
  if (photoId) emit("tag", photoId);
}

function onKeydown(e: KeyboardEvent): void {
  if (e.key === "Escape" && photoMenuState.open) {
    // 菜单优先吃掉 Esc，避免同时关闭查看器/面板
    e.stopPropagation();
    closePhotoMenu();
  }
}

function onPointerDown(e: PointerEvent): void {
  if (!photoMenuState.open) return;
  const el = e.target as HTMLElement | null;
  if (!el?.closest(".photo-ctx-menu")) closePhotoMenu();
}

onMounted(() => {
  window.addEventListener("keydown", onKeydown, true);
  window.addEventListener("pointerdown", onPointerDown, true);
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKeydown, true);
  window.removeEventListener("pointerdown", onPointerDown, true);
});
</script>

<template>
  <div
    v-if="photoMenuState.open"
    class="photo-ctx-menu"
    :style="{ left: `${photoMenuState.x}px`, top: `${photoMenuState.y}px` }"
    @contextmenu.prevent
  >
    <button title="在系统文件管理器中显示并选中原图" @click="locate">📂 打开文件位置</button>
    <button
      v-if="photoMenuState.target?.photoId"
      title="给这张照片打标签（只改索引，不动原图）"
      @click="tagPhoto"
    >
      🏷 标签…
    </button>
  </div>
</template>

<style scoped>
.photo-ctx-menu {
  position: fixed;
  z-index: 300;
  min-width: 150px;
  padding: 4px;
  background: var(--panel);
  border: 1px solid var(--line);
  border-radius: 6px;
  box-shadow: var(--shadow-pop);
}
.photo-ctx-menu button {
  display: block;
  width: 100%;
  padding: 7px 10px;
  border: 0;
  border-radius: 4px;
  background: transparent;
  color: var(--text);
  font-size: 13px;
  text-align: left;
  cursor: pointer;
}
.photo-ctx-menu button:hover {
  background: var(--info-bg);
  color: var(--info-text);
}
</style>
