<script setup lang="ts">
/**
 * 标签管理面板（P1-9）。
 *
 * 只做「标签本身」的增删改：新建 / 重命名 / 删除。
 * 给照片打标走 TagPicker（右键菜单或查看器入口），两者共用 tagLogic 的判定函数。
 *
 * 红线：删除标签必须先二次确认，取消 / Esc / 点遮罩零命令调用。
 */
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import ConfirmDialog from "./ConfirmDialog.vue";
import {
  deleteTagLines,
  normalizeTagName,
  sortTags,
  tagKindLabel,
  validateTagName,
  type DeleteTagResult,
  type TagInfo,
} from "../tagLogic";

const emit = defineEmits<{
  (e: "close"): void;
  (e: "changed"): void;
}>();

const tags = ref<TagInfo[]>([]);
const loading = ref(false);
const loadError = ref("");
const actionMsg = ref("");

// 新建
const newName = ref("");
const creating = ref(false);
const createError = ref("");
const newInput = ref<HTMLInputElement | null>(null);

// 行内重命名
const editingId = ref<string | null>(null);
const editingName = ref("");
const renameError = ref("");
// 行内输入框在 v-for 内，Vue 会把 ref 收成数组（同一时刻只有一行在编辑）
const renameInput = ref<HTMLInputElement | HTMLInputElement[] | null>(null);

// 删除确认
const confirmTarget = ref<TagInfo | null>(null);

const sortedTags = computed(() => sortTags(tags.value));
const totalPhotos = computed(() =>
  tags.value.reduce((sum, t) => sum + t.photoCount, 0),
);

async function load(): Promise<void> {
  loading.value = true;
  loadError.value = "";
  try {
    tags.value = await invoke<TagInfo[]>("list_tags");
  } catch (e) {
    loadError.value = `加载标签失败：${e}`;
  } finally {
    loading.value = false;
  }
}

async function create(): Promise<void> {
  createError.value = "";
  const err = validateTagName(newName.value, tags.value);
  if (err) {
    createError.value = err;
    return;
  }
  const name = normalizeTagName(newName.value)!;
  creating.value = true;
  try {
    const created = await invoke<TagInfo>("create_tag", { name, kind: "manual" });
    tags.value = [...tags.value, created];
    newName.value = "";
    actionMsg.value = `已创建标签「${created.name}」`;
    emit("changed");
    newInput.value?.focus();
  } catch (e) {
    createError.value = String(e);
  } finally {
    creating.value = false;
  }
}

function startRename(tag: TagInfo): void {
  editingId.value = tag.id;
  editingName.value = tag.name;
  renameError.value = "";
  // 等 DOM 换行内输入框后再聚焦选中，省一次点击
  requestAnimationFrame(() => {
    const raw = renameInput.value;
    const el = Array.isArray(raw) ? raw[0] : raw;
    el?.focus();
    el?.select();
  });
}

function cancelRename(): void {
  editingId.value = null;
  editingName.value = "";
  renameError.value = "";
}

async function commitRename(tag: TagInfo): Promise<void> {
  const err = validateTagName(editingName.value, tags.value, tag.id);
  if (err) {
    renameError.value = err;
    return;
  }
  const name = normalizeTagName(editingName.value)!;
  if (name === tag.name) {
    cancelRename();
    return;
  }
  try {
    const updated = await invoke<TagInfo>("rename_tag", { id: tag.id, name });
    tags.value = tags.value.map((t) => (t.id === tag.id ? updated : t));
    actionMsg.value = `已重命名为「${updated.name}」`;
    cancelRename();
    emit("changed");
  } catch (e) {
    renameError.value = String(e);
  }
}

function askDelete(tag: TagInfo): void {
  actionMsg.value = "";
  confirmTarget.value = tag;
}

/** 只有确认回调会构造 confirm:true；取消路径不碰命令。 */
async function doDelete(): Promise<void> {
  const target = confirmTarget.value;
  confirmTarget.value = null;
  if (!target) return;
  try {
    const r = await invoke<DeleteTagResult>("delete_tag", {
      id: target.id,
      confirm: true,
    });
    tags.value = tags.value.filter((t) => t.id !== target.id);
    actionMsg.value = `已删除「${target.name}」，移除 ${r.removedRelations} 条关联`;
    emit("changed");
  } catch (e) {
    actionMsg.value = `删除失败：${e}`;
  }
}

function onKeydown(e: KeyboardEvent): void {
  // 确认框自己处理 Esc（视为取消），这里不要抢
  if (confirmTarget.value) return;
  if (e.key !== "Escape") return;
  if (editingId.value) {
    e.stopPropagation();
    cancelRename();
    return;
  }
  emit("close");
}

onMounted(() => {
  void load();
  window.addEventListener("keydown", onKeydown, true);
  requestAnimationFrame(() => newInput.value?.focus());
});
onBeforeUnmount(() => window.removeEventListener("keydown", onKeydown, true));
</script>

<template>
  <div class="tg-mask" @click.self="emit('close')">
    <div class="tg-panel">
      <div class="tg-head">
        <h2>标签</h2>
        <button class="tg-close" title="关闭 (Esc)" @click="emit('close')">✕</button>
      </div>
      <p class="tg-hint">
        标签只写入索引库，不改原图、不写 EXIF。给照片打标请右击缩略图或在查看器里点「＋ 标签」。
      </p>

      <!-- 新建 -->
      <div class="tg-new">
        <input
          ref="newInput"
          v-model="newName"
          class="tg-input"
          type="text"
          placeholder="新标签名，回车创建"
          maxlength="40"
          :disabled="creating"
          @keydown.enter.prevent="create"
          @keydown.esc.prevent="newName = ''"
          @input="createError = ''"
        />
        <button class="tg-btn primary" :disabled="creating || !newName.trim()" @click="create">
          {{ creating ? "创建中…" : "新建" }}
        </button>
      </div>
      <p v-if="createError" class="tg-error">{{ createError }}</p>

      <!-- 概览 -->
      <div class="tg-summary">
        <span v-if="loading">加载中…</span>
        <span v-else>共 {{ tags.length }} 个标签 · 累计 {{ totalPhotos }} 条照片关联</span>
      </div>
      <p v-if="loadError" class="tg-error">
        {{ loadError }}
        <button class="tg-link" @click="load">重试</button>
      </p>
      <p v-if="actionMsg" class="tg-ok">{{ actionMsg }}</p>

      <!-- 列表 -->
      <ul v-if="sortedTags.length" class="tg-list">
        <li v-for="tag in sortedTags" :key="tag.id" class="tg-item">
          <span
            class="tg-dot"
            :class="{ auto: tag.kind === 'auto' }"
            :style="tag.color ? { background: tag.color } : undefined"
          ></span>

          <template v-if="editingId === tag.id">
            <input
              ref="renameInput"
              v-model="editingName"
              class="tg-input tg-rename"
              type="text"
              maxlength="40"
              @keydown.enter.prevent="commitRename(tag)"
              @keydown.esc.prevent="cancelRename"
              @input="renameError = ''"
            />
            <button class="tg-btn primary sm" @click="commitRename(tag)">保存</button>
            <button class="tg-btn sm" @click="cancelRename">取消</button>
          </template>

          <template v-else>
            <span class="tg-name" :title="tag.name">{{ tag.name }}</span>
            <span class="tg-kind" :class="tag.kind">{{ tagKindLabel(tag.kind) }}</span>
            <span class="tg-count">{{ tag.photoCount }} 张</span>
            <button class="tg-btn sm" title="重命名" @click="startRename(tag)">改名</button>
            <button class="tg-btn sm danger" title="删除标签" @click="askDelete(tag)">删</button>
          </template>
        </li>
      </ul>
      <p v-else-if="!loading && !loadError" class="tg-empty">
        还没有标签。在上面的输入框里建一个，然后右击照片即可打标。
      </p>
      <p v-if="renameError" class="tg-error">{{ renameError }}</p>
    </div>

    <!-- 删除确认：文案由 deleteTagLines 统一生成，含关联数与「原图不受影响」 -->
    <ConfirmDialog
      :open="!!confirmTarget"
      :title="`删除标签「${confirmTarget?.name ?? ''}」？`"
      :lines="confirmTarget ? deleteTagLines(confirmTarget) : []"
      confirm-text="删除标签"
      :danger="true"
      @confirm="doDelete"
      @cancel="confirmTarget = null"
    />
  </div>
</template>

<style scoped>
.tg-mask {
  position: fixed;
  inset: 0;
  background: var(--scrim);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 900;
}
.tg-panel {
  width: min(620px, 94vw);
  max-height: 86vh;
  overflow: auto;
  background: var(--panel);
  border-radius: 12px;
  padding: 18px 20px 16px;
  box-shadow: var(--shadow-pop);
  color: var(--text);
}
.tg-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.tg-head h2 { margin: 0; font-size: 17px; }
.tg-close {
  border: 0; background: transparent; color: var(--muted);
  font-size: 16px; cursor: pointer; padding: 4px 8px;
}
.tg-hint { margin: 6px 0 14px; font-size: 12px; color: var(--dim); line-height: 1.6; }

.tg-new { display: flex; gap: 8px; }
.tg-input {
  flex: 1;
  border: 1px solid var(--line-strong);
  border-radius: 6px;
  padding: 7px 10px;
  font-size: 13px;
  color: var(--text);
  background: var(--panel);
}
.tg-input:focus { outline: none; border-color: var(--accent); box-shadow: 0 0 0 3px var(--accent-tint); }

.tg-btn {
  border: 1px solid var(--line-strong);
  background: var(--panel);
  color: var(--muted);
  border-radius: 6px;
  padding: 7px 14px;
  font-size: 13px;
  cursor: pointer;
  white-space: nowrap;
}
.tg-btn:hover { background: var(--subtle); }
.tg-btn:disabled { opacity: 0.5; cursor: default; }
.tg-btn.primary { background: var(--accent); border-color: var(--accent); color: var(--on-solid); font-weight: 600; }
.tg-btn.primary:hover { background: var(--accent-pressed); }
.tg-btn.danger { color: var(--danger); border-color: var(--danger-line); }
.tg-btn.danger:hover { background: var(--danger-bg); }
.tg-btn.sm { padding: 4px 10px; font-size: 12px; }

.tg-summary { margin: 14px 0 6px; font-size: 12px; color: var(--dim); }
.tg-error { margin: 8px 0 0; font-size: 12px; color: var(--danger); }
.tg-ok { margin: 8px 0 0; font-size: 12px; color: var(--ok-text); }
.tg-link {
  border: 0; background: transparent; color: var(--accent);
  font-size: 12px; cursor: pointer; text-decoration: underline; padding: 0 2px;
}

.tg-list { list-style: none; margin: 6px 0 0; padding: 0; }
.tg-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 2px;
  border-bottom: 1px solid var(--line-soft);
}
.tg-item:last-child { border-bottom: 0; }
.tg-dot {
  width: 8px; height: 8px; border-radius: 50%;
  background: var(--accent); flex: none;
}
.tg-dot.auto { background: var(--dim); }
.tg-name {
  flex: 1;
  min-width: 0;
  font-size: 13px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.tg-kind {
  flex: none;
  font-size: 10px;
  border-radius: 8px;
  padding: 1px 7px;
  background: var(--accent-soft);
  color: var(--accent-text);
}
.tg-kind.auto { background: var(--sunken); color: var(--dim); }
.tg-count { flex: none; font-size: 11px; color: var(--dim); min-width: 46px; text-align: right; }
.tg-rename { flex: 1; }
.tg-empty { margin: 14px 0 0; font-size: 12px; color: var(--faint); }
</style>
