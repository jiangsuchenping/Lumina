<script setup lang="ts">
/**
 * 全局照片右键菜单（2026-12-03）：所有图片/文件图标统一从这里提供
 * 「打开文件位置」一项。仅有 photoId 时（人物相册人脸）先查库解析路径。
 *
 * 人脸隐私：本组件不输出 console、不把人脸图片或特征写入日志；
 * 只把用户的定位结果通过 notice 事件交给 App.vue 提示。
 */
import { onMounted, onBeforeUnmount } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { photoMenuState, closePhotoMenu } from "../photoContextMenu";
import { revealFile } from "../revealFile";

const emit = defineEmits<{ (e: "notice", message: string): void }>();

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
  </div>
</template>

<style scoped>
.photo-ctx-menu {
  position: fixed;
  z-index: 300;
  min-width: 150px;
  padding: 4px;
  background: #fff;
  border: 1px solid #dbe3ef;
  border-radius: 6px;
  box-shadow: 0 8px 24px rgba(15, 23, 42, 0.18);
}
.photo-ctx-menu button {
  display: block;
  width: 100%;
  padding: 7px 10px;
  border: 0;
  border-radius: 4px;
  background: transparent;
  color: #1f2937;
  font-size: 13px;
  text-align: left;
  cursor: pointer;
}
.photo-ctx-menu button:hover {
  background: #eff6ff;
  color: #1e40af;
}
</style>
