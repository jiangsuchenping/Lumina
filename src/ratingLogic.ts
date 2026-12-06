/**
 * 星级评分纯逻辑（P1-10）。
 *
 * 抽出来的原因：点星语义（点当前星清零）与越界夹取是最容易写错、又最难在 GUI 上
 * 反复验证的部分。放成无 IO 纯函数后，node 测试直接钉死，组件只负责渲染与 invoke。
 *
 * 后端还有一道范围校验（`rating.rs::set_rating`），这里是第二道，防止 UI 误传把库写坏。
 */

/** 星级上限；0 表示未评分。 */
export const MAX_RATING = 5;

/** 把任意输入夹到 0..=5 的整数（NaN / 负数 / 小数 / 超限都收敛）。 */
export function clampRating(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.min(MAX_RATING, Math.max(0, Math.round(value)));
}

/**
 * 点第 `clicked` 颗星后的新值：
 * - 与当前相同 → 0（再点一次取消，Lightroom/digiKam 习惯）；
 * - 其他合法值 → 直接设为 clicked；
 * - 非法值（0 / >5 / 小数）→ 返回 current 不变（不写库）。
 */
export function nextRating(current: number, clicked: number): number {
  const cur = clampRating(current);
  if (!Number.isInteger(clicked) || clicked < 1 || clicked > MAX_RATING) return cur;
  return cur === clicked ? 0 : clicked;
}

/** 5 颗星的状态数组：`on` 表示该颗点亮（索引 < rating）。 */
export function starStates(rating: number): ("on" | "off")[] {
  const r = clampRating(rating);
  return Array.from({ length: MAX_RATING }, (_, i) => (i < r ? "on" : "off"));
}

/** 提示文案：「未评分」/「3 星」。 */
export function ratingLabel(rating: number): string {
  const r = clampRating(rating);
  return r === 0 ? "未评分" : `${r} 星`;
}

/**
 * 网格卡片角标文本（P1-12）：`★N`，0 星/非法值返回空串（模板据此 `v-if` 不渲染）。
 *
 * 复用 `clampRating` 而不是自己判边界——它已把 NaN / ±Infinity / 负数 / 小数统一收敛，
 * 避免第二套夹取实现跟查看器不一致。`undefined` 单独兜住，是为了兼容「旧后端不返回
 * rating 字段」的情形：那种情况应静默不显示角标，而不是渲染出 `★undefined`。
 */
export function ratingBadge(rating: number | undefined): string {
  const r = clampRating(rating ?? 0);
  return r > 0 ? `★${r}` : "";
}
