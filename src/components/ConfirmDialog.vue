<script setup lang="ts">
/**
 * 通用二次确认弹窗。
 *
 * 项目红线（用户明确）：「所有隐私信息的启用，涉及数据丢失的操作，都需要进行二次确认」。
 * 本组件是这条红线在前端的落地载体：
 * - 确认按钮显式化，不存在"点一下即生效"的路径；
 * - Esc、点击遮罩、取消按钮 **一律视为未确认**，只触发 cancel，不改变任何状态；
 * - 文案由调用方传入，必须写清"会发生什么、存什么、删什么"。
 */
import { onMounted, onBeforeUnmount } from "vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    title: string;
    /** 逐条说明，渲染为要点列表 */
    lines?: string[];
    confirmText?: string;
    cancelText?: string;
    /** 危险操作（删除数据）用红色主按钮 */
    danger?: boolean;
  }>(),
  {
    lines: () => [],
    confirmText: "确认",
    cancelText: "取消",
    danger: false,
  },
);

const emit = defineEmits<{
  (e: "confirm"): void;
  (e: "cancel"): void;
}>();

function onKeydown(e: KeyboardEvent) {
  // Esc = 未确认
  if (e.key === "Escape" && props.open) emit("cancel");
}

onMounted(() => window.addEventListener("keydown", onKeydown));
onBeforeUnmount(() => window.removeEventListener("keydown", onKeydown));
</script>

<template>
  <div v-if="open" class="modal-backdrop" @click.self="emit('cancel')">
    <div class="modal" role="dialog" aria-modal="true">
      <h3 class="modal-title">{{ title }}</h3>
      <ul v-if="lines.length" class="modal-lines">
        <li v-for="(line, i) in lines" :key="i">{{ line }}</li>
      </ul>
      <div class="modal-actions">
        <button class="modal-btn cancel" @click="emit('cancel')">{{ cancelText }}</button>
        <button :class="['modal-btn', 'confirm', { danger }]" @click="emit('confirm')">
          {{ confirmText }}
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.modal-backdrop {
  position: fixed;
  inset: 0;
  background: var(--scrim);
  display: grid;
  place-items: center;
  z-index: 1000;
}
.modal {
  width: min(520px, calc(100vw - 48px));
  background: var(--panel);
  border-radius: 10px;
  padding: 22px 24px 18px;
  box-shadow: var(--shadow-pop);
}
.modal-title {
  margin: 0 0 12px;
  font-size: 15px;
  color: var(--text);
}
.modal-lines {
  margin: 0 0 18px;
  padding-left: 18px;
  font-size: 13px;
  line-height: 1.75;
  color: var(--muted);
}
.modal-lines li { margin-bottom: 4px; }
.modal-actions {
  display: flex;
  justify-content: flex-end;
  gap: 10px;
}
.modal-btn {
  border-radius: 6px;
  padding: 8px 18px;
  font-size: 13px;
  cursor: pointer;
  border: 1px solid var(--line-strong);
  background: var(--panel);
  color: var(--muted);
}
.modal-btn.cancel:hover { background: var(--subtle); }
.modal-btn.confirm {
  background: var(--accent-hover);
  border-color: var(--accent);
  color: var(--on-solid);
  font-weight: 600;
}
.modal-btn.confirm:hover { background: var(--accent-pressed); }
.modal-btn.confirm.danger {
  background: var(--danger);
  border-color: var(--danger);
}
.modal-btn.confirm.danger:hover { background: var(--danger-hover); }
</style>
