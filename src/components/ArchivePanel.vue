<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import ConfirmDialog from "./ConfirmDialog.vue";
import {
  emptyRuleForm,
  formatExecResult,
  formatPreviewSummary,
  formatProgress,
  formatUndoResult,
  toRulePayload,
  validateRuleForm,
  type RuleForm,
} from "../archiveLogic";

// —— P2-1 规则归档（CONTRACT §2，键名由 contract.test.mjs 钉死）——
export interface ArchiveRule {
  id: string;
  name: string;
  takenFrom: string | null;
  takenTo: string | null;
  minRating: number;
  tagIds: string[];
  targetRoot: string;
  byMonth: boolean;
  createdAt: string;
  updatedAt: string;
}
export interface ArchivePreviewItem {
  fileId: string;
  photoId: string;
  fileName: string;
  srcPath: string;
  dstPath: string;
  takenAt: string | null;
}
export interface ArchivePreview {
  items: ArchivePreviewItem[];
  total: number;
  targetRoot: string;
}
export interface ArchiveExecResult {
  moved: number;
  skipped: number;
  failed: number;
}
export interface ArchiveUndoResult {
  restored: number;
  skipped: number;
  failed: number;
}
export interface ArchiveAction {
  id: string;
  ruleId: string | null;
  ruleName: string;
  createdAt: string;
  undoneAt: string | null;
  moved: number;
  skipped: number;
  failed: number;
}

interface TagOption {
  id: string;
  name: string;
}

const emit = defineEmits<{ (e: "close"): void }>();

const rules = ref<ArchiveRule[]>([]);
const history = ref<ArchiveAction[]>([]);
const tags = ref<TagOption[]>([]);
const selectedRuleId = ref("");
const editing = ref<RuleForm | null>(null);
const editingId = ref(""); // 空 = 新建
const preview = ref<ArchivePreview | null>(null);
const busy = ref(false);
const progressText = ref("");
const resultMsg = ref("");
const errorMsg = ref("");

/** 待确认动作：只有 confirm 回调才会以 confirm=true 调用后端（冻结门槛）。 */
type PendingConfirm = "execute" | "undo" | "delete";
const pending = ref<PendingConfirm | null>(null);
const undoTargetId = ref("");

let unlisten: UnlistenFn | null = null;

async function refresh() {
  try {
    rules.value = await invoke<ArchiveRule[]>("archive_rule_list");
    history.value = await invoke<ArchiveAction[]>("archive_history");
    errorMsg.value = "";
  } catch (e) {
    errorMsg.value = String(e);
  }
}

async function loadTags() {
  try {
    const list = await invoke<TagOption[]>("list_tags");
    tags.value = list;
  } catch {
    // 标签加载失败不阻塞面板（表单可不选标签）
  }
}

onMounted(async () => {
  await refresh();
  await loadTags();
  unlisten = await listen<{ done: number; total: number }>("archive-progress", (ev) => {
    progressText.value = formatProgress(ev.payload.done, ev.payload.total);
  });
});
onUnmounted(() => {
  unlisten?.();
});

function startCreate() {
  editingId.value = "";
  editing.value = emptyRuleForm();
  preview.value = null;
}

function startEdit() {
  const r = rules.value.find((x) => x.id === selectedRuleId.value);
  if (!r) return;
  editingId.value = r.id;
  editing.value = {
    name: r.name,
    takenFrom: r.takenFrom ?? "",
    takenTo: r.takenTo ?? "",
    minRating: r.minRating,
    tagIds: [...r.tagIds],
    targetRoot: r.targetRoot,
    byMonth: r.byMonth,
  };
  preview.value = null;
}

function cancelEdit() {
  editing.value = null;
  editingId.value = "";
  errorMsg.value = "";
}

async function pickTargetRoot() {
  try {
    const dir = await openDialog({ directory: true, multiple: false, title: "选择归档目标目录" });
    if (typeof dir === "string" && editing.value) {
      editing.value.targetRoot = dir;
    }
  } catch {
    // 用户取消选择
  }
}

function toggleTag(id: string) {
  if (!editing.value) return;
  const i = editing.value.tagIds.indexOf(id);
  if (i >= 0) editing.value.tagIds.splice(i, 1);
  else editing.value.tagIds.push(id);
}

async function saveRule() {
  if (!editing.value) return;
  const errs = validateRuleForm(editing.value);
  if (errs.length) {
    errorMsg.value = errs.join("；");
    return;
  }
  busy.value = true;
  errorMsg.value = "";
  try {
    const now = new Date().toISOString();
    const prev = rules.value.find((x) => x.id === editingId.value);
    const payload = toRulePayload(editing.value, editingId.value, prev?.createdAt ?? now);
    const saved = await invoke<ArchiveRule>("archive_rule_save", { rule: payload });
    await refresh();
    selectedRuleId.value = saved.id;
    editing.value = null;
    editingId.value = "";
    resultMsg.value = `规则「${saved.name}」已保存`;
  } catch (e) {
    errorMsg.value = String(e);
  } finally {
    busy.value = false;
  }
}

function askDelete() {
  if (!selectedRuleId.value) return;
  pending.value = "delete";
}

function askExecute() {
  if (!selectedRuleId.value) return;
  pending.value = "execute";
}

function askUndo(actionId: string) {
  undoTargetId.value = actionId;
  pending.value = "undo";
}

const confirmTitle = computed(() => {
  switch (pending.value) {
    case "execute":
      return "执行归档？";
    case "undo":
      return "撤销归档？";
    case "delete":
      return "删除归档规则？";
    default:
      return "";
  }
});

const confirmLines = computed<string[]>(() => {
  switch (pending.value) {
    case "execute": {
      const total = preview.value?.total ?? 0;
      const root = preview.value?.targetRoot ?? "";
      return [
        `将把 ${total} 张照片的文件移动到 ${root}（按拍摄年月分层）`,
        "移动前先预览核对；同名冲突会跳过，绝不覆盖",
        "原图字节不变，操作逐条记录，可在历史里整批撤销",
        "索引路径会同步更新，归档后仍可搜索到这些照片",
      ];
    }
    case "undo":
      return [
        "将把该批归档的文件移回原位置",
        "原位已被同名文件占用的会跳过，不覆盖",
        "索引路径同步还原，撤销后照片仍可搜索",
      ];
    case "delete":
      return ["仅删除规则定义，已执行的归档历史保留", "如需恢复文件请先在历史中撤销"];
    default:
      return [];
  }
});

const confirmText = computed(() => {
  switch (pending.value) {
    case "execute":
      return "归档";
    case "undo":
      return "撤销";
    case "delete":
      return "删除";
    default:
      return "确认";
  }
});

function onCancel() {
  pending.value = null;
}

async function onConfirm() {
  const act = pending.value;
  pending.value = null;
  if (!act) return;
  busy.value = true;
  errorMsg.value = "";
  resultMsg.value = "";
  progressText.value = "";
  try {
    if (act === "execute") {
      const r = await invoke<ArchiveExecResult>("archive_execute", {
        ruleId: selectedRuleId.value,
        confirm: true,
      });
      resultMsg.value = formatExecResult(r);
      preview.value = null;
    } else if (act === "undo") {
      const r = await invoke<ArchiveUndoResult>("archive_undo", {
        actionId: undoTargetId.value,
        confirm: true,
      });
      resultMsg.value = formatUndoResult(r);
    } else {
      await invoke("archive_rule_delete", { id: selectedRuleId.value, confirm: true });
      resultMsg.value = "规则已删除";
      selectedRuleId.value = "";
      preview.value = null;
    }
    await refresh();
  } catch (e) {
    // 后端冻结文案（CONTRACT §3）原样展示
    errorMsg.value = String(e);
  } finally {
    busy.value = false;
    progressText.value = "";
  }
}

async function runPreview() {
  if (!selectedRuleId.value) return;
  busy.value = true;
  errorMsg.value = "";
  resultMsg.value = "";
  try {
    preview.value = await invoke<ArchivePreview>("archive_preview", {
      ruleId: selectedRuleId.value,
    });
  } catch (e) {
    preview.value = null;
    errorMsg.value = String(e);
  } finally {
    busy.value = false;
  }
}

const previewSummary = computed(() =>
  preview.value ? formatPreviewSummary(preview.value.total, preview.value.targetRoot) : "",
);
/** 前端只渲染前 50 条（全量可能上千，DOM 上限红线）。 */
const previewRows = computed(() => preview.value?.items.slice(0, 50) ?? []);

function tagName(id: string): string {
  return tags.value.find((t) => t.id === id)?.name ?? id.slice(0, 8);
}
</script>

<template>
  <div class="fp-mask" @click.self="emit('close')">
    <div class="fp-panel ar-panel">
      <div class="fp-head">
        <h2>规则归档</h2>
        <button class="fp-close" title="关闭 (Esc)" @click="emit('close')">✕</button>
      </div>
      <p class="fp-hint">
        按时间/星级/标签定义规则，先预览再二次确认移动；操作逐条记录，可整批撤销。原图字节永不改变。
      </p>

      <!-- 规则区 -->
      <section class="ar-section">
        <div class="ar-row">
          <select v-model="selectedRuleId" class="ar-select" @change="preview = null">
            <option value="">— 选择规则 —</option>
            <option v-for="r in rules" :key="r.id" :value="r.id">{{ r.name }}</option>
          </select>
          <button class="ar-btn" :disabled="busy" @click="startCreate">新建</button>
          <button class="ar-btn" :disabled="!selectedRuleId || busy" @click="startEdit">编辑</button>
          <button class="ar-btn danger" :disabled="!selectedRuleId || busy" @click="askDelete">删除</button>
        </div>

        <div v-if="editing" class="ar-form">
          <label class="ar-field">
            <span>规则名</span>
            <input v-model="editing.name" type="text" placeholder="如：2023 年前旧照" />
          </label>
          <div class="ar-row">
            <label class="ar-field">
              <span>拍摄起（含）</span>
              <input v-model="editing.takenFrom" type="date" />
            </label>
            <label class="ar-field">
              <span>拍摄止（含）</span>
              <input v-model="editing.takenTo" type="date" />
            </label>
            <label class="ar-field">
              <span>星级 ≥</span>
              <select v-model.number="editing.minRating">
                <option :value="0">不限</option>
                <option v-for="n in 5" :key="n" :value="n">{{ n }}</option>
              </select>
            </label>
          </div>
          <label class="ar-field">
            <span>标签（可多选，命中任一即算）</span>
            <div class="ar-tags">
              <button
                v-for="t in tags"
                :key="t.id"
                type="button"
                class="ar-tag"
                :class="{ on: editing.tagIds.includes(t.id) }"
                @click="toggleTag(t.id)"
              >
                {{ t.name }}
              </button>
              <span v-if="tags.length === 0" class="ar-muted">暂无标签</span>
            </div>
          </label>
          <div class="ar-row">
            <label class="ar-field grow">
              <span>归档目标目录</span>
              <input v-model="editing.targetRoot" type="text" placeholder="选择移动到的目录" readonly />
            </label>
            <button class="ar-btn" type="button" @click="pickTargetRoot">选择…</button>
            <label class="ar-check">
              <input v-model="editing.byMonth" type="checkbox" />
              <span>按年月分层（YYYY/MM）</span>
            </label>
          </div>
          <div class="ar-row">
            <button class="ar-btn primary" :disabled="busy" @click="saveRule">保存规则</button>
            <button class="ar-btn" :disabled="busy" @click="cancelEdit">取消</button>
          </div>
        </div>
      </section>

      <!-- 预览与执行 -->
      <section class="ar-section">
        <div class="ar-row">
          <button
            class="ar-btn"
            :disabled="!selectedRuleId || busy || !!editing"
            @click="runPreview"
          >
            预览影响
          </button>
          <button
            class="ar-btn primary"
            :disabled="!selectedRuleId || busy || !!editing"
            @click="askExecute"
          >
            执行归档
          </button>
          <span v-if="preview" class="ar-muted">{{ previewSummary }}</span>
        </div>
        <p v-if="progressText" class="ar-progress">{{ progressText }}</p>
        <div v-if="previewRows.length" class="ar-table-wrap">
          <table class="ar-table">
            <thead>
              <tr><th>文件</th><th>原位置</th><th>目标位置</th></tr>
            </thead>
            <tbody>
              <tr v-for="it in previewRows" :key="it.fileId">
                <td>{{ it.fileName }}</td>
                <td class="path">{{ it.srcPath }}</td>
                <td class="path">{{ it.dstPath }}</td>
              </tr>
            </tbody>
          </table>
          <p v-if="preview && preview.total > 50" class="ar-muted">
            仅显示前 50 条，共 {{ preview.total }} 张
          </p>
        </div>
      </section>

      <!-- 历史与撤销 -->
      <section class="ar-section">
        <div class="ar-row"><b>归档历史</b></div>
        <div v-if="history.length === 0" class="ar-muted">暂无归档记录</div>
        <div v-for="a in history" :key="a.id" class="ar-action">
          <span class="ar-action-main">
            {{ a.ruleName }}
            <span class="ar-muted">{{ a.createdAt.replace("T", " ").slice(0, 19) }}</span>
          </span>
          <span class="ar-counts">移 {{ a.moved }} · 跳 {{ a.skipped }} · 败 {{ a.failed }}</span>
          <span v-if="a.undoneAt" class="ar-done">已撤销</span>
          <button
            v-else
            class="ar-btn"
            :disabled="busy || a.moved === 0"
            @click="askUndo(a.id)"
          >
            撤销
          </button>
        </div>
      </section>

      <p v-if="resultMsg" class="ar-result">{{ resultMsg }}</p>
      <p v-if="errorMsg" class="ar-error">{{ errorMsg }}</p>

      <div class="fp-foot">
        <button class="fp-done" @click="emit('close')">完成</button>
      </div>
    </div>

    <ConfirmDialog
      :open="pending !== null"
      :title="confirmTitle"
      :lines="confirmLines"
      :confirm-text="confirmText"
      @confirm="onConfirm"
      @cancel="onCancel"
    />
  </div>
</template>

<style scoped>
.fp-mask {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.45);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 60;
}
.fp-panel {
  width: min(720px, 94vw);
  max-height: 88vh;
  overflow: auto;
  background: var(--panel, #1d1f24);
  border: 1px solid var(--line, #33363d);
  border-radius: 12px;
  padding: 18px 20px;
  color: var(--text, #e8eaed);
}
.fp-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.fp-head h2 {
  margin: 0;
  font-size: 17px;
}
.fp-close {
  border: none;
  background: transparent;
  color: inherit;
  font-size: 16px;
  cursor: pointer;
  padding: 4px 8px;
}
.fp-hint {
  margin: 4px 0 12px;
  font-size: 12px;
  opacity: 0.7;
}
.ar-section {
  border: 1px solid var(--line, #33363d);
  border-radius: 8px;
  padding: 10px 12px;
  margin-bottom: 10px;
  background: var(--bg, #14161a);
}
.ar-row {
  display: flex;
  gap: 8px;
  align-items: center;
  flex-wrap: wrap;
}
.ar-row + .ar-row,
.ar-form {
  margin-top: 10px;
}
.ar-select {
  flex: 1;
  min-width: 160px;
  background: var(--panel, #1d1f24);
  color: inherit;
  border: 1px solid var(--line, #33363d);
  border-radius: 6px;
  padding: 7px 10px;
}
.ar-btn {
  border: 1px solid var(--line, #33363d);
  background: var(--panel, #1d1f24);
  color: inherit;
  border-radius: 6px;
  padding: 7px 14px;
  font-size: 13px;
  cursor: pointer;
}
.ar-btn:disabled {
  opacity: 0.5;
  cursor: default;
}
.ar-btn.primary {
  background: #2f6feb;
  border-color: #2f6feb;
  color: #fff;
}
.ar-btn.danger {
  color: #ff9c9c;
}
.ar-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 12px;
  opacity: 0.9;
}
.ar-field.grow {
  flex: 1;
  min-width: 220px;
}
.ar-field input,
.ar-field select {
  background: var(--panel, #1d1f24);
  color: inherit;
  border: 1px solid var(--line, #33363d);
  border-radius: 6px;
  padding: 7px 10px;
  font-size: 13px;
}
.ar-check {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
}
.ar-tags {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 4px;
}
.ar-tag {
  border: 1px solid var(--line, #33363d);
  background: var(--panel, #1d1f24);
  color: inherit;
  border-radius: 999px;
  padding: 4px 12px;
  font-size: 12px;
  cursor: pointer;
}
.ar-tag.on {
  background: #2f6feb;
  border-color: #2f6feb;
  color: #fff;
}
.ar-muted {
  font-size: 12px;
  opacity: 0.6;
}
.ar-progress {
  margin: 8px 0 0;
  font-size: 13px;
  color: #7ec8ff;
}
.ar-table-wrap {
  margin-top: 8px;
  max-height: 200px;
  overflow: auto;
}
.ar-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 12px;
}
.ar-table th,
.ar-table td {
  border-bottom: 1px solid var(--line, #33363d);
  text-align: left;
  padding: 5px 6px;
}
.ar-table .path {
  opacity: 0.7;
  max-width: 240px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ar-action {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 0;
  border-bottom: 1px solid var(--line, #33363d);
  font-size: 13px;
}
.ar-action-main {
  flex: 1;
}
.ar-counts {
  font-size: 12px;
  opacity: 0.75;
}
.ar-done {
  font-size: 12px;
  color: #7ee2a8;
}
.ar-result {
  margin: 6px 0 0;
  font-size: 13px;
  color: #7ee2a8;
}
.ar-error {
  margin: 6px 0 0;
  font-size: 13px;
  color: #ff9c9c;
}
.fp-foot {
  display: flex;
  justify-content: flex-end;
  margin-top: 14px;
  border-top: 1px solid var(--line, #33363d);
  padding-top: 12px;
}
.fp-done {
  border: 1px solid var(--line, #33363d);
  background: var(--bg, #14161a);
  color: inherit;
  border-radius: 6px;
  padding: 7px 16px;
  font-size: 13px;
  cursor: pointer;
}
</style>
