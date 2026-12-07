<script setup lang="ts">
// P1-17 主色回填面板：把 P1-3 已冻结的三条命令接到前端（报告 / 回填 / 取消）。
// 类型与纯逻辑唯一来源：src/colorBackfillLogic.ts（契约 PAIRS 指向该文件）。
import { ref, computed, onMounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import {
  DEFAULT_LIMIT,
  normalizeLimit,
  coveragePct,
  sortedBuckets,
  reportLine,
  backfillTitle,
  type ColorBackfillResult,
  type ColorReport,
  type CancelResult,
} from "../colorBackfillLogic";

const emit = defineEmits<{ (e: "close"): void; (e: "changed"): void }>();

const report = ref<ColorReport | null>(null);
const loadError = ref("");
const loading = ref(false);
const running = ref(false);
const result = ref<ColorBackfillResult | null>(null);
const limit = ref<number | null>(DEFAULT_LIMIT);
const retryFailed = ref(false);
const actionMsg = ref("");
const actionError = ref("");

const limitValid = computed(() => normalizeLimit(limit.value) !== null);
const buckets = computed(() => sortedBuckets(report.value?.byBucket ?? {}));
const pct = computed(() => (report.value ? coveragePct(report.value) : 0));

async function loadReport() {
  loading.value = true;
  loadError.value = "";
  try {
    report.value = await invoke<ColorReport>("color_report");
  } catch (e) {
    loadError.value = `读取主色报告失败: ${e}`;
  } finally {
    loading.value = false;
  }
}

async function startBackfill() {
  const l = normalizeLimit(limit.value);
  if (l === null) {
    actionError.value = "limit 必须在 1 到 2000 之间";
    return;
  }
  running.value = true;
  result.value = null;
  actionMsg.value = "";
  actionError.value = "";
  try {
    const v = await invoke<ColorBackfillResult>("backfill_colors", {
      limit: l,
      retryFailed: retryFailed.value,
    });
    result.value = v;
    actionMsg.value = backfillTitle(v);
    emit("changed");
    await loadReport();
  } catch (e) {
    actionError.value = `主色回填失败: ${e}`;
  } finally {
    running.value = false;
  }
}

async function cancelBackfill() {
  actionMsg.value = "";
  actionError.value = "";
  try {
    const v = await invoke<CancelResult>("cancel_color_backfill");
    actionMsg.value = v?.cancelled
      ? "已请求取消，当前张跑完后停；未处理的仍保留"
      : "未找到进行中的回填";
  } catch (e) {
    actionError.value = `取消回填失败: ${e}`;
  }
}

// 真机 TC-Z2（2026-12-07）：面板打开即拉报告——此前 onMounted 只 import 未调用，
// 报告永不加载、永久停在「读取中…」。
onMounted(loadReport);
</script>

<template>
  <div class="cb-mask" @click.self="emit('close')">
    <div class="cb-panel">
      <div class="cb-head">
        <h2>主色回填</h2>
        <button class="cb-close" title="关闭 (Esc)" @click="emit('close')">✕</button>
      </div>

      <p v-if="loadError" class="cb-error">
        {{ loadError }}
        <button type="button" @click="loadReport">重试</button>
      </p>

      <div v-if="report" class="cb-report">
        <p class="cb-line">{{ reportLine(report) }}</p>
        <div class="cb-progress"><div class="cb-progress-fill" :style="{ width: `${pct}%` }" /></div>
        <div class="cb-buckets">
          <div v-for="[name, n] in buckets" :key="name" class="cb-bucket">
            <span class="cb-swatch" :class="`cb-${name}`" />
            <span class="cb-bucket-name">{{ name }}</span>
            <span class="cb-bucket-n">{{ n }}</span>
          </div>
        </div>
      </div>
      <p v-else-if="!loadError" class="cb-muted">读取中…</p>

      <div class="cb-actions">
        <label class="cb-field">
          每批上限
          <input v-model.number="limit" type="number" min="1" max="2000" :disabled="running" />
        </label>
        <label class="cb-check">
          <input v-model="retryFailed" type="checkbox" :disabled="running" />
          重试失败项
        </label>
        <button type="button" :disabled="running || !limitValid" @click="startBackfill">
          {{ running ? "回填中…" : "开始回填" }}
        </button>
        <button type="button" :disabled="!running" @click="cancelBackfill">取消回填</button>
      </div>
      <p v-if="!limitValid" class="cb-error">limit 必须在 1 到 2000 之间</p>
      <p v-if="actionMsg" class="cb-ok">{{ actionMsg }}</p>
      <p v-if="actionError" class="cb-error">{{ actionError }}</p>
      <p class="cb-hint">未上色的照片不会出现在「多维筛选 → 主色」里；扫描新照片时会自动上色。</p>
    </div>
  </div>
</template>

<style scoped>
.cb-mask {
  position: fixed; inset: 0; z-index: 900;
  background: var(--scrim);
  display: flex; justify-content: flex-end;
}
.cb-panel {
  width: min(460px, 92vw); height: 100vh;
  background: var(--panel); box-shadow: var(--shadow-drawer);
  display: flex; flex-direction: column; overflow-y: auto;
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "Microsoft YaHei", sans-serif;
  color: var(--text);
}
.cb-head {
  display: flex; align-items: center; justify-content: space-between;
  padding: 16px 18px 10px; border-bottom: 1px solid var(--sunken);
}
.cb-head h2 { margin: 0; font-size: 16px; }
.cb-close {
  border: none; background: transparent; font-size: 16px; color: var(--muted);
  cursor: pointer; padding: 4px 8px; border-radius: 6px;
}
.cb-close:hover { background: var(--subtle); color: var(--text); }
.cb-report { padding: 14px 18px; }
.cb-line { margin: 0 0 8px; font-size: 14px; font-weight: 600; }
.cb-progress { height: 6px; background: var(--sunken); border-radius: 3px; overflow: hidden; }
.cb-progress-fill { height: 100%; background: var(--accent); }
.cb-buckets {
  margin-top: 12px; display: grid; grid-template-columns: 1fr 1fr; gap: 6px 12px;
}
.cb-bucket { display: flex; align-items: center; font-size: 12px; }
.cb-swatch { width: 10px; height: 10px; border-radius: 2px; margin-right: 6px; background: var(--sunken); }
.cb-red { background: var(--sw-red); } .cb-orange { background: var(--sw-orange); }
.cb-yellow { background: var(--sw-yellow); } .cb-green { background: var(--sw-green); }
.cb-cyan { background: var(--sw-cyan); } .cb-blue { background: var(--sw-blue); }
.cb-purple { background: var(--sw-purple); } .cb-monochrome { background: var(--sw-gray); }
.cb-bucket-name { flex: 1; color: var(--muted); }
.cb-bucket-n { font-variant-numeric: tabular-nums; font-weight: 600; }
.cb-actions {
  display: flex; flex-wrap: wrap; align-items: center; gap: 10px;
  padding: 14px 18px; border-top: 1px solid var(--sunken);
}
.cb-field { display: flex; align-items: center; gap: 6px; font-size: 13px; }
.cb-field input { width: 76px; padding: 5px 7px; border: 1px solid var(--line-strong); border-radius: 6px; }
.cb-check { display: flex; align-items: center; gap: 5px; font-size: 13px; }
.cb-actions button {
  padding: 6px 12px; border: 1px solid var(--line-strong); background: var(--panel);
  border-radius: 6px; cursor: pointer; font-size: 13px;
}
.cb-actions button:first-of-type { background: var(--accent); border-color: var(--accent); color: var(--on-solid); }
.cb-actions button:disabled { opacity: 0.5; cursor: not-allowed; }
.cb-ok, .cb-error, .cb-muted, .cb-hint { margin: 6px 18px; font-size: 12px; }
.cb-ok { color: var(--sw-green); } .cb-error { color: var(--danger-text-strong); } .cb-muted, .cb-hint { color: var(--muted); }
.cb-hint { margin-top: auto; padding-top: 10px; border-top: 1px solid var(--sunken); }
</style>
