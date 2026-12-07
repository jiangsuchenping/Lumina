<script setup lang="ts">
import { ref, reactive, onMounted, onBeforeUnmount, computed, watch } from "vue";
import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import FaceAlbum from "./components/FaceAlbum.vue";
import StartupError from "./components/StartupError.vue";
// P1-13：StartupStatus 类型移到纯模型文件，供契约测试与 node 单测直接读取。
import type { StartupStatus } from "./startupStatusModel";
import { rescanTitle, rescanFailureLines, rescanDisabledReason } from "./watchRescanLogic";
import JobFailures from "./components/JobFailures.vue";
import IndexHealth from "./components/IndexHealth.vue";
import ColorBackfillPanel from "./components/ColorBackfillPanel.vue";
import DuplicateFinder from "./components/DuplicateFinder.vue";
import FilterPanel from "./components/FilterPanel.vue";
import XmpPanel from "./components/XmpPanel.vue";
import ArchivePanel from "./components/ArchivePanel.vue";
import TagPanel from "./components/TagPanel.vue";
import TagPicker from "./components/TagPicker.vue";
import { type TagInfo } from "./tagLogic";
import { nextRating, ratingBadge, ratingLabel, starStates } from "./ratingLogic";
import PhotoGrid from "./components/PhotoGrid.vue";
import PhotoContextMenu from "./components/PhotoContextMenu.vue";
import { openPhotoMenu } from "./photoContextMenu";
import { logFrontend } from "./frontendLog";
import { LruCache } from "./lruCache";
// P1-14：缩略图淘汰判定抽成纯函数，node:test 直接覆盖 TC-D3 的缓存上限。
import { thumbEvictions } from "./virtualGridLogic";
// P1-15：失败徽标文案与 FailureCounts 类型共用同一来源。
import { failureBadgeText, type FailureCounts } from "./failureModel";
// 主题切换：纯逻辑在 themeLogic（node 单测覆盖），这里只做 DOM/窗口粘合
import { applyTheme, readTheme, writeTheme, type Theme } from "./themeLogic";
import { kneeCut } from "./searchRank";
import {
  buildYears,
  queueSummary as buildQueueSummary,
  decideSemanticUse,
  fuseHits,
  rankFused,
} from "./appLogic";
import {
  buildFilterInput,
  emptyDraft,
  filterChips,
  isFilterActive,
  stripChip,
  type FilterDraft,
  type FilterOptions,
} from "./filterLogic";
import appIcon from "./assets/app-icon.png";

interface Photo {
  id: string;
  name: string;
  takenAt: string;
  width: number;
  height: number;
  thumbPath: string;
  filePath: string;
  /** P1-12：0–5，0 = 未评分（后端 COALESCE 归一，永不为 null） */
  rating: number;
  /** 统一搜索命中的归一化匹配度百分比（榜首 100）；仅搜索结果里存在 */
  score?: number;
}
interface Root {
  id: string;
  path: string;
  enabled: boolean;
  lastScanAt: string;
}
interface Exclude { id: string; path: string; }
interface Stats { photos: number; files: number; thumbnails: number; roots: number; }
interface SearchHit { photoId: string; score: number; }
interface ModelStatus {
  version: string;
  visionReady: boolean;
  textReady: boolean;
  vocabReady: boolean;
  dllReady: boolean;
  ready: boolean;
  loaded: boolean;
  error: string | null;
  message: string;
}
interface OcrStatus {
  version: string;
  detReady: boolean;
  recReady: boolean;
  dictReady: boolean;
  ready: boolean;
  loaded: boolean;
  error: string | null;
  message: string;
}
interface TextHit { photoId: string; text: string; snippet: string; score: number; }
// 统一搜索结果：语义 + 文字 RRF 融合后的排序项
interface UnifiedResult {
  photo: Photo;
  pct: number;       // 归一化匹配度（榜首 100%）
  sources: string[]; // 命中来源：语义 / 文字
  snippet: string;   // 文字命中高亮片段
  reason: string;    // 匹配理由（开发调试：各路排名 + 原始分）
  weak: boolean;     // true = 语义无清晰边界，仅弱相关兜底（角标不显示匹配度%）
}

const photos = ref<Photo[]>([]);
const roots = ref<Root[]>([]);
const excludes = ref<Exclude[]>([]);
const stats = ref<Stats>({ photos: 0, files: 0, thumbnails: 0, roots: 0 });
const scanning = ref(false);
const progress = ref({ scanned: 0, indexed: 0, root: "", index: 0, total: 0 });
const message = ref("");
// P0-3：启动状态必须是前端第一个 invoke 的结果；非 ok 时只渲染错误页。
const startupStatus = ref<StartupStatus | null>(null);
const startupFailed = computed(() => startupStatus.value !== null && startupStatus.value.state !== "ok");
const thumbUrls = ref<Record<string, string>>({});
const activeYear = ref<string>("全部");
const expandedExcludes = ref(false);

// 搜索：一个输入框同时做语义（CN-CLIP）与文字（OCR+FTS5）检索，RRF 融合排序；
// 人物相册（人脸聚类）保留独立入口
const faceMode = ref(false);
const searchQuery = ref("");
const searchResults = ref<UnifiedResult[] | null>(null); // null = 未搜索，显示普通浏览
const searching = ref(false);
const modelStatus = ref<ModelStatus | null>(null);
const embedding = ref(false);

// OCR 检索状态
const ocrStatus = ref<OcrStatus | null>(null);
const ocrRunning = ref(false);

// P0-1 队列状态：三种 kind 的进度 + 统计
interface JobProgress { kind: string; done: number; failed: number; pending: number; current: string | null; finished?: boolean }
interface QueueStats { kind: string; pending: number; running: number; done: number; failed: number; cancelled: number; total: number }
interface EnqueueResult { inserted: number; backlog: number }
interface RunResult { started: boolean }
// P1-5 人脸补漏三命令返回（CONTRACT v2.1，键名与 hardening.rs 快照对齐）
interface FaceBackfillResult { enqueuedJobs: number; candidateFaces: number }
interface FaceBackfillStatus {
  pendingJobs: number; runningJobs: number; candidateFaces: number; lastRunAt: string | null;
}
interface CancelFaceBackfillResult { cancelled: boolean }
// P0-1 T5.4：runner 运行态（running=有 worker 线程；paused=暂停中）
interface RunnerState { kind: string; running: boolean; paused: boolean }
const jobProgress = ref<Record<string, JobProgress>>({});
const jobStatsMap = ref<Record<string, QueueStats>>({});
const runnerStates = ref<Record<string, RunnerState>>({});
// P1-5：face_backfill 进入队列条（进度/取消/暂停通用逻辑），但它绝不自动入队，
// 只有手动 run_face_backfill 才会出现 pending。
const queueKinds = ["embed", "ocr", "face", "face_backfill"] as const;
/** kind → 中文标签（队列条按钮与摘要共用）。 */
function kindZh(k: string): string {
  if (k === "embed") return "语义";
  if (k === "ocr") return "文字";
  if (k === "face_backfill") return "人脸补漏";
  return "人脸";
}
let queuePollTimer: number | null = null;
const queueActive = computed(() => queueKinds.some((k) =>
  (jobProgress.value[k]?.pending ?? 0) > 0 ||
  (jobStatsMap.value[k]?.pending ?? 0) > 0 ||
  (jobStatsMap.value[k]?.running ?? 0) > 0 ||
  (jobStatsMap.value[k]?.failed ?? 0) > 0
));
const queueDone = computed(() => queueKinds.reduce((s, k) => s + (jobProgress.value[k]?.done ?? 0), 0));
const queuePending = computed(() => queueKinds.reduce((s, k) => s + (jobProgress.value[k]?.pending ?? 0), 0));
const queueFailed = computed(() => queueKinds.reduce((s, k) => s + (jobProgress.value[k]?.failed ?? 0), 0));
const queueFailedKinds = computed(() => queueKinds.filter((k) => (jobStatsMap.value[k]?.failed ?? 0) > 0));
// T5.4：有 worker 线程在跑的 kind 才显示「暂停/继续」（未运行时不显示，避免误导）
const queueRunningKinds = computed(() => queueKinds.filter((k) => runnerStates.value[k]?.running));
const queuePausedAny = computed(() => queueKinds.some((k) => runnerStates.value[k]?.paused));
const queueSummary = computed(() => buildQueueSummary(queueKinds, jobStatsMap.value));

async function refreshJobStats() {
  for (const k of queueKinds) {
    try {
      jobStatsMap.value[k] = await invoke("job_stats", { kind: k });
    } catch { /* 队列未启动时忽略 */ }
  }
  // T5.4：一次拿三种 kind 的运行态（暂停/继续按钮的显隐依据）
  try {
    const list = await invoke<RunnerState[]>("job_runner_states");
    const m: Record<string, RunnerState> = {};
    for (const s of list) m[s.kind] = s;
    runnerStates.value = m;
  } catch { /* 同上，静默 */ }
}

async function startQueue(kind: string, silent = false) {
  const r = await invoke<RunResult>("run_jobs", { kind });
  if (r.started && !silent) {
    message.value = `已启动${kind === "embed" ? "语义索引" : kind === "ocr" ? "文字索引" : "人脸识别"}队列`;
  }
  return r.started;
}

/** 等某个 kind 排空；后台 runner 是异步的，自动流水线靠它保证阶段顺序。 */
async function waitQueueIdle(kind: string, timeoutMs = 30 * 60 * 1000) {
  const startedAt = Date.now();
  while (Date.now() - startedAt < timeoutMs) {
    const s = await invoke<QueueStats>("job_stats", { kind });
    if (s.pending === 0 && s.running === 0) return;
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  throw new Error(`${kind} 队列等待超时`);
}

/** 旧命令的队列版：先补队，再拉起 runner 并等待排空。 */
async function runQueueKind(kind: string) {
  const enq = await invoke<EnqueueResult>("enqueue_jobs", { kind });
  if (enq.backlog > 0) {
    await startQueue(kind, true);
    await waitQueueIdle(kind);
  }
  await refreshJobStats();
  return enq;
}

async function retryQueueFailures(kind: string) {
  try {
    const r = await invoke<{ retried: number }>("retry_failed_jobs", { kind });
    if (r.retried > 0) {
      await startQueue(kind, true);
      await waitQueueIdle(kind);
    }
    message.value = r.retried > 0 ? `已重试 ${r.retried} 条失败任务` : "当前没有失败任务";
    await refreshJobStats();
  } catch (e) { message.value = `重试失败队列失败: ${e}`; }
}

async function cancelQueue(kind: string) {
  try {
    // P1-5：补漏走专用命令（CONTRACT §1），只中断当前任务、pending 保留可续跑
    if (kind === "face_backfill") {
      const r = await invoke<CancelFaceBackfillResult>("cancel_face_backfill");
      message.value = r.cancelled
        ? "已请求停止人脸补漏（当前这张跑完即停，队列保留可续跑）"
        : "人脸补漏当前没有在运行";
      await refreshJobStats();
      return;
    }
    await invoke("cancel_jobs", { kind });
    message.value = `已取消 ${kind} 队列`;
    await refreshJobStats();
  } catch (e) { message.value = `取消队列失败: ${e}`; }
}

/** T5.4 暂停：不 claim 新任务，正在处理的那一张会跑完；线程保留，继续只需清标志。 */
async function pauseQueue(kind: string) {
  try {
    const r = await invoke<{ paused: boolean; running: boolean }>("pause_jobs", { kind });
    message.value = r.running ? `已暂停 ${kind} 队列（当前这张会跑完）` : "队列未在运行，无需暂停";
    await refreshJobStats();
  } catch (e) { message.value = `暂停队列失败: ${e}`; }
}

/** T5.4 继续：worker 下一轮（≤100ms）恢复取任务；若线程已退出则提示重新开始。 */
async function resumeQueue(kind: string) {
  try {
    const r = await invoke<{ paused: boolean; running: boolean }>("resume_jobs", { kind });
    message.value = r.running ? `已继续 ${kind} 队列` : "队列已结束，请重新开始";
    await refreshJobStats();
  } catch (e) { message.value = `继续队列失败: ${e}`; }
}

// P0-2 失败可见：状态栏徽标 + 失败面板 + 首屏提示条
/** P0-2 失败徽标计数；P1-5 扩展 faceBackfill（P0-2 契约扩展，T3.2） */
const failureCounts = ref<FailureCounts>({ embed: 0, ocr: 0, face: 0, faceBackfill: 0, total: 0 });
const showFailurePanel = ref(false);
// 「知道了」只隐藏本次会话（不持久化）：问题没解决，下次启动仍应看到
const failureHintDismissed = ref(false);

async function refreshFailureCounts() {
  try {
    failureCounts.value = await invoke<FailureCounts>("failure_counts");
  } catch { /* 启动早期或状态异常时静默，不阻塞主流程 */ }
}

// P0-5 索引诊断：侧栏入口「索引状态 · 正常 / N 项异常」的异常计数
// 异常数 = filesMissing + jobs.failed + (modelDirOk ? 0 : 1)（T5.2）
interface IndexAnomaly { total: number }
const indexAnomalyCount = ref(0);
const showIndexHealth = ref(false);
// P1-17 主色回填面板：回填完成后刷新筛选选项（颜色下拉）与顶部统计
const showColorBackfill = ref(false);
async function onColorBackfillChanged() {
  try {
    filterOptions.value = await invoke<FilterOptions>("filter_options");
    await refresh();
  } catch {
    /* 刷新失败不阻塞，下次打开筛选面板会重拉 */
  }
}
// 完全重复 / 几乎相同检测面板
const showDuplicateFinder = ref(false);
/** P1-7（M5）：去重 apply/undo 成功后刷新主视图（虚拟网格重拉第 0 页 + 统计）。 */
async function onDuplicatesChanged() {
  await initVirtualGrid();
  await refresh();
}
// P1-4 多维筛选：草稿为 null 或无生效条件时走原 list_photos_page（J5）
const showFilterPanel = ref(false);
// 界面主题：localStorage 记忆，未设置过为亮色；只改界面配色，不动照片与索引
const theme = ref<Theme>(readTheme((k) => localStorage.getItem(k)));
function syncWindowTheme(value: Theme) {
  // 原生标题栏跟着走。失败只影响标题栏配色，界面本身已生效，所以不弹错；
  // 但必须留痕迹——2026-12-07 曾因缺 core:window:allow-set-theme 权限静默失败。
  getCurrentWindow()
    .setTheme(value)
    .catch((e) => console.warn("[theme] 原生标题栏主题同步失败:", e));
}
function setTheme(value: Theme) {
  theme.value = value;
  writeTheme((k, v) => localStorage.setItem(k, v), value);
  applyTheme(document.documentElement, value);
  syncWindowTheme(value);
}
// P1-8 XMP sidecar 写回面板
const showXmpPanel = ref(false);
// P2-1 规则归档面板
const showArchivePanel = ref(false);
// P1-9 标签管理面板 + 打标弹层（photoId + 文件名用于标题）
const showTagPanel = ref(false);
const tagPickerPhoto = ref<{ id: string; name: string } | null>(null);
/** 查看器标签 chips 缓存：photoId → 标签（切换照片按需拉，打标后失效重拉） */
const viewerTags = ref<Record<string, TagInfo[]>>({});
// P1-10 星级：当前照片的星级 + 按 photoId 的缓存（切图不重复请求）
const viewerRating = ref(0);
const viewerRatingCache = ref<Record<string, number>>({});
const filterDraft = ref<FilterDraft | null>(null);
const filterOptions = ref<FilterOptions | null>(null);
const filterActive = computed(() => isFilterActive(filterDraft.value));
/** chips 显示用的标签名（来自 filter_options.tags）。 */
const filterTagNames = computed(() => {
  const m: Record<string, string> = {};
  for (const t of filterOptions.value?.tags ?? []) m[t.value] = t.label;
  return m;
});
/** 顶栏展示的条件 chips。 */
const activeChips = computed(() =>
  filterDraft.value ? filterChips(filterDraft.value, filterTagNames.value) : []
);

/** 全局错误兜底：双击 exe 时没有开发者工具，必须把前端异常落到文件里。 */
function onGlobalError(e: ErrorEvent) {
  logFrontend("error", `${e.message} @ ${e.filename}:${e.lineno}:${e.colno}`, "window.error");
}
function onUnhandledRejection(e: PromiseRejectionEvent) {
  const reason = e.reason instanceof Error
    ? `${e.reason.message} | ${e.reason.stack ?? ""}`
    : String(e.reason);
  logFrontend("error", `未处理的 Promise 拒绝: ${reason}`, "unhandledrejection");
}

async function refreshIndexAnomaly() {
  try {
    const r = await invoke<{ filesMissing: number; jobs: { failed: number }; modelDirOk: boolean }>("index_report");
    indexAnomalyCount.value = r.filesMissing + r.jobs.failed + (r.modelDirOk ? 0 : 1);
  } catch { /* 索引报告暂不可用时不显示异常数，入口仍可打开面板 */ }
}

// ===== P0-6 文件监听（V9）=====
interface WatchStatus {
  active: boolean;
  rootCount: number;
  degraded: string[];
  lastEventAt: string | null;
  lastError: string | null;
  autostart: boolean;
}
interface WatchActionResult { ok: boolean; roots: number; failed: { path: string; reason: string }[] }

const watchStatus = ref<WatchStatus>({
  active: false,
  rootCount: 0,
  degraded: [],
  lastEventAt: null,
  lastError: null,
  autostart: true,
});
const watchToast = ref("");
let watchToastTimer: number | null = null;

async function refreshWatchStatus() {
  try {
    watchStatus.value = await invoke<WatchStatus>("watch_status");
  } catch { /* 读取失败保持上次值；active=false 即「未知/已暂停」 */ }
}

// P1-18：手动重扫目录（watch_rescan，CONTRACT.md §1）——指定某根全扫，补监听漏掉的变化。
const rescanBusy = ref(false);
const rescanSelectedRoot = ref("");
const rescanTitleText = ref("");
const rescanFailureText = ref("");
let rescanResultTimer: number | null = null;

const rescanDisabledReasonText = computed(() =>
  rescanDisabledReason(roots.value, rescanSelectedRoot.value || null, rescanBusy.value),
);

async function rescanRoot() {
  if (rescanBusy.value || !rescanSelectedRoot.value) return;
  rescanBusy.value = true;
  rescanTitleText.value = "";
  rescanFailureText.value = "";
  try {
    const result: { ok: boolean; roots: number; failed: { path: string; reason: string }[] } =
      await invoke("watch_rescan", { rootId: rescanSelectedRoot.value });
    const label = roots.value.find((r) => r.id === rescanSelectedRoot.value)?.path ?? rescanSelectedRoot.value;
    rescanTitleText.value = rescanTitle(result, label);
    const lines = rescanFailureLines(result);
    rescanFailureText.value = lines.map((l) => `${l.path}：${l.reason}`).join("\n");
    await refreshWatchStatus();
    void refreshIndexAnomaly();
  } catch (e) {
    rescanTitleText.value = `重扫失败：${e}`;
  } finally {
    rescanBusy.value = false;
    if (rescanResultTimer !== null) window.clearTimeout(rescanResultTimer);
    rescanResultTimer = window.setTimeout(() => {
      rescanTitleText.value = "";
      rescanFailureText.value = "";
      rescanResultTimer = null;
    }, 4000);
  }
}

// T5.2：开关「自动监听目录变化」——写 settings.watch.enabled；开启立即启动，关闭立即停止。
async function toggleWatchAutostart(next: boolean) {
  try {
    await invoke("watch_set_autostart", { on: next });
    if (next) {
      const r = await invoke<WatchActionResult>("watch_start");
      if (!r.ok && r.failed.length) message.value = `监听部分失败：${r.failed[0].reason}`;
    }
    await refreshWatchStatus();
  } catch (e) {
    message.value = `切换自动监听失败: ${e}`;
    await refreshWatchStatus();
  }
}

// T5.1：状态栏文案与降级提示
const watchStatusText = computed(() => {
  const s = watchStatus.value;
  if (!s.active) return "监听已暂停";
  const base = `监听中 · ${s.rootCount} 个目录`;
  return s.degraded.length ? `${base} · ${s.degraded.length} 个降级` : base;
});
const watchDegradedTitle = computed(() => watchStatus.value.degraded.join("\n"));

// 开关事件：读 checked 再切换（避免模板里做类型断言）
function onWatchAutostartChange(e: Event) {
  void toggleWatchAutostart((e.target as HTMLInputElement).checked);
}

// T5.3：watch-progress 轻提示 + 顶部时刷新第一页
async function onWatchProgress(payload: { upserted: number; deleted: number; scans: number }) {
  const { upserted, deleted } = payload;
  if (upserted <= 0 && deleted <= 0) return;
  watchToast.value =
    deleted > 0 ? `刚刚更新 ${upserted} 张，${deleted} 张已移除` : `刚刚更新 ${upserted} 张`;
  if (watchToastTimer !== null) window.clearTimeout(watchToastTimer);
  watchToastTimer = window.setTimeout(() => {
    watchToast.value = "";
    watchToastTimer = null;
  }, 3000);

  void refreshWatchStatus();
  void refreshIndexAnomaly();
  // 仅在「全部」视图、非搜索、未扫描、停在顶部时刷新第一页；否则不打断用户浏览
  const atTop = (gridRef.value?.scrollTop?.() ?? 0) < 300;
  if (atTop && !searchQuery.value && !faceMode.value && activeYearNum.value === null && !scanning.value) {
    thumbUrls.value = {};
    thumbLru.clear();
    await refresh();
    await initVirtualGrid();
  } else {
    try {
      stats.value = await invoke<Stats>("get_stats");
    } catch { /* 统计刷新失败不影响主流程 */ }
  }
}


// 按年份分组，作为年份尺导航。过滤逻辑（跳过 EXIF 脏时间戳）抽到 appLogic.ts 并有单测覆盖。
const years = computed(() => buildYears(photos.value.map((p) => p.takenAt)));

const visiblePhotos = computed(() => {
  // 人物相册模式：主区域交给 FaceAlbum 组件渲染
  if (faceMode.value) return [];
  // 搜索模式：按 RRF 融合后的顺序展示（score = 归一化匹配度百分比）
  if (searchResults.value !== null) {
    return searchResults.value.map((r) => ({ ...r.photo, score: r.pct }));
  }
  if (activeYear.value === "全部") return photos.value;
  return photos.value.filter((p) => p.takenAt.startsWith(activeYear.value));
});

const enabledCount = computed(() => roots.value.filter((r) => r.enabled).length);

// 批量并发加载缩略图（按 id）：每批 8 张，避免 IPC 堆积；缺失的（生成失败）静默跳过。
// 直接按 id invoke，不依赖 photos.value 是否已加载 —— 搜索命中的 id 可能超出
// list_photos 的 limit 范围，按 id 加载才稳。
async function loadThumbsByIds(ids: string[]) {
  const batch = 8;
  for (let i = 0; i < ids.length; i += batch) {
    const chunk = ids.slice(i, i + batch);
    await Promise.all(
      chunk.map(async (id) => {
        if (thumbUrls.value[id]) return;
        try {
          const url = await invoke<string>("read_thumbnail", { photoId: id });
          thumbUrls.value[id] = url;
          // P0-4：记录进 LRU，超容量淘汰最旧，并同步从渲染源 thumbUrls 删掉，
          // 保证"缩略图缓存 ≤ 300"（SPEC 目标 D3 / DESIGN §4）
          // P1-14：必须在 set 之前算淘汰——LruCache.set 内部已把容量钳到 300，
          // 旧的 `if (size > 300)` 恒假，thumbUrls 只增不减（TC-D3 真机必挂）。
          const evicted = thumbEvictions(thumbLru, id);
          thumbLru.set(id, url);
          for (const k of evicted) delete thumbUrls.value[k];
        } catch {
          /* 缩略图缺失：保留占位 */
        }
      })
    );
  }
}

// 批量并发加载缩略图（按照片列表）：复用上面的按-id 批并发核心。
async function loadAllThumbs(list: Photo[]) {
  await loadThumbsByIds(list.map((p) => p.id));
}

async function refresh() {
  try {
    photos.value = await invoke<Photo[]>("list_photos", { limit: 2000, offset: 0 });
    roots.value = await invoke<Root[]>("list_roots");
    excludes.value = await invoke<Exclude[]>("list_excludes");
    stats.value = await invoke<Stats>("get_stats");
    // P0-4：虚拟模式下不整包拉 2000 张缩略图（那是 60–120MB 常驻内存，D3 目标）；
    // 网格按可见行 ±1 预取、LRU 上限 300。非虚拟（回退/搜索）模式保留全量加载。
    if (!USE_VIRTUAL_GRID) await loadAllThumbs(photos.value);
  } catch (e) {
    message.value = `加载失败: ${e}`;
  }
}

// ===== P0-4 虚拟滚动 + 分页 =====
// 回滚开关（CONTRACT §5）：false 时网格回退全量 v-for 渲染（保留旧路径到验收后一月再删）
const USE_VIRTUAL_GRID = true;

interface YearBucket { year: number; count: number; offset: number; }
interface YearOffset { offset: number; exists: boolean; }

// P1-2 标签类型已迁到 src/tagLogic.ts（P1-9 起唯一来源，contract.test.mjs 从那里读）

// P1-17：ColorBackfillResult / ColorReport 已迁到 src/colorBackfillLogic.ts（唯一来源，
// contract.test.mjs 从那里读）；App.vue 不再重复声明，避免两处漂移。

const PAGE = 200;            // 每页元数据条数（DESIGN §3.1）
const MAX_PAGES = 5;        // 页 LRU 上限：保留最近 5 页（≈1000 条元数据）
/**
 * 页缓存必须是响应式 Map：PhotoGrid 的 renderRows computed 通过 getAt 读取它，
 * 普通 Map 的 set 不会被 Vue 追踪 → 首屏拉到数据后网格不重算，
 * 要等改窗体大小触发 ResizeObserver 才刷新（2026-12-03 首屏空白根因）。
 */
const pageCache = reactive(new Map<number, Photo[]>());
let pageOrder: number[] = [];              // 页访问顺序（手动 LRU）
const inflightPages = new Set<number>();
const pageTotal = ref(0);
const pageReady = ref(false);
const scanningStale = ref(false);         // 扫描期间提示"列表将在扫描结束后刷新"（SPEC §10）
const yearBuckets = ref<YearBucket[]>([]);
const activeYearNum = ref<number | null>(null);   // null = 全部
// 缩略图 LRU（容量 300，SPEC 目标 D3）；thumbUrls 仍是渲染源，超容量时同步淘汰
const thumbLru = new LruCache<string>(300);

function getPhotoAt(i: number): Photo | undefined {
  const arr = pageCache.get(Math.floor(i / PAGE));
  return arr ? arr[i % PAGE] : undefined;
}

async function ensurePages(from: number, to: number) {
  if (!USE_VIRTUAL_GRID || to < 0) return;
  const pFrom = Math.floor(from / PAGE);
  const pTo = Math.floor(to / PAGE);
  for (let p = pFrom; p <= pTo; p++) {
    if (pageCache.has(p) || inflightPages.has(p)) continue;
    inflightPages.add(p);
    try {
      // P1-4：筛选态走 filter_photos（同一分页协议），否则走原 list_photos_page（J5）
      const page =
        filterDraft.value && filterActive.value
          ? await invoke<{ items: Photo[]; total: number }>("filter_photos", {
              input: buildFilterInput(filterDraft.value, PAGE, p * PAGE),
            })
          : await invoke<{ items: Photo[]; total: number }>("list_photos_page", {
              limit: PAGE,
              offset: p * PAGE,
            });
      pageCache.set(p, page.items);
      pageTotal.value = page.total;
      pageReady.value = true;
      logFrontend("debug", `[grid] 页 ${p} 已加载 ${page.items.length} 条 total=${page.total}`, "grid");
      pageOrder = [p, ...pageOrder.filter((x) => x !== p)];
      while (pageOrder.length > MAX_PAGES) pageCache.delete(pageOrder.pop()!);
    } catch {
      /* 该页暂不渲染，骨架占位；滚动回来重试一次（DESIGN §8） */
    } finally {
      inflightPages.delete(p);
    }
  }
}

async function resetPaging() {
  pageCache.clear();
  pageOrder = [];
  inflightPages.clear();
  pageReady.value = false;
  scanningStale.value = false;
}

// 年份尺：后端一次聚合出 year/count/offset（DESIGN §5.1），失败则隐藏年份尺（CONTRACT §3）
async function loadYears() {
  if (!USE_VIRTUAL_GRID) return;
  try {
    yearBuckets.value = await invoke<YearBucket[]>("list_years");
  } catch {
    yearBuckets.value = [];
  }
}

// 年份点击 → 用后端 offset 直接定位（O(1)，不走前端 filter）
async function jumpToYear(year: number) {
  activeYearNum.value = year;
  const grid = gridRef.value;
  if (!grid) return;
  try {
    const { offset } = await invoke<YearOffset>("photo_offset_for_year", { year });
    grid.scrollToIndex(offset);
  } catch {
    /* 年份越界/无照片：忽略本次跳转（CONTRACT §3） */
  }
}
const gridRef = ref<InstanceType<typeof PhotoGrid> | null>(null);

// 虚拟网格"浏览模式"可见的卡片数据源（交给 PhotoGrid 的 getAt）
function browseGetAt(i: number): Photo | undefined {
  return getPhotoAt(i);
}
// 浏览模式的 total：页面未就绪前用 stats.photos 兜底，避免滚动条高度塌缩
const browseTotalEffective = computed(() =>
  pageReady.value ? pageTotal.value : stats.value.photos
);

// P0-4：是否用虚拟网格渲染浏览模式（开搜索或回退时退回全量 v-for）
const useVirtualBrowse = computed(() =>
  USE_VIRTUAL_GRID && searchResults.value === null && !faceMode.value
);
// 浏览模式下"是否空"（搜索/人物模式各有自己的空态，这里只看浏览）
const browsingEmpty = computed(() => !useVirtualBrowse.value ? false : browseTotalEffective.value === 0);

// PhotoGrid 可见范围 → 换算要加载的页 + 预取可见行缩略图（DESIGN §3.1/§4.2，并发 8）
function onGridRange(r: { from: number; to: number }) {
  ensurePages(r.from, r.to);
  // 预取：把可见范围内的已加载照片缩略图拉进来（缺的走占位，失败不重试）
  const ids: string[] = [];
  for (let i = Math.max(0, r.from); i <= Math.min(r.to, browseTotalEffective.value - 1); i++) {
    const p = getPhotoAt(i);
    if (p && !thumbUrls.value[p.id]) ids.push(p.id);
  }
  if (ids.length) {
    logFrontend("debug", `[grid] 预取缩略图 ${ids.length} 张 range=${r.from}-${r.to}`, "grid");
    loadThumbsByIds(ids);
  }
}

// 扫描后/首屏：清空旧页 → 重新拉第 0 页 + 刷新年份尺
async function initVirtualGrid() {
  if (!USE_VIRTUAL_GRID) return;
  logFrontend("debug", "[grid] initVirtualGrid 开始", "grid");
  await resetPaging();
  await loadYears();
  await ensurePages(0, PAGE - 1);
  logFrontend("info", `[grid] initVirtualGrid 完成 total=${pageTotal.value} 缓存页数=${pageCache.size}`, "grid");
}

// ===== P1-4 多维筛选 =====
/** 打开面板：首次拉 filter_options（选项带计数），面板内部改动即时回调。 */
async function openFilterPanel() {
  showFilterPanel.value = true;
  if (!filterOptions.value) {
    try {
      filterOptions.value = await invoke<FilterOptions>("filter_options");
    } catch {
      /* 选项拉取失败时面板显示「选项加载中…」，不影响已有筛选 */
    }
  }
}

/** 面板条件变化：空草稿 = 清空筛选（恢复年份尺 + list_photos_page），否则重置分页重查（J7）。 */
async function onDraftChange(draft: FilterDraft) {
  filterDraft.value = isFilterActive(draft) ? draft : null;
  activeYearNum.value = null;
  await initVirtualGrid();
  gridRef.value?.scrollToIndex(0);
  logFrontend(
    "debug",
    `[filter] 条件变化 active=${filterActive.value} total=${pageTotal.value}`,
    "filter"
  );
}

// ===== P1-9 标签管理面板与打标 =====
/** 打开某张照片的打标弹层（右键菜单 / 查看器「＋ 标签」共用）。 */
function openTagPicker(photoId: string, name?: string) {
  const hit = visiblePhotos.value.find((p) => p.id === photoId);
  tagPickerPhoto.value = { id: photoId, name: name || hit?.name || "照片" };
}

/** 拉某张照片的标签（查看器 chips 用），有缓存不重复请求。 */
async function loadViewerTags(photoId: string, force = false) {
  if (!force && viewerTags.value[photoId]) return;
  try {
    const list = await invoke<TagInfo[]>("tags_for_photo", { photoId });
    viewerTags.value = { ...viewerTags.value, [photoId]: list };
  } catch {
    /* 标签拉取失败不影响看图，保持空 chips */
  }
}

/** 拉某张照片的星级（缓存优先）。读失败按 0 显示，不打扰浏览。 */
async function loadViewerRating(photoId: string) {
  const cached = viewerRatingCache.value[photoId];
  if (cached !== undefined) {
    viewerRating.value = cached;
    return;
  }
  try {
    const r = await invoke<number>("photo_rating", { photoId });
    viewerRatingCache.value = { ...viewerRatingCache.value, [photoId]: r };
    // 期间切过照片则不覆盖当前显示
    if (viewerPhoto.value?.id === photoId) viewerRating.value = r;
  } catch {
    if (viewerPhoto.value?.id === photoId) viewerRating.value = 0;
  }
}

/**
 * 点第 star 颗星：乐观更新 + 失败回滚（P1-10 Q4）。
 * 点当前星级会清零（nextRating 的 toggle 语义）。
 */
async function ratePhoto(star: number) {
  const photo = viewerPhoto.value;
  if (!photo) return;
  const before = viewerRating.value;
  const next = nextRating(before, star);
  if (next === before) return; // 非法点击，不写库
  viewerRating.value = next; // 先给反馈
  try {
    const r = await invoke<{ photoId: string; rating: number }>("set_photo_rating", {
      photoId: photo.id,
      rating: next,
    });
    viewerRatingCache.value = { ...viewerRatingCache.value, [photo.id]: r.rating };
    if (viewerPhoto.value?.id === photo.id) viewerRating.value = r.rating;
  } catch (e) {
    viewerRating.value = before; // 回滚，避免「显示成功、库里没写」
    message.value = `设置星级失败: ${e}`;
  }
}

/** 标签数据变化（新建/改名/删除/打标后）：失效缓存 + 重拉筛选选项，让新标签立刻可筛。 */
async function onTagsChanged() {
  viewerTags.value = {};
  try {
    filterOptions.value = await invoke<FilterOptions>("filter_options");
  } catch {
    /* 选项刷新失败不阻塞，下次打开筛选面板会重拉 */
  }
  if (viewerPhoto.value) await loadViewerTags(viewerPhoto.value.id, true);
}

/** 移除单个 chip 条件（App 侧直接改草稿，与面板状态同步靠 initial 重挂载）。 */
async function onRemoveChip(key: string) {
  if (!filterDraft.value) return;
  await onDraftChange(stripChip(filterDraft.value, key));
}

/** P1-5 人脸补漏手动触发（绝不自动运行）：limit=null 走后端默认 500（CONTRACT §1）。 */
async function runFaceBackfill() {
  try {
    const r = await invoke<FaceBackfillResult>("run_face_backfill", { limit: null });
    message.value =
      r.enqueuedJobs > 0
        ? `人脸补漏：已入队 ${r.enqueuedJobs} 张候选照片（候选脸共 ${r.candidateFaces} 张，仅自动挂接相似归属，不改原图）`
        : r.candidateFaces > 0
          ? `人脸补漏：没有新入队的照片（候选脸 ${r.candidateFaces} 张已在队列中）`
          : "人脸补漏：没有待处理的候选照片";
    await refreshJobStats();
  } catch (e) {
    message.value = `人脸补漏启动失败: ${e}`;
  }
}

// 加载模型就绪状态
async function refreshModelStatus() {
  try {
    modelStatus.value = await invoke<ModelStatus>("model_status");
  } catch {
    modelStatus.value = null;
  }
}

// 批量向量化：入队 → 后台 runner → 等排空（只处理缺当前版本向量的照片）
async function runEmbedding(prefix: string) {
  embedding.value = true;
  message.value = `${prefix}正在生成语义向量...`;
  try {
    await runQueueKind("embed");
    await refreshModelStatus();
  } finally {
    embedding.value = false;
  }
}

// 批量 OCR 索引：入队 → 后台 runner → 等排空
async function runOcr() {
  ocrRunning.value = true;
  message.value = "正在识别图片内文字...";
  try {
    await runQueueKind("ocr");
    await refreshOcrStatus();
  } finally {
    ocrRunning.value = false;
  }
}

// 启动后台自动化链：加载模型 → 队列索引 → 加载 OCR → 队列索引。全程无手动按钮。
async function runAutoPipeline() {
  // 语义链：模型文件缺失（ready=false）时跳过并提示
  if (modelStatus.value?.ready) {
    try {
      message.value = "正在加载语义模型...";
      await invoke<{ loaded: boolean }>("load_model");
      await refreshModelStatus();
      await runEmbedding("后台索引中：");
    } catch (e) {
      message.value = `语义索引失败: ${e}`;
    }
  }
  // 文字链
  if (ocrStatus.value?.ready) {
    try {
      message.value = "正在加载文字识别模型...";
      await invoke<{ loaded: boolean }>("load_ocr_model");
      await refreshOcrStatus();
      await runOcr();
    } catch (e) {
      message.value = `文字索引失败: ${e}`;
    }
  }
  // 人脸链：默认自动启用（用户显式停用过才跳过），自动加载模型 → 队列识别 → 三轮聚类。
  // 全程无启用门槛、无手动按钮（2026-12-01 依用户要求）。
  try {
    const fe = await invoke<{ enabled: boolean }>("get_face_enabled");
    if (fe.enabled) {
      const fs = await invoke<{ ready: boolean; loaded: boolean }>("face_status");
      if (fs.ready && !fs.loaded) {
        message.value = "正在加载人脸模型...";
        await invoke<{ loaded: boolean }>("load_face_model");
      }
      if (fs.ready) {
        // 人脸任务以 jobs 表自身判断"已完成"：0 张脸的照片不会无限重跑。
        const enq = await runQueueKind("face");
        if (enq.backlog > 0) {
          for (const round of ["seed", "mid", "dense"]) {
            await invoke("cluster_faces", { round });
          }
          message.value = `新增照片已识别人脸：入队 ${enq.inserted} 张`;
        }
      }
    }
  } catch (e) {
    message.value = `人脸索引失败: ${e}`;
  }
  message.value = modelStatus.value?.loaded || ocrStatus.value?.loaded
    ? "索引已就绪，可以直接搜索"
    : "AI 模型文件未就绪，语义与文字检索暂不可用（浏览与扫描不受影响）";
}

// 扫描后补量索引：只处理新增/缺向量的照片，后台执行不阻塞
async function autoIndexNewPhotos() {
  try {
    if (modelStatus.value?.loaded) await runEmbedding("补量索引中：");
    if (ocrStatus.value?.loaded) await runOcr();
  } catch {
    /* 后台补索引失败不阻塞，下次启动自动补齐 */
  }
}

// 中文查询扩展表（开发阶段静态维护；后续可换模型自动扩展）
const QUERY_EXPANSIONS: Record<string, string[]> = {
  "艺考": ["统考", "校考", "美术", "成绩", "录取"],
};

// 统一搜索：语义 + 文字并行，RRF 融合（score = Σ 1/(60+rank)），前端归一化为匹配度百分比
async function doSearch() {
  const q = searchQuery.value.trim();
  if (!q) {
    clearSearch();
    return;
  }
  searching.value = true;
  try {
    // 文字路：主词 + 查询扩展词（中文关联词，静态表 QUERY_EXPANSIONS 维护）并发
    // 检索。实测「艺考」相关照片的 OCR 文字多为「美术/统考/录取/成绩」等变体词，
    // 字面匹配搜不到、CLIP 语义也桥接不动，只能显式扩展。扩展命中权重 0.5 <
    // 主词 1.2：精确命中排前，扩展命中补充召回（角标标「扩展」）。
    const expansions = QUERY_EXPANSIONS[q] ?? [];
    const settled = await Promise.allSettled([
      modelStatus.value?.loaded
        ? invoke<SearchHit[]>("search_text", { query: q, topK: 40 })
        : Promise.resolve<SearchHit[] | null>(null),
      invoke<TextHit[]>("search_text_in_image", { query: q, limit: 60 }),
      invoke<SearchHit[]>("search_by_name", { query: q, limit: 30 }),
      ...expansions.map((w) =>
        invoke<TextHit[]>("search_text_in_image", { query: w, limit: 30 }).then((hits) => ({ word: w, hits }))
      ),
    ]);
    const semHits = settled[0].status === "fulfilled" ? (settled[0].value as SearchHit[] | null) : null;
    const textHits = settled[1].status === "fulfilled" ? (settled[1].value as TextHit[]) : [];
    const nameHits = settled[2].status === "fulfilled" ? (settled[2].value as SearchHit[]) : [];
    const extGroups = settled
      .slice(3)
      .filter((r): r is PromiseFulfilledResult<{ word: string; hits: TextHit[] }> => r.status === "fulfilled")
      .map((r) => r.value);

    // 语义路：按「断崖」判定该保留几张（规则与实测数据见 searchRank.ts）。
    // 旧实现是「跌破榜首 88% 截断」+「top1-top4 落差 <0.025 视为无区分度」，
    // 两者都是相对判据，在窄带分布上等于没设：实测搜「猫」榜首 0.3972，
    // 88% = 0.3495，而噪声底噪本身就有 0.35 → 23 张无关图照样通过；同一个库
    // 搜「狗」却因落差只有 0.0035 被整段丢弃。同样"库里没有"的概念，处理相反。
    // 断崖判定 + 弱相关丢弃 + RRF 融合 + 归一化均抽到 appLogic.ts 并有单测覆盖。
    const cut = kneeCut(semHits?.map((h) => h.score) ?? []);
    const { semList, semWeak, semWeakDropped } = decideSemanticUse(
      semHits,
      cut,
      textHits.length + nameHits.length
    );
    const fused = fuseHits({ semList, textHits, nameHits, extGroups });
    const weakIds = new Set(semWeak ? semList.map((h) => h.photoId) : []);
    const byId = new Map(photos.value.map((p) => [p.id, p]));
    const ranked = rankFused(fused, new Set(byId.keys()), weakIds);
    searchResults.value = ranked
      .map((r) => {
        const photo = byId.get(r.photoId);
        if (!photo) return null;
        const { photoId: _id, ...rest } = r;
        return { photo, ...rest };
      })
      .filter((r): r is UnifiedResult => !!r);

    await loadThumbs(searchResults.value.map((r) => r.photo.id));
    const semPart = !modelStatus.value?.loaded
      ? "语义未就绪"
      : semWeakDropped
        ? "语义弃用(已有文字命中)"
        : semWeak
          ? `语义弱相关 ${semList.length}`
          : `语义 ${semList.length}`;
    message.value = searchResults.value.length
      ? `找到 ${searchResults.value.length} 张（${semPart} · 文字 ${textHits.length}）`
      : "没有匹配的照片";
  } catch (e) {
    message.value = `搜索失败: ${e}`;
  } finally {
    searching.value = false;
  }
}

// 批量并发加载搜索命中项的缩略图（复用按-id 批并发核心，最多 60 张）
function loadThumbs(ids: string[]) {
  return loadThumbsByIds(ids.slice(0, 60));
}

// 加载 OCR 模型状态
async function refreshOcrStatus() {
  try {
    ocrStatus.value = await invoke<OcrStatus>("ocr_status");
  } catch {
    ocrStatus.value = null;
  }
}

function clearSearch() {
  searchQuery.value = "";
  searchResults.value = null;
}

// 某张照片的统一搜索结果（来源标签 / 文字高亮片段）
function resultOf(photoId: string): UnifiedResult | undefined {
  return searchResults.value?.find((r) => r.photo.id === photoId);
}

// ===== 原图查看器（点击卡片放大，左右切换，ESC/✕/点遮罩关闭） =====
const viewerPhoto = ref<Photo | null>(null);
// 实际渲染的 src：先用已缓存的缩略图（data URL）占位，原图后台解码完成后无感替换。
// 直接加载原图会：解码期间白屏 + 尺寸从 0 跳变（光标随之"变形"）+ 主线程卡顿。
const viewerDisplaySrc = ref("");
const viewerSrc = computed(() =>
  viewerPhoto.value ? convertFileSrc(viewerPhoto.value.filePath) : ""
);
watch(
  () => viewerPhoto.value,
  (p) => {
    if (!p) {
      viewerDisplaySrc.value = "";
      return;
    }
    viewerDisplaySrc.value = thumbUrls.value[p.id] || "";
    const full = viewerSrc.value;
    const probe = new Image();
    probe.onload = () => {
      // 期间切换过图片则丢弃过期结果
      if (viewerPhoto.value?.id === p.id) viewerDisplaySrc.value = full;
    };
    probe.src = full;
  },
  { immediate: true },
);
/** 查看器标签 chips 与星级：切图时按需拉取（缓存见 viewerTags / viewerRatingCache）。 */
watch(
  () => viewerPhoto.value?.id,
  (id) => {
    if (id) {
      void loadViewerTags(id);
      void loadViewerRating(id);
    }
  },
);
const viewerTagList = computed(() =>
  viewerPhoto.value ? viewerTags.value[viewerPhoto.value.id] ?? [] : [],
);

const viewerIndex = computed(() =>
  viewerPhoto.value ? visiblePhotos.value.findIndex((p) => p.id === viewerPhoto.value!.id) : -1
);
// ===== 查看器缩放与平移 =====
// 基准态 zoom=1 为「适应窗口」（fit）；缩放超过 1 时可拖拽查看被裁部分。
const zoom = ref(1);
const pan = ref({ x: 0, y: 0 });
const dragging = ref(false);
let dragOrigin = { x: 0, y: 0 };
let dragPan = { x: 0, y: 0 };
let dragMoved = false; // 拖拽过则不触发"点遮罩关闭"

const imgStyle = computed(() => ({
  transform: `translate(${pan.value.x}px, ${pan.value.y}px) scale(${zoom.value})`,
  cursor: zoom.value > 1 ? (dragging.value ? "grabbing" : "grab") : "default",
}));

function zoomBy(factor: number) {
  zoom.value = Math.min(6, Math.max(0.2, zoom.value * factor));
  if (zoom.value <= 1) pan.value = { x: 0, y: 0 };
}
function resetView() {
  zoom.value = 1;
  pan.value = { x: 0, y: 0 };
}
/** Ctrl+滚轮缩放（普通滚轮留给页面/列表）。需要 passive:false 才能 preventDefault。 */
function onViewerWheel(e: WheelEvent) {
  if (!viewerPhoto.value || !(e.ctrlKey || e.metaKey)) return;
  e.preventDefault();
  zoomBy(e.deltaY < 0 ? 1.12 : 1 / 1.12);
}
function onImgPointerDown(e: PointerEvent) {
  if (zoom.value <= 1) return;
  dragging.value = true;
  dragMoved = false;
  dragOrigin = { x: e.clientX, y: e.clientY };
  dragPan = { ...pan.value };
  (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
}
function onImgPointerMove(e: PointerEvent) {
  if (!dragging.value) return;
  if (Math.abs(e.clientX - dragOrigin.x) + Math.abs(e.clientY - dragOrigin.y) > 3) dragMoved = true;
  pan.value = {
    x: dragPan.x + (e.clientX - dragOrigin.x),
    y: dragPan.y + (e.clientY - dragOrigin.y),
  };
}
function onImgPointerUp() {
  dragging.value = false;
}
function onBackdropClick() {
  if (dragMoved) {
    dragMoved = false;
    return;
  }
  closeViewer();
}

/** 按 photoId 打开查看器（人物相册点头像查看原图用）。 */
function openViewerById(photoId: string) {
  const p = photos.value.find((x) => x.id === photoId);
  if (p) openViewer(p);
}
function openViewer(photo: Photo) {
  resetView();
  viewerPhoto.value = photo;
}
function closeViewer() {
  resetView();
  viewerPhoto.value = null;
}
function viewerStep(delta: number) {
  const idx = viewerIndex.value + delta;
  if (idx >= 0 && idx < visiblePhotos.value.length) {
    resetView();
    viewerPhoto.value = visiblePhotos.value[idx];
  }
}
function onViewerKey(e: KeyboardEvent) {
  if (!viewerPhoto.value) return;
  if (e.key === "Escape") closeViewer();
  else if (e.key === "ArrowLeft") viewerStep(-1);
  else if (e.key === "ArrowRight") viewerStep(1);
}

// 点击添加 → 弹出系统原生目录选择框（Windows Search 风格）
async function pickAndAddRoot() {
  const selected = await open({ directory: true, multiple: false, title: "选择要索引的照片目录" });
  if (!selected || typeof selected !== "string") return;
  try {
    await invoke("add_scan_root", { path: selected });
    await refresh();
    message.value = `已添加目录：${selected}（原图不会被移动或修改）`;
  } catch (e) {
    message.value = `添加失败: ${e}`;
  }
}

async function pickAndAddExclude() {
  const selected = await open({ directory: true, multiple: false, title: "选择要排除的目录" });
  if (!selected || typeof selected !== "string") return;
  try {
    await invoke("add_scan_exclude", { path: selected });
    await refresh();
    message.value = `已排除目录：${selected}（下次扫描生效）`;
  } catch (e) {
    message.value = `添加排除失败: ${e}`;
  }
}

async function toggleRoot(root: Root) {
  try {
    await invoke("set_root_enabled", { id: root.id, enabled: !root.enabled });
    await refresh();
  } catch (e) {
    message.value = `切换失败: ${e}`;
  }
}

async function removeRoot(root: Root) {
  try {
    await invoke("remove_scan_root", { id: root.id });
    await refresh();
    message.value = "已移除目录配置（已索引的照片保留，原图未动）";
  } catch (e) {
    message.value = `移除失败: ${e}`;
  }
}

async function removeExclude(ex: Exclude) {
  try {
    await invoke("remove_scan_exclude", { id: ex.id });
    await refresh();
  } catch (e) {
    message.value = `移除排除失败: ${e}`;
  }
}

async function scanRoot(path: string) {
  if (scanning.value) return;
  scanning.value = true;
  scanningStale.value = true; // P0-4：扫描期间浏览列表可能过期，计数区提示"结束后刷新"
  progress.value = { scanned: 0, indexed: 0, root: path, index: 1, total: 1 };
  message.value = `正在扫描：${path}`;
  try {
    const result = await invoke<{ added: number; skipped: number; errors: number }>("scan_directory", { path });
    message.value = `扫描完成：新增 ${result.added}，跳过 ${result.skipped}，错误 ${result.errors}`;
    thumbUrls.value = {};
    thumbLru.clear();
    await refresh();
    await initVirtualGrid(); // P0-4：扫描后清旧页、重拉第 0 页 + 刷新年份尺
    autoIndexNewPhotos(); // 后台补量索引新照片
  } catch (e) {
    message.value = `扫描失败: ${e}`;
  } finally {
    scanning.value = false;
  }
}

async function scanAll() {
  if (scanning.value || enabledCount.value === 0) return;
  scanning.value = true;
  progress.value = { scanned: 0, indexed: 0, root: "", index: 0, total: enabledCount.value };
  message.value = "正在扫描全部启用的目录...";
  try {
    const result = await invoke<{ added: number; skipped: number; errors: number; rootsScanned: number }>("scan_all");
    message.value = `全部扫描完成：${result.rootsScanned} 个目录，新增 ${result.added}，跳过 ${result.skipped}，错误 ${result.errors}`;
    thumbUrls.value = {};
    thumbLru.clear();
    await refresh();
    await initVirtualGrid(); // P0-4：扫描后清旧页、重拉第 0 页 + 刷新年份尺
    autoIndexNewPhotos(); // 后台补量索引新照片
  } catch (e) {
    message.value = `扫描失败: ${e}`;
  } finally {
    scanning.value = false;
  }
}

function formatDate(iso: string) {
  return iso ? iso.slice(0, 10) : "未扫描";
}

onMounted(async () => {
  // P1-14：TESTPLAN §4.4 的 CDP 脚本通过 window.__debugCacheSize 读缓存大小；
  // 仅 dev 构建暴露，发布版被 tree-shake 掉。
  if (import.meta.env.DEV) {
    (window as Window & { __debugCacheSize?: () => number }).__debugCacheSize = () => thumbLru.size;
  }
  // P0-3：这是整个前端的第一个 invoke，必须能成功（后端无条件 manage 状态）。
  try {
    const st = await invoke<StartupStatus>("startup_status");
    startupStatus.value = st;
    if (st.state !== "ok") return; // 错误页由 StartupError 渲染，不跑后续监听/流水线
  } catch (e) {
    startupStatus.value = {
      state: "dbOpenFailed",
      message: `读取启动状态失败: ${e}`,
      dataDir: "",
      canRebuild: false,
      otherPid: null,
    };
    return;
  }
  // 原生标题栏与已记忆的主题对齐（CSS 变量在 main.ts 挂载前就贴好了）
  syncWindowTheme(theme.value);
  window.addEventListener("keydown", onViewerKey);
  window.addEventListener("wheel", onViewerWheel, { passive: false });
  // 前端异常落盘（无开发者工具也能事后定位）
  window.addEventListener("error", onGlobalError);
  window.addEventListener("unhandledrejection", onUnhandledRejection);
  await listen<{ scanned: number; indexed: number; root?: string; index?: number; total?: number }>("scan-progress", (event) => {
    progress.value = { ...progress.value, ...event.payload };
  });
  await listen<JobProgress>("job-progress", (event) => {
    jobProgress.value = { ...jobProgress.value, [event.payload.kind]: event.payload };
    // 终态事件到达时刷新一次统计；平时靠 1s 轮询兜底（事件可能在监听前发出）
    if (event.payload.finished) {
      refreshJobStats();
      // P0-2：失败计数随队列事件刷新（failure_counts 是 sync 命令，亚毫秒）
      void refreshFailureCounts();
    }
  });
  await refreshJobStats();
  await refreshFailureCounts();
  void refreshIndexAnomaly(); // P0-5：侧栏「索引状态」异常数（首次加载，后台不阻塞）
  await refreshWatchStatus(); // P0-6 V9：监听状态（状态栏）
  await listen<{ upserted: number; deleted: number; scans: number }>("watch-progress", (event) => {
    void onWatchProgress(event.payload);
  });
  // 启动对账完成：异常数可能已从 N 降到 0，必须即时刷新侧栏（2026-12-03）
  await listen<{ cleared: number; stillMissing: number }>("reconcile-complete", (event) => {
    message.value = `启动对账：已恢复 ${event.payload.cleared} 个实际存在的文件标记`;
    void refreshIndexAnomaly();
    logFrontend("info", `启动对账 cleared=${event.payload.cleared} stillMissing=${event.payload.stillMissing}`, "reconcile");
  });
  queuePollTimer = window.setInterval(() => { void refreshJobStats(); }, 1000);
  await refresh();
  await initVirtualGrid(); // P0-4：首屏拉第 0 页 + 年份尺
  await refreshModelStatus();
  await refreshOcrStatus();
  if (roots.value.length === 0) {
    message.value = "点「添加目录」选择本地照片文件夹，然后扫描。Lumina 只读原图，不会移动或修改。";
  } else {
    // 后台自动初始化：加载模型 → 向量化 → OCR 建索引，无需手动操作
    runAutoPipeline();
  }
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onViewerKey);
  window.removeEventListener("wheel", onViewerWheel);
  window.removeEventListener("error", onGlobalError);
  window.removeEventListener("unhandledrejection", onUnhandledRejection);
  if (queuePollTimer !== null) {
    window.clearInterval(queuePollTimer);
    queuePollTimer = null;
  }
  if (watchToastTimer !== null) {
    window.clearTimeout(watchToastTimer);
    watchToastTimer = null;
  }
});
</script>

<template>
  <div class="app">
    <StartupError v-if="startupFailed && startupStatus" :status="startupStatus" />
    <template v-else>
    <aside class="sidebar">
      <div class="brand">
        <img class="logo" :src="appIcon" alt="" />
        <div>
          <h1>Lumina</h1>
          <span class="subtitle">本地智能照片库</span>
        </div>
      </div>

      <!-- Windows Search 风格：索引位置列表 -->
      <section class="panel">
        <div class="panel-head">
          <h2>索引目录</h2>
          <button class="add-btn" :disabled="scanning" @click="pickAndAddRoot" title="添加本地目录">＋ 添加</button>
        </div>
        <div v-if="roots.length === 0" class="empty-hint">还没有添加目录</div>
        <div v-for="root in roots" :key="root.id" class="root-item" :class="{ disabled: !root.enabled }">
          <label class="check" :title="root.enabled ? '已启用（取消勾选则跳过扫描）' : '已停用'">
            <input type="checkbox" :checked="root.enabled" @change="toggleRoot(root)" />
          </label>
          <div class="root-info">
            <span class="root-path" :title="root.path">{{ root.path }}</span>
            <span class="root-meta">上次扫描 {{ formatDate(root.lastScanAt) }}</span>
          </div>
          <button class="icon-btn" :disabled="scanning || !root.enabled" @click="scanRoot(root.path)" title="扫描此目录">▶</button>
          <button class="icon-btn danger" :disabled="scanning" @click="removeRoot(root)" title="移除目录配置">✕</button>
        </div>
        <button class="scan-all-btn" :disabled="scanning || enabledCount === 0" @click="scanAll">
          {{ scanning ? `扫描中 ${progress.index}/${progress.total}...` : `全部扫描（${enabledCount} 个目录）` }}
        </button>
      </section>

      <!-- 排除目录：可折叠 -->
      <section class="panel">
        <div class="panel-head">
          <h2 class="clickable" @click="expandedExcludes = !expandedExcludes">
            {{ expandedExcludes ? '▾' : '▸' }} 排除目录 <span class="badge">{{ excludes.length }}</span>
          </h2>
          <button v-if="expandedExcludes" class="add-btn" :disabled="scanning" @click="pickAndAddExclude" title="添加排除目录">＋ 排除</button>
        </div>
        <div v-if="expandedExcludes">
          <p class="hint">这些目录及其子目录在扫描时会被跳过</p>
          <div v-if="excludes.length === 0" class="empty-hint">无排除项</div>
          <div v-for="ex in excludes" :key="ex.id" class="exclude-item">
            <span class="root-path" :title="ex.path">{{ ex.path }}</span>
            <button class="icon-btn danger" :disabled="scanning" @click="removeExclude(ex)" title="移除排除">✕</button>
          </div>
        </div>
      </section>

      <section class="panel stats">
        <h2>索引状态</h2>
        <div class="stat-row"><span>照片</span><b>{{ stats.photos }}</b></div>
        <div class="stat-row"><span>文件</span><b>{{ stats.files }}</b></div>
        <div class="stat-row"><span>缩略图</span><b>{{ stats.thumbnails }}</b></div>
      </section>

      <!-- P0-5 索引诊断入口：点击打开诊断面板；有异常时红色提示 N 项 -->
      <button
        class="index-health-entry"
        :class="{ warn: indexAnomalyCount > 0 }"
        @click="showIndexHealth = true"
      >
        <span>索引状态 · {{ indexAnomalyCount > 0 ? `${indexAnomalyCount} 项异常` : "正常" }}</span>
        <span class="chev">›</span>
      </button>

      <!-- P1-17 主色回填入口：历史库无主色时颜色筛选永远为空，需显式触发回填 -->
      <button class="index-health-entry" @click="showColorBackfill = true">
        <span>主色回填</span>
        <span class="chev">›</span>
      </button>

      <!-- 完全重复 / 几乎相同照片检测入口（2026-12-03） -->
      <button class="index-health-entry" @click="showDuplicateFinder = true">
        <span>重复与相似照片</span>
        <span class="chev">›</span>
      </button>

      <!-- P1-4 多维筛选入口：筛选中时入口带标记 -->
      <button class="index-health-entry" @click="openFilterPanel">
        <span>多维筛选{{ filterActive ? " · 筛选中" : "" }}</span>
        <span class="chev">›</span>
      </button>

      <!-- P1-5 人脸补漏手动入口：绝不自动运行，点击才入队启动 -->
      <button
        class="index-health-entry"
        title="把与已有人物簇高度相似的未归属人脸自动挂接（只改索引，不碰原图）"
        @click="runFaceBackfill"
      >
        <span>人脸补漏 · 手动</span>
        <span class="chev">›</span>
      </button>

      <!-- P1-8 XMP sidecar 写回入口（默认关闭，面板内二次确认） -->
      <button
        class="index-health-entry"
        title="把标签与星级写成原图旁的 .xmp sidecar（原图只读）"
        @click="showXmpPanel = true"
      >
        <span>XMP sidecar 写回</span>
        <span class="chev">›</span>
      </button>

      <!-- P2-1 规则归档入口（默认关闭，面板内二次确认 + 可撤销） -->
      <button
        class="index-health-entry"
        title="按时间/星级/标签规则把照片归档到根目录下的年月分层目录（可撤销，绝不覆盖）"
        @click="showArchivePanel = true"
      >
        <span>规则归档</span>
        <span class="chev">›</span>
      </button>

      <!-- P1-9 标签管理入口：新建/改名/删标签；给照片打标走右键菜单或查看器 -->
      <button
        class="index-health-entry"
        title="管理标签（新建/重命名/删除）；给照片打标请右击缩略图"
        @click="showTagPanel = true"
      >
        <span>标签</span>
        <span class="chev">›</span>
      </button>

      <!-- P0-6 V9：监听状态（T5.1）+ 自动监听开关（T5.2） -->
      <div class="watch-row" :title="watchDegradedTitle">
        <span
          class="watch-dot"
          :class="{ on: watchStatus.active, warn: watchStatus.degraded.length > 0 }"
        ></span>
        <span class="watch-text">{{ watchStatusText }}</span>
      </div>
      <label class="watch-toggle" title="目录内容变化时自动更新索引（隐私/性能考虑可关闭）">
        <input
          type="checkbox"
          :checked="watchStatus.autostart"
          @change="onWatchAutostartChange"
        />
        <span>自动监听目录变化</span>
      </label>
      <!-- P1-18：手动重扫某扫描根（CONTRACT §1）；监听未启动也可用 -->
      <div class="watch-rescan">
        <select
          v-model="rescanSelectedRoot"
          :disabled="rescanBusy || rescanDisabledReasonText !== ''"
          title="选择要重扫的目录"
        >
          <option value="">重扫目录…</option>
          <option v-for="r in roots" :key="r.id" :value="r.id">{{ r.path }}</option>
        </select>
        <button
          class="watch-rescan-btn"
          type="button"
          :disabled="rescanDisabledReasonText !== ''"
          :title="rescanDisabledReasonText || '立即全扫所选目录'"
          @click="rescanRoot"
        >
          {{ rescanBusy ? "重扫中…" : "重扫" }}
        </button>
      </div>
      <div v-if="rescanTitleText || rescanFailureText" class="watch-rescan-result">
        <div>{{ rescanTitleText }}</div>
        <div v-if="rescanFailureText" class="watch-rescan-fail">{{ rescanFailureText }}</div>
      </div>

      <div class="sidebar-foot">
        <div class="privacy-note">🔒 纯本地运行 · 原图永不移动</div>
        <div class="theme-row">
          <span class="theme-label">界面主题</span>
          <div class="mode-switch">
            <button
              class="mode-btn"
              :class="{ active: theme === 'light' }"
              type="button"
              @click="setTheme('light')"
            >
              ☀ 浅色
            </button>
            <button
              class="mode-btn"
              :class="{ active: theme === 'dark' }"
              type="button"
              @click="setTheme('dark')"
            >
              🌙 深色
            </button>
          </div>
        </div>
      </div>
    </aside>

    <main class="main">
      <!-- 搜索区：一个输入框融合语义 + 文字检索；人物相册独立入口 -->
      <section class="search-bar">
        <div class="mode-switch">
          <button
            :class="['mode-btn', { active: !faceMode }]"
            @click="faceMode = false"
            title="搜索照片：内容语义匹配 + 图片内文字，融合排序"
          >照片搜索</button>
          <button
            :class="['mode-btn', { active: faceMode }]"
            @click="faceMode = true"
            title="人物相册：按人脸把同一个人的照片聚在一起（默认关闭，需二次确认启用）"
          >人物相册</button>
        </div>
        <template v-if="!faceMode">
          <div class="search-input-wrap">
            <span class="search-icon">⌕</span>
            <input
              v-model="searchQuery"
              class="search-input"
              type="text"
              placeholder="用中文描述照片内容，或搜索照片里的文字，如「海边日落」「发票」…"
              @keyup.enter="doSearch"
            />
            <button v-if="searchQuery" class="search-clear" @click="clearSearch" title="清除搜索">✕</button>
          </div>
          <button class="search-btn" :disabled="searching" @click="doSearch">{{ searching ? "搜索中…" : "搜索" }}</button>
          <!-- 后台索引状态（全自动，无手动按钮） -->
          <div class="model-actions">
            <span v-if="modelStatus && !modelStatus.ready" class="pipe-status off" :title="modelStatus.message">语义未就绪</span>
            <span v-else-if="!modelStatus?.loaded" class="pipe-status">模型加载中…</span>
            <span v-else-if="embedding" class="pipe-status">后台索引中…</span>
            <span v-else class="pipe-status ok" :title="modelStatus?.message">● 语义就绪</span>
            <span v-if="ocrStatus && !ocrStatus.ready" class="pipe-status off" :title="ocrStatus.message">文字未就绪</span>
            <span v-else-if="!ocrStatus?.loaded" class="pipe-status">OCR 加载中…</span>
            <span v-else-if="ocrRunning" class="pipe-status">文字索引中…</span>
            <span v-else class="pipe-status ok" :title="ocrStatus?.message">● 文字就绪</span>
            <!-- P0-2：失败徽标。failed=0 时不渲染，避免噪声；点击打开失败面板 -->
            <button
              v-if="failureCounts.total > 0"
              class="fail-badge"
              title="查看处理失败的照片清单"
              @click="showFailurePanel = true"
            >{{ failureBadgeText(failureCounts.total) }}</button>
          </div>
        </template>
      </section>
      <div v-if="!faceMode && modelStatus && !modelStatus.ready && !modelStatus.error" class="model-hint">
        ⓘ {{ modelStatus.message }} —— 模型文件为可选下载资源，放入 models/cn-clip-b16 后即可启用语义搜图。
      </div>
      <div v-if="!faceMode && ocrStatus && !ocrStatus.ready && !ocrStatus.error" class="model-hint">
        ⓘ {{ ocrStatus.message }} —— OCR 模型为可选下载资源，放入 models/ppocr-v5 后即可启用文字检索。
      </div>
      <!-- P0-2 首屏提示条：不弹窗、不打断；「知道了」仅隐藏本次会话 -->
      <div v-if="!faceMode && failureCounts.total > 0 && !failureHintDismissed" class="fail-hint">
        <span>⚠ {{ failureCounts.total }} 张照片处理失败，可能导致搜不到</span>
        <button class="fail-hint-btn" @click="showFailurePanel = true">查看</button>
        <button class="fail-hint-btn" @click="failureHintDismissed = true">知道了</button>
      </div>

      <header v-if="!faceMode" class="topbar">
        <!-- P1-4：筛选态只显示条件 chips，年份尺暂停使用（两套年份语义不混用） -->
        <div
          v-if="USE_VIRTUAL_GRID && searchResults === null && filterActive"
          class="year-rail filter-chips"
        >
          <span v-for="c in activeChips" :key="c.key" class="filter-chip">
            {{ c.label }}
            <button
              class="filter-chip-x"
              :title="`移除条件：${c.label}`"
              @click="onRemoveChip(c.key)"
            >✕</button>
          </span>
          <button class="filter-chip-clear" @click="onDraftChange(emptyDraft())">清空筛选</button>
        </div>
        <!-- P0-4：虚拟浏览模式下年份尺走后端 list_years，点击用 offset 直接定位 -->
        <div
          class="year-rail"
          v-if="USE_VIRTUAL_GRID && searchResults === null && !filterActive"
        >
          <button :class="['year-btn', 'year-item', { active: activeYearNum === null }]" @click="activeYearNum = null">全部</button>
          <button
            v-for="b in yearBuckets" :key="b.year"
            :class="['year-btn', 'year-item', { active: activeYearNum === b.year }]"
            @click="jumpToYear(b.year)"
          >{{ b.year }}</button>
        </div>
        <div v-if="!(USE_VIRTUAL_GRID && searchResults === null)" class="year-rail">
          <button v-for="y in years" :key="y" :class="['year-btn', { active: activeYear === y }]" @click="activeYear = y">{{ y }}</button>
        </div>
        <span class="count">
          <template v-if="USE_VIRTUAL_GRID && searchResults === null && !scanningStale">{{ browseTotalEffective }} 张</template>
          <template v-else>{{ visiblePhotos.length }} 张</template>
        </span>
      </header>

      <div v-if="message && !faceMode" class="message">{{ message }}</div>
      <div v-if="scanning && progress.root" class="progress">当前目录：{{ progress.root }} · 已遍历 {{ progress.scanned }} · 新入库 {{ progress.indexed }}</div>
      <div v-if="queueActive && !faceMode" class="queue-bar">
        <span class="queue-text">{{ queueSummary || `后台索引中… 已完成 ${queueDone}` }}<span v-if="queuePausedAny" class="queue-paused-tag">已暂停</span></span>
        <button v-for="k in queueFailedKinds" :key="`retry-${k}`" class="queue-cancel" :title="`重试失败的 ${k} 任务`" @click="retryQueueFailures(k)">重试失败 {{ kindZh(k) }}</button>
        <button v-for="k in queueRunningKinds" :key="`pause-${k}`" class="queue-pause" :class="{ paused: runnerStates[k]?.paused }" :title="runnerStates[k]?.paused ? `继续 ${k} 队列` : `暂停 ${k} 队列（当前这张会跑完）`" @click="runnerStates[k]?.paused ? resumeQueue(k) : pauseQueue(k)">{{ runnerStates[k]?.paused ? '继续' : '暂停' }} {{ kindZh(k) }}</button>
        <button v-for="k in queueKinds" :key="k" class="queue-cancel" :title="`取消 ${k} 队列`" @click="cancelQueue(k)">取消 {{ kindZh(k) }}</button>
      </div>

      <!-- 人物相册模式：阶段 4 人脸聚类 -->
      <FaceAlbum v-if="faceMode" @open-photo="openViewerById" />

      <template v-else>
        <div v-if="browsingEmpty" class="empty-state">
          <div class="empty-icon">▦</div>
          <p>
            {{
              searchResults !== null
                ? "没有匹配的照片"
                : filterActive
                  ? "没有符合筛选条件的照片"
                  : "还没有照片"
            }}
          </p>
          <span v-if="searchResults !== null">换个描述试试；若索引仍在后台生成，稍后再搜会有更多结果</span>
          <span v-else-if="filterActive">调整上方筛选条件，或点「清空筛选」恢复全量</span>
          <span v-else>添加目录并扫描后，照片会显示在这里</span>
        </div>

        <!-- P0-4 浏览模式：行级虚拟化网格（骨架占位 + 分页填充 + LRU 缩略图） -->
        <PhotoGrid
          v-else-if="useVirtualBrowse"
          ref="gridRef"
          :get-at="browseGetAt"
          :thumb-urls="thumbUrls"
          :total="browseTotalEffective"
          @select="openViewer"
          @range="onGridRange"
        />

        <!-- P0-4 搜索/回退模式：全量 v-for（结果 ≤100 条，不需虚拟化；DESIGN §0.1） -->
        <div v-else class="grid">
          <div
            v-for="photo in visiblePhotos"
            :key="photo.id"
            class="card"
            :title="photo.filePath"
            @click="openViewer(photo)"
            @contextmenu="openPhotoMenu($event, { photoId: photo.id, path: photo.filePath, label: photo.name })"
          >
            <div class="thumb-wrap">
              <img
                v-if="thumbUrls[photo.id]"
                :src="thumbUrls[photo.id]"
                :alt="photo.name"
              />
              <div v-else class="thumb-placeholder">{{ photo.width ? `${photo.width}×${photo.height}` : "暂无缩略图" }}</div>
              <!-- 统一搜索命中：综合匹配度% + 来源标签（语义/文字）。
                   语义无清晰边界（弱相关）时不显示百分比，避免把噪声包装成"匹配"。 -->
              <span v-if="photo.score !== undefined" class="score-badge" :class="{ weak: resultOf(photo.id)?.weak }">
                {{ resultOf(photo.id)?.weak ? "弱相关" : `${photo.score}%` }}<em v-if="resultOf(photo.id)" class="source-tag">{{ resultOf(photo.id)?.sources.join("+") }}</em>
              </span>
              <!-- P1-12：星级角标（右下角，与右上角的 score-badge 不重叠） -->
              <span v-if="ratingBadge(photo.rating)" class="rating-badge" aria-hidden="true">{{ ratingBadge(photo.rating) }}</span>
            </div>
            <div class="card-meta">
              <span class="card-name">{{ photo.name || '未命名' }}</span>
              <span class="card-date">{{ formatDate(photo.takenAt) }}</span>
            </div>
            <!-- 文字命中：显示高亮片段（后端已用 <b> 标记命中词） -->
            <div v-if="resultOf(photo.id)?.snippet" class="card-hit" v-html="resultOf(photo.id)?.snippet"></div>
            <!-- 匹配理由（开发调试）：各路排名 + 原始分 -->
            <div v-if="resultOf(photo.id)" class="card-debug">{{ resultOf(photo.id)?.reason }}</div>
          </div>
        </div>
      </template>

      <!-- P0-2 失败面板：只在用户点击时加载（不在启动时预加载） -->
      <JobFailures
        v-if="showFailurePanel"
        @close="showFailurePanel = false"
        @changed="refreshFailureCounts"
      />

      <!-- P0-5 索引诊断面板：点侧栏入口时挂载；面板内操作（补生成/重建）后刷新侧栏异常数 -->
      <IndexHealth
        v-if="showIndexHealth"
        @close="showIndexHealth = false"
        @changed="refreshIndexAnomaly"
      />

      <!-- P1-17 主色回填面板：回填完成 emit changed → 刷新筛选选项与统计 -->
      <ColorBackfillPanel
        v-if="showColorBackfill"
        @close="showColorBackfill = false"
        @changed="onColorBackfillChanged"
      />

      <!-- 重复与相似照片面板：点侧栏入口才挂载（2026-12-03；P1-7 加 apply/undo 后刷新主视图） -->
      <DuplicateFinder
        v-if="showDuplicateFinder"
        @close="showDuplicateFinder = false"
        @changed="onDuplicatesChanged"
      />
      <FilterPanel
        v-if="showFilterPanel"
        :options="filterOptions"
        :initial="filterDraft"
        @change="onDraftChange"
        @close="showFilterPanel = false"
      />
      <!-- P1-8 XMP sidecar 面板：photo-count 仅用于确认文案展示（实际范围=全部可见照片） -->
      <XmpPanel
        v-if="showXmpPanel"
        :photo-count="stats.photos"
        @close="showXmpPanel = false"
      />
      <!-- P2-1 规则归档面板：预览/执行/撤销均在面板内二次确认 -->
      <ArchivePanel
        v-if="showArchivePanel"
        @close="showArchivePanel = false"
      />
      <!-- P1-9 标签管理面板：增删改后通知刷新筛选选项与查看器 chips -->
      <TagPanel
        v-if="showTagPanel"
        @close="showTagPanel = false"
        @changed="onTagsChanged"
      />
      <!-- P1-9 打标弹层：右键菜单或查看器「＋ 标签」打开 -->
      <TagPicker
        v-if="tagPickerPhoto"
        :photo-id="tagPickerPhoto.id"
        :photo-name="tagPickerPhoto.name"
        @close="tagPickerPhoto = null"
        @saved="onTagsChanged"
      />

      <!-- P0-6 V9：监听更新轻提示（T5.3），不驱动进度条，只做「刚刚更新 N 张」 -->
      <transition name="watch-toast">
        <div v-if="watchToast" class="watch-toast">{{ watchToast }}</div>
      </transition>

      <!-- 原图查看器：点击卡片放大，左右方向键/按钮切换，ESC 或点遮罩关闭。
           原图只读展示（asset protocol 直接从磁盘流式读取，不经 IPC 复制）。 -->
      <div v-if="viewerPhoto" class="viewer" :class="{ zooming: dragging }" @click.self="onBackdropClick">
        <button class="viewer-close" title="关闭 (Esc)" @click="closeViewer">✕</button>
        <button v-if="viewerIndex > 0" class="viewer-nav prev" title="上一张 (←)" @click="viewerStep(-1)">‹</button>
        <img
          class="viewer-img"
          :src="viewerDisplaySrc"
          :alt="viewerPhoto.name"
          :style="imgStyle"
          draggable="false"
          @pointerdown="onImgPointerDown"
          @pointermove="onImgPointerMove"
          @pointerup="onImgPointerUp"
          @pointercancel="onImgPointerUp"
          @contextmenu="openPhotoMenu($event, { photoId: viewerPhoto!.id, path: viewerPhoto!.filePath, label: viewerPhoto!.name })"
        />
        <button
          v-if="viewerIndex >= 0 && viewerIndex < visiblePhotos.length - 1"
          class="viewer-nav next" title="下一张 (→)" @click="viewerStep(1)"
        >›</button>
        <!-- 缩放控件：按钮或 Ctrl+滚轮 -->
        <div class="viewer-controls">
          <button class="zoom-btn" title="缩小" @click="zoomBy(1 / 1.25)">−</button>
          <span class="zoom-pct" title="点击恢复适应窗口" @click="resetView">{{ Math.round(zoom * 100) }}%</span>
          <button class="zoom-btn" title="放大" @click="zoomBy(1.25)">＋</button>
          <span class="zoom-sep"></span>
          <button class="zoom-btn wide" title="恢复适应窗口 (0)" @click="resetView">适应窗口</button>
        </div>
        <div class="viewer-caption">
          <span class="viewer-name">{{ viewerPhoto.name }}</span>
          <span class="viewer-meta">{{ formatDate(viewerPhoto.takenAt) }} · {{ viewerPhoto.width }}×{{ viewerPhoto.height }}</span>
          <!-- P1-9：当前照片的标签 chips + 打标入口（只改索引，不动原图） -->
          <span class="viewer-tags">
            <span v-for="t in viewerTagList" :key="t.id" class="viewer-tag">{{ t.name }}</span>
            <button
              class="viewer-tag-add"
              title="给这张照片打标签"
              @click.stop="openTagPicker(viewerPhoto!.id, viewerPhoto!.name)"
            >＋ 标签</button>
          </span>
          <!-- P1-10：星级（点当前星清零；只改 photos.rating，不碰原图） -->
          <span class="viewer-rating" :title="ratingLabel(viewerRating)">
            <button
              v-for="(s, i) in starStates(viewerRating)"
              :key="i"
              class="star"
              :class="s"
              :title="`${i + 1} 星`"
              @click.stop="ratePhoto(i + 1)"
            >★</button>
          </span>
          <span class="viewer-hint">右击图片可打开文件位置或打标签</span>
        </div>
      </div>
    </main>
    </template>

    <!-- 全局照片右键菜单：网格 / 搜索 / 人物相册 / 重复面板 / 查看器共用 -->
    <PhotoContextMenu @notice="message = $event" @tag="openTagPicker" />
  </div>
</template>

<style>
/*
 * 主题 token 唯一源：亮色在 :root，深色在 :root[data-theme="dark"]。
 * 组件内禁止再写颜色字面量（scripts/check-theme-tokens.mjs 会拦），
 * 需要新色值先在这里加 token。--bg/--panel/--line/--text 四个名字是
 * ArchivePanel / FilterPanel / XmpPanel 原本 var() 引用的名字，保持一致。
 */
:root {
  font-family: "Segoe UI", system-ui, -apple-system, sans-serif;
  color: var(--text);
  background: var(--bg);

  /* 表面 */
  --bg: #f5f6f8;
  --panel: #ffffff;
  --panel-raised: #ffffff;
  --sunken: #eef0f4;
  --subtle: #f4f5f8;
  --field-bg: #ffffff;

  /* 描边 */
  --line: #e6e8ec;
  --line-soft: #eceef2;
  --line-strong: #d0d5dd;

  /* 文字 */
  --text: #1f2430;
  --muted: #5a6172;
  --dim: #8a90a0;
  --faint: #aab0bd;
  --on-solid: #ffffff;

  /* 品牌蓝 */
  --accent: #4f7cff;
  --accent-hover: #4b7bec;
  --accent-strong: #2563eb;
  --accent-pressed: #3f6edb;
  --accent-disabled: #9db8ff;
  --accent-text: #3d5bd0;
  --accent-soft: #eef3ff;
  --accent-tint: rgba(79, 124, 255, 0.12);
  --accent-tint-strong: rgba(47, 111, 235, 0.18);

  /* 信息 / 队列 */
  --info-bg: #eff6ff;
  --info-line: #dbeafe;
  --info-line-strong: #bfdbfe;
  --info-line-max: #93c5fd;
  --info-text: #1e40af;

  /* 成功 */
  --ok: #12b76a;
  --ok-strong: #27ae60;
  --ok-text: #15803d;
  --ok-line: #7ee2a8;

  /* 警告（模型未就绪 / 暂停） */
  --warn: #f79009;
  --warn-solid: #e8a33d;
  --warn-text: #8a6d1f;
  --warn-text-strong: #92400e;
  --warn-bg: #fdf6e3;
  --warn-bg-strong: #fef3c7;
  --warn-line: #f0e6c8;
  --warn-line-strong: #fcd34d;

  /* 危险（失败 / 删除） */
  --danger: #d9534f;
  --danger-hover: #c54844;
  --danger-text: #b42318;
  --danger-text-strong: #dc2626;
  --danger-bg: #fef2f2;
  --danger-bg-strong: #fee2e2;
  --danger-line: #fecaca;

  /* 遮罩层：模态背景 / 浮层阴影 */
  --scrim: rgba(20, 24, 33, 0.45);
  --shadow-sm: 0 1px 2px rgba(0, 0, 0, 0.06);
  --shadow-md: 0 4px 16px rgba(0, 0, 0, 0.08);
  --shadow-lg: 0 6px 20px rgba(0, 0, 0, 0.18);
  --shadow-xl: 0 18px 50px rgba(0, 0, 0, 0.25);
  --shadow-pop: 0 12px 40px rgba(0, 0, 0, 0.22);
  --shadow-drawer: -12px 0 32px rgba(15, 23, 42, 0.18);

  /* 缩略图上的角标：叠在任意照片上，两种主题都保持深底，不跟随主题 */
  --pill-score: rgba(30, 36, 50, 0.72);
  --pill-score-weak: rgba(30, 36, 50, 0.45);
  --pill-rating: rgba(20, 22, 26, 0.72);
  --pill-rating-text: #f5b301;
  --pill-photo-btn: rgba(20, 24, 33, 0.75);
  --pill-neutral: rgba(90, 96, 110, 0.85);

  /* 原图查看器 / 灯箱舞台：固定深色，保证照片边缘不吃主题 */
  --stage-bg: rgba(16, 18, 24, 0.92);
  --stage-ctl: rgba(20, 22, 30, 0.78);
  --stage-text: #e8eaef;
  --stage-dim: #9aa0ad;
  --stage-hot: #ffd9a0;
  --stage-tag-bg: rgba(79, 124, 255, 0.22);
  --stage-tag-line: rgba(79, 124, 255, 0.45);
  --stage-tag-text: #dfe7ff;
  --toast-bg: rgba(31, 36, 48, 0.92);
  --danger-solid: rgba(217, 83, 79, 0.9);

  /* 深底之上的白色半透明叠加（洗色），两种主题同值 */
  --wash-10: rgba(255, 255, 255, 0.10);
  --wash-12: rgba(255, 255, 255, 0.12);
  --wash-14: rgba(255, 255, 255, 0.14);
  --wash-18: rgba(255, 255, 255, 0.18);
  --wash-20: rgba(255, 255, 255, 0.20);
  --wash-22: rgba(255, 255, 255, 0.22);
  --wash-24: rgba(255, 255, 255, 0.24);
  --wash-25: rgba(255, 255, 255, 0.25);
  --wash-28: rgba(255, 255, 255, 0.28);
  --wash-35: rgba(255, 255, 255, 0.35);
  --wash-50: rgba(255, 255, 255, 0.50);
  --wash-70: rgba(255, 255, 255, 0.70);

  /* 照片色彩标签色卡：是数据语义，不随主题变化 */
  --sw-red: #e5484d;
  --sw-orange: #f76b15;
  --sw-yellow: #f5d90a;
  --sw-green: #30a46c;
  --sw-cyan: #00b8c4;
  --sw-blue: #3e63dd;
  --sw-purple: #8e4ec6;
  --sw-gray: #8b8d98;

  /* 紫色辅助（筛选态清除按钮） */
  --violet-text: #9c7bef;
}

:root[data-theme="dark"] {
  --bg: #14161a;
  --panel: #1d1f24;
  --panel-raised: #23262c;
  --sunken: #17191d;
  --subtle: #262a31;
  --field-bg: #17191d;

  --line: #33363d;
  --line-soft: #2b2e35;
  --line-strong: #454a54;

  --text: #e8eaed;
  --muted: #b6bcc7;
  --dim: #98a1b0;
  --faint: #7c838f;
  --on-solid: #ffffff;

  --accent: #5c86ff;
  --accent-hover: #6b93ff;
  --accent-strong: #3b6fe0;
  --accent-pressed: #4f7cff;
  --accent-disabled: #3a4560;
  --accent-text: #9db8ff;
  --accent-soft: rgba(92, 134, 255, 0.16);
  --accent-tint: rgba(92, 134, 255, 0.18);
  --accent-tint-strong: rgba(92, 134, 255, 0.28);

  --info-bg: rgba(92, 134, 255, 0.14);
  --info-line: rgba(92, 134, 255, 0.30);
  --info-line-strong: rgba(92, 134, 255, 0.45);
  --info-line-max: rgba(92, 134, 255, 0.60);
  --info-text: #b8c9ff;

  --ok: #3ddc97;
  --ok-strong: #34d17f;
  --ok-text: #6ce0a4;
  --ok-line: #2a7f52;

  --warn: #fcae2f;
  --warn-solid: #e8a33d;
  --warn-text: #f4c04f;
  --warn-text-strong: #f7cd6a;
  --warn-bg: rgba(252, 209, 26, 0.14);
  --warn-bg-strong: rgba(252, 209, 26, 0.22);
  --warn-line: rgba(252, 209, 26, 0.32);
  --warn-line-strong: rgba(252, 209, 26, 0.55);

  --danger: #ff6b66;
  --danger-hover: #e5484d;
  --danger-text: #ffb4ab;
  --danger-text-strong: #ff8a84;
  --danger-bg: rgba(255, 107, 102, 0.16);
  --danger-bg-strong: rgba(255, 107, 102, 0.26);
  --danger-line: rgba(255, 107, 102, 0.42);

  --scrim: rgba(0, 0, 0, 0.62);
  --shadow-sm: 0 1px 2px rgba(0, 0, 0, 0.45);
  --shadow-md: 0 4px 16px rgba(0, 0, 0, 0.55);
  --shadow-lg: 0 6px 20px rgba(0, 0, 0, 0.6);
  --shadow-xl: 0 18px 50px rgba(0, 0, 0, 0.7);
  --shadow-pop: 0 12px 40px rgba(0, 0, 0, 0.6);
  --shadow-drawer: -12px 0 32px rgba(0, 0, 0, 0.55);
  --violet-text: #b8a1ff;
  --sw-red: #ff6b66;
  --sw-orange: #ff9245;
  --sw-yellow: #f5d90a;
  --sw-green: #4cc98a;
  --sw-cyan: #22c8d4;
  --sw-blue: #6b8dff;
  --sw-purple: #b070e6;
  --sw-gray: #9a9ca6;
}

* { box-sizing: border-box; }
body { margin: 0; }
.app { display: flex; height: 100vh; overflow: hidden; background: var(--bg); }

.sidebar {
  width: 300px; flex-shrink: 0; background: var(--panel);
  border-right: 1px solid var(--line); display: flex; flex-direction: column;
  padding: 20px 16px; gap: 18px; overflow-y: auto;
}
.brand { display: flex; align-items: center; gap: 12px; }
/* 界面 logo 与 Windows 图标同源（src-tauri/icons 同一套设计），保持一致 */
.logo {
  width: 40px; height: 40px; border-radius: 10px;
  display: block; object-fit: contain; flex: none;
}
.brand h1 { margin: 0; font-size: 18px; }
.subtitle { font-size: 11px; color: var(--dim); }

.panel h2 {
  font-size: 11px; text-transform: uppercase; letter-spacing: 0.08em;
  color: var(--dim); margin: 0 0 10px;
}
.panel-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 10px; }
.panel-head h2 { margin: 0; }
.add-btn {
  font-size: 11px; padding: 5px 10px; border: 1px solid var(--accent);
  background: var(--accent); color: var(--on-solid); border-radius: 5px; cursor: pointer;
}
.add-btn:disabled { opacity: 0.5; cursor: default; }
.hint { font-size: 11px; color: var(--faint); margin: 8px 0 4px; }
.badge {
  background: var(--sunken); color: var(--dim); border-radius: 8px;
  padding: 1px 6px; font-size: 10px; margin-left: 2px;
}
.clickable { cursor: pointer; user-select: none; }

.empty-hint { font-size: 12px; color: var(--faint); padding: 8px 0; }
.root-item {
  display: flex; align-items: center; gap: 6px; padding: 8px 0;
  border-bottom: 1px solid var(--line-soft);
}
.root-item.disabled .root-info { opacity: 0.45; }
.check { display: flex; align-items: center; cursor: pointer; }
.check input { accent-color: var(--accent); cursor: pointer; }
.root-info { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
.root-path {
  font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
}
.root-meta { font-size: 10px; color: var(--faint); }
.icon-btn {
  width: 24px; height: 24px; flex-shrink: 0; border: 1px solid var(--line);
  background: var(--panel); color: var(--accent); border-radius: 5px; cursor: pointer; font-size: 11px;
  display: grid; place-items: center;
}
.icon-btn.danger { color: var(--danger); }
.icon-btn:disabled { opacity: 0.4; cursor: default; }
.exclude-item {
  display: flex; align-items: center; gap: 6px; padding: 6px 0;
  border-bottom: 1px solid var(--line-soft);
}
.scan-all-btn {
  width: 100%; margin-top: 12px; padding: 9px; font-size: 12px;
  border: none; border-radius: 6px; cursor: pointer;
  background: var(--accent); color: var(--on-solid); font-weight: 600;
}
.scan-all-btn:disabled { opacity: 0.5; cursor: default; }

.stats .stat-row {
  display: flex; justify-content: space-between;
  font-size: 13px; padding: 4px 0; color: var(--muted);
}
.stats .stat-row b { color: var(--text); }
.privacy-note {
  font-size: 11px; color: var(--dim);
  padding: 10px; background: var(--subtle); border-radius: 6px; text-align: center;
}
/* 侧栏常驻底部区：隐私说明 + 主题切换。
   margin-top:auto 让内容不满一屏时沉底，position:sticky 让内容超一屏时钉在
   可视区底边——两种情况下主题开关都不用滚动去找。 */
.sidebar-foot {
  margin: auto -16px -20px; padding: 12px 16px 16px;
  position: sticky; bottom: 0; z-index: 2;
  display: flex; flex-direction: column; gap: 10px;
  background: var(--panel); border-top: 1px solid var(--line);
}
.theme-row { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
.theme-label { font-size: 11px; text-transform: uppercase; letter-spacing: 0.08em; color: var(--dim); }
.theme-row .mode-switch { flex-shrink: 0; }

/* P0-6 V9：监听状态行（T5.1）+ 自动监听开关（T5.2）+ 更新提示（T5.3） */
.watch-row {
  display: flex; align-items: center; gap: 6px;
  font-size: 12px; color: var(--muted); padding: 6px 10px;
}
.watch-dot { width: 8px; height: 8px; border-radius: 50%; background: var(--faint); flex-shrink: 0; }
.watch-dot.on { background: var(--ok); }
.watch-dot.warn { background: var(--warn); }
.watch-text { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.watch-toggle {
  display: flex; align-items: center; gap: 6px;
  font-size: 12px; color: var(--muted); padding: 2px 10px 8px; cursor: pointer;
}
.watch-toggle input { cursor: pointer; }
.watch-rescan {
  display: flex; align-items: center; gap: 6px; padding: 2px 10px 4px;
}
.watch-rescan select {
  flex: 1; min-width: 0; font-size: 12px; color: var(--muted);
  padding: 4px 6px; border: 1px solid var(--line); border-radius: 5px; background: var(--panel);
}
.watch-rescan-btn {
  font-size: 12px; padding: 4px 10px; border: 1px solid var(--accent);
  border-radius: 5px; background: var(--accent); color: var(--on-solid); cursor: pointer; white-space: nowrap;
}
.watch-rescan-btn:disabled { opacity: 0.4; cursor: default; background: var(--accent-disabled); border-color: var(--accent-disabled); }
.watch-rescan-result {
  font-size: 11px; color: var(--muted); padding: 2px 10px 6px; line-height: 1.5;
}
.watch-rescan-fail { color: var(--danger); white-space: pre-line; }
.watch-toast {
  position: fixed; right: 20px; bottom: 20px; z-index: 60;
  background: var(--toast-bg); color: var(--on-solid);
  font-size: 12px; padding: 8px 14px; border-radius: 8px;
  box-shadow: var(--shadow-lg);
}
.watch-toast-enter-active, .watch-toast-leave-active { transition: opacity 0.25s, transform 0.25s; }
.watch-toast-enter-from, .watch-toast-leave-to { opacity: 0; transform: translateY(6px); }

.main { flex: 1; display: flex; flex-direction: column; overflow: hidden; }
.topbar {
  height: 56px; flex-shrink: 0; background: var(--panel);
  border-bottom: 1px solid var(--line);
  display: flex; align-items: center; justify-content: space-between;
  padding: 0 24px; gap: 16px;
}
.year-rail { display: flex; gap: 4px; overflow-x: auto; }
/* P1-4 筛选态：条件 chips（替代年份尺） */
.filter-chips { align-items: center; }
.filter-chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 3px 8px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--accent-tint-strong);
  font-size: 12px;
  white-space: nowrap;
}
.filter-chip-x {
  border: none;
  background: transparent;
  color: inherit;
  cursor: pointer;
  font-size: 11px;
  padding: 0 2px;
}
.filter-chip-x:hover { color: var(--danger-text); }
.filter-chip-clear {
  border: 1px solid var(--line);
  background: transparent;
  color: var(--violet-text);
  border-radius: 999px;
  padding: 3px 10px;
  font-size: 12px;
  cursor: pointer;
  white-space: nowrap;
}
.filter-chip-clear:hover { border-color: var(--violet-text); }
.year-btn {
  padding: 6px 12px; font-size: 12px; border: none; background: transparent;
  color: var(--dim); border-radius: 6px; cursor: pointer; white-space: nowrap;
}
.year-btn.active { background: var(--accent); color: var(--on-solid); }
.count { font-size: 12px; color: var(--dim); white-space: nowrap; }

.message {
  margin: 12px 24px 0; padding: 10px 14px; font-size: 13px;
  background: var(--accent-soft); color: var(--accent-text); border-radius: 6px;
}
.progress { margin: 8px 24px 0; font-size: 12px; color: var(--dim); }

.empty-state {
  flex: 1; display: flex; flex-direction: column;
  align-items: center; justify-content: center; color: var(--dim);
}
.empty-icon { font-size: 64px; color: var(--line-strong); }
.empty-state p { margin: 12px 0 4px; font-size: 16px; color: var(--muted); }
.empty-state span { font-size: 13px; }

.grid {
  flex: 1; min-height: 0; overflow-y: auto; padding: 20px 24px;
  display: grid; grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
  grid-auto-rows: min-content;
  gap: 12px; align-content: start;
}
.card {
  background: var(--panel); border-radius: 8px; overflow: hidden;
  border: 1px solid var(--line-soft); cursor: pointer;
  transition: transform 0.12s, box-shadow 0.12s;
}
.card:hover { transform: translateY(-2px); box-shadow: var(--shadow-md); }
.thumb-wrap {
  position: relative;
  height: 120px; background: var(--sunken);
  display: grid; place-items: center; overflow: hidden;
}
.score-badge {
  position: absolute; top: 6px; right: 6px;
  padding: 2px 7px; border-radius: 10px;
  background: var(--pill-score); color: var(--on-solid);
  font-size: 11px; line-height: 1.4; pointer-events: none;
}
/* 弱相关：语义无清晰边界，改用描边样式，视觉上与"确认匹配"区分开 */
.score-badge.weak {
  background: var(--pill-score-weak);
  border: 1px solid var(--wash-50);
  color: var(--stage-text);
}
.score-badge .source-tag {
  font-style: normal; margin-left: 4px; padding-left: 5px;
  border-left: 1px solid var(--wash-35);
  font-size: 10px; opacity: 0.85;
}
/* P1-12：网格星级角标。纯展示 —— pointer-events:none 保证不拦卡片点击与右键；
   右下角定位，与右上角的 .score-badge 不重叠。PhotoGrid 复用这份全局样式。 */
.rating-badge {
  position: absolute; right: 6px; bottom: 6px;
  padding: 1px 6px; border-radius: 9px;
  background: var(--pill-rating);
  color: var(--pill-rating-text);
  font-size: 11px; line-height: 1.5;
  letter-spacing: 0.5px;
  pointer-events: none; user-select: none;
}
.thumb-wrap img { width: 100%; height: 100%; object-fit: cover; display: block; }
/* 卡片定位改由统一右键菜单提供：无需Hover按钮，也避免遮挡缩略图 */
.thumb-placeholder { font-size: 12px; color: var(--faint); }
.card-meta { padding: 8px 10px; display: flex; flex-direction: column; gap: 2px; }
.card-name {
  font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
}
.card-date { font-size: 11px; color: var(--faint); }
/* 文字检索命中的高亮片段 */
.card-hit {
  padding: 0 10px 9px; font-size: 11px; line-height: 1.5; color: var(--muted);
  word-break: break-all; max-height: 42px; overflow: hidden;
  border-top: 1px dashed var(--line-soft); margin-top: 2px; padding-top: 6px;
}
.card-hit :deep(b) { color: var(--danger); font-weight: 600; }
/* 匹配理由（开发调试）：各路排名 + 原始分 */
.card-debug {
  padding: 0 10px 9px; font-size: 10px; line-height: 1.5;
  color: var(--dim); word-break: break-all; max-height: 42px; overflow: hidden;
  font-family: Consolas, monospace;
}

/* 搜索区（语义 / 文字 双模式） */
.search-bar {
  display: flex; align-items: center; gap: 10px;
  padding: 14px 24px 10px; border-bottom: 1px solid var(--line);
}
.mode-switch {
  display: flex; background: var(--sunken); border-radius: 18px; padding: 3px; gap: 2px;
  flex-shrink: 0;
}
.mode-btn {
  border: none; background: transparent; color: var(--muted); cursor: pointer;
  font-size: 12px; padding: 5px 12px; border-radius: 15px; white-space: nowrap;
  transition: background 0.15s, color 0.15s;
}
.mode-btn.active { background: var(--panel-raised); color: var(--accent-text); font-weight: 600; box-shadow: var(--shadow-sm); }
.search-input-wrap {
  flex: 1; display: flex; align-items: center; gap: 8px;
  background: var(--panel); border: 1px solid var(--line-strong); border-radius: 20px;
  padding: 7px 14px; transition: border-color 0.15s;
}
.search-input-wrap:focus-within { border-color: var(--accent); }
.search-icon { font-size: 18px; color: var(--dim); line-height: 1; }
.search-input {
  flex: 1; border: none; outline: none; font-size: 13px;
  color: var(--text); background: transparent;
}
.search-input::placeholder { color: var(--faint); }
.search-clear {
  border: none; background: transparent; color: var(--dim);
  cursor: pointer; font-size: 13px; padding: 2px 4px;
}
.search-btn {
  border: none; border-radius: 18px; padding: 8px 18px;
  font-size: 13px; cursor: pointer; white-space: nowrap;
  transition: opacity 0.15s;
}
.search-btn { background: var(--accent); color: var(--on-solid); }
.search-btn:disabled { opacity: 0.5; cursor: not-allowed; }
.model-actions { display: flex; align-items: center; gap: 10px; }
/* P0-1 队列进度条 */
.queue-bar {
  display: flex; align-items: center; gap: 10px; flex-wrap: wrap;
  margin: 0 24px 8px; padding: 7px 12px;
  background: var(--info-bg); border: 1px solid var(--info-line); border-radius: 6px;
  font-size: 12px; color: var(--info-text);
}
.queue-text { flex: 1; min-width: 200px; }
.queue-cancel {
  background: transparent; border: 1px solid var(--info-line-strong); border-radius: 4px;
  padding: 2px 8px; color: var(--info-text); cursor: pointer; font-size: 11px;
}
.queue-cancel:hover { background: var(--info-line); }
/* T5.4 暂停/继续：与「取消」区分开（暂停是可逆的，用实心浅蓝；暂停中高亮为琥珀） */
.queue-pause {
  background: var(--info-line); border: 1px solid var(--info-line-max); border-radius: 4px;
  padding: 2px 8px; color: var(--info-text); cursor: pointer; font-size: 11px;
}
.queue-pause:hover { background: var(--info-line-strong); }
.queue-pause.paused { background: var(--warn-bg-strong); border-color: var(--warn-line-strong); color: var(--warn-text-strong); }
.queue-paused-tag {
  margin-left: 8px; padding: 1px 6px; border-radius: 999px;
  background: var(--warn-bg-strong); color: var(--warn-text-strong); font-size: 11px;
}
/* 后台索引状态文字（自动化链，无手动按钮） */
.pipe-status { font-size: 12px; color: var(--dim); white-space: nowrap; }
.pipe-status.ok { color: var(--ok-strong); }
.pipe-status.off { color: var(--warn); }
.model-hint {
  padding: 8px 24px; font-size: 12px; color: var(--warn-text);
  background: var(--warn-bg); border-bottom: 1px solid var(--warn-line);
}

/* P0-2 失败徽标与首屏提示条 */
.fail-badge {
  border: 1px solid var(--danger-line); background: var(--danger-bg); color: var(--danger-text-strong);
  border-radius: 999px; padding: 2px 10px; font-size: 12px;
  cursor: pointer; white-space: nowrap;
}
.fail-badge:hover { background: var(--danger-bg-strong); }
.fail-hint {
  display: flex; align-items: center; gap: 8px; flex-wrap: wrap;
  margin: 0 0 8px; padding: 8px 24px;
  font-size: 12px; color: var(--warn-text);
  background: var(--warn-bg); border-bottom: 1px solid var(--warn-line);
}
.fail-hint-btn {
  border: 1px solid var(--warn-line-strong); background: var(--panel); color: var(--warn-text-strong);
  border-radius: 5px; padding: 2px 10px; font-size: 12px; cursor: pointer;
}
.fail-hint-btn:hover { background: var(--warn-bg-strong); }

/* P0-5 索引诊断入口（侧栏）：常态灰，有异常时红色提示 */
.index-health-entry {
  width: 100%; display: flex; align-items: center; justify-content: space-between;
  gap: 8px; padding: 9px 12px; border-radius: 8px; cursor: pointer;
  font-size: 13px; border: 1px solid var(--line); background: var(--panel); color: var(--text);
  transition: background 0.12s, border-color 0.12s;
}
.index-health-entry:hover { background: var(--bg); }
.index-health-entry .chev { color: var(--dim); font-size: 16px; }
.index-health-entry.warn { border-color: var(--danger-line); background: var(--danger-bg); color: var(--danger-text); }
.index-health-entry.warn .chev { color: var(--danger-text-strong); }

/* 原图查看器 */
.viewer {
  position: fixed; inset: 0; z-index: 100;
  background: var(--stage-bg);
  display: flex; align-items: center; justify-content: center;
}
.viewer-img {
  max-width: 88vw; max-height: 86vh; object-fit: contain;
  border-radius: 4px; user-select: none;
  transform-origin: center center;
  transition: transform 0.12s ease-out;
  touch-action: none;
}
/* 拖拽平移时关掉过渡，保证跟手 */
.viewer.zooming .viewer-img { transition: none; }
/* 缩放控件：按钮 + 百分比 + Ctrl+滚轮提示 */
.viewer-controls {
  position: absolute; bottom: 58px; left: 50%; transform: translateX(-50%);
  display: flex; align-items: center; gap: 4px;
  background: var(--stage-ctl); border: 1px solid var(--wash-14);
  border-radius: 20px; padding: 5px 8px;
}
.zoom-btn {
  width: 28px; height: 26px; border: none; border-radius: 6px;
  background: var(--wash-10); color: var(--on-solid);
  font-size: 14px; line-height: 1; cursor: pointer;
}
.zoom-btn.wide { width: auto; padding: 0 9px; font-size: 12px; }
.zoom-btn:hover { background: var(--wash-24); }
.zoom-pct {
  min-width: 46px; text-align: center; color: var(--on-solid);
  font-size: 12px; font-variant-numeric: tabular-nums;
  cursor: pointer; user-select: none;
}
.zoom-pct:hover { color: var(--stage-hot); }
.zoom-sep { width: 1px; height: 16px; background: var(--wash-18); margin: 0 3px; }
.viewer-close {
  position: absolute; top: 14px; right: 18px;
  width: 36px; height: 36px; border: none; border-radius: 50%;
  background: var(--wash-12); color: var(--on-solid);
  font-size: 16px; cursor: pointer;
}
.viewer-close:hover { background: var(--wash-25); }
.viewer-nav {
  position: absolute; top: 50%; transform: translateY(-50%);
  width: 44px; height: 64px; border: none;
  background: var(--wash-10); color: var(--on-solid);
  font-size: 28px; cursor: pointer; line-height: 1;
}
.viewer-nav:hover { background: var(--wash-22); }
.viewer-nav.prev { left: 16px; }
.viewer-nav.next { right: 16px; }
.viewer-caption {
  position: absolute; left: 0; right: 0; bottom: 14px;
  display: flex; flex-direction: column; align-items: center; gap: 2px;
  color: var(--stage-text); pointer-events: none;
}
.viewer-name { font-size: 13px; max-width: 70vw; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.viewer-meta { font-size: 11px; color: var(--stage-dim); }
.viewer-hint { font-size: 11px; color: var(--stage-dim); }
/* P1-9 标签 chips：caption 整体 pointer-events:none，按钮单独放开 */
.viewer-tags {
  display: flex; align-items: center; gap: 6px; flex-wrap: wrap;
  justify-content: center; max-width: 80vw; margin-top: 2px;
}
.viewer-tag {
  font-size: 11px; padding: 1px 8px; border-radius: 9px;
  background: var(--stage-tag-bg); color: var(--stage-tag-text);
  border: 1px solid var(--stage-tag-line);
}
.viewer-tag-add {
  pointer-events: auto;
  font-size: 11px; padding: 1px 9px; border-radius: 9px; cursor: pointer;
  background: var(--pill-photo-btn); color: var(--stage-text);
  border: 1px solid var(--wash-28);
}
.viewer-tag-add:hover { background: var(--wash-18); }
/* P1-10 星级：caption 整体 pointer-events:none，星星单独放开 */
.viewer-rating {
  display: flex; align-items: center; gap: 2px; margin-top: 3px;
  pointer-events: auto;
}
.viewer-rating .star {
  border: 0; background: transparent; padding: 0 1px;
  font-size: 17px; line-height: 1; cursor: pointer;
  color: var(--wash-35);
  transition: transform .1s, color .1s;
}
.viewer-rating .star.on { color: var(--pill-rating-text); }
.viewer-rating .star:hover { transform: scale(1.15); }
.viewer-rating .star.off:hover { color: var(--wash-70); }
</style>
