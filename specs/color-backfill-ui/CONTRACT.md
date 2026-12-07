# CONTRACT · 主色回填前端入口（P1-17）

> 前后端接口契约。通用规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。
> 本模块**不新增、不修改命令**，只是把 P1-3 已冻结的契约接到前端。

| 项 | 值 |
|---|---|
| 对应规范 | P1-17 |
| 契约版本 | v1（2026-12-07） |
| 上游契约 | [`../dominant-color/CONTRACT.md`](../dominant-color/CONTRACT.md) v2（冻结） |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §3–§5 |

---

## 1. 使用的命令（全部来自 P1-3，签名不变）

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `color_report` | sync | — | `ColorReport` | 是 |
| `backfill_colors` | async | `{limit?, retryFailed?}` | `ColorBackfillResult` | 是 |
| `cancel_color_backfill` | async | — | `CancelResult` | 是 |

`limit` 默认 200、范围 1..2000；`retryFailed` 默认 false。

## 2. 类型定义（唯一来源 `src/colorBackfillLogic.ts`）

```ts
export interface ColorBackfillResult {
  processed: number; skipped: number; failed: number;
  cancelled: boolean; remaining: number;
}
export interface ColorReport {
  total: number; withColor: number; remaining: number;
  byBucket: Record<string, number>;
}
export interface CancelResult { cancelled: boolean }
```

与 Rust 侧 `#[serde(rename_all = "camelCase")]` 的 `ColorBackfillResult` / `ColorReport`
逐字对应；`cancel_color_backfill` 返回 `serde_json::json!({ "cancelled": true })`。

`contract.test.mjs` 的 PAIRS 增 `ColorBackfillResult` / `ColorReport` 两行，源文件指向
`src/colorBackfillLogic.ts`；`CancelResult` 为单字段结构，按项目惯例不入 PAIRS。

## 3. 错误返回（沿用 P1-3）

| 场景 | `Err(String)` | 前端处置 |
|---|---|---|
| limit 非法 | `"limit 必须在 1 到 2000 之间"` | `normalizeLimit` 预先拦截，禁用按钮并提示同文案 |
| 数据库失败 | `"主色回填失败: {原始错误}"` | 顶部提示原始错误，`running` 复位，不 emit `changed` |
| 报告读取失败 | 命令 Err | 面板显示 `读取主色报告失败: {e}` + 重试按钮 |
| 取消时无回填 | `CancelResult.cancelled === false` | 提示「未找到进行中的回填」，不报错 |

单张 missing / 解码失败不返回命令 Err，计入 `skipped` / `failed`。

## 4. 事件

本版不新增 Tauri 事件（P1-3 CONTRACT §4）。前端只在 mount 与回填完成后调用 `color_report`，
不做轮询；批处理命令返回时已完成或已取消。

## 5. 兼容性与红线

- 前端类型来源从 `App.vue` 死接口迁到 `src/colorBackfillLogic.ts`；`App.vue` 不再重复声明。
- 不改 `Photo` / `FilterInput` / `FilterOptions` 契约，颜色筛选出口 P1-4 已冻结。
- 取消只置标志、不删除 items（P1-3 SPEC §10 红线）。
- 回填只改主色三列与两张状态表，不碰原图字节、不触发 XMP 写回或归档。
