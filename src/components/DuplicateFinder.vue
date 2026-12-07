<script setup lang="ts">
import { ref, computed, onMounted, onBeforeUnmount } from "vue";
import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { openPhotoMenu } from "../photoContextMenu";
import ConfirmDialog from "./ConfirmDialog.vue";
import {
  buildApplyInput,
  buildSimilarApplyInput,
  paginate,
  pageCount,
  visiblePhotoIds,
  GROUP_PAGE_SIZE,
  FILE_PAGE_SIZE,
} from "../dedupeLogic";

// 「完全重复 / 几乎相同」检测 + 去重决策面板（2026-12-03 检测；P1-7 2026-12-04 加操作）
// 完全重复：content_hash 相同（扫描时已复用 photo_id，这里按 photo 分组列出所有路径）
// 几乎相同：pHash 汉明距离 ≤ threshold（默认 8/64），只提示不合并、不删除
// P1-7：保留选择 → ConfirmDialog 二次确认 → dedupe_apply/undo；取消/Esc/遮罩零调用。
interface DuplicateFile {
  fileId: string;
  path: string;
}
interface ExactGroup {
  contentHash: string;
  photoId: string;
  name: string;
  paths: string[];
  files: DuplicateFile[];
  count: number;
}
interface SimilarMatch {
  photoId: string;
  name: string;
  path: string;
  distance: number;
}
interface SimilarGroup {
  photoId: string;
  name: string;
  path: string;
  matches: SimilarMatch[];
}

// —— 去重决策与撤销闭环（P1-6，CONTRACT.md §2）——

export interface DedupeApplyInput {
  groupKey: string;
  kind: "exact" | "similar";
  keepFileId?: string;
  removeFileIds: string[];
  keepPhotoId?: string;
  removePhotoIds: string[];
  confirm: boolean;
}

export interface DedupeUndoInput {
  actionId: string;
  confirm: boolean;
}

export interface DedupeTarget {
  targetKind: "file" | "photo";
  targetId: string;
}

export interface DedupeAction {
  id: string;
  groupKey: string;
  kind: "exact" | "similar";
  keepKind: "file" | "photo";
  keepId: string;
  targets: DedupeTarget[];
  createdAt: string;
  undoneAt: string | null;
}

export interface DedupeApplyResult {
  actionId: string;
  removed: number;
}

export interface DedupeUndoResult {
  restored: number;
}
interface BackfillResult { computed: number; skipped: number; failed: number }

const emit = defineEmits<{ (e: "close"): void; (e: "changed"): void }>();

const tab = ref<"exact" | "similar" | "history">("exact");
const exactGroups = ref<ExactGroup[]>([]);
const similarGroups = ref<SimilarGroup[]>([]);
const threshold = ref(8);
/** 加载 similar_groups 时使用的阈值：apply 的 groupKey 必须与它一致（DESIGN §3.2）。 */
const loadedThreshold = ref(8);
const loading = ref(false);
const errorMsg = ref("");
const resultMsg = ref("");
const thumbUrls = ref<Record<string, string>>({});
const backfillMsg = ref("");
const backfilling = ref(false);
// 大图对比：点任一缩略图打开，组内左右切换（原图走 asset protocol，不经 IPC 复制）
const lightbox = ref<{ paths: string[]; index: number; title: string } | null>(null);

// —— P1-7：分页（每页 20 组、组内每页 50 文件）、保留选择、历史 ——
const exactPage = ref(0);
const similarPage = ref(0);
/** exact 组内文件分页：photoId → 页码（0 起）。 */
const filePages = ref<Record<string, number>>({});
/** exact：photoId → 保留的 fileId（未选为 undefined → 按钮 disabled，M2）。 */
const keepFileSel = ref<Record<string, string>>({});
/** similar：组头 photoId → 保留的 photoId。 */
const keepPhotoSel = ref<Record<string, string>>({});
const history = ref<DedupeAction[]>([]);
const historyLoading = ref(false);
const busy = ref(false);

/** 待确认动作：只有 confirm 回调才会构造 confirm=true 入参并 invoke（M3）。 */
type PendingConfirm =
  | { mode: "apply-exact"; group: ExactGroup }
  | { mode: "apply-similar"; group: SimilarGroup }
  | { mode: "undo"; action: DedupeAction };
const pending = ref<PendingConfirm | null>(null);

function openLightbox(paths: string[], index: number, title: string) {
  if (paths.length === 0) return;
  lightbox.value = { paths, index: Math.max(0, index), title };
}
function stepLightbox(delta: number) {
  const lb = lightbox.value;
  if (!lb) return;
  lb.index = (lb.index + delta + lb.paths.length) % lb.paths.length;
}
/** 路径只在 tooltip 里显示文件名，不把完整路径铺在面板上。 */
function fileName(path: string): string {
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

/** CONTRACT §3：后端冻结错误 → 前端展示文案。 */
const ERR_ZH: Record<string, string> = {
  "移除照片需二次确认": "操作需要确认，请重试",
  "有目标不属于该分组": "分组已变化，请刷新",
  "所选目标已在另一条未撤销操作中": "目标已被其他操作处理，请刷新历史",
  "该操作已撤销": "已撤销，请刷新",
};
function errText(e: unknown): string {
  const s = String(e);
  return ERR_ZH[s] ?? s;
}

const exactVisible = computed(() =>
  paginate(exactGroups.value, exactPage.value, GROUP_PAGE_SIZE),
);
const similarVisible = computed(() =>
  paginate(similarGroups.value, similarPage.value, GROUP_PAGE_SIZE),
);
const exactPages = computed(() => pageCount(exactGroups.value.length, GROUP_PAGE_SIZE));
const similarPages = computed(() => pageCount(similarGroups.value.length, GROUP_PAGE_SIZE));

/** 当前页可见组（缩略图只收集这些，TC-M1a）。 */
function onExactPage(p: number) {
  exactPage.value = p;
  void loadThumbs(visiblePhotoIds(exactVisible.value));
}
function onSimilarPage(p: number) {
  similarPage.value = p;
  void loadThumbs(
    visiblePhotoIds(similarVisible.value).concat(
      similarVisible.value.flatMap((g) => g.matches.map((m) => m.photoId)),
    ),
  );
}
function exactFilesOf(g: ExactGroup): DuplicateFile[] {
  return paginate(g.files, filePages.value[g.photoId] ?? 0, FILE_PAGE_SIZE);
}
function exactFilePages(g: ExactGroup): number {
  return pageCount(g.files.length, FILE_PAGE_SIZE);
}
function onExactFilePage(g: ExactGroup, p: number) {
  filePages.value = { ...filePages.value, [g.photoId]: p };
}

const emptyText = computed(() =>
  tab.value === "exact"
    ? "没有完全重复的照片（相同内容已自动复用同一张照片记录）"
    : tab.value === "similar"
      ? "没有找到几乎相同的照片；可尝试调高阈值"
      : "还没有去重操作记录",
);

function onKeydown(e: KeyboardEvent) {
  if (lightbox.value) {
    if (e.key === "Escape") { lightbox.value = null; return; }
    if (e.key === "ArrowLeft") { stepLightbox(-1); return; }
    if (e.key === "ArrowRight") { stepLightbox(1); return; }
  }
  // 弹窗打开时 Esc 由 ConfirmDialog 处理为 cancel，这里不抢
  if (pending.value) return;
  if (e.key === "Escape") emit("close");
}

async function loadThumbs(ids: string[]) {
  const uniq = [...new Set(ids)];
  for (let i = 0; i < uniq.length; i += 8) {
    const chunk = uniq.slice(i, i + 8);
    await Promise.all(chunk.map(async (id) => {
      if (thumbUrls.value[id]) return;
      try {
        thumbUrls.value[id] = await invoke<string>("read_thumbnail", { photoId: id });
      } catch { /* 缩略图缺失不影响分组展示 */ }
    }));
  }
}

async function loadHistory() {
  historyLoading.value = true;
  try {
    history.value = await invoke<DedupeAction[]>("dedupe_history");
  } catch (e) {
    errorMsg.value = errText(e);
  } finally {
    historyLoading.value = false;
  }
}

async function load() {
  loading.value = true;
  errorMsg.value = "";
  try {
    if (tab.value === "exact") {
      exactGroups.value = await invoke<ExactGroup[]>("duplicate_groups");
      exactPage.value = 0;
      filePages.value = {};
      keepFileSel.value = {};
      await loadThumbs(visiblePhotoIds(exactVisible.value));
    } else if (tab.value === "similar") {
      similarGroups.value = await invoke<SimilarGroup[]>("similar_groups", { threshold: threshold.value });
      loadedThreshold.value = threshold.value;
      similarPage.value = 0;
      keepPhotoSel.value = {};
      await loadThumbs(
        visiblePhotoIds(similarVisible.value).concat(
          similarVisible.value.flatMap((g) => g.matches.map((m) => m.photoId)),
        ),
      );
    } else {
      await loadHistory();
    }
  } catch (e) {
    errorMsg.value = errText(e);
  } finally {
    loading.value = false;
  }
}

async function onTab(next: "exact" | "similar" | "history") {
  tab.value = next;
  resultMsg.value = "";
  await load();
}

async function backfill() {
  backfilling.value = true;
  backfillMsg.value = "";
  try {
    const r = await invoke<BackfillResult>("backfill_image_hashes");
    backfillMsg.value = `已计算 ${r.computed} 张，跳过 ${r.skipped} 张，失败 ${r.failed} 张`;
    await load();
  } catch (e) {
    backfillMsg.value = `计算失败: ${errText(e)}`;
  } finally {
    backfilling.value = false;
  }
}

// —— P1-7：二次确认 → invoke ——

function askApplyExact(g: ExactGroup) {
  if (!keepFileSel.value[g.photoId]) return;
  pending.value = { mode: "apply-exact", group: g };
}
function askApplySimilar(g: SimilarGroup) {
  if (!keepPhotoSel.value[g.photoId]) return;
  pending.value = { mode: "apply-similar", group: g };
}
function askUndo(a: DedupeAction) {
  pending.value = { mode: "undo", action: a };
}

const confirmTitle = computed(() => {
  const p = pending.value;
  if (!p) return "";
  if (p.mode === "undo") return "撤销这次去重操作？";
  return p.mode === "apply-exact" ? "隐藏这组重复文件？" : "隐藏这些相似照片？";
});
const confirmLines = computed(() => {
  const p = pending.value;
  if (!p) return [];
  if (p.mode === "apply-exact") {
    const keep = p.group.files.find((f) => f.fileId === keepFileSel.value[p.group.photoId]);
    return [
      `仅从索引移除除「${keep?.path.split(/[\\/]/).pop() ?? "保留项"}」外的 ${p.group.files.length - 1} 个副本文件`,
      "不会删除、移动或重命名任何原图文件",
      "可在「操作历史」中撤销此操作",
    ];
  }
  if (p.mode === "apply-similar") {
    return [
      `仅从索引移除该组中除保留项外的 ${p.group.matches.length} 张相似照片`,
      "不会删除、移动或重命名任何原图文件",
      "可在「操作历史」中撤销此操作",
    ];
  }
  return [
    `恢复该操作移除的 ${p.action.targets.length} 个目标到索引视图`,
    "不会改动任何原图文件",
  ];
});

/** 确认回调：这里才构造 confirm=true 入参并 invoke（取消/Esc/遮罩只关闭弹窗，零调用）。 */
async function onConfirm() {
  const p = pending.value;
  pending.value = null;
  if (!p || busy.value) return;
  busy.value = true;
  errorMsg.value = "";
  resultMsg.value = "";
  try {
    if (p.mode === "apply-exact") {
      const input = buildApplyInput(p.group, keepFileSel.value[p.group.photoId]);
      if (!input) { resultMsg.value = "分组已变化，请刷新"; await load(); return; }
      const r = await invoke<DedupeApplyResult>("dedupe_apply", { input });
      resultMsg.value = `已从索引移除 ${r.removed} 个重复副本（可撤销）`;
    } else if (p.mode === "apply-similar") {
      const input = buildSimilarApplyInput(
        p.group, loadedThreshold.value, keepPhotoSel.value[p.group.photoId],
      );
      if (!input) { resultMsg.value = "分组已变化，请刷新"; await load(); return; }
      const r = await invoke<DedupeApplyResult>("dedupe_apply", { input });
      resultMsg.value = `已从索引移除 ${r.removed} 张相似照片（可撤销）`;
    } else {
      const input: DedupeUndoInput = { actionId: p.action.id, confirm: true };
      const r = await invoke<DedupeUndoResult>("dedupe_undo", { input });
      resultMsg.value = `已恢复 ${r.restored} 个目标`;
    }
    await load();
    if (tab.value !== "history") await loadHistory();
    emit("changed"); // 主视图刷新（M5）
  } catch (e) {
    // 命令 Err：toast 中文错误，本地状态不变（SPEC §5.4）
    errorMsg.value = errText(e);
    await load();
  } finally {
    busy.value = false;
  }
}

function onCancelConfirm() {
  // 取消/Esc/遮罩：只关闭弹窗，不构造入参、不 invoke（M3）
  pending.value = null;
}

function undoLabel(a: DedupeAction): string {
  return a.kind === "exact" ? "完全重复" : "几乎相同";
}

onMounted(async () => {
  window.addEventListener("keydown", onKeydown);
  await load();
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKeydown);
});
</script>

<template>
  <div class="df-mask" @click.self="emit('close')">
    <div class="df-panel">
      <div class="df-head">
        <h2>重复与相似照片</h2>
        <button class="df-close" title="关闭 (Esc)" @click="emit('close')">✕</button>
      </div>

      <div class="df-tabs">
        <button :class="{ active: tab === 'exact' }" @click="onTab('exact')">完全重复</button>
        <button :class="{ active: tab === 'similar' }" @click="onTab('similar')">几乎相同</button>
        <button :class="{ active: tab === 'history' }" @click="onTab('history')">
          操作历史{{ history.length ? ` (${history.length})` : "" }}
        </button>
      </div>

      <div v-if="tab === 'similar'" class="df-toolbar">
        <label>
          相似度阈值（汉明距离，越小越严格）：{{ threshold }}/64
          <input v-model.number="threshold" type="range" min="1" max="24" />
        </label>
        <button :disabled="loading || backfilling" @click="backfill">
          {{ backfilling ? "计算中…" : "为已有照片补算感知哈希" }}
        </button>
        <button :disabled="loading" @click="load">重新检测</button>
      </div>
      <p v-if="backfillMsg" class="df-hint">{{ backfillMsg }}</p>
      <p v-if="resultMsg" class="df-ok">{{ resultMsg }}</p>
      <p v-if="errorMsg" class="df-error">{{ errorMsg }}</p>

      <div class="df-body">
        <p v-if="loading || historyLoading" class="df-hint">检测中…</p>
        <p v-else-if="tab === 'exact' && exactGroups.length === 0" class="df-empty">{{ emptyText }}</p>
        <p v-else-if="tab === 'similar' && similarGroups.length === 0" class="df-empty">{{ emptyText }}</p>
        <p v-else-if="tab === 'history' && history.length === 0" class="df-empty">{{ emptyText }}</p>

        <div v-if="tab === 'exact'" class="df-groups">
          <div v-for="g in exactVisible" :key="g.photoId" class="df-group">
            <div class="df-group-head">
              <strong>{{ g.name }}</strong>
              <span class="df-badge">{{ g.count }} 个相同副本</span>
              <span class="df-hint-inline">保留 1 个，其余从索引隐藏</span>
              <button
                class="df-apply"
                :disabled="!keepFileSel[g.photoId] || busy"
                :title="keepFileSel[g.photoId] ? '二次确认后隐藏其余副本' : '请先选择要保留的文件'"
                @click="askApplyExact(g)"
              >隐藏其余</button>
            </div>
            <!-- 每个副本一张缩略图：单选保留、左键看原图、右击定位；不铺完整路径 -->
            <div class="df-thumbs">
              <div v-for="(f, fi) in exactFilesOf(g)" :key="f.fileId" class="df-tile">
                <label class="df-pick" :title="`保留 ${fileName(f.path)}`">
                  <input
                    v-model="keepFileSel[g.photoId]"
                    type="radio"
                    :name="`keep-${g.photoId}`"
                    :value="f.fileId"
                  />
                  保留
                </label>
                <img
                  v-if="thumbUrls[g.photoId]"
                  :src="thumbUrls[g.photoId]"
                  class="df-tile-img"
                  :title="`${fileName(f.path)} · 点击查看原图 / 右击定位文件`"
                  alt=""
                  @click="openLightbox(g.paths, g.paths.indexOf(f.path), g.name)"
                  @contextmenu="openPhotoMenu($event, { path: f.path, label: fileName(f.path) })"
                />
                <div
                  v-else
                  class="df-tile-empty"
                  @contextmenu="openPhotoMenu($event, { path: f.path, label: fileName(f.path) })"
                >无缩略图</div>
                <span class="df-tile-label">{{ fileName(f.path) }}</span>
              </div>
            </div>
            <div v-if="exactFilePages(g) > 1" class="df-subpager">
              <button :disabled="(filePages[g.photoId] ?? 0) <= 0" @click="onExactFilePage(g, (filePages[g.photoId] ?? 0) - 1)">上一页</button>
              <span>{{ (filePages[g.photoId] ?? 0) + 1 }} / {{ exactFilePages(g) }}</span>
              <button :disabled="(filePages[g.photoId] ?? 0) >= exactFilePages(g) - 1" @click="onExactFilePage(g, (filePages[g.photoId] ?? 0) + 1)">下一页</button>
            </div>
          </div>
          <div v-if="exactPages > 1" class="df-pager">
            <button :disabled="exactPage <= 0" @click="onExactPage(exactPage - 1)">上一页</button>
            <span>第 {{ exactPage + 1 }} / {{ exactPages }} 页（共 {{ exactGroups.length }} 组）</span>
            <button :disabled="exactPage >= exactPages - 1" @click="onExactPage(exactPage + 1)">下一页</button>
          </div>
        </div>

        <div v-else-if="tab === 'similar'" class="df-groups">
          <div v-for="g in similarVisible" :key="g.photoId" class="df-group">
            <div class="df-group-head">
              <strong>{{ g.name }}</strong>
              <span class="df-badge">{{ g.matches.length }} 张相似</span>
              <span class="df-hint-inline">保留 1 张，其余从索引隐藏</span>
              <button
                class="df-apply"
                :disabled="!keepPhotoSel[g.photoId] || busy"
                :title="keepPhotoSel[g.photoId] ? '二次确认后隐藏其余相似照片' : '请先选择要保留的照片'"
                @click="askApplySimilar(g)"
              >隐藏其余</button>
            </div>
            <!-- 并排缩略图：组头原图 + 各匹配图，单选保留，点击任一张打开原图对比 -->
            <div class="df-thumbs">
              <div class="df-tile">
                <label class="df-pick" title="保留这张原图">
                  <input
                    v-model="keepPhotoSel[g.photoId]"
                    type="radio"
                    :name="`keep-s-${g.photoId}`"
                    :value="g.photoId"
                  />
                  保留
                </label>
                <img
                  v-if="thumbUrls[g.photoId]"
                  :src="thumbUrls[g.photoId]"
                  class="df-tile-img"
                  title="点击查看原图 / 右击定位文件"
                  alt=""
                  @click="openLightbox([g.path, ...g.matches.map(m => m.path)], 0, g.name)"
                  @contextmenu="openPhotoMenu($event, { path: g.path, label: fileName(g.path) })"
                />
                <div class="df-tile-empty" v-else>无缩略图</div>
                <span class="df-tile-label">原图</span>
              </div>
              <div v-for="(m, mi) in g.matches" :key="m.photoId" class="df-tile">
                <label class="df-pick" :title="`保留 ${m.name}`">
                  <input
                    v-model="keepPhotoSel[g.photoId]"
                    type="radio"
                    :name="`keep-s-${g.photoId}`"
                    :value="m.photoId"
                  />
                  保留
                </label>
                <img
                  v-if="thumbUrls[m.photoId]"
                  :src="thumbUrls[m.photoId]"
                  class="df-tile-img"
                  title="点击查看原图 / 右击定位文件"
                  alt=""
                  @click="openLightbox([g.path, ...g.matches.map(x => x.path)], mi + 1, g.name)"
                  @contextmenu="openPhotoMenu($event, { path: m.path, label: fileName(m.path) })"
                />
                <div class="df-tile-empty" v-else>无缩略图</div>
                <span class="df-tile-label df-dist">距离 {{ m.distance }}</span>
              </div>
            </div>
          </div>
          <div v-if="similarPages > 1" class="df-pager">
            <button :disabled="similarPage <= 0" @click="onSimilarPage(similarPage - 1)">上一页</button>
            <span>第 {{ similarPage + 1 }} / {{ similarPages }} 页（共 {{ similarGroups.length }} 组）</span>
            <button :disabled="similarPage >= similarPages - 1" @click="onSimilarPage(similarPage + 1)">下一页</button>
          </div>
        </div>

        <!-- 操作历史：未撤销项可撤销（二次确认） -->
        <div v-else class="df-groups">
          <div v-for="a in history" :key="a.id" class="df-group df-hist">
            <div class="df-group-head">
              <strong>{{ undoLabel(a) }}</strong>
              <span class="df-badge">{{ a.targets.length }} 个目标</span>
              <span class="df-hint-inline">{{ a.createdAt.replace("T", " ").slice(0, 19) }}</span>
              <span v-if="a.undoneAt" class="df-done">已撤销</span>
              <button
                v-else
                class="df-apply"
                :disabled="busy"
                title="二次确认后恢复这批目标"
                @click="askUndo(a)"
              >撤销</button>
            </div>
            <p class="df-hint-inline df-hist-key">分组 {{ a.groupKey }}</p>
          </div>
        </div>
      </div>

      <p class="df-foot">仅从索引隐藏并支持撤销，不会删除或移动任何原图；磁盘空间请自行管理。</p>
    </div>

    <!-- 二次确认：取消/Esc/遮罩一律不调用命令（M3） -->
    <ConfirmDialog
      :open="pending !== null"
      :title="confirmTitle"
      :lines="confirmLines"
      :confirm-text="pending?.mode === 'undo' ? '确认撤销' : '确认隐藏'"
      :danger="pending?.mode !== 'undo'"
      @confirm="onConfirm"
      @cancel="onCancelConfirm"
    />

    <!-- 原图对比：点缩略图打开，左右方向键/按钮切换组内图片 -->
    <div v-if="lightbox" class="df-lightbox" @click.self="lightbox = null">
      <button class="df-lb-close" title="关闭 (Esc)" @click="lightbox = null">✕</button>
      <div class="df-lb-title">{{ lightbox.title }} · {{ lightbox.index + 1 }}/{{ lightbox.paths.length }}</div>
      <img
        class="df-lb-img"
        :src="convertFileSrc(lightbox.paths[lightbox.index])"
        :alt="lightbox.title"
        @click.self="lightbox = null"
        @contextmenu="openPhotoMenu($event, { path: lightbox!.paths[lightbox!.index], label: fileName(lightbox!.paths[lightbox!.index]) })"
      />
      <div class="df-lb-bar">
        <button v-if="lightbox.paths.length > 1" @click="stepLightbox(-1)">← 上一张</button>
        <span class="df-lb-hint">右击图片可打开文件位置</span>
        <button v-if="lightbox.paths.length > 1" @click="stepLightbox(1)">下一张 →</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.df-mask {
  position: fixed; inset: 0; z-index: 90;
  background: var(--scrim);
  display: flex; align-items: center; justify-content: center;
}
.df-panel {
  width: min(820px, 92vw); max-height: 88vh; overflow: hidden;
  display: flex; flex-direction: column;
  background: var(--panel); border-radius: 10px; box-shadow: var(--shadow-xl);
}
.df-head {
  display: flex; align-items: center; justify-content: space-between;
  padding: 14px 20px; border-bottom: 1px solid var(--line);
}
.df-head h2 { margin: 0; font-size: 16px; color: var(--text); }
.df-close {
  border: none; background: transparent; cursor: pointer;
  font-size: 16px; color: var(--muted); padding: 4px 8px;
}
.df-close:hover { color: var(--text); }
.df-tabs { display: flex; gap: 8px; padding: 10px 20px 0; }
.df-tabs button {
  border: 1px solid var(--line); background: var(--subtle); color: var(--muted);
  border-radius: 6px; padding: 6px 14px; cursor: pointer; font-size: 13px;
}
.df-tabs button.active { background: var(--accent-strong); border-color: var(--accent-strong); color: var(--on-solid); }
.df-toolbar {
  display: flex; align-items: center; gap: 14px; flex-wrap: wrap;
  padding: 12px 20px; font-size: 12px; color: var(--muted);
}
.df-toolbar label { display: flex; align-items: center; gap: 8px; }
.df-toolbar input[type=range] { width: 160px; }
.df-toolbar button {
  border: 1px solid var(--info-line-strong); background: var(--info-bg); color: var(--info-text);
  border-radius: 4px; padding: 4px 10px; cursor: pointer; font-size: 12px;
}
.df-toolbar button:disabled { opacity: .5; cursor: default; }
.df-body { flex: 1; overflow: auto; padding: 4px 20px 16px; }
.df-hint, .df-error, .df-empty { font-size: 13px; color: var(--muted); }
.df-error { color: var(--danger-text-strong); }
.df-ok { font-size: 13px; color: var(--ok-text); }
.df-groups { display: flex; flex-direction: column; gap: 10px; }
.df-group {
  border: 1px solid var(--line); border-radius: 8px; padding: 10px 12px;
  background: var(--panel-raised);
}
.df-group-head { display: flex; align-items: center; gap: 10px; font-size: 13px; color: var(--text); flex-wrap: wrap; }
.df-hint-inline { font-size: 11px; color: var(--dim); }
.df-hist-key { margin: 6px 0 0; word-break: break-all; }
.df-done { font-size: 11px; color: var(--ok-text); margin-left: auto; }
/* P1-7：隐藏/撤销按钮（未选保留项时 disabled） */
.df-apply {
  margin-left: auto; border: 1px solid var(--danger-line); background: var(--danger-bg);
  color: var(--danger-text-strong); border-radius: 4px; padding: 4px 12px;
  cursor: pointer; font-size: 12px;
}
.df-apply:hover:not(:disabled) { background: var(--danger-bg-strong); }
.df-apply:disabled { opacity: .45; cursor: default; }
/* 并排缩略图：组内每个副本/匹配图一张，点开看原图、右击定位文件 */
.df-thumbs { display: flex; gap: 10px; flex-wrap: wrap; margin-top: 10px; }
.df-tile {
  width: 118px; border: 1px solid var(--line); border-radius: 6px;
  overflow: hidden; background: var(--panel); text-align: center;
}
/* P1-7：保留单选（M2——exact 绑 fileId、similar 绑 photoId） */
.df-pick {
  display: flex; align-items: center; justify-content: center; gap: 4px;
  font-size: 11px; color: var(--muted); padding: 3px 0 2px; cursor: pointer;
  border-bottom: 1px solid var(--sunken); background: var(--subtle);
}
.df-pick input { margin: 0; cursor: pointer; }
.df-tile-img {
  width: 100%; height: 88px; object-fit: cover; display: block;
  cursor: zoom-in; background: var(--sunken);
}
.df-tile-img:hover { outline: 2px solid var(--accent-strong); outline-offset: -2px; }
.df-tile-empty { height: 88px; line-height: 88px; font-size: 11px; color: var(--dim); background: var(--sunken); }
.df-tile-label {
  display: block; padding: 3px 0; font-size: 11px; color: var(--muted);
  border-top: 1px solid var(--sunken); white-space: nowrap;
  overflow: hidden; text-overflow: ellipsis;
}
/* 双层分页（SPEC §5.4：每页 20 组、组内 50 文件，DOM ≤300） */
.df-pager, .df-subpager {
  display: flex; align-items: center; justify-content: center; gap: 12px;
  margin-top: 10px; font-size: 12px; color: var(--muted);
}
.df-subpager { margin-top: 6px; justify-content: flex-end; }
.df-pager button, .df-subpager button {
  border: 1px solid var(--line); background: var(--subtle); color: var(--muted);
  border-radius: 4px; padding: 3px 10px; cursor: pointer; font-size: 12px;
}
.df-pager button:disabled, .df-subpager button:disabled { opacity: .45; cursor: default; }
.df-hist { background: var(--panel); }
/* 原图对比灯箱 */
.df-lightbox {
  position: fixed; inset: 0; z-index: 120;
  background: var(--stage-bg);
  display: flex; flex-direction: column; align-items: center; justify-content: center;
  gap: 12px;
}
.df-lb-close {
  position: absolute; top: 16px; right: 20px;
  border: none; background: transparent; color: var(--stage-text);
  font-size: 20px; cursor: pointer;
}
.df-lb-title { color: var(--stage-text); font-size: 13px; }
.df-lb-img {
  max-width: 88vw; max-height: 78vh; object-fit: contain;
  border-radius: 4px; cursor: zoom-out;
}
.df-lb-bar { display: flex; gap: 10px; align-items: center; }
.df-lb-hint { color: var(--stage-dim); font-size: 11px; }
.df-lb-bar button {
  border: 1px solid var(--wash-28); border-radius: 5px;
  background: var(--wash-10); color: var(--on-solid);
  padding: 5px 14px; font-size: 12px; cursor: pointer;
}
.df-lb-bar button:hover { background: var(--wash-20); }
.df-badge {
  display: inline-block; padding: 1px 8px; border-radius: 999px;
  background: var(--warn-bg-strong); color: var(--warn-text-strong); font-size: 11px;
}
.df-dist { color: var(--accent-strong); margin-right: 6px; }
.df-foot {
  margin: 0; padding: 10px 20px; border-top: 1px solid var(--line);
  font-size: 11px; color: var(--dim);
}
</style>
