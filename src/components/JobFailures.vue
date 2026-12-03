<script setup lang="ts">
import { ref, onMounted, onBeforeUnmount } from "vue";
import { invoke } from "@tauri-apps/api/core";

// P0-2 契约 §2.2：类型与后端 serde camelCase 输出逐字对应
// P1-5（P0-2 契约扩展，T3.2）：新增 face_backfill
export type JobKind = "embed" | "ocr" | "face" | "face_backfill";
export type ErrorKind =
  | "decode" | "missing" | "permission" | "unsupported" | "busy" | "unknown";

export interface FailureRow {
  jobId: string;
  kind: JobKind;
  photoId: string | null;
  fileName: string;
  filePath: string;
  errorKind: ErrorKind;
  errorHint: string;
  errorMsg: string;
  attempts: number;
  finishedAt: string;
}

export interface FailureCounts { embed: number; ocr: number; face: number; faceBackfill: number; total: number }

const emit = defineEmits<{ (e: "close"): void; (e: "changed"): void }>();

// kind 分组 Tab：null = 全部
const TABS: { key: JobKind | "all"; label: string }[] = [
  { key: "all", label: "全部" },
  { key: "embed", label: "语义索引" },
  { key: "ocr", label: "文字识别" },
  { key: "face", label: "人脸" },
  { key: "face_backfill", label: "人脸补漏" },
];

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

function kindLabel(k: string): string {
  if (k === "embed") return "语义索引";
  if (k === "ocr") return "文字识别";
  if (k === "face_backfill") return "人脸补漏";
  return "人脸";
}

/** Tab 徽标数：kind → camelCase 计数键（face_backfill → faceBackfill）。 */
function countOf(k: JobKind | "all"): number {
  if (k === "all") return counts.value.total;
  if (k === "face_backfill") return counts.value.faceBackfill;
  return counts.value[k];
}

function shortTime(iso: string): string {
  return iso ? iso.slice(0, 10) : "";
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
    if (msg.includes("已不存在") || msg.includes("不在失败状态")) {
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
  const ok = window.confirm(
    "确定忽略这些失败项吗？\n\n只是不再提示，不会删除照片或影响已建索引。"
  );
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
  background: rgba(15, 23, 42, 0.35);
  display: flex; justify-content: flex-end;
}
.jf-panel {
  width: min(480px, 92vw);
  height: 100vh;
  background: #fff;
  box-shadow: -12px 0 32px rgba(15, 23, 42, 0.18);
  display: flex; flex-direction: column;
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "Microsoft YaHei", sans-serif;
  color: #1f2328;
}
.jf-head {
  display: flex; align-items: center; justify-content: space-between;
  padding: 16px 18px 10px;
  border-bottom: 1px solid #eef0f3;
}
.jf-head h2 { margin: 0; font-size: 16px; }
.jf-count { color: #d92d20; font-weight: 600; }
.jf-close {
  border: none; background: transparent; font-size: 16px;
  color: #6b7280; cursor: pointer; padding: 4px 8px; border-radius: 6px;
}
.jf-close:hover { background: #f3f4f6; color: #1f2328; }

.jf-tabs { display: flex; gap: 6px; padding: 10px 18px 0; }
.jf-tab {
  border: 1px solid #e5e7eb; background: #fff; color: #475467;
  border-radius: 999px; padding: 4px 12px; font-size: 12px; cursor: pointer;
}
.jf-tab.active { background: #eef4ff; border-color: #2563eb; color: #1d4ed8; }

.jf-error {
  margin: 8px 18px 0; padding: 8px 10px; font-size: 12px;
  color: #b42318; background: #fff5f4; border: 1px solid #fecdca; border-radius: 6px;
}
.jf-list { flex: 1; overflow-y: auto; padding: 10px 18px; }
.jf-empty { margin-top: 48px; text-align: center; color: #475467; font-size: 14px; }
.jf-empty span { display: block; margin-top: 6px; font-size: 12px; color: #98a2b3; }
.jf-loading { text-align: center; color: #98a2b3; font-size: 12px; }

.jf-row {
  display: flex; align-items: flex-start; gap: 10px;
  padding: 12px 0; border-bottom: 1px solid #f2f4f7;
}
.jf-row-main { flex: 1; min-width: 0; }
.jf-row-title { display: flex; align-items: baseline; gap: 8px; }
.jf-name { font-size: 13px; font-weight: 600; word-break: break-all; }
.jf-kind {
  flex: none; font-size: 11px; color: #475467;
  background: #f2f4f7; border-radius: 4px; padding: 1px 6px;
}
.jf-hint { margin-top: 4px; font-size: 12px; color: #b42318; }
.jf-meta {
  margin-top: 4px; display: flex; flex-wrap: wrap; gap: 8px;
  font-size: 11px; color: #98a2b3;
}
.jf-path {
  max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
}
.jf-detail { margin-top: 4px; font-size: 11px; color: #667085; }
.jf-detail summary { cursor: pointer; user-select: none; }
.jf-detail code {
  display: block; margin-top: 4px; padding: 6px 8px;
  background: #f8fafc; border: 1px solid #eef0f3; border-radius: 6px;
  word-break: break-all; white-space: pre-wrap; max-height: 120px; overflow: auto;
}
.jf-retry {
  flex: none; border: 1px solid #2563eb; background: #fff; color: #1d4ed8;
  border-radius: 7px; padding: 5px 12px; font-size: 12px; cursor: pointer;
}
.jf-retry:hover { background: #eef4ff; }
.jf-retry:disabled { opacity: 0.55; cursor: default; }

.jf-foot {
  display: flex; gap: 10px; justify-content: flex-end;
  padding: 12px 18px; border-top: 1px solid #eef0f3;
}
.jf-btn {
  border: 1px solid #d0d5dd; background: #fff; color: #344054;
  border-radius: 7px; padding: 8px 16px; font-size: 13px; cursor: pointer;
}
.jf-btn:hover { background: #f9fafb; }
.jf-btn.warn { color: #b42318; border-color: #fecdca; }
.jf-btn.warn:hover { background: #fff5f4; }
.jf-btn:disabled { opacity: 0.55; cursor: default; }
</style>
