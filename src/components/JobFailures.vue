<script setup lang="ts">
import { ref, onMounted, onBeforeUnmount } from "vue";
import { invoke } from "@tauri-apps/api/core";

// P1-15：契约类型与纯判定抽到 failureModel.ts，node:test 可直接覆盖；
// 模板 DOM 与中文文案逐字不变，这里只做薄调用。
import {
  FAILURE_TABS,
  kindLabel,
  countOf as countOfModel,
  shortTime,
  isBenignRetryError,
  DISMISS_CONFIRM_TEXT,
  type FailureRow,
  type FailureCounts,
  type JobKind,
} from "../failureModel";

const emit = defineEmits<{ (e: "close"): void; (e: "changed"): void }>();

// kind 分组 Tab：null = 全部（P1-15：标签与顺序由纯模型定义）
const TABS = FAILURE_TABS;

const activeTab = ref<JobKind | "all">("all");
const rows = ref<FailureRow[]>([]);
const counts = ref<FailureCounts>({ embed: 0, ocr: 0, face: 0, faceBackfill: 0, total: 0 });
const loading = ref(false);
const loadError = ref("");
const busy = ref(false);
const expanded = ref<Record<string, boolean>>({});
const hasMore = ref(false);
const PAGE = 50;

const scroller = ref<HTMLElement | null>(null);

function kindParam(): string | null {
  return activeTab.value === "all" ? null : activeTab.value;
}

/** Tab 徽标数：kind → camelCase 计数键（face_backfill → faceBackfill）。 */
function countOf(k: JobKind | "all"): number {
  return countOfModel(counts.value, k);
}

async function refreshCounts() {
  try {
    counts.value = await invoke<FailureCounts>("failure_counts");
    emit("changed");
  } catch { /* 状态读取失败不打断面板 */ }
}

async function loadFirstPage() {
  loading.value = true;
  loadError.value = "";
  rows.value = [];
  try {
    const page = await invoke<FailureRow[]>("list_job_failures", {
      kind: kindParam(), limit: PAGE, offset: 0,
    });
    rows.value = page;
    hasMore.value = page.length >= PAGE;
  } catch (e) {
    loadError.value = `读取失败清单失败: ${e}`;
  } finally {
    loading.value = false;
  }
}

async function loadMore() {
  if (!hasMore.value || loading.value) return;
  loading.value = true;
  try {
    const page = await invoke<FailureRow[]>("list_job_failures", {
      kind: kindParam(), limit: PAGE, offset: rows.value.length,
    });
    rows.value = [...rows.value, ...page];
    hasMore.value = page.length >= PAGE;
  } catch (e) {
    loadError.value = `读取失败清单失败: ${e}`;
  } finally {
    loading.value = false;
  }
}

function onScroll() {
  const el = scroller.value;
  if (!el) return;
  if (el.scrollTop + el.clientHeight >= el.scrollHeight - 40) void loadMore();
}

function switchTab(k: JobKind | "all") {
  activeTab.value = k;
  void loadFirstPage();
}

/** 单条重试：成功移除该行并刷新计数；「该任务已不存在/不在失败状态」也直接移除行。 */
async function retryRow(row: FailureRow) {
  busy.value = true;
  try {
    await invoke("retry_job", { jobId: row.jobId });
    rows.value = rows.value.filter((r) => r.jobId !== row.jobId);
    await refreshCounts();
  } catch (e) {
    const msg = String(e);
    if (isBenignRetryError(msg)) {
      rows.value = rows.value.filter((r) => r.jobId !== row.jobId);
      await refreshCounts();
    } else {
      loadError.value = `重试失败: ${msg}`;
    }
  } finally {
    busy.value = false;
  }
}

/** 全部重试（当前 Tab 范围）：无需二次确认——重试无害且可重复。 */
async function retryAll() {
  busy.value = true;
  try {
    const r = await invoke<{ retried: number }>("retry_failed_jobs", { kind: kindParam() });
    await refreshCounts();
    await loadFirstPage();
    if (r.retried > 0) emit("changed");
  } catch (e) {
    loadError.value = `批量重试失败: ${e}`;
  } finally {
    busy.value = false;
  }
}

/** 忽略全部：需要二次确认（DESIGN §5.2）。忽略只改任务状态，不动照片。 */
async function dismissAll() {
  const ok = window.confirm(DISMISS_CONFIRM_TEXT);
  if (!ok) return;
  busy.value = true;
  try {
    const r = await invoke<{ dismissed: number }>("dismiss_failures", { kind: kindParam() });
    await refreshCounts();
    await loadFirstPage();
    if (r.dismissed > 0) emit("changed");
  } catch (e) {
    loadError.value = `忽略失败: ${e}`;
  } finally {
    busy.value = false;
  }
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === "Escape") emit("close");
}

onMounted(async () => {
  window.addEventListener("keydown", onKeydown);
  await refreshCounts();
  await loadFirstPage();
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKeydown);
});
</script>

<template>
  <div class="jf-mask" @click.self="emit('close')">
    <div class="jf-panel">
      <div class="jf-head">
        <h2>处理失败 <span class="jf-count">({{ counts.total }})</span></h2>
        <button class="jf-close" title="关闭 (Esc)" @click="emit('close')">✕</button>
      </div>

      <div class="jf-tabs">
        <button
          v-for="t in TABS" :key="t.key"
          :class="['jf-tab', { active: activeTab === t.key }]"
          @click="switchTab(t.key)"
        >{{ t.label }} {{ countOf(t.key) }}</button>
      </div>

      <p v-if="loadError" class="jf-error">{{ loadError }}</p>

      <div ref="scroller" class="jf-list" @scroll.passive="onScroll">
        <p v-if="!loading && rows.length === 0" class="jf-empty">
          没有失败项
          <span>处理失败的照片会出现在这里</span>
        </p>

        <div v-for="row in rows" :key="row.jobId" class="jf-row">
          <div class="jf-row-main">
            <div class="jf-row-title">
              <span class="jf-name">{{ row.fileName || '(照片已删除)' }}</span>
              <span class="jf-kind">{{ kindLabel(row.kind) }}</span>
            </div>
            <div class="jf-hint">{{ row.errorHint }}</div>
            <div class="jf-meta">
              <span v-if="row.filePath" class="jf-path" :title="row.filePath">{{ row.filePath }}</span>
              <span v-if="row.fileName && !row.filePath" class="jf-path">ID {{ row.jobId.slice(0, 8) }}</span>
              <span>{{ row.attempts }} 次</span>
              <span>{{ shortTime(row.finishedAt) }}</span>
            </div>
            <details v-if="row.errorMsg" class="jf-detail">
              <summary>详情</summary>
              <code>{{ row.errorMsg }}</code>
            </details>
          </div>
          <button class="jf-retry" :disabled="busy" @click="retryRow(row)">重试</button>
        </div>

        <p v-if="loading" class="jf-loading">加载中…</p>
      </div>

      <div class="jf-foot">
        <button class="jf-btn" :disabled="busy || counts.total === 0" @click="retryAll">全部重试</button>
        <button class="jf-btn warn" :disabled="busy || counts.total === 0" @click="dismissAll">忽略全部</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.jf-mask {
  position: fixed; inset: 0; z-index: 900;
  background: var(--scrim);
  display: flex; justify-content: flex-end;
}
.jf-panel {
  width: min(480px, 92vw);
  height: 100vh;
  background: var(--panel);
  box-shadow: var(--shadow-drawer);
  display: flex; flex-direction: column;
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "Microsoft YaHei", sans-serif;
  color: var(--text);
}
.jf-head {
  display: flex; align-items: center; justify-content: space-between;
  padding: 16px 18px 10px;
  border-bottom: 1px solid var(--sunken);
}
.jf-head h2 { margin: 0; font-size: 16px; }
.jf-count { color: var(--danger-text-strong); font-weight: 600; }
.jf-close {
  border: none; background: transparent; font-size: 16px;
  color: var(--muted); cursor: pointer; padding: 4px 8px; border-radius: 6px;
}
.jf-close:hover { background: var(--subtle); color: var(--text); }

.jf-tabs { display: flex; gap: 6px; padding: 10px 18px 0; }
.jf-tab {
  border: 1px solid var(--line); background: var(--panel); color: var(--muted);
  border-radius: 999px; padding: 4px 12px; font-size: 12px; cursor: pointer;
}
.jf-tab.active { background: var(--accent-soft); border-color: var(--accent-strong); color: var(--accent-text); }

.jf-error {
  margin: 8px 18px 0; padding: 8px 10px; font-size: 12px;
  color: var(--danger-text); background: var(--danger-bg); border: 1px solid var(--danger-line); border-radius: 6px;
}
.jf-list { flex: 1; overflow-y: auto; padding: 10px 18px; }
.jf-empty { margin-top: 48px; text-align: center; color: var(--muted); font-size: 14px; }
.jf-empty span { display: block; margin-top: 6px; font-size: 12px; color: var(--dim); }
.jf-loading { text-align: center; color: var(--dim); font-size: 12px; }

.jf-row {
  display: flex; align-items: flex-start; gap: 10px;
  padding: 12px 0; border-bottom: 1px solid var(--line-soft);
}
.jf-row-main { flex: 1; min-width: 0; }
.jf-row-title { display: flex; align-items: baseline; gap: 8px; }
.jf-name { font-size: 13px; font-weight: 600; word-break: break-all; }
.jf-kind {
  flex: none; font-size: 11px; color: var(--muted);
  background: var(--subtle); border-radius: 4px; padding: 1px 6px;
}
.jf-hint { margin-top: 4px; font-size: 12px; color: var(--danger-text); }
.jf-meta {
  margin-top: 4px; display: flex; flex-wrap: wrap; gap: 8px;
  font-size: 11px; color: var(--dim);
}
.jf-path {
  max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
}
.jf-detail { margin-top: 4px; font-size: 11px; color: var(--muted); }
.jf-detail summary { cursor: pointer; user-select: none; }
.jf-detail code {
  display: block; margin-top: 4px; padding: 6px 8px;
  background: var(--subtle); border: 1px solid var(--sunken); border-radius: 6px;
  word-break: break-all; white-space: pre-wrap; max-height: 120px; overflow: auto;
}
.jf-retry {
  flex: none; border: 1px solid var(--accent-strong); background: var(--panel); color: var(--accent-text);
  border-radius: 7px; padding: 5px 12px; font-size: 12px; cursor: pointer;
}
.jf-retry:hover { background: var(--accent-soft); }
.jf-retry:disabled { opacity: 0.55; cursor: default; }

.jf-foot {
  display: flex; gap: 10px; justify-content: flex-end;
  padding: 12px 18px; border-top: 1px solid var(--sunken);
}
.jf-btn {
  border: 1px solid var(--line-strong); background: var(--panel); color: var(--muted);
  border-radius: 7px; padding: 8px 16px; font-size: 13px; cursor: pointer;
}
.jf-btn:hover { background: var(--subtle); }
.jf-btn.warn { color: var(--danger-text); border-color: var(--danger-line); }
.jf-btn.warn:hover { background: var(--danger-bg); }
.jf-btn:disabled { opacity: 0.55; cursor: default; }
</style>
