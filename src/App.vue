<script setup lang="ts">
import { ref, onMounted, computed } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";
import FaceAlbum from "./components/FaceAlbum.vue";

interface Photo {
  id: string;
  name: string;
  takenAt: string;
  width: number;
  height: number;
  thumbPath: string;
  filePath: string;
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

const photos = ref<Photo[]>([]);
const roots = ref<Root[]>([]);
const excludes = ref<Exclude[]>([]);
const stats = ref<Stats>({ photos: 0, files: 0, thumbnails: 0, roots: 0 });
const scanning = ref(false);
const progress = ref({ scanned: 0, indexed: 0, root: "", index: 0, total: 0 });
const message = ref("");
const thumbUrls = ref<Record<string, string>>({});
const activeYear = ref<string>("全部");
const expandedExcludes = ref(false);

// 搜索模式：semantic = 语义搜图（CN-CLIP），text = 图片内文字检索（OCR + FTS5），
// face = 人物相册（人脸聚类，阶段 4）
const searchMode = ref<"semantic" | "text" | "face">("semantic");

// 语义搜索状态
const searchQuery = ref("");
const searchHits = ref<SearchHit[] | null>(null); // null = 未搜索，显示普通浏览
const searching = ref(false);
const modelStatus = ref<ModelStatus | null>(null);
const embedding = ref(false);
const embedProgress = ref({ processed: 0, failed: 0, current: 0, total: 0 });

// OCR 检索状态
const textHits = ref<TextHit[] | null>(null);
const ocrStatus = ref<OcrStatus | null>(null);
const ocrRunning = ref(false);
const ocrProgress = ref({ processed: 0, failed: 0, current: 0, total: 0 });

// 按年份分组，作为年份尺导航。只接受形如 "YYYY-…" 且前 4 位为数字的合法时间戳，
// 跳过 EXIF 脏数据（如 '"2026-03-0T 11:14:3'），避免年份 tab 出现 '"202' 这类残值。
const years = computed(() => {
  const set = new Set<string>();
  for (const p of photos.value) {
    if (!p.takenAt) continue;
    const y = p.takenAt.slice(0, 4);
    if (/^\d{4}$/.test(y)) set.add(y);
  }
  return ["全部", ...Array.from(set).sort((a, b) => b.localeCompare(a))];
});

const visiblePhotos = computed(() => {
  // 人物相册模式：主区域交给 FaceAlbum 组件渲染
  if (searchMode.value === "face") return [];
  // 搜索模式：按相似度顺序展示命中的照片
  if (searchHits.value !== null) {
    const byId = new Map(photos.value.map((p) => [p.id, p]));
    return searchHits.value.map((h) => byId.get(h.photoId)).filter((p): p is Photo => !!p);
  }
  // 文字检索模式：按 FTS5 相关度展示命中的照片
  if (textHits.value !== null) {
    const byId = new Map(photos.value.map((p) => [p.id, p]));
    return textHits.value.map((h) => byId.get(h.photoId)).filter((p): p is Photo => !!p);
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
          thumbUrls.value[id] = await invoke<string>("read_thumbnail", { photoId: id });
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
    await loadAllThumbs(photos.value);
  } catch (e) {
    message.value = `加载失败: ${e}`;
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

// 加载 CLIP 模型（含 SHA256 校验），首次使用触发
async function loadModel() {
  message.value = "正在加载 CN-CLIP 模型（首次约需数秒）...";
  try {
    const r = await invoke<{ loaded: boolean; cached?: boolean; ms?: number }>("load_model");
    message.value = `模型已加载${r.cached ? "（缓存）" : ""}，耗时 ${r.ms}ms`;
    await refreshModelStatus();
  } catch (e) {
    message.value = `模型加载失败: ${e}`;
  }
}

// 对已扫描照片批量向量化
async function embedAll() {
  if (!modelStatus.value?.loaded) {
    message.value = "请先加载模型";
    return;
  }
  embedding.value = true;
  message.value = "正在生成向量...";
  try {
    const r = await invoke<{ processed: number; failed: number; total: number; vectorized: number }>("embed_photos", {});
    message.value = `向量化完成：本次处理 ${r.processed} 张，失败 ${r.failed} 张，累计 ${r.vectorized} 张`;
  } catch (e) {
    message.value = `向量化失败: ${e}`;
  } finally {
    embedding.value = false;
  }
}

// 自然语言搜图（CN-CLIP 语义）
async function doSearch() {
  const q = searchQuery.value.trim();
  if (!q) {
    clearSearch();
    return;
  }
  searching.value = true;
  message.value = `搜索「${q}」...`;
  try {
    if (searchMode.value === "text") {
      // 图片内文字检索（OCR + FTS5 全文索引）
      const hits = await invoke<TextHit[]>("search_text_in_image", { query: q, limit: 60 });
      textHits.value = hits;
      searchHits.value = null;
      message.value = hits.length ? `找到 ${hits.length} 张含该文字的照片` : "没有找到包含该文字的照片";
      await loadThumbs(hits.map((h) => h.photoId));
    } else {
      const hits = await invoke<SearchHit[]>("search_text", { query: q, topK: 40 });
      searchHits.value = hits;
      textHits.value = null;
      message.value = hits.length ? `找到 ${hits.length} 张相关照片` : "没有匹配的照片";
      await loadThumbs(hits.map((h) => h.photoId));
    }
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

// 切换搜索模式时清空上一模式的命中，避免混显
function switchMode(mode: "semantic" | "text" | "face") {
  if (searchMode.value === mode) return;
  searchMode.value = mode;
  searchHits.value = null;
  textHits.value = null;
  message.value = "";
}

// 加载 OCR 模型状态
async function refreshOcrStatus() {
  try {
    ocrStatus.value = await invoke<OcrStatus>("ocr_status");
  } catch {
    ocrStatus.value = null;
  }
}

// 加载 OCR 模型（含 SHA256 校验）
async function loadOcrModel() {
  message.value = "正在加载 PP-OCRv5 模型（首次约需数秒）...";
  try {
    const r = await invoke<{ loaded: boolean; cached?: boolean; ms?: number }>("load_ocr_model");
    message.value = `OCR 模型已加载${r.cached ? "（缓存）" : ""}，耗时 ${r.ms}ms`;
    await refreshOcrStatus();
  } catch (e) {
    message.value = `OCR 模型加载失败: ${e}`;
  }
}

// 批量 OCR 索引（识别图片内文字并建立全文索引）
async function ocrAll() {
  if (!ocrStatus.value?.loaded) {
    message.value = "请先加载 OCR 模型";
    return;
  }
  ocrRunning.value = true;
  message.value = "正在识别图片内文字...";
  try {
    const r = await invoke<{ processed: number; failed: number; total: number; withText: number; ocrDocs: number }>("ocr_photos", {});
    message.value = `文字识别完成：处理 ${r.processed} 张，失败 ${r.failed} 张，其中 ${r.withText} 张含文字，累计索引 ${r.ocrDocs} 张`;
    await refreshOcrStatus();
  } catch (e) {
    message.value = `文字识别失败: ${e}`;
  } finally {
    ocrRunning.value = false;
  }
}

function clearSearch() {
  searchQuery.value = "";
  searchHits.value = null;
  textHits.value = null;
}

// 取某张照片的文字命中高亮片段（后端已用 <b> 标记命中词）
function hitSnippet(photoId: string): string {
  if (!textHits.value) return "";
  return textHits.value.find((h) => h.photoId === photoId)?.snippet ?? "";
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
  progress.value = { scanned: 0, indexed: 0, root: path, index: 1, total: 1 };
  message.value = `正在扫描：${path}`;
  try {
    const result = await invoke<{ added: number; skipped: number; errors: number }>("scan_directory", { path });
    message.value = `扫描完成：新增 ${result.added}，跳过 ${result.skipped}，错误 ${result.errors}`;
    thumbUrls.value = {};
    await refresh();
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
    await refresh();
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
  await listen<{ scanned: number; indexed: number; root?: string; index?: number; total?: number }>("scan-progress", (event) => {
    progress.value = { ...progress.value, ...event.payload };
  });
  await listen<{ processed: number; failed: number; current: number; total: number }>("ocr-progress", (event) => {
    ocrProgress.value = { ...ocrProgress.value, ...event.payload };
  });
  await refresh();
  await refreshModelStatus();
  await refreshOcrStatus();
  if (roots.value.length === 0) {
    message.value = "点「添加目录」选择本地照片文件夹，然后扫描。Lumina 只读原图，不会移动或修改。";
  }
});
</script>

<template>
  <div class="app">
    <aside class="sidebar">
      <div class="brand">
        <div class="logo">◎</div>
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

      <div class="privacy-note">🔒 纯本地运行 · 原图永不移动</div>
    </aside>

    <main class="main">
      <!-- 搜索区：语义搜图 / 图片内文字检索 -->
      <section class="search-bar">
        <div class="mode-switch">
          <button
            :class="['mode-btn', { active: searchMode === 'semantic' }]"
            @click="switchMode('semantic')"
            title="用自然语言描述照片内容（CN-CLIP 语义匹配）"
          >语义搜图</button>
          <button
            :class="['mode-btn', { active: searchMode === 'text' }]"
            @click="switchMode('text')"
            title="搜索图片里出现的文字（OCR + 全文索引）"
          >文字检索</button>
          <button
            :class="['mode-btn', { active: searchMode === 'face' }]"
            @click="switchMode('face')"
            title="人物相册：按人脸把同一个人的照片聚在一起（默认关闭，需二次确认启用）"
          >人物相册</button>
        </div>
        <div v-if="searchMode !== 'face'" class="search-input-wrap">
          <span class="search-icon">⌕</span>
          <input
            v-model="searchQuery"
            class="search-input"
            type="text"
            :placeholder="searchMode === 'semantic'
              ? '用中文描述照片，如「海边日落」「穿红裙子的女孩」…'
              : '搜索照片里的文字，如「发票」「2026-0530」…'"
            @keyup.enter="doSearch"
          />
          <button v-if="searchQuery" class="search-clear" @click="clearSearch" title="清除搜索">✕</button>
        </div>
        <button v-if="searchMode !== 'face'" class="search-btn" :disabled="searching" @click="doSearch">{{ searching ? "搜索中…" : "搜索" }}</button>
        <div v-if="searchMode !== 'face'" class="model-actions">
          <template v-if="searchMode === 'semantic'">
            <button
              v-if="!modelStatus?.loaded"
              class="model-btn"
              :disabled="!modelStatus?.ready"
              @click="loadModel"
              :title="modelStatus?.message || '模型未就绪'"
            >加载模型</button>
            <button
              v-else
              class="model-btn"
              :disabled="embedding"
              @click="embedAll"
            >{{ embedding ? "向量化中…" : "生成索引" }}</button>
            <span v-if="modelStatus" class="model-dot" :class="modelStatus.loaded ? 'ok' : 'off'" :title="modelStatus.message"></span>
          </template>
          <template v-else>
            <button
              v-if="!ocrStatus?.loaded"
              class="model-btn"
              :disabled="!ocrStatus?.ready"
              @click="loadOcrModel"
              :title="ocrStatus?.message || 'OCR 模型未就绪'"
            >加载 OCR</button>
            <button
              v-else
              class="model-btn"
              :disabled="ocrRunning"
              @click="ocrAll"
            >{{ ocrRunning ? "识别中…" : "识别文字" }}</button>
            <span v-if="ocrStatus" class="model-dot" :class="ocrStatus.loaded ? 'ok' : 'off'" :title="ocrStatus.message"></span>
          </template>
        </div>
      </section>
      <div v-if="searchMode === 'semantic' && modelStatus && !modelStatus.ready && !modelStatus.error" class="model-hint">
        ⓘ {{ modelStatus.message }} —— 模型文件为可选下载资源，放入 models/cn-clip-b16 后即可启用语义搜图。
      </div>
      <div v-if="searchMode === 'text' && ocrStatus && !ocrStatus.ready && !ocrStatus.error" class="model-hint">
        ⓘ {{ ocrStatus.message }} —— OCR 模型为可选下载资源，放入 models/ppocr-v5 后即可启用文字检索。
      </div>

      <header v-if="searchMode !== 'face'" class="topbar">
        <div class="year-rail">
          <button v-for="y in years" :key="y" :class="['year-btn', { active: activeYear === y }]" @click="activeYear = y">{{ y }}</button>
        </div>
        <span class="count">{{ visiblePhotos.length }} 张</span>
      </header>

      <div v-if="message && searchMode !== 'face'" class="message">{{ message }}</div>
      <div v-if="scanning && progress.root" class="progress">当前目录：{{ progress.root }} · 已遍历 {{ progress.scanned }} · 新入库 {{ progress.indexed }}</div>

      <!-- 人物相册模式：阶段 4 人脸聚类 -->
      <FaceAlbum v-if="searchMode === 'face'" />

      <template v-else>
        <div v-if="visiblePhotos.length === 0" class="empty-state">
          <div class="empty-icon">▦</div>
          <p>{{ (searchHits !== null || textHits !== null) ? "没有匹配的照片" : "还没有照片" }}</p>
          <span v-if="searchHits !== null || textHits !== null">
            {{ searchMode === 'semantic' ? '换个描述试试，或先点「生成索引」向量化照片' : '换个文字试试，或先点「识别文字」建立全文索引' }}
          </span>
          <span v-else>添加目录并扫描后，照片会显示在这里</span>
        </div>

        <div v-else class="grid">
          <div v-for="photo in visiblePhotos" :key="photo.id" class="card" :title="photo.filePath">
            <div class="thumb-wrap">
              <img
                v-if="thumbUrls[photo.id]"
                :src="thumbUrls[photo.id]"
                :alt="photo.name"
              />
              <div v-else class="thumb-placeholder">{{ photo.width ? `${photo.width}×${photo.height}` : "暂无缩略图" }}</div>
            </div>
            <div class="card-meta">
              <span class="card-name">{{ photo.name || '未命名' }}</span>
              <span class="card-date">{{ formatDate(photo.takenAt) }}</span>
            </div>
            <!-- 文字检索命中：显示高亮片段 -->
            <div v-if="hitSnippet(photo.id)" class="card-hit" v-html="hitSnippet(photo.id)"></div>
          </div>
        </div>
      </template>
    </main>
  </div>
</template>

<style>
:root {
  font-family: "Segoe UI", system-ui, -apple-system, sans-serif;
  color: #1f2430;
  background: #f5f6f8;
}
* { box-sizing: border-box; }
body { margin: 0; }
.app { display: flex; height: 100vh; overflow: hidden; }

.sidebar {
  width: 300px; flex-shrink: 0; background: #fff;
  border-right: 1px solid #e6e8ec; display: flex; flex-direction: column;
  padding: 20px 16px; gap: 18px; overflow-y: auto;
}
.brand { display: flex; align-items: center; gap: 12px; }
.logo {
  width: 40px; height: 40px; border-radius: 10px;
  background: linear-gradient(135deg, #4f7cff, #7a4fff);
  color: #fff; font-size: 24px; display: grid; place-items: center;
}
.brand h1 { margin: 0; font-size: 18px; }
.subtitle { font-size: 11px; color: #8a90a0; }

.panel h2 {
  font-size: 11px; text-transform: uppercase; letter-spacing: 0.08em;
  color: #8a90a0; margin: 0 0 10px;
}
.panel-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 10px; }
.panel-head h2 { margin: 0; }
.add-btn {
  font-size: 11px; padding: 5px 10px; border: 1px solid #4f7cff;
  background: #4f7cff; color: #fff; border-radius: 5px; cursor: pointer;
}
.add-btn:disabled { opacity: 0.5; cursor: default; }
.hint { font-size: 11px; color: #aab0bd; margin: 8px 0 4px; }
.badge {
  background: #eef0f4; color: #7a8192; border-radius: 8px;
  padding: 1px 6px; font-size: 10px; margin-left: 2px;
}
.clickable { cursor: pointer; user-select: none; }

.empty-hint { font-size: 12px; color: #aab0bd; padding: 8px 0; }
.root-item {
  display: flex; align-items: center; gap: 6px; padding: 8px 0;
  border-bottom: 1px solid #f0f1f4;
}
.root-item.disabled .root-info { opacity: 0.45; }
.check { display: flex; align-items: center; cursor: pointer; }
.check input { accent-color: #4f7cff; cursor: pointer; }
.root-info { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
.root-path {
  font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
}
.root-meta { font-size: 10px; color: #aab0bd; }
.icon-btn {
  width: 24px; height: 24px; flex-shrink: 0; border: 1px solid #dfe2e8;
  background: #fff; color: #4f7cff; border-radius: 5px; cursor: pointer; font-size: 11px;
  display: grid; place-items: center;
}
.icon-btn.danger { color: #d9534f; }
.icon-btn:disabled { opacity: 0.4; cursor: default; }
.exclude-item {
  display: flex; align-items: center; gap: 6px; padding: 6px 0;
  border-bottom: 1px solid #f5f6f8;
}
.scan-all-btn {
  width: 100%; margin-top: 12px; padding: 9px; font-size: 12px;
  border: none; border-radius: 6px; cursor: pointer;
  background: #4f7cff; color: #fff; font-weight: 600;
}
.scan-all-btn:disabled { opacity: 0.5; cursor: default; }

.stats .stat-row {
  display: flex; justify-content: space-between;
  font-size: 13px; padding: 4px 0; color: #5a6172;
}
.stats .stat-row b { color: #1f2430; }
.privacy-note {
  margin-top: auto; font-size: 11px; color: #8a90a0;
  padding: 10px; background: #f7f8fa; border-radius: 6px; text-align: center;
}

.main { flex: 1; display: flex; flex-direction: column; overflow: hidden; }
.topbar {
  height: 56px; flex-shrink: 0; background: #fff;
  border-bottom: 1px solid #e6e8ec;
  display: flex; align-items: center; justify-content: space-between;
  padding: 0 24px; gap: 16px;
}
.year-rail { display: flex; gap: 4px; overflow-x: auto; }
.year-btn {
  padding: 6px 12px; font-size: 12px; border: none; background: transparent;
  color: #7a8192; border-radius: 6px; cursor: pointer; white-space: nowrap;
}
.year-btn.active { background: #4f7cff; color: #fff; }
.count { font-size: 12px; color: #8a90a0; white-space: nowrap; }

.message {
  margin: 12px 24px 0; padding: 10px 14px; font-size: 13px;
  background: #eef3ff; color: #3d5bd0; border-radius: 6px;
}
.progress { margin: 8px 24px 0; font-size: 12px; color: #8a90a0; }

.empty-state {
  flex: 1; display: flex; flex-direction: column;
  align-items: center; justify-content: center; color: #8a90a0;
}
.empty-icon { font-size: 64px; color: #d8dce5; }
.empty-state p { margin: 12px 0 4px; font-size: 16px; color: #5a6172; }
.empty-state span { font-size: 13px; }

.grid {
  flex: 1; min-height: 0; overflow-y: auto; padding: 20px 24px;
  display: grid; grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
  grid-auto-rows: min-content;
  gap: 12px; align-content: start;
}
.card {
  background: #fff; border-radius: 8px; overflow: hidden;
  border: 1px solid #eceef2; transition: transform 0.12s, box-shadow 0.12s;
}
.card:hover { transform: translateY(-2px); box-shadow: 0 4px 16px rgba(0,0,0,0.08); }
.thumb-wrap {
  height: 120px; background: #eef0f4;
  display: grid; place-items: center; overflow: hidden;
}
.thumb-wrap img { width: 100%; height: 100%; object-fit: cover; display: block; }
.thumb-placeholder { font-size: 12px; color: #aab0bd; }
.card-meta { padding: 8px 10px; display: flex; flex-direction: column; gap: 2px; }
.card-name {
  font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
}
.card-date { font-size: 11px; color: #aab0bd; }
/* 文字检索命中的高亮片段 */
.card-hit {
  padding: 0 10px 9px; font-size: 11px; line-height: 1.5; color: #5b6478;
  word-break: break-all; max-height: 42px; overflow: hidden;
  border-top: 1px dashed #eceef3; margin-top: 2px; padding-top: 6px;
}
.card-hit :deep(b) { color: #d94a3d; font-weight: 600; }

/* 搜索区（语义 / 文字 双模式） */
.search-bar {
  display: flex; align-items: center; gap: 10px;
  padding: 14px 24px 10px; border-bottom: 1px solid #e8eaef;
}
.mode-switch {
  display: flex; background: #eef1f7; border-radius: 18px; padding: 3px; gap: 2px;
  flex-shrink: 0;
}
.mode-btn {
  border: none; background: transparent; color: #6b7280; cursor: pointer;
  font-size: 12px; padding: 5px 12px; border-radius: 15px; white-space: nowrap;
  transition: background 0.15s, color 0.15s;
}
.mode-btn.active { background: #fff; color: #2f6fed; font-weight: 600; box-shadow: 0 1px 2px rgba(0,0,0,0.06); }
.search-input-wrap {
  flex: 1; display: flex; align-items: center; gap: 8px;
  background: #fff; border: 1px solid #d8dce5; border-radius: 20px;
  padding: 7px 14px; transition: border-color 0.15s;
}
.search-input-wrap:focus-within { border-color: #4b7bec; }
.search-icon { font-size: 18px; color: #8a93a5; line-height: 1; }
.search-input {
  flex: 1; border: none; outline: none; font-size: 13px;
  color: #1f2430; background: transparent;
}
.search-input::placeholder { color: #aab0bd; }
.search-clear {
  border: none; background: transparent; color: #8a93a5;
  cursor: pointer; font-size: 13px; padding: 2px 4px;
}
.search-btn, .model-btn {
  border: none; border-radius: 18px; padding: 8px 18px;
  font-size: 13px; cursor: pointer; white-space: nowrap;
  transition: opacity 0.15s;
}
.search-btn { background: #4b7bec; color: #fff; }
.model-btn { background: #eef1f7; color: #4b5568; border: 1px solid #d8dce5; }
.search-btn:disabled, .model-btn:disabled { opacity: 0.5; cursor: not-allowed; }
.model-actions { display: flex; align-items: center; gap: 8px; }
.model-dot { width: 9px; height: 9px; border-radius: 50%; display: inline-block; }
.model-dot.ok { background: #2ecc71; }
.model-dot.off { background: #c8ccd5; }
.model-hint {
  padding: 8px 24px; font-size: 12px; color: #8a6d1f;
  background: #fdf6e3; border-bottom: 1px solid #f0e6c8;
}
</style>
