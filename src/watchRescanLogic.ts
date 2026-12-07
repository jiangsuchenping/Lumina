// P1-18 手动重扫目录 · 纯逻辑层（specs/watch-rescan-ui/CONTRACT.md §2）
// 与后端 watch_rescan 的返回形状保持一致（CONTRACT.md §1）。
// 类型刻意不 import 自 App.vue：纯函数层不耦合组件状态，形状靠契约钉死。

// 后端 watch_rescan 返回（src-tauri/src/watcher.rs 的 WatchActionResult）
export interface WatchRescanResult {
  ok: boolean;
  roots: number;
  failed: { path: string; reason: string }[];
}

export interface RescanRoot {
  id: string;
  path: string;
  enabled: boolean;
  lastScanAt: string;
}

// U1：重扫结果标题。成功 → 带目录名；失败 → 说明未生效。
export function rescanTitle(result: WatchRescanResult, rootLabel: string): string {
  if (!result.ok || result.failed.length > 0) {
    return `重扫未完成：${rootLabel}`;
  }
  return `已重扫：${rootLabel}`;
}

// U2：失败明细逐行文案，供 UI 逐条展示（path + reason）。空数组 → []。
export function rescanFailureLines(
  result: WatchRescanResult,
): { path: string; reason: string }[] {
  if (result.failed.length === 0) return [];
  return result.failed.map((f) => ({ path: f.path, reason: f.reason }));
}

// U3：禁用原因。返回非空字符串表示禁用 + tooltip 文案；空串表示可点。
// 规则（U4）：监听未启动/暂停**不**作为禁用原因——重扫是主动全扫，
// 与监听开关状态无关（watch_rescan 直接扫库，不依赖 watcher）。
export function rescanDisabledReason(
  roots: RescanRoot[],
  selectedId: string | null,
  busy: boolean,
): string {
  if (busy) return "正在重扫…";
  if (roots.length === 0) return "暂无扫描目录";
  if (!selectedId) return "请先选择要重扫的目录";
  if (!roots.some((r) => r.id === selectedId)) return "所选目录已不存在";
  return "";
}
