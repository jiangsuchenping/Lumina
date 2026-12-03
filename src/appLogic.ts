/**
 * App.vue 内联纯逻辑的可测抽取。
 *
 * 为什么抽出来：这些函数原本写在 <script setup> 里，vue-tsc 只查类型不查行为，
 * node 也 import 不了 .vue，导致「年份过滤 / 队列摘要 / 搜索融合」三块核心逻辑
 * 从来没有自动化覆盖。抽成无副作用的 .ts 后，用 node --experimental-strip-types
 * 直接测（无需 Vitest/jsdom 新依赖），App.vue 只做薄调用。
 *
 * 所有函数保持与抽取前逐字一致的行为（含中文文案与权重）。
 */

/** 年份尺：只接受前 4 位为数字的合法时间戳，跳过 EXIF 脏数据（如 '"2026-03-0T…'）。 */
export function buildYears(takenAts: Array<string | null | undefined>): string[] {
  const set = new Set<string>();
  for (const t of takenAts) {
    if (!t) continue;
    const y = t.slice(0, 4);
    if (/^\d{4}$/.test(y)) set.add(y);
  }
  return ["全部", ...Array.from(set).sort((a, b) => b.localeCompare(a))];
}

export interface QueueStatLike {
  pending: number;
  running: number;
  done: number;
  failed: number;
}

// 与抽取前的三元表达式逐字等价：embed/ocr 具名，其余（含 face 与未知 kind）一律「人脸识别」。
function queueLabel(k: string): string {
  if (k === "embed") return "语义索引";
  if (k === "ocr") return "文字索引";
  if (k === "face_backfill") return "人脸补漏"; // P1-5
  return "人脸识别";
}

/** 队列摘要：跳过空闲 kind，按固定顺序拼「已处理/待处理/失败」，中文文案与 UI 一致。 */
export function queueSummary(
  kinds: readonly string[],
  stats: Record<string, QueueStatLike | undefined>
): string {
  const parts: string[] = [];
  for (const k of kinds) {
    const s = stats[k];
    if (!s || (s.pending === 0 && s.running === 0 && s.failed === 0)) continue;
    const label = queueLabel(k);
    parts.push(
      `${label} 已处理 ${s.done} · 待处理 ${s.pending + s.running}${s.failed ? ` · 失败 ${s.failed}` : ""}`
    );
  }
  return parts.join(" ｜ ");
}

export interface RankableHit { photoId: string }
export interface ScoredHit extends RankableHit { score: number }
export interface TextHitLike extends RankableHit {
  snippet: string;
  score: number;
}
export interface ExtGroupLike<H extends TextHitLike = TextHitLike> {
  word: string;
  hits: H[];
}

export interface SearchDecision {
  /** 语义断崖判定后实际采用的语义命中（已截断到 count） */
  semList: ScoredHit[];
  /** 无清晰边界，标记弱相关 */
  semWeak: boolean;
  /** 已有文字/文件名强证据 → 整段丢弃弱语义 */
  semWeakDropped: boolean;
}

/**
 * 决定语义路是否采用、采用几条。对应 doSearch 里的断崖判定三行。
 * - cut.weak=false：按 cut.count 截断语义命中。
 * - cut.weak=true 且有文字/文件名强证据：整段丢弃（弱语义只会混入无关图）。
 * - cut.weak=true 且无强证据：保留 cut.count 条并标弱相关（UI 显示「弱相关」）。
 */
export function decideSemanticUse(
  semHits: ScoredHit[] | null,
  cut: { count: number; weak: boolean },
  strongEvidenceCount: number
): SearchDecision {
  const semWeakDropped = cut.weak && strongEvidenceCount > 0;
  const semWeak = cut.weak && !semWeakDropped;
  const semList = semWeakDropped ? [] : (semHits?.slice(0, cut.count) ?? []);
  return { semList, semWeak, semWeakDropped };
}

export interface FusedEntry {
  score: number;
  sources: Set<string>;
  snippet: string;
  reasons: string[];
}

/**
 * RRF 融合：每路按排名贡献 weight/(60+rank+1)，同图多路叠加。
 * 权重：文件名 1.5 > 文字主词 1.2 > 语义 1.0 > 扩展词 0.5。
 */
export function fuseHits(params: {
  semList: ScoredHit[];
  textHits: TextHitLike[];
  nameHits: RankableHit[];
  extGroups: ExtGroupLike[];
}): Map<string, FusedEntry> {
  const { semList, textHits, nameHits, extGroups } = params;
  const fused = new Map<string, FusedEntry>();
  const bump = (
    photoId: string,
    rank: number,
    tag: string,
    label: string,
    weight: number,
    detail: string,
    snippet?: string
  ) => {
    const e = fused.get(photoId) ?? {
      score: 0,
      sources: new Set<string>(),
      snippet: "",
      reasons: [] as string[],
    };
    e.score += weight / (60 + rank + 1);
    e.sources.add(tag);
    e.reasons.push(`${label}#${rank + 1} ${detail}`);
    if (snippet && !e.snippet) e.snippet = snippet;
    fused.set(photoId, e);
  };
  semList.forEach((h, i) =>
    bump(h.photoId, i, "语义", "语义", 1.0, `余弦${h.score.toFixed(3)}`)
  );
  textHits.forEach((h, i) =>
    bump(h.photoId, i, "文字", "文字", 1.2, `fts${h.score.toFixed(2)}`, h.snippet)
  );
  nameHits.forEach((h, i) =>
    bump(h.photoId, i, "文件名", "文件名", 1.5, "文件名匹配")
  );
  extGroups.forEach(({ word, hits }) =>
    hits.forEach((h, i) =>
      bump(h.photoId, i, "扩展", `扩展·${word}`, 0.5, `fts${h.score.toFixed(2)}`, h.snippet)
    )
  );
  return fused;
}

export interface RankedResult {
  photoId: string;
  pct: number;
  sources: string[];
  snippet: string;
  reason: string;
  weak: boolean;
}

/**
 * 融合结果排序 + 归一化（榜首 100%）+ 弱相关标记。
 * weak 只作用于「仅由弱语义命中」的照片（sources.size===1），同时有文字/文件名命中的不算弱。
 * 缺失照片（byId 查不到）会被丢弃，与 UI 行为一致。
 */
export function rankFused(
  fused: Map<string, FusedEntry>,
  knownIds: ReadonlySet<string>,
  weakIds: ReadonlySet<string>
): RankedResult[] {
  const ranked = [...fused.entries()].sort((a, b) => b[1].score - a[1].score);
  const top = ranked[0]?.[1].score ?? 0;
  return ranked
    .filter(([id]) => knownIds.has(id))
    .map(([id, e]) => ({
      photoId: id,
      pct: top > 0 ? Math.round((e.score / top) * 100) : 0,
      sources: [...e.sources],
      snippet: e.snippet,
      reason: e.reasons.join(" · "),
      weak: weakIds.has(id) && e.sources.size === 1,
    }));
}
