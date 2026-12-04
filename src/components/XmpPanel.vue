<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import ConfirmDialog from "./ConfirmDialog.vue";

// —— P1-8 XMP sidecar 写回面板（CONTRACT §1/§2，键名由 contract.test.mjs 钉死）——
// 红线：开启 / 写回 / 导入全部走 ConfirmDialog 二次确认；取消、Esc、点遮罩零调用。
// photoIds 一律省略 = 后端处理全部可见照片（CONTRACT §1）。
export interface XmpStatus {
  enabled: boolean;
  sidecarCount: number;
  lastSyncedAt: string | null;
}
export interface XmpWriteResult {
  written: number;
  skipped: number;
  failed: number;
}
export interface XmpImportResult {
  tagsImported: number;
  ratingsImported: number;
  skipped: number;
  failed: number;
}

const props = defineProps<{ photoCount: number }>();
const emit = defineEmits<{ (e: "close"): void }>();

const status = ref<XmpStatus | null>(null);
const busy = ref(false);
const errorMsg = ref("");
const resultMsg = ref("");

/** 待确认动作：只有 confirm 回调才会以 confirm=true 调用后端（冻结门槛）。 */
type PendingConfirm = "enable" | "disable" | "write" | "import";
const pending = ref<PendingConfirm | null>(null);

async function refresh() {
  try {
    status.value = await invoke<XmpStatus>("xmp_status");
    errorMsg.value = "";
  } catch (e) {
    errorMsg.value = String(e);
  }
}
onMounted(refresh);

/** 开关点击 → 按当前状态决定是开启还是停用，交确认框决定。 */
function toggleEnabled() {
  if (busy.value || !status.value) return;
  pending.value = status.value.enabled ? "disable" : "enable";
}

const lastSyncedText = computed(() => {
  const raw = status.value?.lastSyncedAt;
  if (!raw) return "从未";
  return raw.replace("T", " ").replace(/\.\d+Z$/, "Z");
});

const confirmTitle = computed(() => {
  switch (pending.value) {
    case "enable":
      return "启用 XMP 写回？";
    case "disable":
      return "停用 XMP 写回？";
    case "write":
      return "写回 XMP？";
    case "import":
      return "导入 XMP？";
    default:
      return "";
  }
});

const confirmLines = computed<string[]>(() => {
  switch (pending.value) {
    case "enable":
      return [
        "写回时会在原图旁生成 <原图文件名>.xmp sidecar 文件",
        "原图本身只读：绝不修改、移动或删除",
        "默认关闭，可随时停用",
      ];
    case "disable":
      return [
        "停用后不再写入任何 sidecar",
        "已生成的 sidecar 与备份保留在磁盘上，不会被删除",
        "索引库数据不受影响",
      ];
    case "write":
      return [
        `将为全部 ${props.photoCount} 张可见照片写回标签与星级`,
        "本操作新增 sidecar 与备份文件到原图旁边",
        "已有 sidecar 会先生成备份（.bak-时间戳）再覆盖",
        "原图本身绝不修改、移动或删除",
      ];
    case "import":
      return [
        "从 sidecar 读取标签（dc:subject）与星级（xmp:Rating）写入索引库",
        "已存在的标签不会重复导入（幂等）",
        "只改索引库，不碰原图与 sidecar",
      ];
    default:
      return [];
  }
});

const confirmText = computed(() => {
  switch (pending.value) {
    case "enable":
      return "启用";
    case "disable":
      return "停用";
    case "write":
      return "写回";
    case "import":
      return "导入";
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
  try {
    if (act === "enable" || act === "disable") {
      await invoke("xmp_set_enabled", { enabled: act === "enable", confirm: true });
      await refresh();
      resultMsg.value =
        act === "enable" ? "XMP 写回已启用" : "XMP 写回已停用（已有 sidecar 保留）";
    } else if (act === "write") {
      // photoIds 省略 = 全部可见照片（CONTRACT §1）
      const r = await invoke<XmpWriteResult>("xmp_write", { confirm: true });
      resultMsg.value = `写回完成：成功 ${r.written} · 跳过 ${r.skipped} · 失败 ${r.failed}`;
      await refresh();
    } else {
      const r = await invoke<XmpImportResult>("xmp_import", { confirm: true });
      resultMsg.value =
        `导入完成：标签 ${r.tagsImported} · 星级 ${r.ratingsImported}` +
        ` · 跳过 ${r.skipped} · 失败 ${r.failed}`;
      await refresh();
    }
  } catch (e) {
    // 后端冻结文案（CONTRACT §3）原样展示
    errorMsg.value = String(e);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <div class="fp-mask" @click.self="emit('close')">
    <div class="fp-panel">
      <div class="fp-head">
        <h2>XMP sidecar 写回</h2>
        <button class="fp-close" title="关闭 (Esc)" @click="emit('close')">✕</button>
      </div>

      <p class="fp-hint">
        把索引库里的标签与星级写成原图旁的 <b>.xmp</b> sidecar，供其他软件读取。
        原图只读，默认关闭。
      </p>

      <!-- 状态：开关（走二次确认）+ 计数 -->
      <div class="xmp-status">
        <label class="xmp-toggle" title="开启后写回/导入按钮才真正生效">
          <input
            type="checkbox"
            :checked="status?.enabled ?? false"
            :disabled="!status || busy"
            @change="toggleEnabled"
          />
          <span>启用 XMP 写回</span>
        </label>
        <div class="xmp-meta">
          <span>已写回 <b>{{ status?.sidecarCount ?? "—" }}</b> 张</span>
          <span>最近同步：{{ lastSyncedText }}</span>
        </div>
      </div>
      <p v-if="status && !status.enabled" class="xmp-off">
        当前未开启：写回 / 导入需先启用并二次确认。
      </p>

      <!-- 操作：写回 / 导入（各自独立二次确认；photoIds 省略=全部） -->
      <div class="xmp-actions">
        <button class="xmp-btn primary" :disabled="busy" @click="pending = 'write'">
          写回全部照片
        </button>
        <button class="xmp-btn" :disabled="busy" @click="pending = 'import'">
          从 sidecar 导入
        </button>
      </div>
      <p class="xmp-scope">
        范围：全部 {{ photoCount }} 张可见照片（原图旁新增 sidecar 与备份）
      </p>

      <p v-if="resultMsg" class="xmp-result">{{ resultMsg }}</p>
      <p v-if="errorMsg" class="xmp-error">{{ errorMsg }}</p>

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
  width: min(560px, 92vw);
  max-height: 86vh;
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
  margin-bottom: 4px;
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
.xmp-status {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 12px;
  border: 1px solid var(--line, #33363d);
  border-radius: 8px;
  background: var(--bg, #14161a);
}
.xmp-toggle {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 14px;
  cursor: pointer;
}
.xmp-toggle input {
  width: 16px;
  height: 16px;
}
.xmp-meta {
  display: flex;
  gap: 16px;
  font-size: 12px;
  opacity: 0.75;
}
.xmp-meta b {
  color: var(--text, #e8eaed);
}
.xmp-off {
  margin: 6px 0 0;
  font-size: 12px;
  color: #d9a441;
}
.xmp-actions {
  display: flex;
  gap: 10px;
  margin-top: 14px;
}
.xmp-btn {
  border: 1px solid var(--line, #33363d);
  background: var(--bg, #14161a);
  color: inherit;
  border-radius: 6px;
  padding: 8px 16px;
  font-size: 13px;
  cursor: pointer;
}
.xmp-btn:disabled {
  opacity: 0.5;
  cursor: default;
}
.xmp-btn.primary {
  background: #2f6feb;
  border-color: #2f6feb;
  color: #fff;
}
.xmp-btn.primary:disabled {
  background: #2f6feb;
}
.xmp-scope {
  margin: 8px 0 0;
  font-size: 12px;
  opacity: 0.6;
}
.xmp-result {
  margin: 10px 0 0;
  font-size: 13px;
  color: #7ee2a8;
}
.xmp-error {
  margin: 10px 0 0;
  font-size: 13px;
  color: #ff9c9c;
}
.fp-foot {
  display: flex;
  justify-content: flex-end;
  gap: 10px;
  margin-top: 16px;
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
