// P1-17 主色回填前端入口：契约类型唯一来源 + 纯逻辑（无 Tauri 依赖，可 node 直测）。
// 后端契约见 specs/dominant-color/CONTRACT.md v2；本文件对应 specs/color-backfill-ui/CONTRACT.md。

/** P1-3 CONTRACT §2：backfill_colors 的返回。 */
export interface ColorBackfillResult {
  processed: number;
  skipped: number;
  failed: number;
  cancelled: boolean;
  remaining: number;
}

/** P1-3 CONTRACT §2：color_report 的返回。 */
export interface ColorReport {
  total: number;
  withColor: number;
  remaining: number;
  byBucket: Record<string, number>;
}

/** cancel_color_backfill 的返回（serde_json: { cancelled: true }）。 */
export interface CancelResult {
  cancelled: boolean;
}

export const DEFAULT_LIMIT = 200;
export const MAX_LIMIT = 2000;

/** 8 个固定色桶（P1-3 CONTRACT §5：桶名是契约的一部分）。 */
export const COLOR_BUCKETS = [
  "red",
  "orange",
  "yellow",
  "green",
  "cyan",
  "blue",
  "purple",
  // 契约第 8 桶 = monochrome（dominant_color.rs BUCKETS / SPEC §2.1）；
  // 真机 TC-Z2（2026-12-07）曾误写 "gray"，导致黑白桶计数在面板丢失。
  "monochrome",
] as const;

/** 与后端「limit 必须在 1 到 2000 之间」同一口径；null/undefined 取缺省 200。 */
export function normalizeLimit(v: number | null | undefined): number | null {
  if (v === null || v === undefined) return DEFAULT_LIMIT;
  if (!Number.isInteger(v)) return null;
  if (v < 1 || v > MAX_LIMIT) return null;
  return v;
}

/** 已上色占比，防御异常数据（total<=0 或 withColor>total）。 */
export function coveragePct(r: ColorReport): number {
  if (!Number.isFinite(r.total) || r.total <= 0) return 0;
  if (!Number.isFinite(r.withColor) || r.withColor <= 0) return 0;
  return Math.min(100, Math.round((r.withColor / r.total) * 100));
}

/** 计数降序、同计数按名排；缺失色桶补 0，保证面板固定 8 行。 */
export function sortedBuckets(byBucket: Record<string, number>): [string, number][] {
  const rows = COLOR_BUCKETS.map(
    (b): [string, number] => [b, byBucket?.[b] ?? 0],
  );
  return rows.sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0], "zh-Hans-CN"));
}

/** 报告一行文案。 */
export function reportLine(r: ColorReport): string {
  if (!Number.isFinite(r.total) || r.total <= 0) return "暂无照片";
  return `已上色 ${r.withColor} / ${r.total}（剩余 ${r.remaining}）`;
}

/** 回填结果一行文案。 */
export function backfillLine(r: ColorBackfillResult): string {
  return `处理 ${r.processed} · 跳过 ${r.skipped} · 失败 ${r.failed} · 剩余 ${r.remaining}`;
}

/** 回填完成 / 已取消两种标题。 */
export function backfillTitle(r: ColorBackfillResult): string {
  return `${r.cancelled ? "已取消" : "回填完成"}：${backfillLine(r)}`;
}
