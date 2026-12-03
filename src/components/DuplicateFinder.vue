<script setup lang="ts">
import { ref, onMounted, onBeforeUnmount, computed } from "vue";
import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { openPhotoMenu } from "../photoContextMenu";

// 「完全重复 / 几乎相同」检测面板（2026-12-03）
// 完全重复：content_hash 相同（扫描时已复用 photo_id，这里按 photo 分组列出所有路径）
// 几乎相同：pHash 汉明距离 ≤ threshold（默认 8/64），只提示不合并、不删除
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

const emit = defineEmits<{ (e: "close"): void }>();

const tab = ref<"exact" | "similar">("exact");
const exactGroups = ref<ExactGroup[]>([]);
const similarGroups = ref<SimilarGroup[]>([]);
const threshold = ref(8);
const loading = ref(false);
const errorMsg = ref("");
const thumbUrls = ref<Record<string, string>>({});
const backfillMsg = ref("");
const backfilling = ref(false);
// 大图对比：点任一缩略图打开，组内左右切换（原图走 asset protocol，不经 IPC 复制）
const lightbox = ref<{ paths: string[]; index: number; title: string } | null>(null);

function openLightbox(paths: string[], index: number, title: string) {
  if (paths.length === 0) return;
  lightbox.value = { paths, index, title };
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

const emptyText = computed(() =>
  tab.value === "exact"
    ? "没有完全重复的照片（相同内容已自动复用同一张照片记录）"
    : "没有找到几乎相同的照片；可尝试调高阈值"
);

function onKeydown(e: KeyboardEvent) {
  if (lightbox.value) {
    if (e.key === "Escape") { lightbox.value = null; return; }
    if (e.key === "ArrowLeft") { stepLightbox(-1); return; }
    if (e.key === "ArrowRight") { stepLightbox(1); return; }
  }
  if (e.key === "Escape") emit("close");
}

async function loadThumbs(ids: string[]) {
  for (let i = 0; i < ids.length; i += 8) {
    const chunk = ids.slice(i, i + 8);
    await Promise.all(chunk.map(async (id) => {
      if (thumbUrls.value[id]) return;
      try {
        thumbUrls.value[id] = await invoke<string>("read_thumbnail", { photoId: id });
      } catch { /* 缩略图缺失不影响分组展示 */ }
    }));
  }
}

async function load() {
  loading.value = true;
  errorMsg.value = "";
  try {
    if (tab.value === "exact") {
      exactGroups.value = await invoke<ExactGroup[]>("duplicate_groups");
      await loadThumbs(exactGroups.value.map((g) => g.photoId));
    } else {
      similarGroups.value = await invoke<SimilarGroup[]>("similar_groups", { threshold: threshold.value });
      const ids = similarGroups.value.flatMap((g) => [g.photoId, ...g.matches.map((m) => m.photoId)]);
      await loadThumbs([...new Set(ids)]);
    }
  } catch (e) {
    errorMsg.value = String(e);
  } finally {
    loading.value = false;
  }
}

async function onTab(next: "exact" | "similar") {
  tab.value = next;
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
    backfillMsg.value = `计算失败: ${e}`;
  } finally {
    backfilling.value = false;
  }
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
      <p v-if="errorMsg" class="df-error">{{ errorMsg }}</p>

      <div class="df-body">
        <p v-if="loading" class="df-hint">检测中…</p>
        <p v-else-if="tab === 'exact' && exactGroups.length === 0" class="df-empty">{{ emptyText }}</p>
        <p v-else-if="tab === 'similar' && similarGroups.length === 0" class="df-empty">{{ emptyText }}</p>

        <div v-if="tab === 'exact'" class="df-groups">
          <div v-for="g in exactGroups" :key="g.photoId" class="df-group">
            <div class="df-group-head">
              <strong>{{ g.name }}</strong>
              <span class="df-badge">{{ g.count }} 个相同副本</span>
            </div>
            <!-- 每个副本一张缩略图：左键看原图、右击定位；不再铺完整路径 -->
            <div class="df-thumbs">
              <div v-for="(p, pi) in g.paths" :key="p" class="df-tile">
                <img
                  v-if="thumbUrls[g.photoId]"
                  :src="thumbUrls[g.photoId]"
                  class="df-tile-img"
                  :title="`${fileName(p)} · 点击查看原图 / 右击定位文件`"
                  alt=""
                  @click="openLightbox(g.paths, pi, g.name)"
                  @contextmenu="openPhotoMenu($event, { path: p, label: fileName(p) })"
                />
                <div
                  v-else
                  class="df-tile-empty"
                  @contextmenu="openPhotoMenu($event, { path: p, label: fileName(p) })"
                >无缩略图</div>
                <span class="df-tile-label">{{ fileName(p) }}</span>
              </div>
            </div>
          </div>
        </div>

        <div v-else class="df-groups">
          <div v-for="g in similarGroups" :key="g.photoId" class="df-group">
            <div class="df-group-head">
              <strong>{{ g.name }}</strong>
              <span class="df-badge">{{ g.matches.length }} 张相似</span>
            </div>
            <!-- 并排缩略图：组头原图 + 各匹配图，点击任一张打开原图对比 -->
            <div class="df-thumbs">
              <div class="df-tile">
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
        </div>
      </div>

      <p class="df-foot">仅检测与提示，不会自动删除或合并任何照片与原图。</p>
    </div>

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
  background: rgba(15, 23, 42, 0.45);
  display: flex; align-items: center; justify-content: center;
}
.df-panel {
  width: min(820px, 92vw); max-height: 88vh; overflow: hidden;
  display: flex; flex-direction: column;
  background: #fff; border-radius: 10px; box-shadow: 0 18px 50px rgba(0,0,0,.25);
}
.df-head {
  display: flex; align-items: center; justify-content: space-between;
  padding: 14px 20px; border-bottom: 1px solid #e8ecf3;
}
.df-head h2 { margin: 0; font-size: 16px; color: #1f2937; }
.df-close {
  border: none; background: transparent; cursor: pointer;
  font-size: 16px; color: #64748b; padding: 4px 8px;
}
.df-close:hover { color: #0f172a; }
.df-tabs { display: flex; gap: 8px; padding: 10px 20px 0; }
.df-tabs button {
  border: 1px solid #dbe3ef; background: #f8fafc; color: #475569;
  border-radius: 6px; padding: 6px 14px; cursor: pointer; font-size: 13px;
}
.df-tabs button.active { background: #2563eb; border-color: #2563eb; color: #fff; }
.df-toolbar {
  display: flex; align-items: center; gap: 14px; flex-wrap: wrap;
  padding: 12px 20px; font-size: 12px; color: #475569;
}
.df-toolbar label { display: flex; align-items: center; gap: 8px; }
.df-toolbar input[type=range] { width: 160px; }
.df-toolbar button {
  border: 1px solid #bfdbfe; background: #eff6ff; color: #1e40af;
  border-radius: 4px; padding: 4px 10px; cursor: pointer; font-size: 12px;
}
.df-toolbar button:disabled { opacity: .5; cursor: default; }
.df-body { flex: 1; overflow: auto; padding: 4px 20px 16px; }
.df-hint, .df-error, .df-empty { font-size: 13px; color: #64748b; }
.df-error { color: #dc2626; }
.df-groups { display: flex; flex-direction: column; gap: 10px; }
.df-group {
  border: 1px solid #e8ecf3; border-radius: 8px; padding: 10px 12px;
  background: #fbfcfe;
}
.df-group-head { display: flex; align-items: center; gap: 10px; font-size: 13px; color: #1f2937; }
/* 并排缩略图：组内每个副本/匹配图一张，点开看原图、右击定位文件 */
.df-thumbs { display: flex; gap: 10px; flex-wrap: wrap; margin-top: 10px; }
.df-tile {
  width: 118px; border: 1px solid #e2e8f0; border-radius: 6px;
  overflow: hidden; background: #fff; text-align: center;
}
.df-tile-img {
  width: 100%; height: 88px; object-fit: cover; display: block;
  cursor: zoom-in; background: #eef2f7;
}
.df-tile-img:hover { outline: 2px solid #2563eb; outline-offset: -2px; }
.df-tile-empty { height: 88px; line-height: 88px; font-size: 11px; color: #94a3b8; background: #eef2f7; }
.df-tile-label {
  display: block; padding: 3px 0; font-size: 11px; color: #475569;
  border-top: 1px solid #eef2f7; white-space: nowrap;
  overflow: hidden; text-overflow: ellipsis;
}
/* 原图对比灯箱 */
.df-lightbox {
  position: fixed; inset: 0; z-index: 120;
  background: rgba(10, 12, 18, 0.94);
  display: flex; flex-direction: column; align-items: center; justify-content: center;
  gap: 12px;
}
.df-lb-close {
  position: absolute; top: 16px; right: 20px;
  border: none; background: transparent; color: #e8eaef;
  font-size: 20px; cursor: pointer;
}
.df-lb-title { color: #e8eaef; font-size: 13px; }
.df-lb-img {
  max-width: 88vw; max-height: 78vh; object-fit: contain;
  border-radius: 4px; cursor: zoom-out;
}
.df-lb-bar { display: flex; gap: 10px; align-items: center; }
.df-lb-hint { color: #9aa0ad; font-size: 11px; }
.df-lb-bar button {
  border: 1px solid rgba(255,255,255,.28); border-radius: 5px;
  background: rgba(255,255,255,.10); color: #fff;
  padding: 5px 14px; font-size: 12px; cursor: pointer;
}
.df-lb-bar button:hover { background: rgba(255,255,255,.2); }
.df-badge {
  display: inline-block; margin-left: 10px; padding: 1px 8px; border-radius: 999px;
  background: #fef3c7; color: #92400e; font-size: 11px;
}
.df-dist { color: #2563eb; margin-right: 6px; }
.df-foot {
  margin: 0; padding: 10px 20px; border-top: 1px solid #e8ecf3;
  font-size: 11px; color: #94a3b8;
}
</style>
