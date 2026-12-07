<script setup lang="ts">
import { ref, onMounted, onBeforeUnmount, computed } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

// P0-5 契约 §2.2：类型与后端 serde camelCase 输出逐字对应
interface IndexReport {
  photos: number; files: number; filesMissing: number;
  thumbs: { records: number };
  embeddings: { version: string; count: number; active: boolean }[];
  ocr: { docs: number; activeDocs: number; engine: string };
  faces: { total: number; excluded: number; persons: number; engine: string };
  jobs: { pending: number; running: number; failed: number };
  storage: { dbBytes: number; walBytes: number };
  lastScanAt: string | null;
  modelDirOk: boolean;
}
interface StorageUsage { thumbBytes: number; thumbFiles: number; elapsedMs: number }
interface ThumbVerifyResult { checked: number; missing: string[]; hasMore: boolean; total: number }
interface RegenResult { ok: number; failed: number }
interface RebuildKindResult { deleted: number; enqueued: number }
interface RunResult { started: boolean }
interface JobProgress {
  kind: string; done: number; failed: number; pending: number;
  current: string | null; finished?: boolean;
}

const emit = defineEmits<{ (e: "close"): void; (e: "changed"): void }>();

const report = ref<IndexReport | null>(null);
const storage = ref<StorageUsage | null>(null);
const storageErr = ref(false);
const loadError = ref("");
const loading = ref(false);

const busy = ref(false);
const rebuildBusy = ref("");
// 正在重建的 kind（驱动进度条显示）
const rebuildingKind = ref<"embed" | "ocr" | "">("");
const rebuildProgress = ref<JobProgress | null>(null);
let unlistenProgress: UnlistenFn | null = null;

// 缩略图检查（T5.1 异常区 + 补生成）
const thumbCheck = ref<{ missing: number; total: number } | null>(null);
const regenMsg = ref("");

const activeEmbedding = computed(() =>
  report.value?.embeddings.find((g) => g.active) ?? null
);
const staleEmbeddings = computed(() =>
  (report.value?.embeddings ?? []).filter((g) => !g.active)
);
// T5.4 进度条百分比：已完成（done+failed）占已入队总量的比例
const progressPct = computed(() => {
  const p = rebuildProgress.value;
  if (!p) return 0;
  const total = p.done + p.failed + p.pending;
  if (total === 0) return p.finished ? 100 : 0;
  return Math.min(100, Math.round(((p.done + p.failed) / total) * 100));
});
// 异常项（T5.2 侧栏入口用，但面板内也展示）
const anomalies = computed(() => {
  if (!report.value) return [];
  const a: string[] = [];
  if (report.value.filesMissing > 0) a.push(`${report.value.filesMissing} 个文件缺失`);
  if (report.value.jobs.failed > 0) a.push(`${report.value.jobs.failed} 个任务失败`);
  if (!report.value.modelDirOk) a.push("模型文件缺失，语义搜索不可用");
  if ((thumbCheck.value?.missing ?? 0) > 0) a.push(`${thumbCheck.value!.missing} 张缩略图缺失`);
  return a;
});

function fmtBytes(n: number | undefined): string {
  if (n === undefined || n === null) return "—";
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB"];
  let v = n / 1024;
  let u = 0;
  while (v >= 1024 && u < units.length - 1) { v /= 1024; u++; }
  return `${v.toFixed(1)} ${units[u]}`;
}

function fmtTime(iso: string | null): string {
  return iso ? iso.slice(0, 16).replace("T", " ") : "—";
}

async function loadReport() {
  loading.value = true;
  loadError.value = "";
  storage.value = null;
  storageErr.value = false;
  try {
    // T5.1：先渲染 index_report（快），再异步补 storage_usage（可能 1–2s）
    report.value = await invoke<IndexReport>("index_report");
    checkThumbnails();
  } catch (e) {
    loadError.value = `读取索引报告失败: ${e}`;
  } finally {
    loading.value = false;
  }
  // storage_usage 异步补位，失败显示「无法计算」不影响其它数据
  invoke<StorageUsage>("storage_usage")
    .then((u) => { storage.value = u; })
    .catch(() => { storageErr.value = true; });
}

async function checkThumbnails() {
  try {
    const v = await invoke<ThumbVerifyResult>("verify_thumbnails", { limit: 200, offset: 0 });
    thumbCheck.value = { missing: v.missing.length, total: v.checked };
  } catch { /* 检查失败不打断面板 */ }
}

/** T5.1 异常区：对缺失缩略图补生成（部分失败不算命令失败，CONTRACT §3）。 */
async function regenThumbs() {
  if (!report.value) return;
  busy.value = true;
  regenMsg.value = "";
  try {
    const v = await invoke<ThumbVerifyResult>("verify_thumbnails", { limit: 1000, offset: 0 });
    const missing = v.missing;
    if (missing.length === 0) {
      regenMsg.value = "未发现缺失缩略图";
      thumbCheck.value = { missing: 0, total: v.checked };
      return;
    }
    const r = await invoke<RegenResult>("regenerate_thumbs", { photoIds: missing });
    regenMsg.value = `补生成 ${r.ok} 张，失败 ${r.failed} 张${r.failed ? "（可能原图已丢失）" : ""}`;
    // 重新检查确认
    const v2 = await invoke<ThumbVerifyResult>("verify_thumbnails", { limit: 1000, offset: 0 });
    thumbCheck.value = { missing: v2.missing.length, total: v2.checked };
    emit("changed");
  } catch (e) {
    regenMsg.value = `补生成失败: ${e}`;
  } finally {
    busy.value = false;
  }
}

/** T5.3：重建按钮，各带二次确认与影响说明；人脸不提供按钮（DESIGN §0.3）。 */
async function rebuild(kind: "embed" | "ocr") {
  const impact = kind === "embed"
    ? "会清空当前版本语义向量并重新入队，可能耗时数小时"
    : "会清空当前引擎的文字索引并重新入队，可能耗时较长";
  const ok = window.confirm(`确定重建${kind === "embed" ? "语义索引" : "文字索引"}吗？\n\n${impact}。\n原图不受影响，可随时中断。`);
  if (!ok) return;

  rebuildingKind.value = kind;
  rebuildBusy.value = kind;
  rebuildProgress.value = null;
  try {
    // T4.1：删除当前版本 + 入队
    const r = await invoke<RebuildKindResult>("rebuild_index", { kind, confirm: true });
    // T5.4：拉起 runner 消费队列，进度复用 job-progress 事件
    await invoke<RunResult>("run_jobs", { kind }).catch(() => null);
    // 订阅该 kind 的进度事件
    unlistenProgress = await listen<JobProgress>("job-progress", (ev) => {
      if (ev.payload.kind === kind) {
        rebuildProgress.value = ev.payload;
        if (ev.payload.finished) {
          // 完成后刷新 index_report
          void loadReport();
          void unlistenProgress?.();
          unlistenProgress = null;
          rebuildingKind.value = "";
          rebuildBusy.value = "";
        }
      }
    });
  } catch (e) {
    alert(`重建失败: ${e}`);
    rebuildingKind.value = "";
    rebuildBusy.value = "";
    void unlistenProgress?.();
    unlistenProgress = null;
  }
}

/** 导出报告为文本（T4.3），复制到剪贴板。 */
async function exportReport() {
  try {
    const r = await invoke<{ text: string }>("export_index_report", { includePaths: false });
    await navigator.clipboard.writeText(r.text);
    regenMsg.value = "已复制报告到剪贴板";
  } catch (e) {
    regenMsg.value = `导出失败: ${e}`;
  }
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === "Escape") emit("close");
}

onMounted(async () => {
  window.addEventListener("keydown", onKeydown);
  await loadReport();
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKeydown);
  void unlistenProgress?.();
  unlistenProgress = null;
});
</script>

<template>
  <div class="ih-mask" @click.self="emit('close')">
    <div class="ih-panel">
      <div class="ih-head">
        <h2>索引状态</h2>
        <button class="ih-close" title="关闭 (Esc)" @click="emit('close')">✕</button>
      </div>

      <!-- 模型缺失红条（DESIGN §6） -->
      <p v-if="report && !report.modelDirOk" class="ih-banner">
        ⚠ 模型文件缺失，语义搜索不可用。将模型放入 models/ 目录后自动恢复。
      </p>

      <p v-if="loadError" class="ih-error">{{ loadError }}
        <button class="ih-retry" @click="loadReport">重试</button>
      </p>

      <div v-if="!report && !loadError" class="ih-loading">{{ loading ? "读取索引…" : "" }}</div>

      <div v-if="report" class="ih-body">
        <!-- 概览卡片 -->
        <section class="ih-section">
          <h3>概览</h3>
          <div class="ih-grid">
            <div class="ih-card"><b>{{ report.photos }}</b><span>照片</span></div>
            <div class="ih-card"><b>{{ report.files }}</b><span>文件</span></div>
            <div class="ih-card"><b>{{ report.thumbs.records }}</b><span>缩略图</span></div>
            <div class="ih-card"><b>{{ report.jobs.failed }}</b><span>任务失败</span></div>
          </div>
          <div class="ih-meta">
            <div>最近扫描：{{ fmtTime(report.lastScanAt) }}</div>
            <div>数据库：{{ fmtBytes(report.storage.dbBytes) }}
              <span v-if="report.storage.walBytes > 0">+ WAL {{ fmtBytes(report.storage.walBytes) }}</span>
            </div>
            <div>
              缩略图占用：
              <template v-if="storage">{{ fmtBytes(storage.thumbBytes) }}（{{ storage.thumbFiles }} 个文件，{{ storage.elapsedMs }}ms）</template>
              <template v-else-if="storageErr">无法计算</template>
              <template v-else>计算中…</template>
            </div>
          </div>
        </section>

        <!-- 版本区：旧版本折叠 -->
        <section class="ih-section">
          <h3>向量版本</h3>
          <div v-if="activeEmbedding" class="ih-version active">
            <span class="ih-tag">当前</span> {{ activeEmbedding.version }} · {{ activeEmbedding.count }} 条
          </div>
          <details v-if="staleEmbeddings.length" class="ih-versions">
            <summary>旧版本（{{ staleEmbeddings.length }} 个，共
              {{ staleEmbeddings.reduce((s, g) => s + g.count, 0) }} 条）</summary>
            <div v-for="g in staleEmbeddings" :key="g.version" class="ih-version">
              {{ g.version }} · {{ g.count }} 条 <em>（可清理，暂不提供）</em>
            </div>
          </details>
          <p v-if="report.embeddings.length === 0" class="ih-empty">尚无向量数据</p>
        </section>

        <!-- 索引明细 -->
        <section class="ih-section">
          <h3>索引明细</h3>
          <div class="ih-detail-row">
            <span>文字识别</span>
            <b>{{ report.ocr.activeDocs }}<small> / 共 {{ report.ocr.docs }} 条（{{ report.ocr.engine }}）</small></b>
          </div>
          <div class="ih-detail-row">
            <span>人脸</span>
            <b>{{ report.faces.persons }}<small> 人物簇 / {{ report.faces.total }} 张脸</small></b>
          </div>
          <div class="ih-detail-row">
            <span>任务队列</span>
            <b>{{ report.jobs.pending + report.jobs.running }}<small> 待处理 · 失败 {{ report.jobs.failed }}</small></b>
          </div>
        </section>

        <!-- 异常区 -->
        <section v-if="anomalies.length" class="ih-section anomaly">
          <h3>异常（{{ anomalies.length }}）</h3>
          <ul>
            <li v-for="a in anomalies" :key="a">{{ a }}</li>
          </ul>
          <button v-if="(thumbCheck?.missing ?? 0) > 0" class="ih-act" :disabled="busy" @click="regenThumbs">
            {{ busy && !rebuildingKind ? "处理中…" : "补生成缺失缩略图" }}
          </button>
          <p v-if="regenMsg" class="ih-regenmsg">{{ regenMsg }}</p>
        </section>

        <!-- 操作区（T5.3：三个操作 + 人脸说明） -->
        <section class="ih-section">
          <h3>操作</h3>
          <div class="ih-acts">
            <button class="ih-op" :disabled="busy || !!rebuildingKind" @click="rebuild('embed')">重建语义索引</button>
            <button class="ih-op" :disabled="busy || !!rebuildingKind" @click="rebuild('ocr')">重建文字索引</button>
            <button class="ih-op ghost" :disabled="busy || !!rebuildingKind" @click="exportReport()">导出报告</button>
          </div>
          <!-- 人脸：不提供重建按钮，改一行说明（DESIGN §0.3） -->
          <p class="ih-face-note">
            人脸索引不支持重建：重建会清空人物命名与锁定。如需重跑，请在「人物」页使用「停用并清除」。
          </p>
        </section>
      </div>

      <!-- T5.4 重建进度条 -->
      <div v-if="rebuildingKind && rebuildProgress" class="ih-progress">
        <div class="ih-progress-label">
          正在重建{{ rebuildingKind === "embed" ? "语义" : "文字" }}索引
        </div>
        <div class="ih-progress-bar">
          <div class="ih-progress-fill"
            :style="{ width: progressPct + '%' }"></div>
        </div>
        <div class="ih-progress-meta">
          已处理 {{ rebuildProgress.done }} · 待处理 {{ rebuildProgress.pending }}
          <template v-if="rebuildProgress.failed"> · 失败 {{ rebuildProgress.failed }}</template>
          <template v-if="rebuildProgress.current"> · {{ rebuildProgress.current }}</template>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.ih-mask {
  position: fixed; inset: 0; z-index: 900;
  background: var(--scrim);
  display: flex; justify-content: flex-end;
}
.ih-panel {
  width: min(460px, 92vw);
  height: 100vh;
  background: var(--panel);
  box-shadow: var(--shadow-drawer);
  display: flex; flex-direction: column;
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "Microsoft YaHei", sans-serif;
  color: var(--text);
}
.ih-head {
  display: flex; align-items: center; justify-content: space-between;
  padding: 16px 18px 10px;
  border-bottom: 1px solid var(--sunken);
}
.ih-head h2 { margin: 0; font-size: 16px; }
.ih-close {
  border: none; background: transparent; font-size: 16px;
  color: var(--muted); cursor: pointer; padding: 4px 8px; border-radius: 6px;
}
.ih-close:hover { background: var(--subtle); color: var(--text); }

.ih-banner {
  margin: 12px 18px 0; padding: 8px 10px; font-size: 12px;
  color: var(--danger-text); background: var(--danger-bg); border: 1px solid var(--danger-line); border-radius: 6px;
}
.ih-error {
  margin: 12px 18px 0; padding: 8px 10px; font-size: 12px;
  color: var(--danger-text); background: var(--danger-bg); border: 1px solid var(--danger-line); border-radius: 6px;
  display: flex; align-items: center; justify-content: space-between; gap: 8px;
}
.ih-retry {
  border: 1px solid var(--accent-strong); background: var(--panel); color: var(--accent-text);
  border-radius: 6px; padding: 3px 10px; font-size: 12px; cursor: pointer; flex: none;
}
.ih-retry:hover { background: var(--accent-soft); }
.ih-loading { padding: 48px 18px; text-align: center; color: var(--dim); font-size: 13px; }

.ih-body { flex: 1; overflow-y: auto; padding: 4px 18px 18px; }
.ih-section { padding: 14px 0; border-bottom: 1px solid var(--line-soft); }
.ih-section h3 {
  margin: 0 0 10px; font-size: 11px; text-transform: uppercase;
  letter-spacing: 0.06em; color: var(--dim);
}
.ih-section.anomaly h3 { color: var(--danger-text-strong); }

.ih-grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; }
.ih-card {
  background: var(--subtle); border: 1px solid var(--sunken); border-radius: 8px;
  padding: 10px; text-align: center;
}
.ih-card b { display: block; font-size: 18px; color: var(--text); }
.ih-card span { font-size: 11px; color: var(--dim); }
.ih-meta { margin-top: 10px; font-size: 12px; color: var(--muted); display: flex; flex-direction: column; gap: 3px; }

.ih-version { font-size: 13px; padding: 6px 0; color: var(--muted); }
.ih-version.active { color: var(--accent-text); font-weight: 600; }
.ih-tag {
  display: inline-block; font-size: 10px; font-weight: 600;
  background: var(--accent-soft); color: var(--accent-text); border-radius: 4px;
  padding: 1px 6px; margin-right: 6px; vertical-align: middle;
}
.ih-versions { margin-top: 6px; }
.ih-versions summary {
  cursor: pointer; font-size: 12px; color: var(--muted); user-select: none;
}
.ih-versions .ih-version { color: var(--dim); font-size: 12px; }
.ih-empty { color: var(--dim); font-size: 13px; }

.ih-detail-row {
  display: flex; align-items: baseline; justify-content: space-between;
  padding: 6px 0; font-size: 13px;
}
.ih-detail-row span { color: var(--muted); }
.ih-detail-row b { font-weight: 600; color: var(--text); }
.ih-detail-row small { font-weight: 400; color: var(--dim); margin-left: 4px; }

.ih-section.anomaly ul { margin: 0 0 10px; padding-left: 18px; }
.ih-section.anomaly li { font-size: 13px; color: var(--danger-text); padding: 2px 0; }
.ih-act {
  border: 1px solid var(--accent-strong); background: var(--panel); color: var(--accent-text);
  border-radius: 7px; padding: 6px 14px; font-size: 12px; cursor: pointer;
}
.ih-act:hover { background: var(--accent-soft); }
.ih-act:disabled { opacity: 0.55; cursor: default; }
.ih-regenmsg { margin: 8px 0 0; font-size: 12px; color: var(--muted); }

.ih-acts { display: flex; flex-direction: column; gap: 8px; }
.ih-op {
  border: 1px solid var(--line-strong); background: var(--panel); color: var(--muted);
  border-radius: 7px; padding: 9px 14px; font-size: 13px; cursor: pointer; text-align: left;
}
.ih-op:hover { background: var(--subtle); }
.ih-op.ghost { border-color: var(--line); color: var(--muted); }
.ih-op:disabled { opacity: 0.55; cursor: default; }
.ih-face-note {
  margin: 10px 0 0; font-size: 11px; color: var(--dim); line-height: 1.5;
  padding: 8px 10px; background: var(--subtle); border-radius: 6px;
}

.ih-progress {
  padding: 12px 18px; border-top: 1px solid var(--sunken);
  background: var(--info-bg);
}
.ih-progress-label { font-size: 12px; font-weight: 600; color: var(--info-text); }
.ih-progress-bar {
  height: 6px; background: var(--info-line); border-radius: 3px;
  margin: 8px 0 6px; overflow: hidden;
}
.ih-progress-fill { height: 100%; background: var(--accent-strong); border-radius: 3px; transition: width 0.3s; }
.ih-progress-meta { font-size: 11px; color: var(--muted); }
</style>
