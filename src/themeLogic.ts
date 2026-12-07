export type Theme = "light" | "dark";

export const THEME_KEY = "lumina.theme";
export const DEFAULT_THEME: Theme = "light";
export const THEMES: readonly Theme[] = ["light", "dark"];

/** 只接受已知取值，脏数据（手改 localStorage / 旧版本残留）一律当作未设置。 */
export function normalizeTheme(raw: unknown): Theme | null {
  return raw === "light" || raw === "dark" ? raw : null;
}

/** 未设置过就用默认亮色；不做 prefers-color-scheme 跟随（按产品口径，主题只由用户显式选择）。 */
export function readTheme(get: (key: string) => string | null): Theme {
  return normalizeTheme(get(THEME_KEY)) ?? DEFAULT_THEME;
}

export function writeTheme(set: (key: string, value: string) => void, theme: Theme): void {
  set(THEME_KEY, theme);
}

export function nextTheme(current: Theme): Theme {
  return current === "light" ? "dark" : "light";
}

/** 挂到根元素上，CSS 靠 :root[data-theme="dark"] 覆盖 token。 */
export interface ThemeTarget {
  dataset: Record<string, string | undefined>;
}

export function applyTheme(target: ThemeTarget, theme: Theme): void {
  target.dataset.theme = theme;
}
