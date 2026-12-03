/**
 * 前端落盘日志桥（2026-12-03）：写进后端同一份 logs/lumina-YYYY-MM-DD.log。
 * 失败静默——日志写入绝不能影响界面（约定 0：新路径必须留日志）。
 */
import { invoke } from "@tauri-apps/api/core";

export type FrontendLogLevel = "debug" | "info" | "warn" | "error";

export function logFrontend(
  level: FrontendLogLevel,
  message: string,
  source?: string,
): void {
  void invoke("log_frontend", { level, message, source: source ?? null }).catch(() => {});
}
