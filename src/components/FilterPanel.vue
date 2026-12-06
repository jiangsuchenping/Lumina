<script setup lang="ts">
import { computed, reactive, ref, watch } from "vue";
import {
  BUCKET_ZH,
  emptyDraft,
  type FilterDraft,
  type FilterOptions,
} from "../filterLogic";

// P1-4 多维筛选面板：条件控件即改即发 change，App 侧重置分页并调 filter_photos。
// 清空按钮把草稿归零 → change 空草稿 → App 恢复 list_photos_page + 年份尺（J7）。
const props = defineProps<{
  options: FilterOptions | null;
  initial: FilterDraft | null;
}>();
const emit = defineEmits<{
  (e: "change", draft: FilterDraft): void;
  (e: "close"): void;
}>();

const draft = reactive<FilterDraft>(
  props.initial
    ? { ...props.initial, tagIds: [...props.initial.tagIds] }
    : emptyDraft()
);
// 日期输入独立于草稿：打字过程中的半截值（"2023-03-"）不触发查询，
// 只在 change（选完/失焦）时提交（DESIGN §3.3）。
const dateFrom = ref(draft.takenFrom ?? "");
const dateTo = ref(draft.takenTo ?? "");

watch(draft, () => {
  emit("change", { ...draft, tagIds: [...draft.tagIds] });
});

function commitDates() {
  draft.takenFrom = dateFrom.value.trim() || undefined;
  draft.takenTo = dateTo.value.trim() || undefined;
}

function onYearChange(e: Event) {
  const v = (e.target as HTMLSelectElement).value;
  if (v) draft.year = Number(v);
  else delete draft.year;
}

// P1-11：星级下限控件。点同一颗再点一次 = 取消（回到「不限」）；
// 点第 N 颗 = 「≥N 星」。draft 是 reactive 对象，赋值/delete 都会触发上面的
// watch → change → App 侧改即发，不需要额外 emit（DESIGN §3.2）。
function toggleRating(n: number) {
  if (draft.minRating === n) delete draft.minRating;
  else draft.minRating = n;
}

function clearAll() {
  for (const k of Object.keys(draft)) {
    delete (draft as Record<string, unknown>)[k];
  }
  Object.assign(draft, emptyDraft());
  dateFrom.value = "";
  dateTo.value = "";
}

// 相机品牌收窄后，已选机型若不在新集合里则自动清掉（防死条件）
const makeOptions = computed(() => {
  const map = new Map<string, number>();
  for (const c of props.options?.cameras ?? []) {
    if (!c.make) continue;
    map.set(c.make, (map.get(c.make) ?? 0) + c.count);
  }
  return [...map.entries()].map(([make, count]) => ({ make, count }));
});
const modelOptions = computed(() => {
  const cams = props.options?.cameras ?? [];
  const scoped = draft.cameraMake
    ? cams.filter((c) => c.make === draft.cameraMake)
    : cams;
  const map = new Map<string, number>();
  for (const c of scoped) {
    if (!c.model) continue;
    map.set(c.model, (map.get(c.model) ?? 0) + c.count);
  }
  return [...map.entries()].map(([model, count]) => ({ model, count }));
});
watch(
  () => draft.cameraMake,
  () => {
    if (
      draft.cameraModel &&
      !modelOptions.value.some((m) => m.model === draft.cameraModel)
    ) {
      delete draft.cameraModel;
    }
  }
);

const bucketZh = BUCKET_ZH;
</script>

<template>
  <div class="fp-mask" @click.self="emit('close')">
    <div class="fp-panel">
      <div class="fp-head">
        <h2>多维筛选</h2>
        <button class="fp-close" title="关闭 (Esc)" @click="emit('close')">✕</button>
      </div>

      <p class="fp-hint">条件之间取「且」；标签多选内部为「或」。筛选时年份尺暂停使用。</p>

      <div class="fp-grid">
        <label class="fp-field">
          <span>年份</span>
          <select :value="draft.year ?? ''" @change="onYearChange">
            <option value="">全部</option>
            <option v-for="y in options?.years ?? []" :key="y.year" :value="String(y.year)">
              {{ y.year }}（{{ y.count }}）
            </option>
          </select>
        </label>

        <label class="fp-field">
          <span>相机品牌</span>
          <select v-model="draft.cameraMake">
            <option value="">全部</option>
            <option v-for="m in makeOptions" :key="m.make" :value="m.make">
              {{ m.make }}（{{ m.count }}）
            </option>
          </select>
        </label>

        <label class="fp-field">
          <span>机型</span>
          <select v-model="draft.cameraModel">
            <option value="">全部</option>
            <option v-for="m in modelOptions" :key="m.model" :value="m.model">
              {{ m.model }}（{{ m.count }}）
            </option>
          </select>
        </label>

        <label class="fp-field">
          <span>镜头</span>
          <select v-model="draft.lensModel">
            <option value="">全部</option>
            <option
              v-for="l in options?.lenses ?? []"
              :key="l.value"
              :value="l.value"
            >{{ l.value }}（{{ l.count }}）</option>
          </select>
        </label>

        <label class="fp-field">
          <span>主色</span>
          <select v-model="draft.colorBucket">
            <option value="">全部</option>
            <option
              v-for="b in options?.colorBuckets ?? []"
              :key="b.value"
              :value="b.value"
            >{{ bucketZh[b.value] ?? b.value }}（{{ b.count }}）</option>
          </select>
        </label>

        <div class="fp-field fp-date">
          <span>拍摄日期</span>
          <div class="fp-date-row">
            <input v-model="dateFrom" type="date" title="起始日期（含当天）" @change="commitDates" />
            <em>—</em>
            <input v-model="dateTo" type="date" title="结束日期（含当天）" @change="commitDates" />
          </div>
        </div>
      </div>

      <div class="fp-rating">
        <div class="fp-tags-title">星级下限</div>
        <div class="fp-stars">
          <button
            v-for="n in 5"
            :key="n"
            class="fp-star"
            :class="{ on: (draft.minRating ?? 0) >= n }"
            :title="draft.minRating === n ? `${n} 星以上（再点取消）` : `${n} 星以上`"
            :aria-pressed="draft.minRating === n"
            @click="toggleRating(n)"
          >★</button>
          <span class="fp-star-hint">{{ draft.minRating ? `≥${draft.minRating} 星` : "不限" }}</span>
        </div>
      </div>

      <div class="fp-tags">
        <div class="fp-tags-title">标签（多选）</div>
        <label
          v-for="t in options?.tags ?? []"
          :key="t.value"
          class="fp-tag"
          :title="`${t.label} · ${t.count} 张`"
        >
          <input v-model="draft.tagIds" type="checkbox" :value="t.value" />
          <span>{{ t.label }}</span>
          <span class="fp-count">{{ t.count }}</span>
        </label>
        <p v-if="options && options.tags.length === 0" class="fp-empty">暂无带标签的照片</p>
        <p v-if="!options" class="fp-empty">选项加载中…</p>
      </div>

      <div class="fp-foot">
        <button class="fp-clear" @click="clearAll">清空筛选</button>
        <button class="fp-done" @click="emit('close')">完成</button>
      </div>
    </div>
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
  width: min(680px, 92vw);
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
.fp-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
  gap: 10px 14px;
}
.fp-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 12px;
}
.fp-field select,
.fp-field input[type="date"] {
  background: var(--bg, #14161a);
  color: inherit;
  border: 1px solid var(--line, #33363d);
  border-radius: 6px;
  padding: 6px 8px;
  font-size: 13px;
}
.fp-date-row {
  display: flex;
  align-items: center;
  gap: 6px;
}
.fp-date-row em {
  font-style: normal;
  opacity: 0.6;
}
/* P1-11：星级下限控件，视觉与 P1-10 查看器星级一致（金色实心 = 生效） */
.fp-rating {
  margin-top: 14px;
  border-top: 1px solid var(--line, #33363d);
  padding-top: 10px;
}
.fp-stars {
  display: flex;
  align-items: center;
  gap: 2px;
}
.fp-star {
  border: none;
  background: transparent;
  color: rgba(255, 255, 255, 0.28);
  font-size: 20px;
  line-height: 1;
  padding: 0 1px;
  cursor: pointer;
  transition: color 0.12s, transform 0.12s;
}
.fp-star.on {
  color: #f5b301;
}
.fp-star:hover {
  transform: scale(1.15);
}
.fp-star-hint {
  margin-left: 8px;
  font-size: 12px;
  opacity: 0.7;
}
.fp-tags {
  margin-top: 14px;
  border-top: 1px solid var(--line, #33363d);
  padding-top: 10px;
}
.fp-tags-title {
  font-size: 12px;
  opacity: 0.75;
  margin-bottom: 6px;
}
.fp-tag {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  margin: 0 10px 6px 0;
  font-size: 13px;
  cursor: pointer;
}
.fp-count {
  font-size: 11px;
  opacity: 0.6;
}
.fp-empty {
  font-size: 12px;
  opacity: 0.6;
  margin: 4px 0;
}
.fp-foot {
  display: flex;
  justify-content: flex-end;
  gap: 10px;
  margin-top: 14px;
}
.fp-clear,
.fp-done {
  border: 1px solid var(--line, #33363d);
  background: var(--bg, #14161a);
  color: inherit;
  border-radius: 6px;
  padding: 7px 16px;
  font-size: 13px;
  cursor: pointer;
}
.fp-clear:hover {
  border-color: #b45353;
  color: #ff9c9c;
}
.fp-done {
  background: #2f6feb;
  border-color: #2f6feb;
  color: #fff;
}
</style>
