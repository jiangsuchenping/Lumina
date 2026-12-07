<script setup lang="ts">
/**
 * 单张照片的打标弹层（P1-9）。
 *
 * 交互设计（DESIGN §2.2）：勾选只改本地状态，点「保存」才算差异提交。
 * - 只新增：直接 tag_photos（不删数据，不打扰）；
 * - 有移除：先二次确认，确认后才 untag_photos(confirm=true)；
 * - 无差异：直接关闭，零命令。
 * 这样既满足「移除关联必须二次确认」的红线，又不会让高频打标每次都弹窗。
 */
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import ConfirmDialog from "./ConfirmDialog.vue";
import {
  canSaveTagSelection,
  diffTagSelection,
  sortTags,
  tagKindLabel,
  type TagInfo,
} from "../tagLogic";

const props = defineProps<{ photoId: string; photoName: string }>();
const emit = defineEmits<{
  (e: "close"): void;
  (e: "saved"): void;
}>();

const tags = ref<TagInfo[]>([]);
const current = ref<string[]>([]); // 照片已有标签（用于算差异）
const selected = ref<string[]>([]);
const loading = ref(false);
const loadError = ref("");
const saveError = ref("");
const saving = ref(false);
const search = ref("");

/** 待确认的移除差异（有值时才弹确认框；取消则什么都不提交）。 */
const pending = ref<{ toAdd: string[]; toRemove: string[] } | null>(null);

const visibleTags = computed(() => {
  const q = search.value.trim().toLowerCase();
  const list = sortTags(tags.value);
  return q ? list.filter((t) => t.name.toLowerCase().includes(q)) : list;
});

const diff = computed(() => diffTagSelection(current.value, selected.value));
const canSave = computed(() => canSaveTagSelection(current.value, selected.value));

const removeLines = computed(() => {
  const ids = pending.value?.toRemove ?? [];
  const names = ids
    .map((id) => tags.value.find((t) => t.id === id)?.name ?? id)
    .map((n) => `「${n}」`);
  return [
    `将从这张照片移除 ${ids.length} 个标签：${names.join("、")}。`,
    "只移除照片与标签的关联，照片本身与原图不受影响。",
  ];
});

async function load(): Promise<void> {
  loading.value = true;
  loadError.value = "";
  try {
    const [all, mine] = await Promise.all([
      invoke<TagInfo[]>("list_tags"),
      invoke<TagInfo[]>("tags_for_photo", { photoId: props.photoId }),
    ]);
    tags.value = all;
    const ids = mine.map((t) => t.id);
    current.value = ids;
    selected.value = [...ids];
  } catch (e) {
    loadError.value = `加载标签失败：${e}`;
  } finally {
    loading.value = false;
  }
}

function toggle(tagId: string): void {
  const i = selected.value.indexOf(tagId);
  if (i >= 0) selected.value.splice(i, 1);
  else selected.value.push(tagId);
}

function isChecked(tagId: string): boolean {
  return selected.value.includes(tagId);
}

/** 保存入口：有移除先确认；只有新增直接提交；无差异直接关。 */
function save(): void {
  const d = diffTagSelection(current.value, selected.value);
  if (!d.toAdd.length && !d.toRemove.length) {
    emit("close");
    return;
  }
  if (d.toRemove.length) {
    pending.value = d;
    return;
  }
  void apply(d.toAdd, d.toRemove);
}

/** 只有这里会构造 confirm:true，取消路径不碰任何命令。 */
async function apply(toAdd: string[], toRemove: string[]): Promise<void> {  pending.value = null;
  saving.value = true;
  saveError.value = "";
  try {
    for (const tagId of toAdd) {
      await invoke("tag_photos", {
        photoIds: [props.photoId],
        tagId,
        source: "manual",
      });
    }
    for (const tagId of toRemove) {
      // 不传 source：让任意来源的关联都能被移除（用户明确取消勾选就是要去掉它）
      await invoke("untag_photos", {
        photoIds: [props.photoId],
        tagId,
        source: null,
        confirm: true,
      });
    }
    emit("saved");
    emit("close");
  } catch (e) {
    saveError.value = `保存失败：${e}`;
  } finally {
    saving.value = false;
  }
}

/** 确认框回调：取出待提交差异（apply 内部会清空 pending）。 */
function confirmRemove(): void {
  const d = pending.value;
  if (!d) return;
  void apply(d.toAdd, d.toRemove);
}

function onKeydown(e: KeyboardEvent): void {
  if (pending.value) return; // 确认框自己处理 Esc
  if (e.key === "Escape") {
    e.stopPropagation();
    emit("close");
  }
}

onMounted(() => {
  void load();
  window.addEventListener("keydown", onKeydown, true);
});
onBeforeUnmount(() => window.removeEventListener("keydown", onKeydown, true));
</script>

<template>
  <div class="tp-mask" @click.self="emit('close')">
    <div class="tp-panel">
      <div class="tp-head">
        <h2>标签 · <span class="tp-file" :title="photoName">{{ photoName }}</span></h2>
        <button class="tp-close" title="关闭 (Esc)" @click="emit('close')">✕</button>
      </div>
      <p class="tp-hint">勾选后点保存生效；取消勾选会先确认再移除。只改索引，不动原图。</p>

      <input
        v-model="search"
        class="tp-search"
        type="text"
        placeholder="搜索标签…"
        maxlength="40"
      />

      <div v-if="loading" class="tp-empty">加载中…</div>
      <p v-else-if="loadError" class="tp-error">
        {{ loadError }}
        <button class="tp-link" @click="load">重试</button>
      </p>
      <div v-else-if="!visibleTags.length" class="tp-empty">
        {{ tags.length ? "没有匹配的标签" : "还没有标签，请先在侧栏「标签」里新建" }}
      </div>
      <ul v-else class="tp-list">
        <li v-for="tag in visibleTags" :key="tag.id">
          <label class="tp-item" :class="{ on: isChecked(tag.id) }">
            <input
              type="checkbox"
              :checked="isChecked(tag.id)"
              :disabled="saving"
              @change="toggle(tag.id)"
            />
            <span class="tp-name" :title="tag.name">{{ tag.name }}</span>
            <span class="tp-kind" :class="tag.kind">{{ tagKindLabel(tag.kind) }}</span>
            <span class="tp-count">{{ tag.photoCount }} 张</span>
          </label>
        </li>
      </ul>

      <p v-if="saveError" class="tp-error">{{ saveError }}</p>

      <div class="tp-foot">
        <span class="tp-diff">
          已选 {{ selected.length }} 个
          <template v-if="diff.toAdd.length"> · 新增 {{ diff.toAdd.length }}</template>
          <template v-if="diff.toRemove.length"> · 移除 {{ diff.toRemove.length }}</template>
        </span>
        <button class="tp-btn" :disabled="saving" @click="emit('close')">取消</button>
        <button
          class="tp-btn primary"
          :disabled="!canSave || saving"
          :title="canSave ? '提交本次修改' : '没有改动'"
          @click="save"
        >
          {{ saving ? "保存中…" : "保存" }}
        </button>
      </div>
    </div>

    <ConfirmDialog
      :open="!!pending"
      :title="`移除 ${pending?.toRemove.length ?? 0} 个标签？`"
      :lines="removeLines"
      confirm-text="移除标签"
      :danger="true"
      @confirm="confirmRemove"
      @cancel="pending = null"
    />
  </div>
</template>

<style scoped>
.tp-mask {
  position: fixed;
  inset: 0;
  background: var(--scrim);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 950;
}
.tp-panel {
  width: min(520px, 94vw);
  max-height: 84vh;
  display: flex;
  flex-direction: column;
  background: var(--panel);
  border-radius: 12px;
  padding: 18px 20px 14px;
  box-shadow: var(--shadow-pop);
  color: var(--text);
}
.tp-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}
.tp-head h2 {
  margin: 0;
  font-size: 16px;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.tp-file { font-weight: 400; color: var(--muted); }
.tp-close {
  border: 0; background: transparent; color: var(--muted);
  font-size: 16px; cursor: pointer; padding: 4px 8px; flex: none;
}
.tp-hint { margin: 6px 0 10px; font-size: 12px; color: var(--dim); line-height: 1.6; }

.tp-search {
  border: 1px solid var(--line-strong);
  border-radius: 6px;
  padding: 7px 10px;
  font-size: 13px;
  margin-bottom: 8px;
}
.tp-search:focus { outline: none; border-color: var(--accent); box-shadow: 0 0 0 3px var(--accent-tint); }

.tp-list {
  list-style: none;
  margin: 0;
  padding: 0;
  overflow: auto;
  flex: 1;
  min-height: 80px;
}
.tp-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 6px;
  border-radius: 6px;
  cursor: pointer;
}
.tp-item:hover { background: var(--subtle); }
.tp-item.on { background: var(--accent-soft); }
.tp-item input { accent-color: var(--accent); cursor: pointer; }
.tp-name {
  flex: 1;
  min-width: 0;
  font-size: 13px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.tp-kind {
  flex: none;
  font-size: 10px;
  border-radius: 8px;
  padding: 1px 7px;
  background: var(--accent-soft);
  color: var(--accent-text);
}
.tp-kind.auto { background: var(--sunken); color: var(--dim); }
.tp-count { flex: none; font-size: 11px; color: var(--dim); min-width: 46px; text-align: right; }

.tp-empty { padding: 16px 4px; font-size: 12px; color: var(--faint); }
.tp-error { margin: 6px 0 0; font-size: 12px; color: var(--danger); }
.tp-link {
  border: 0; background: transparent; color: var(--accent);
  font-size: 12px; cursor: pointer; text-decoration: underline; padding: 0 2px;
}

.tp-foot {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 12px;
  padding-top: 10px;
  border-top: 1px solid var(--line-soft);
}
.tp-diff { flex: 1; font-size: 12px; color: var(--dim); }
.tp-btn {
  border: 1px solid var(--line-strong);
  background: var(--panel);
  color: var(--muted);
  border-radius: 6px;
  padding: 7px 14px;
  font-size: 13px;
  cursor: pointer;
}
.tp-btn:hover { background: var(--subtle); }
.tp-btn:disabled { opacity: 0.5; cursor: default; }
.tp-btn.primary { background: var(--accent); border-color: var(--accent); color: var(--on-solid); font-weight: 600; }
.tp-btn.primary:hover { background: var(--accent-pressed); }
</style>
