// P1-4 多维筛选纯逻辑（App.vue / FilterPanel.vue 共用）。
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
}

/** chips 的 key：固定 7 个条件键 + `tag:<id>`（单标签可单独移除）。 */
export type ChipKey =
  | "year"
  | "cameraMake"
  | "cameraModel"
  | "lensModel"
  | "colorBucket"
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

function clean(v: string | undefined): string | undefined {
  if (v === undefined) return undefined;
  const s = v.trim();
  return s === "" ? undefined : s;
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
    case "takenFrom":
      delete next.takenFrom;
      break;
    case "takenTo":
      delete next.takenTo;
      break;
  }
  return next;
}
