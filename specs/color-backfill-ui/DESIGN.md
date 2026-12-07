# DESIGN · 主色回填前端入口（P1-17）

> 对应 [`SPEC.md`](./SPEC.md) §5。只设计与本模块新增/修改有关的细节。

## 1. 总体思路

后端三命令与筛选出口都已冻结，本模块是**纯前端补链**：抽一份唯一类型来源 + 纯逻辑，
做一个面板把 `color_report` / `backfill_colors` / `cancel_color_backfill` 串起来，
回填完成后通知 App.vue 刷新筛选选项。不碰 Rust、不碰 schema。

## 2. 影响面

| 文件 | 改动 |
|---|---|
| `src/colorBackfillLogic.ts` | **新增**：契约类型 + 纯函数（`normalizeLimit`/`coveragePct`/`sortedBuckets`/`reportLine`/`backfillLine`/`backfillTitle`） |
| `tests/colorBackfillLogic.test.mjs` | **新增**：node 测试 |
| `src/components/ColorBackfillPanel.vue` | **新增**：报告区 / 回填区 / 取消 / 错误重试 |
| `src/App.vue` | 侧栏入口 + `@changed` 刷新联动 + 删 `ColorBackfillResult`/`ColorReport` 死接口 |
| `tests/contract.test.mjs` | PAIRS 增 `ColorBackfillResult`/`ColorReport`，源改为 `src/colorBackfillLogic.ts` |
| `package.json` / `scripts/test-all.sh` | 加 `test:color-backfill` 脚本并接入 L2 组 |
| `specs/README.md` / `STATUS.md` / `docs/真机验收操作手册.md` | 登记 P1-17 与新增真机用例 |

## 3. 纯逻辑设计

### 3.1 类型

从 `App.vue:493-505` 的死接口原样迁出，键名与 P1-3 `CONTRACT.md` §2 的 camelCase 逐字一致：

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

### 3.2 `normalizeLimit(v): number | null`

- `v == null` → `DEFAULT_LIMIT` (200)
- `Number.isInteger(v) && 1 <= v <= 2000` → `v`
- 其余（0、负数、>2000、非整数、NaN）→ `null`

合法性判定与后端 `"limit 必须在 1 到 2000 之间"` 同一口径，前端只负责禁用按钮与提示。

### 3.3 `coveragePct(r)`

`total <= 0` → 0；否则 `Math.round(withColor / total * 100)`，夹到 0..100。
防御后端返回 `withColor > total` 这类异常数据。

### 3.4 `sortedBuckets(byBucket)`

`Object.entries` → 按计数降序、同计数按 key 的 `localeCompare("zh-Hans-CN")` 升序。
8 个固定色桶由常量 `COLOR_BUCKETS` 给出；缺失的桶补 0，保证面板始终显示 8 行。

### 3.5 文案

- `reportLine(r)` → `已上色 12 / 266（剩余 254）`；total=0 → `暂无照片`。
- `backfillLine(r)` → `处理 200 · 跳过 3 · 失败 0 · 剩余 54`。
- `backfillTitle(r)` → `已取消：${backfillLine(r)}` 或 `回填完成：${backfillLine(r)}`。

## 4. 面板设计

### 4.1 状态

```ts
const report = ref<ColorReport | null>(null);
const loadError = ref("");
const running = ref(false);
const result = ref<ColorBackfillResult | null>(null);
const limit = ref<number | null>(DEFAULT_LIMIT);
const retryFailed = ref(false);
const actionError = ref("");
```

`setInterval` 轮询**不做**（CONTRACT §4 无事件、命令返回即完成）；只在 mount 与回填完成后拉报告。

### 4.2 流程

1. `onMounted` → `loadReport()`：`invoke<ColorReport>("color_report")`；catch 写 `loadError`。
2. `startBackfill()`：
   - `const l = normalizeLimit(limit.value)`；`null` → 提示并 return；
   - `running = true`、`result = null`、`actionError = ""`；
   - `await invoke<ColorBackfillResult>("backfill_colors", { limit: l, retryFailed: retryFailed.value })`；
   - 成功 → `result = v`、`emit("changed")`、`loadReport()`；
   - 失败 → `actionError = String(e)`，**不 emit**、报告不刷新；
   - `finally` → `running = false`。
3. `cancelBackfill()`：`invoke<CancelResult>("cancel_color_backfill", {})`；
   `cancelled === false` → 提示「未找到进行中的回填」；`true` → 提示「已请求取消，当前张跑完后停」。
   注意：取消请求与回填命令返回是两条独立调用，结果提示不与 `result` 混用。

### 4.3 与 App.vue 的联动

- 侧栏入口放在索引诊断附近，文案「主色回填」；面板以 v-if 挂载，关闭只卸载组件。
- `@changed` → 复用现有的筛选选项刷新函数与 `get_stats`；若现有代码没有独立刷新函数，
  则直接调用已有的 `loadFilterOptions()` / `refreshStats()`，不新造重复逻辑。
- 回填完成后不清空用户当前筛选条件（避免打翻正在做的工作），只让选项数据更新。

## 5. 契约同步

`tests/contract.test.mjs` 的 `PAIRS` 增两行指向 `src/colorBackfillLogic.ts`：

```js
["ColorBackfillResult", "src/colorBackfillLogic.ts", "ColorBackfillResult"],
["ColorReport", "src/colorBackfillLogic.ts", "ColorReport"],
```

`CancelResult` 为单字段结构，按项目惯例（见 P1-10 `RatingResult` 注）不入 PAIRS。
若 `hardening.rs` 已有对应快照则复用，不为本模块新增 Rust 快照（不改后端）。

## 6. 红线

- 三条后端命令只读不改；`generate_handler!` 不动。
- 不在 App.vue 重复声明 `ColorBackfillResult` / `ColorReport`（删除死接口）。
- 回填按钮必须可重复点击后禁用（`running`），取消按钮仅进行中可用。
- 失败路径不刷新报告、不 emit `changed`，避免界面显示成功而库里没写。
