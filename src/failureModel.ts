/**
 * 失败面板的纯判定逻辑（P1-15）。
 *
 * 这些文案与计数原本嵌在 JobFailures.vue 的 <script setup> 与 App.vue 的模板里，
 * node 无法 import .vue，导致 P0-2 的 TC-B2（徽标「失败 N」、面板文案）
 * 只能靠 CDP 人眼检查。抽成无 Vue 依赖的 .ts 后用 node:test 直接覆盖。
 *
 * `errorHint` 的权威源是后端 job_errors::hint_zh()，随 FailureRow 返回，
 * 这里**不复制**错误分类映射，避免前后端两套中文文案漂移。
 */

export type JobKind = "embed" | "ocr" | "face" | "face_backfill";
export type ErrorKind = "decode" | "missing" | "permission" | "unsupported" | "busy" | "unknown";

/** P0-2 契约 §2.2：与后端 serde camelCase 输出逐字对应。 */
export interface FailureRow {
  jobId: string;
  kind: JobKind;
  photoId: string | null;
  fileName: string;
  filePath: string;
  errorKind: ErrorKind;
  errorHint: string;
  errorMsg: string;
  attempts: number;
  finishedAt: string;
}

/** P1-5 扩展后五种 kind 的计数（faceBackfill 为 camelCase 键）。 */
export interface FailureCounts {
  embed: number;
  ocr: number;
  face: number;
  faceBackfill: number;
  total: number;
}

/** Tab 顺序即 DOM 顺序。 */
export const FAILURE_TABS: { key: JobKind | "all"; label: string }[] = [
  { key: "all", label: "全部" },
  { key: "embed", label: "语义索引" },
  { key: "ocr", label: "文字识别" },
  { key: "face", label: "人脸" },
  { key: "face_backfill", label: "人脸补漏" },
];

/** 状态栏徽标文案（App.vue `.fail-badge`）。 */
export function failureBadgeText(total: number): string {
  return `失败 ${total}`;
}

/** 抽屉标题（JobFailures.vue `.jf-head h2`）。 */
export function failurePanelTitle(total: number): string {
  return `处理失败 (${total})`;
}

/** kind 显示名：逐字沿用原 switch。 */
export function kindLabel(k: string): string {
  if (k === "embed") return "语义索引";
  if (k === "ocr") return "文字识别";
  if (k === "face_backfill") return "人脸补漏";
  return "人脸";
}

/** Tab 徽标计数：face_backfill 映射到 camelCase 的 faceBackfill。 */
export function countOf(c: FailureCounts, k: JobKind | "all"): number {
  if (k === "all") return c.total;
  if (k === "face_backfill") return c.faceBackfill;
  return c[k];
}

/** 列表时间只显示日期；空串兜底。 */
export function shortTime(iso: string): string {
  return iso ? iso.slice(0, 10) : "";
}

/** 重试竞态的良性错误：任务已不存在或状态已变，直接移行即可，不弹错误。 */
export function isBenignRetryError(msg: string): boolean {
  return msg.includes("已不存在") || msg.includes("不在失败状态");
}

/** 忽略全部二次确认文案（DESIGN §5.2：说明只是不再提示）。 */
export const DISMISS_CONFIRM_TEXT =
  "确定忽略这些失败项吗？\n\n只是不再提示，不会删除照片或影响已建索引。";
