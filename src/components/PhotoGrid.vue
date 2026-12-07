<script setup lang="ts">
/**
 * P0-4 行级虚拟化网格（DESIGN §2）。
 *
 * 只负责"浏览模式"的网格渲染：容器测量 → 列数/行高计算 → 可见行 ±buffer 渲染 +
 * 绝对定位。卡片高度由 CSS 变量 --card-h 唯一决定，JS 从 getComputedStyle 读同一份值，
 * 两侧同一真相（DESIGN §0.2）。搜索模式不用本组件（DESIGN §0.1）。
 *
 * 数据源：photos[i] 存在就渲染卡片，缺失渲染骨架（分页数据未到时的占位）。
 * total 可大于 photos.length（还没加载的页撑出滚动条高度）。
 */
import { computed, onMounted, onBeforeUnmount, ref, watch, nextTick } from "vue";
import { openPhotoMenu } from "../photoContextMenu";
import { logFrontend } from "../frontendLog";
import { ratingBadge } from "../ratingLogic";
// P1-14：几何计算交给纯函数，node:test 直接覆盖 D1/D4 判定。
import {
  gridColumns,
  gridRowHeight,
  gridTotalRows,
  gridTotalHeight,
  visibleRowRange,
  scrollTopForIndex,
  type GridLayout,
} from "../virtualGridLogic";

export interface Photo {
  id: string; name: string; takenAt: string;
  width: number; height: number;
  thumbPath: string; filePath: string;
  /** P1-12：0–5，0 = 未评分（后端 COALESCE 归一） */
  rating: number;
  score?: number;
}

const props = defineProps<{
  // 按全库序号取照片；未加载（分页缺失）返回 undefined → 渲染骨架占位
  getAt: (index: number) => Photo | undefined;
  thumbUrls: Record<string, string>;
  // 全库总数（可远大于已加载数据量，未加载页也撑出滚动条高度）
  total: number;
}>();

const emit = defineEmits<{
  (e: "select", photo: Photo): void;
  // 可见行 ±buffer 覆盖的全库序号范围（含），供 App 换算成要加载的页
  (e: "range", r: { from: number; to: number }): void;
}>();

// 滚动容器
const scroller = ref<HTMLElement | null>(null);
// 视口高度
const viewportH = ref(600);
// 容器内宽（不含 padding）
const contentW = ref(1000);

// 从 CSS 变量读同一份布局参数（DESIGN §0.2）
const cardH = ref(172);
const gap = ref(12);
const padX = ref(24);
const minW = ref(160);

function readLayoutVars() {
  const el = scroller.value;
  if (!el) return;
  const s = getComputedStyle(el);
  const h = parseFloat(s.getPropertyValue("--card-h"));
  const g = parseFloat(s.getPropertyValue("--gap"));
  const p = parseFloat(s.getPropertyValue("--pad-x"));
  const m = parseFloat(s.getPropertyValue("--min-w"));
  if (!Number.isNaN(h)) cardH.value = h;
  if (!Number.isNaN(g)) gap.value = g;
  if (!Number.isNaN(p)) padX.value = p;
  if (!Number.isNaN(m)) minW.value = m;
}

const total = computed(() => props.total);
// P1-14：CSS 变量仍是唯一数据源，纯函数只负责计算（与 node 测试共用同一实现）。
const layout = computed<GridLayout>(() => ({
  cardH: cardH.value,
  gap: gap.value,
  padX: padX.value,
  minW: minW.value,
}));
const rowHeight = computed(() => gridRowHeight(layout.value));
const columns = computed(() => gridColumns(contentW.value, layout.value));
const totalRows = computed(() => gridTotalRows(total.value, columns.value));
// 占位总高：totalRows * rowHeight - gap（最后一行不留 gap）
const totalHeight = computed(() => gridTotalHeight(totalRows.value, layout.value));

// 滚动位置
const scrollTop = ref(0);
// 渲染窗口：±BUFFER 行
const BUFFER = 2;
const rowRange = computed(() =>
  visibleRowRange(scrollTop.value, viewportH.value, totalRows.value, layout.value, BUFFER)
);
const firstRow = computed(() => rowRange.value.firstRow);
const lastRow = computed(() => rowRange.value.lastRow);

// 当前要渲染的行号列表
interface RowSlot { row: number; index: number; items: (Photo | null)[]; }
const renderRows = computed<RowSlot[]>(() => {
  const rows: RowSlot[] = [];
  for (let r = firstRow.value; r <= lastRow.value; r++) {
    const items: (Photo | null)[] = [];
    for (let c = 0; c < columns.value; c++) {
      const i = r * columns.value + c;
      items.push(i < total.value ? (props.getAt(i) ?? null) : null);
    }
    rows.push({ row: r, index: r * columns.value, items });
  }
  return rows;
});

function onScroll() {
  if (scroller.value) scrollTop.value = scroller.value.scrollTop;
}

// ResizeObserver 去抖 100ms（SPEC §10：列数在缩放时抖动）
let ro: ResizeObserver | null = null;
let debounce: number | undefined;
function measure() {
  const el = scroller.value;
  if (!el) return;
  const w = el.clientWidth;
  viewportH.value = el.clientHeight;
  contentW.value = Math.max(0, w - 2 * padX.value);
  logFrontend(
    "debug",
    `[PhotoGrid] measure client=${w}x${el.clientHeight} contentW=${contentW.value}`,
    "grid",
  );
}
function observe() {
  const el = scroller.value;
  if (!el || typeof ResizeObserver === "undefined") { measure(); return; }
  ro = new ResizeObserver(() => {
    window.clearTimeout(debounce);
    debounce = window.setTimeout(() => { readLayoutVars(); measure(); }, 100);
  });
  ro.observe(el);
  readLayoutVars();
  measure();
}

// 运行时自检（DESIGN §0.2 / T3.3）：首张卡片实测高度与 --card-h 差 >1px 就警告
let selfChecked = false;
async function selfCheck() {
  await nextTick();
  const el = scroller.value;
  if (!el) return;
  const card = el.querySelector<HTMLElement>(".pg-card");
  if (!card) return;
  const real = card.getBoundingClientRect().height;
  if (Math.abs(real - cardH.value) > 1) {
    console.warn(
      `[PhotoGrid] 卡片实测高 ${real}px 与 CSS 变量 --card-h ${cardH.value}px 相差 >1px，` +
      `改 CSS 记得同步变量，否则虚拟化会累计偏移`,
    );
  }
  selfChecked = true;
}

onMounted(() => { observe(); selfCheck(); });
watch(() => [cardH.value, total.value], () => { if (selfChecked) selfCheck(); });
// 可见行窗口变化 → 通知父组件该加载哪些页
watch(renderRows, (rows) => {
  if (rows.length === 0) return;
  emit("range", {
    from: rows[0].index,
    to: rows[rows.length - 1].index + rows[rows.length - 1].items.length - 1,
  });
}, { immediate: true }); // 首屏就要报可见范围：否则已缓存的页不会触发缩略图预取
onBeforeUnmount(() => {
  ro?.disconnect();
  window.clearTimeout(debounce);
});

// 对外暴露调试方法（仅 dev 构建；TESTPLAN TC-D3 __debugCacheSize）
defineExpose({
  columns: () => columns.value,
  totalRows: () => totalRows.value,
  totalHeight: () => totalHeight.value,
  // P0-6 V9：监听更新时判断"是否停在列表顶部"，据此决定是否刷新第一页
  scrollTop: () => scrollTop.value,
  // 年份尺跳转：滚到第 index 张所在的行首（DESIGN §5.2，floor(offset/columns)*rowHeight）
  scrollToIndex(index: number) {
    if (scroller.value) scroller.value.scrollTop = scrollTopForIndex(index, columns.value, layout.value);
  },
});</script>

<template>
  <div
    ref="scroller"
    class="photo-grid"
    @scroll.passive="onScroll"
  >
    <div class="pg-spacer" :style="{ height: totalHeight + 'px' }">
      <div
        v-for="rs in renderRows"
        :key="rs.row"
        class="pg-row"
        :style="{
          top: rs.row * rowHeight + 'px',
          gridTemplateColumns: `repeat(${columns}, 1fr)`,
        }"
      >
        <template v-for="(p, ci) in rs.items" :key="ci">
          <!-- 已加载：正常卡片 -->
          <div
            v-if="p"
            class="card pg-card"
            :title="p.filePath"
            @click="emit('select', p)"
            @contextmenu="openPhotoMenu($event, { photoId: p.id, path: p.filePath, label: p.name })"
          >
            <div class="thumb-wrap">
              <img v-if="thumbUrls[p.id]" :src="thumbUrls[p.id]" :alt="p.name" />
              <div v-else class="thumb-placeholder">
                {{ p.width ? `${p.width}×${p.height}` : "暂无缩略图" }}
              </div>
              <!-- P1-12：星级角标（0 星不渲染；pointer-events:none，不拦卡片点击） -->
              <span v-if="ratingBadge(p.rating)" class="rating-badge" aria-hidden="true">{{ ratingBadge(p.rating) }}</span>
            </div>
            <div class="card-meta">
              <span class="card-name">{{ p.name || '未命名' }}</span>
              <span class="card-date">{{ p.takenAt?.slice(0, 10) }}</span>
            </div>
          </div>
          <!-- 未加载：骨架占位（分页数据未到，不阻塞滚动） -->
          <div v-else class="card pg-card pg-skeleton" aria-hidden="true">
            <div class="thumb-wrap pg-skel-thumb"></div>
            <div class="card-meta">
              <span class="skel-line"></span>
              <span class="skel-line skel-line-sm"></span>
            </div>
          </div>
        </template>
      </div>
    </div>
  </div>
</template>

<style>
/* P0-4 虚拟网格布局变量 —— JS 从 getComputedStyle 读同一份值（DESIGN §0.2 唯一真相）。
   改这里务必保持一致；卡片高度被写死成变量，虚拟化才不会累计偏移。
   --card-h = 缩略图 120 + 元信息(padding 8*2 + 两行 12/11 + gap 2) 取整 ≈ 172 */
.photo-grid {
  --card-h: 172px;
  --gap: 12px;
  --pad-x: 24px;
  --min-w: 160px;
  flex: 1; min-height: 0; overflow-y: auto;
  position: relative;
  scroll-behavior: auto;
}
.pg-spacer {
  position: relative;
  padding: 0 var(--pad-x);
}
.pg-row {
  position: absolute;
  left: var(--pad-x); right: var(--pad-x);
  display: grid;
  gap: var(--gap);
  height: var(--card-h);
}
/* 定位文件统一走右键菜单，卡片不再放悬浮按钮 */
/* 卡片在虚拟网格里固定高度（搜索模式原 .grid 的卡片仍走 App 样式） */
.photo-grid .card {
  height: var(--card-h);
}
/* 骨架占位：灰块，缩略图区略深，元信息两行短条 */
.photo-grid .pg-skeleton {
  cursor: default;
}
.pg-skel-thumb {
  background: linear-gradient(90deg, var(--line-soft) 25%, var(--subtle) 37%, var(--line-soft) 63%);
  background-size: 400% 100%;
  animation: pg-shimmer 1.2s ease infinite;
}
.skel-line {
  display: block; height: 8px; border-radius: 4px;
  background: var(--line); margin-top: 6px;
}
.skel-line-sm { width: 60%; height: 7px; }
@keyframes pg-shimmer {
  0% { background-position: 100% 0; }
  100% { background-position: 0 0; }
}
</style>
