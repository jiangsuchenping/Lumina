<script setup lang="ts">
import { computed, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

export interface StartupStatus {
  state: "ok" | "dbOpenFailed" | "migrationFailed" | "corrupted" | "locked";
  message: string | null;
  dataDir: string;
  canRebuild: boolean;
  otherPid: number | null;
}

const props = defineProps<{ status: StartupStatus }>();
const busy = ref(false);
const hint = ref("");

const title = computed(() => {
  switch (props.status.state) {
    case "dbOpenFailed": return "无法打开索引库";
    case "migrationFailed": return "索引库升级失败";
    case "corrupted": return "索引库损坏";
    case "locked": return "已有一个 Lumina 在运行";
    default: return "启动失败";
  }
});

const body = computed(() => {
  switch (props.status.state) {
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
});

const showRetry = computed(() => props.status.state === "dbOpenFailed");
const showRebuild = computed(() => props.status.state === "corrupted" && props.status.canRebuild);
const showDataDir = computed(() => props.status.state !== "locked" && !!props.status.dataDir);

async function retry() {
  hint.value = "正在重试…";
  window.location.reload();
}

async function openDataDir() {
  try {
    await invoke("open_data_dir");
  } catch (e) {
    hint.value = `无法自动打开数据目录，请手动复制下面的路径：${e}`;
  }
}

async function rebuild() {
  const ok = window.confirm(
    "确定重建索引库吗？\n\n旧库会改名保留（不会删除），原图不受影响。\n重建后需要重新启动 Lumina，并重新扫描照片。"
  );
  if (!ok) return;
  busy.value = true;
  hint.value = "正在安排重建…";
  try {
    const r = await invoke<{ ok: boolean; needRestart: boolean }>("rebuild_index_db", { confirm: true });
    if (r.needRestart) {
      hint.value = "已安排重建，重启后生效。正在关闭窗口…";
      try {
        await getCurrentWindow().close();
      } catch {
        hint.value = "已安排重建。请手动关闭并重新启动 Lumina。";
      }
    }
  } catch (e) {
    hint.value = `重建安排失败：${e}`;
  } finally {
    busy.value = false;
  }
}

async function quit() {
  try {
    await getCurrentWindow().close();
  } catch {
    hint.value = "请手动关闭此窗口。";
  }
}
</script>

<template>
  <div class="startup-shell">
    <div class="startup-card">
      <div class="startup-mark">!</div>
      <h1>{{ title }}</h1>
      <p class="startup-body">{{ body }}</p>
      <p v-if="status.state === 'locked' && status.otherPid" class="startup-detail">
        进程 ID：{{ status.otherPid }}
      </p>
      <p v-if="status.message" class="startup-detail">{{ status.message }}</p>
      <p v-if="showDataDir" class="startup-path">
        数据目录：<code>{{ status.dataDir }}</code>
      </p>
      <p v-if="hint" class="startup-hint">{{ hint }}</p>
      <div class="startup-actions">
        <button v-if="showRetry" class="primary" @click="retry">重试</button>
        <button v-if="showRebuild" class="primary" :disabled="busy" @click="rebuild">重建索引</button>
        <button v-if="showDataDir" @click="openDataDir">打开数据目录</button>
        <button @click="quit">退出</button>
      </div>
      <p class="startup-note">Lumina 只读原图；这里处理的是可重建的索引库。</p>
    </div>
  </div>
</template>

<style scoped>
.startup-shell {
  min-height: 100vh;
  display: flex;
  align-items: center;
  justify-content: center;
  background: #f5f7fb;
  color: #1f2328;
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "Microsoft YaHei", sans-serif;
}
.startup-card {
  width: min(560px, calc(100vw - 48px));
  background: #fff;
  border: 1px solid #e5e7eb;
  border-radius: 14px;
  box-shadow: 0 10px 32px rgba(31, 35, 40, 0.08);
  padding: 32px;
}
.startup-mark {
  width: 40px; height: 40px; border-radius: 50%;
  background: #fff1f0; color: #d92d20;
  font-size: 24px; font-weight: 700;
  display: flex; align-items: center; justify-content: center;
  margin-bottom: 16px;
}
h1 { font-size: 22px; margin: 0 0 12px; }
.startup-body { font-size: 14px; line-height: 1.7; margin: 0 0 12px; }
.startup-detail {
  font-size: 12px; color: #b42318; background: #fff5f4;
  border: 1px solid #fecdca; border-radius: 6px;
  padding: 9px 12px; line-height: 1.6; word-break: break-all;
}
.startup-path { font-size: 12px; color: #6b7280; word-break: break-all; }
.startup-path code { background: #f3f4f6; border-radius: 4px; padding: 2px 5px; }
.startup-hint { font-size: 12px; color: #8a6d1f; background: #fffaeb; border-radius: 6px; padding: 8px 10px; }
.startup-actions { display: flex; flex-wrap: wrap; gap: 10px; margin-top: 22px; }
button {
  border: 1px solid #d0d5dd; background: #fff; color: #344054;
  border-radius: 7px; padding: 9px 16px; font-size: 13px; cursor: pointer;
}
button:hover { background: #f9fafb; }
button.primary { background: #2563eb; border-color: #2563eb; color: #fff; }
button.primary:hover { background: #1d4ed8; }
button:disabled { opacity: 0.55; cursor: default; }
.startup-note { margin: 20px 0 0; font-size: 11px; color: #98a2b3; }
</style>
