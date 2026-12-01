/**
 * 语义检索结果的「该保留几张」判定。
 *
 * 为什么需要它：CN-CLIP 的余弦相似度只保证**排序**，不保证**相关**。同一模型下
 * 所有图片的分数都挤在一条窄带里，实测 264 张真实库：「猫」的查询下全库余弦落在
 * 0.30~0.40，均值 0.305、标准差 0.027。因此：
 *
 *   - 绝对阈值不可用（曾试过 SEMANTIC_MIN_SCORE=0.38，对不同查询时松时紧）；
 *   - 「相对榜首 88%」也不可用 —— 榜首 0.3972 时 88% = 0.3495，而噪声底噪本身
 *     就有 0.35，等于没设。这正是「搜猫返回 23 张无关图」的直接原因。
 *
 * 可用的信号是**断崖**：真命中与噪声之间存在明显间隙，纯噪声之间几乎没有间隙。
 * 实测（264 张真实库，查询 → 前 20 名内的最大间隙 / 实际真命中数）：
 *
 *   | 查询       | 最大间隙 | 位置        | 真命中 |
 *   |-----------|---------|-------------|-------|
 *   | 成绩单     | 0.0345  | 第 1→2 名   | 1     |
 *   | 身份证     | 0.0334  | 第 3→4 名   | 3     |
 *   | 猫        | 0.0224  | 第 1→2 名   | 1     |
 *   | 海边日落   | 0.0212  | 第 11→12 名 | 11    |
 *   | 表格       | 0.0176  | 第 3→4 名   | 3     |
 *   | 二维码     | 0.0085  | 第 3→4 名   | 0~3（边界） |
 *   | 风景       | 0.0041  | 无断崖      | 大量同类，连续衰减 |
 *   | 狗        | 0.0024  | 无断崖      | 0     |
 *
 * 真命中的断崖 0.0176~0.0345，纯噪声 ≤0.0085，两者之间留了 1.7 倍余量取
 * KNEE_MIN_GAP = 0.010。
 *
 * 两条兜底：
 *   1. 找不到断崖（如「风景」这类库里同类照片很多、分数连续衰减的查询）时，
 *      不硬切，退回最多 WEAK_FALLBACK 张并标记 `weak`，由 UI 显示「弱相关」
 *      而不是匹配度百分比 —— 宁可少给，也不把噪声包装成 100% 匹配。
 *   2. 调用方若同时有文字/文件名命中（强证据），应把 weak 结果整段丢弃。
 */

/** 只在序列前若干名内找断崖：更靠后的间隙已无区分意义（噪声级）。 */
export const KNEE_WINDOW = 20;

/** 断崖下限。实测真命中 0.0176~0.0345、纯噪声 ≤0.0085，取中间值。 */
export const KNEE_MIN_GAP = 0.01;

/** 无断崖时最多返回几张（全部标记为弱相关）。 */
export const WEAK_FALLBACK = 8;

export interface KneeCutResult {
  /** 应保留的条数 */
  count: number;
  /** true = 没有清晰边界，保留的只是「弱相关」兜底 */
  weak: boolean;
  /** 找到的最大间隙（无断崖时同样返回，便于调试） */
  gap: number;
  /** 断崖位置：第 at 名与第 at+1 名之间（0 基）；-1 = 未计算 */
  at: number;
}

export interface KneeCutOptions {
  window?: number;
  minGap?: number;
  weakFallback?: number;
}

/**
 * 按分数序列（必须已按余弦降序）判定保留条数。
 */
export function kneeCut(scores: number[], opts: KneeCutOptions = {}): KneeCutResult {
  const { window = KNEE_WINDOW, minGap = KNEE_MIN_GAP, weakFallback = WEAK_FALLBACK } = opts;
  const n = scores.length;
  if (n === 0) return { count: 0, weak: false, gap: 0, at: -1 };
  // 只有一条时没有间隙可算，直接保留
  if (n === 1) return { count: 1, weak: false, gap: 0, at: -1 };

  const end = Math.min(n, window);
  let gap = 0;
  let at = -1;
  for (let i = 0; i < end - 1; i++) {
    const g = scores[i] - scores[i + 1];
    if (g > gap) {
      gap = g;
      at = i;
    }
  }

  if (gap >= minGap) return { count: at + 1, weak: false, gap, at };
  return { count: Math.min(n, weakFallback), weak: true, gap, at };
}
