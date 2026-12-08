<script setup lang="ts">
// 在线升级面板：查看当前版本 / 手动检查 / 下载安装 / 重启，并开关「每 30 分钟自动检查」。
// 状态与副作用都在 src/updateService.ts，本组件只读状态 + 触发动作。
import { onMounted } from "vue";
import {
  updateState,
  checkForUpdate,
  installUpdate,
  restartNow,
  setAutoCheckEnabled,
  setAutoDownloadEnabled,
  currentTitleText,
  currentProgressText,
} from "../updateService";

const emit = defineEmits<{ (e: "close"): void }>();

onMounted(() => {
  if (!updateState.current) {
    void checkForUpdate(false);
  }
});
</script>

<template>
  <div class="up-mask" @click.self="emit('close')">
    <div class="up-panel">
      <div class="up-head">
        <h2>检查更新</h2>
        <button class="up-close" title="关闭 (Esc)" @click="emit('close')">✕</button>
      </div>

      <p class="up-current">当前版本：v{{ updateState.current || "读取中…" }}</p>

      <div class="up-actions">
        <button
          type="button"
          :disabled="updateState.stage === 'checking' || updateState.stage === 'downloading' || updateState.stage === 'installing'"
          @click="checkForUpdate(true)"
        >
          {{ updateState.stage === "checking" ? "检查中…" : "检查更新" }}
        </button>
        <button v-if="updateState.stage === 'available'" type="button" @click="installUpdate">下载并安装</button>
        <button v-if="updateState.stage === 'done'" type="button" @click="restartNow">重启</button>
      </div>

      <p v-if="updateState.stage === 'uptodate'" class="up-ok">{{ currentTitleText() }}</p>
      <p v-if="updateState.stage === 'downloading'" class="up-line">{{ currentProgressText() }}</p>
      <p v-else-if="updateState.stage === 'installing'" class="up-line">正在安装更新…（应用会短暂关闭）</p>
      <p v-else-if="updateState.stage === 'done'" class="up-line">更新已安装，点「重启」立即生效</p>

      <div v-if="updateState.stage === 'downloading'" class="up-progress">
        <div
          class="up-progress-fill"
          :style="{ width: updateState.total > 0 ? `${Math.min(100, Math.round((updateState.downloaded / updateState.total) * 100))}%` : '0%' }"
        />
      </div>

      <div v-if="updateState.info" class="up-info">
        <p class="up-title">{{ currentTitleText() }}</p>
        <p v-if="updateState.info.date" class="up-muted">发布时间：{{ updateState.info.date }}</p>
        <pre v-if="updateState.info.notes" class="up-notes">{{ updateState.info.notes }}</pre>
      </div>

      <p v-if="updateState.error" class="up-error">{{ updateState.error }}</p>

      <label class="up-check">
        <input
          type="checkbox"
          :checked="updateState.autoCheckEnabled"
          @change="setAutoCheckEnabled(($event.target as HTMLInputElement).checked)"
        />
        每 30 分钟自动检查一次（只查版本，不自动下载安装）
      </label>

      <label class="up-check" :class="{ dim: !updateState.autoCheckEnabled }">
        <input
          type="checkbox"
          :checked="updateState.autoDownloadEnabled"
          :disabled="!updateState.autoCheckEnabled"
          @change="setAutoDownloadEnabled(($event.target as HTMLInputElement).checked)"
        />
        发现新版本时自动下载安装（默认关；安装前仍校验签名，重启需手动点「重启」）
      </label>

      <p class="up-muted up-hint">
        更新包从 GitHub Releases 下载，安装前会校验 Ed25519 签名；照片库与索引不受影响。
      </p>
    </div>
  </div>
</template>

<style scoped>
.up-mask {
  position: fixed; inset: 0; z-index: 900;
  display: flex; align-items: center; justify-content: center;
  background: var(--scrim);
}
.up-panel {
  width: 460px; max-width: calc(100vw - 32px); max-height: calc(100vh - 64px); overflow: auto;
  padding: 18px 20px; border-radius: 12px;
  background: var(--panel); color: var(--text); border: 1px solid var(--line);
  box-shadow: var(--shadow-lg);
}
.up-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 6px; }
.up-head h2 { margin: 0; font-size: 15px; }
.up-close { border: none; background: transparent; color: var(--dim); font-size: 16px; cursor: pointer; }
.up-current { margin: 4px 0 12px; font-size: 13px; color: var(--dim); }
.up-actions { display: flex; gap: 8px; margin-bottom: 12px; }
.up-actions button {
  padding: 7px 14px; border-radius: 8px; cursor: pointer; font-size: 13px;
  border: 1px solid var(--line); background: var(--bg); color: var(--text);
}
.up-actions button:disabled { opacity: 0.55; cursor: not-allowed; }
.up-line { margin: 0 0 8px; font-size: 13px; }
.up-ok { margin: 0 0 8px; font-size: 13px; color: var(--ok-text); }
.up-progress { height: 6px; border-radius: 3px; background: var(--line); overflow: hidden; margin-bottom: 10px; }
.up-progress-fill { height: 100%; background: var(--accent); transition: width 0.15s linear; }
.up-info { border-top: 1px solid var(--line); padding-top: 10px; margin-bottom: 10px; }
.up-title { margin: 0 0 4px; font-size: 13px; }
.up-muted { margin: 0; font-size: 12px; color: var(--dim); }
.up-notes {
  margin: 8px 0 0; padding: 8px; max-height: 140px; overflow: auto;
  font-size: 12px; line-height: 1.5; white-space: pre-wrap;
  background: var(--bg); border: 1px solid var(--line); border-radius: 8px;
}
.up-error { margin: 0 0 10px; font-size: 12px; color: var(--danger-text); }
.up-check {
  display: flex; align-items: center; gap: 6px; margin: 4px 0 8px;
  font-size: 12px; color: var(--text); cursor: pointer;
}
.up-check.dim { opacity: 0.55; }
.up-hint { margin-top: 6px; line-height: 1.5; }
</style>
