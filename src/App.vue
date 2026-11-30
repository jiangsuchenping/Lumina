<script setup lang="ts">
import { ref, onMounted, computed } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";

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

// 按年份分组，作为年份尺导航
const years = computed(() => {
  const set = new Set<string>();
  for (const p of photos.value) {
    if (p.takenAt) set.add(p.takenAt.slice(0, 4));
  }
  return ["全部", ...Array.from(set).sort((a, b) => b.localeCompare(a))];
});

const visiblePhotos = computed(() => {
  if (activeYear.value === "全部") return photos.value;
  return photos.value.filter((p) => p.takenAt.startsWith(activeYear.value));
});

const enabledCount = computed(() => roots.value.filter((r) => r.enabled).length);

async function refresh() {
  try {
    photos.value = await invoke<Photo[]>("list_photos", { limit: 2000, offset: 0 });
    roots.value = await invoke<Root[]>("list_roots");
    excludes.value = await invoke<Exclude[]>("list_excludes");
    stats.value = await invoke<Stats>("get_stats");
    for (const p of photos.value.slice(0, 80)) {
      if (thumbUrls.value[p.id]) continue;
      try {
        thumbUrls.value[p.id] = await invoke<string>("read_thumbnail", { photoId: p.id });
      } catch { /* 缩略图缺失显示占位 */ }
    }
  } catch (e) {
    message.value = `加载失败: ${e}`;
  }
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
  await refresh();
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
      <header class="topbar">
        <div class="year-rail">
          <button v-for="y in years" :key="y" :class="['year-btn', { active: activeYear === y }]" @click="activeYear = y">{{ y }}</button>
        </div>
        <span class="count">{{ visiblePhotos.length }} 张</span>
      </header>

      <div v-if="message" class="message">{{ message }}</div>
      <div v-if="scanning && progress.root" class="progress">当前目录：{{ progress.root }} · 已遍历 {{ progress.scanned }} · 新入库 {{ progress.indexed }}</div>

      <div v-if="visiblePhotos.length === 0" class="empty-state">
        <div class="empty-icon">▦</div>
        <p>还没有照片</p>
        <span>添加目录并扫描后，照片会显示在这里</span>
      </div>

      <div v-else class="grid">
        <div v-for="photo in visiblePhotos" :key="photo.id" class="card" :title="photo.filePath">
          <div class="thumb-wrap">
            <img v-if="thumbUrls[photo.id]" :src="thumbUrls[photo.id]" :alt="photo.name" loading="lazy" />
            <div v-else class="thumb-placeholder">{{ photo.width }}×{{ photo.height }}</div>
          </div>
          <div class="card-meta">
            <span class="card-name">{{ photo.name || '未命名' }}</span>
            <span class="card-date">{{ formatDate(photo.takenAt) }}</span>
          </div>
        </div>
      </div>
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
  flex: 1; overflow-y: auto; padding: 20px 24px;
  display: grid; grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
  gap: 12px; align-content: start;
}
.card {
  background: #fff; border-radius: 8px; overflow: hidden;
  border: 1px solid #eceef2; transition: transform 0.12s, box-shadow 0.12s;
}
.card:hover { transform: translateY(-2px); box-shadow: 0 4px 16px rgba(0,0,0,0.08); }
.thumb-wrap {
  aspect-ratio: 4 / 3; background: #eef0f4;
  display: grid; place-items: center; overflow: hidden;
}
.thumb-wrap img { width: 100%; height: 100%; object-fit: cover; display: block; }
.thumb-placeholder { font-size: 12px; color: #aab0bd; }
.card-meta { padding: 8px 10px; display: flex; flex-direction: column; gap: 2px; }
.card-name {
  font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
}
.card-date { font-size: 11px; color: #aab0bd; }
</style>
