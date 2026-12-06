// P1-4 多维筛选纯逻辑（App.vue / FilterPanel.vue 共用）。
// P1-11 扩展：新增可选 `minRating`（星级下限 1–5，语义 `p.rating >= N`）。
// 测试：node --experimental-strip-types tests/filterLogic.test.mjs
//
// 这里同时是契约类型 FilterInput / FilterOptions 的 TS 真值来源，
// contract.test.mjs 会把它与 Rust 侧 serde 快照逐字对齐（CONTRACT §2）。

/** 筛选入参（契约 §2）。limit/offset 由调用方按分页补上。 */
export interface FilterInput {
  year?: number;
  cameraMake?: string;
  cameraModel?: string;
  lensModel?: string;
  colorBucket?: string;
  tagIds?: string[];
  takenFrom?: string;
  takenTo?: string;
  /** P1-11：星级下限 1–5；缺省 = 不限（0 也视为不限，由后端归一）。 */
  minRating?: number;
  limit: number;
  offset: number;
}

/** 筛选面板选项（契约 §2）。 */
export interface FilterOptions {
  years: { year: number; count: number }[];
  cameras: { make: string | null; model: string | null; count: number }[];
  lenses: { value: string; count: number }[];
  colorBuckets: { value: string; count: number }[];
  tags: { value: string; label: string; count: number }[];
}

/** 面板草稿：只有条件，没有分页字段。 */
export interface FilterDraft {
  year?: number;
  cameraMake?: string;
  cameraModel?: string;
  lensModel?: string;
  colorBucket?: string;
  tagIds: string[];
  takenFrom?: string;
  takenTo?: string;
  /** P1-11：星级下限 1–5（面板只产生 1–5，不产生 0）。 */
  minRating?: number;
}

/** chips 的 key：固定 8 个条件键 + `tag:<id>`（单标签可单独移除）。 */
export type ChipKey =
  | "year"
  | "cameraMake"
  | "cameraModel"
  | "lensModel"
  | "colorBucket"
  | "minRating"
  | "takenFrom"
  | "takenTo"
  | `tag:${string}`;

export interface FilterChip {
  key: ChipKey;
  label: string;
}

/** 色桶中文名（与 dominant_color 的 8 桶一致）。 */
export const BUCKET_ZH: Record<string, string> = {
  red: "红",
  orange: "橙",
  yellow: "黄",
  green: "绿",
  cyan: "青",
  blue: "蓝",
  purple: "紫",
  monochrome: "黑白",
};

/** 星级下限上限（与 P1-10 的 MAX_RATING 一致；这里不复用是为了让 filterLogic 零依赖）。 */
export const MAX_MIN_RATING = 5;

function clean(v: string | undefined): string | undefined {
  if (v === undefined) return undefined;
  const s = v.trim();
  return s === "" ? undefined : s;
}

/**
 * 星级下限是否有效：只接受 1..=5 的整数。
 * 0 / 越界 / 小数 / NaN 一律视为「没设条件」，避免把 0 传给后端后语义歧义
 * （后端虽然会把 0 归一为不限，但前端不该依赖那层宽容）。
 */
function validMinRating(v: number | undefined): number | undefined {
  if (typeof v !== "number" || !Number.isInteger(v)) return undefined;
  return v >= 1 && v <= MAX_MIN_RATING ? v : undefined;
}

/** 空草稿（清空筛选）。 */
export function emptyDraft(): FilterDraft {
  return { tagIds: [] };
}

/** 草稿 → 契约入参：trim、空串丢弃、tagIds 去重（与后端 normalize 一致）。 */
export function buildFilterInput(
  draft: FilterDraft,
  limit: number,
  offset: number
): FilterInput {
  const out: FilterInput = { limit, offset };
  if (typeof draft.year === "number" && !Number.isNaN(draft.year)) out.year = draft.year;
  const make = clean(draft.cameraMake);
  if (make) out.cameraMake = make;
  const model = clean(draft.cameraModel);
  if (model) out.cameraModel = model;
  const lens = clean(draft.lensModel);
  if (lens) out.lensModel = lens;
  const bucket = clean(draft.colorBucket);
  if (bucket) out.colorBucket = bucket;
  const minRating = validMinRating(draft.minRating);
  if (minRating !== undefined) out.minRating = minRating;
  const from = clean(draft.takenFrom);
  if (from) out.takenFrom = from;
  const to = clean(draft.takenTo);
  if (to) out.takenTo = to;
  const tags = [...new Set(draft.tagIds ?? [])].sort();
  if (tags.length > 0) out.tagIds = tags;
  return out;
}

/** 是否处于筛选态（决定年份尺禁用 / chips 显示 / 走 filter_photos）。 */
export function isFilterActive(draft: FilterDraft | null | undefined): boolean {
  if (!draft) return false;
  return (
    typeof draft.year === "number" ||
    !!clean(draft.cameraMake) ||
    !!clean(draft.cameraModel) ||
    !!clean(draft.lensModel) ||
    !!clean(draft.colorBucket) ||
    validMinRating(draft.minRating) !== undefined ||
    !!clean(draft.takenFrom) ||
    !!clean(draft.takenTo) ||
    (draft.tagIds ?? []).length > 0
  );
}

/** 生效条件 → chips（中文标签；标签用 tagNames 映射成显示名，缺失回退 id）。 */
export function filterChips(
  draft: FilterDraft,
  tagNames: Record<string, string> = {}
): FilterChip[] {
  const chips: FilterChip[] = [];
  if (typeof draft.year === "number") chips.push({ key: "year", label: `${draft.year} 年` });
  const make = clean(draft.cameraMake);
  if (make) chips.push({ key: "cameraMake", label: `相机 ${make}` });
  const model = clean(draft.cameraModel);
  if (model) chips.push({ key: "cameraModel", label: `机型 ${model}` });
  const lens = clean(draft.lensModel);
  if (lens) chips.push({ key: "lensModel", label: `镜头 ${lens}` });
  const bucket = clean(draft.colorBucket);
  if (bucket) chips.push({ key: "colorBucket", label: `色 ${BUCKET_ZH[bucket] ?? bucket}` });
  const minRating = validMinRating(draft.minRating);
  if (minRating !== undefined) {
    chips.push({ key: "minRating", label: `≥${minRating} 星` });
  }
  for (const id of [...new Set(draft.tagIds ?? [])].sort()) {
    chips.push({ key: `tag:${id}`, label: `标签 ${tagNames[id] ?? id}` });
  }
  const from = clean(draft.takenFrom);
  if (from) chips.push({ key: "takenFrom", label: `起 ${from}` });
  const to = clean(draft.takenTo);
  if (to) chips.push({ key: "takenTo", label: `止 ${to}` });
  return chips;
}

/** 移除单个筛选条件（chip 上的 ✕）；返回新草稿，不改原对象。 */
export function stripChip(draft: FilterDraft, key: string): FilterDraft {
  const next: FilterDraft = { ...draft, tagIds: [...(draft.tagIds ?? [])] };
  if (key.startsWith("tag:")) {
    const id = key.slice(4);
    next.tagIds = next.tagIds.filter((t) => t !== id);
    return next;
  }
  switch (key) {
    case "year":
      delete next.year;
      break;
    case "cameraMake":
      delete next.cameraMake;
      break;
    case "cameraModel":
      delete next.cameraModel;
      break;
    case "lensModel":
      delete next.lensModel;
      break;
    case "colorBucket":
      delete next.colorBucket;
      break;
    case "minRating":
      delete next.minRating;
      break;
    case "takenFrom":
      delete next.takenFrom;
      break;
    case "takenTo":
      delete next.takenTo;
      break;
  }
  return next;
}
