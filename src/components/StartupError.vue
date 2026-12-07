<script setup lang="ts">
import { computed, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  startupTitle,
  startupBody,
  startupButtons,
  type StartupStatus,
} from "../startupStatusModel";

const props = defineProps<{ status: StartupStatus }>();
const busy = ref(false);
const hint = ref("");

// P1-13：标题/正文/按钮判定抽到 startupStatusModel.ts，由 node:test 直接覆盖；
// 这里只做薄调用，模板 DOM 与中文文案逐字不变。
const title = computed(() => startupTitle(props.status));
const body = computed(() => startupBody(props.status));
const buttons = computed(() => startupButtons(props.status));
const showRetry = computed(() => buttons.value.includes("retry"));
const showRebuild = computed(() => buttons.value.includes("rebuild"));
const showDataDir = computed(() => buttons.value.includes("openDataDir"));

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
  background: var(--subtle);
  color: var(--text);
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "Microsoft YaHei", sans-serif;
}
.startup-card {
  width: min(560px, calc(100vw - 48px));
  background: var(--panel);
  border: 1px solid var(--line);
  border-radius: 14px;
  box-shadow: var(--shadow-lg);
  padding: 32px;
}
.startup-mark {
  width: 40px; height: 40px; border-radius: 50%;
  background: var(--danger-bg); color: var(--danger-text-strong);
  font-size: 24px; font-weight: 700;
  display: flex; align-items: center; justify-content: center;
  margin-bottom: 16px;
}
h1 { font-size: 22px; margin: 0 0 12px; }
.startup-body { font-size: 14px; line-height: 1.7; margin: 0 0 12px; }
.startup-detail {
  font-size: 12px; color: var(--danger-text); background: var(--danger-bg);
  border: 1px solid var(--danger-line); border-radius: 6px;
  padding: 9px 12px; line-height: 1.6; word-break: break-all;
}
.startup-path { font-size: 12px; color: var(--muted); word-break: break-all; }
.startup-path code { background: var(--subtle); border-radius: 4px; padding: 2px 5px; }
.startup-hint { font-size: 12px; color: var(--warn-text); background: var(--warn-bg); border-radius: 6px; padding: 8px 10px; }
.startup-actions { display: flex; flex-wrap: wrap; gap: 10px; margin-top: 22px; }
button {
  border: 1px solid var(--line-strong); background: var(--panel); color: var(--muted);
  border-radius: 7px; padding: 9px 16px; font-size: 13px; cursor: pointer;
}
button:hover { background: var(--subtle); }
button.primary { background: var(--accent-strong); border-color: var(--accent-strong); color: var(--on-solid); }
button.primary:hover { background: var(--accent-text); }
button:disabled { opacity: 0.55; cursor: default; }
.startup-note { margin: 20px 0 0; font-size: 11px; color: var(--dim); }
</style>
