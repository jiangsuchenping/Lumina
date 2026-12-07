# CONTRACT · 手动重扫目录入口（P1-18）

> 本模块**不新增、不修改命令**，只给 P0-6 已冻结的 `watch_rescan` 补前端入口。

| 项 | 值 |
|---|---|
| 对应规范 | P1-18 |
| 契约版本 | v1（2026-12-07） |
| 上游契约 | [`../file-watcher-incremental-index/CONTRACT.md`](../file-watcher-incremental-index/CONTRACT.md)（冻结） |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §3–§4 |

---

## 1. 使用的命令（来自 P0-6，签名不变）

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `watch_rescan` | async | `{rootId: string}` | `WatchActionResult` | 否（每次触发一次全扫） |
| `watch_status` | sync | — | `WatchStatus` | 是 |
| `list_roots` | sync | — | `Array<{id,path,enabled,lastScanAt}>` | 是 |

本模块只新增调用 `watch_rescan`；`watch_status` 在重扫后回读，`list_roots` 复用 App.vue 已有的 `roots`。

## 2. 类型（沿用 P0-6 CONTRACT §2，不重复声明为契约真值）

```ts
interface WatchFailure { path: string; reason: string }
interface WatchActionResult { ok: boolean; roots: number; failed: WatchFailure[] }
```

`src/watchRescanLogic.ts` 里为纯逻辑函数声明同形状的局部变量类型，
`contract.test.mjs` 的 PAIRS **不改**（真值仍在 App.vue / hardening.rs）。

## 3. 错误返回（沿用 P0-6）

| 场景 | 处置 |
|---|---|
| rootId 不存在于 `scan_roots` | 后端返回 `WatchActionResult`（`ok:false` + `failed`），前端逐条显示 path/reason |
| 命令 Err | `message = 重扫失败: {e}`，`rescanBusy` 复位 |
| 无根目录 | 前端禁用并提示「请先添加扫描目录」 |

## 4. 事件

不新增事件；重扫是「安排一次全扫」，命令返回不代表扫完。
后续索引变化由既有 `watch-progress` 与网格刷新链路处理（P0-6 V9）。

## 5. 兼容性与红线

- 不改 `WatchStatus` / `WatchActionResult` / `WatchFailure` 契约，不改 `generate_handler!`。
- 自动监听开关行为不变；重扫与监听是否启动无关（后端语义）。
- 一次只重扫一个根，不做全部批量。
