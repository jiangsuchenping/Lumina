# SPEC · 主色回填前端入口（P1-17）

| 项 | 值 |
|---|---|
| 规范 ID | P1-17 |
| 状态 | 已验收（2026-12-07：TASKS 12/12，Z1–Z5 自动化全过 + 真机 TC-Z2～Z5 全过——期间发现并修复 2 个 bug（`onMounted` 漏调用致面板永久「读取中…」；`COLOR_BUCKETS` 第8桶 gray→monochrome 致黑白桶计数丢失），修复后报告/limit50/中途取消/统计与筛选保持全过，见 TASKS 完成记录与真机手册批次 2e） |
| 优先级 | P1（补断链，不改后端） |
| 依赖 | P1-3 `dominant-color`（命令与契约）、P1-4 `multi-filter`（颜色筛选出口） |
| 影响模块 | `src/colorBackfillLogic.ts`（新增）、`src/components/ColorBackfillPanel.vue`（新增）、`src/App.vue`、`tests/colorBackfillLogic.test.mjs`（新增）、`tests/contract.test.mjs`、`package.json`、`scripts/test-all.sh` |
| 迁移编号 | 无（复用 0007 已落地的 `photos.dominant_color/color_bucket/color_version` 与两张状态表） |
| 验收编号 | Z1–Z5 |

---

## 1. 问题与证据

P1-3 已落地完整的主色链，P1-4 的筛选面板也有「主色」下拉（`FilterPanel.vue:153-157` 读 `options.colorBuckets`），
但**用户没有任何入口触发回填**：

- 后端三条命令全部注册在 `lib.rs` 的 `invoke_handler`：`backfill_colors`、`cancel_color_backfill`、`color_report`
  （`commands.rs:749/773/784`），但全项目 `src/` 下 `grep invoke` 三条**零命中**；
- `App.vue:493-505` 定义了 `ColorBackfillResult` 与 `ColorReport` 两个 interface，**却从未被任何变量或函数使用**，是死代码；
- `scanner.rs:256-261` 只在**扫描时**顺带算主色，历史库（迁移 0007 之前入库、或扫描失败过的照片）永远是 `dominant_color IS NULL`。

后果：用户打开筛选面板选「绿色」，历史照片永远不出现；`color_report.remaining` 长期 >0 却无处可查、无处可填。
这与 P1-9 `tag-ui` 发现的问题同构——**后端能力早已就绪、前端/查询侧零入口**，属于断链而非新功能。

## 2. 目标

1. 新增 `ColorBackfillPanel.vue`：展示 `color_report` 的 `total/withColor/remaining/byBucket`，提供回填与取消入口。
2. 回填可指定 `limit`（1..2000，缺省 200）与 `retryFailed`，命令返回后展示 `processed/skipped/failed/remaining`。
3. 取消入口调 `cancel_color_backfill`，明确告知「当前张跑完后停、pending 不删除」。
4. 回填成功后刷新筛选选项与顶部统计，让颜色筛选立即覆盖新上色的照片。
5. 前后端类型唯一来源迁到 `src/colorBackfillLogic.ts`，`contract.test.mjs` 的 PAIRS 指向该文件。

## 3. 非目标

- 不改任何后端命令签名、不改 schema、不动 `dominant_color.rs` 的分类算法。
- 不改 `Photo` / `FilterInput` / `FilterOptions` 契约（颜色筛选出口 P1-4 已冻结）。
- 不做自动回填、不做定时回填——必须由用户显式点击（与 XMP/归档的确认红线一致）。
- 不做回填进度事件：P1-3 `CONTRACT.md` §4 明确本版无事件，前端只靠命令返回 + 重新拉报告。
- 不做色桶可视化图表，只列 8 色桶计数。

## 4. 用户故事

- 我打开「主色回填」，看到「总计 266，已上色 12，剩余 254」，知道颜色筛选为什么之前没结果。
- 我点「回填 200 张」，跑完看到「处理 200 / 跳过 3 / 失败 0 / 剩余 54」，再打开筛选面板选「绿」能看到新上色的照片。
- 回填跑到一半我想停，点「取消」，提示当前张跑完后停、未处理的仍在队列里，下次可继续。
- 有历史失败项时我勾「重试失败项」，能把 attempts<3 的失败照片再跑一遍。
- 报告读取失败时面板显示错误与重试按钮，不会白屏。

## 5. 设计

### 5.1 纯逻辑 `src/colorBackfillLogic.ts`

唯一类型来源与纯函数：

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

export const DEFAULT_LIMIT = 200;
export const MAX_LIMIT = 2000;
export function normalizeLimit(v: number | null | undefined): number | null // 非法返回 null
export function coveragePct(r: ColorReport): number                          // withColor/total，0 张时 0
export function sortedBuckets(byBucket: Record<string, number>): [string, number][]
export function reportLine(r: ColorReport): string                          // 「已上色 12 / 266（剩余 254）」
export function backfillLine(r: ColorBackfillResult): string                 // 「处理 200 · 跳过 3 · 失败 0 · 剩余 54」
export function backfillTitle(r: ColorBackfillResult): string                // 取消时前缀「已取消：」
```

### 5.2 面板 `ColorBackfillPanel.vue`

- `onMounted` 拉 `color_report`；失败存 `loadError` 并显示「重试」。
- 顶部三数：`total` / `withColor` / `remaining` + `coveragePct` 进度条。
- 8 色桶列表由 `sortedBuckets` 渲染（计数降序，同计数按名称排），0 计数也显示（8 桶固定）。
- 回填区：`limit` 数字输入（`normalizeLimit` 校验，非法禁用按钮并提示 1..2000）、`retryFailed` 复选框、
  「开始回填」按钮；进行中禁用输入，显示 `backfillLine` 结果。
- 「取消回填」按钮仅进行中可用（后端命令是异步的，前端用本地 `running` 标志）。
- emits：`close`（关闭面板）、`changed`（回填完成，App.vue 据此刷新选项/统计）。

### 5.3 App.vue 接入

- 侧栏入口按钮「主色回填」，挂在索引诊断入口附近；点击挂载面板。
- `@changed` 回调：重新拉 `filter_options`（已有 `refreshFilterOptions` 之类的函数则复用）、`get_stats`，
  并清掉与本面板相关的提示；具体函数以现有代码为准，不新增重复实现。
- 删掉 `App.vue:493-505` 两个死接口（类型来源改为 `colorBackfillLogic.ts`）。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| `color_report` 失败 | 面板显示 `读取主色报告失败: {e}` + 重试按钮，不白屏 |
| `limit` 非法 | 前端禁用按钮 + 提示「limit 必须在 1 到 2000 之间」（与后端文案一致） |
| `backfill_colors` 失败 | 顶部提示原始错误、`running` 复位，报告不刷新（避免误报成功） |
| 取消返回 `cancelled:false` | 提示「未找到进行中的回填」而不是当作成功 |

## 6. 红线与约束

- 三条后端命令**只读不改**：不改 Rust 代码、不改 `generate_handler!` 注册。
- 回填只改 `photos` 的主色三列与两张状态表，**不碰原图字节**（沿用 P1-3 实现）。
- 不自动触发回填、不自动触发 XMP 写回或归档。
- 取消只置标志，不删除 pending（P1-3 SPEC §10 红线）。
- 类型唯一来源：契约 PAIRS 改指向 `src/colorBackfillLogic.ts`，不在 App.vue 重复声明。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| Z1 | 纯逻辑覆盖 limit 校验（缺省 200 / 边界 1、2000 / 0、-1、2001、非整数 → null）、覆盖率、色桶排序、两段文案 | `npm run test:color-backfill`（node 测试） |
| Z2 | 面板展示报告的四个部分；读取失败可重试 | node 逻辑测试 + `npm run build` + 真机 TC-Z2 |
| Z3 | 回填按钮按 `limit`/`retryFailed` 调命令，成功后展示四段结果并 emit `changed` | node 逻辑测试 + 真机 TC-Z3 |
| Z4 | 取消按钮调 `cancel_color_backfill`，`cancelled:false` 有区分提示 | node 逻辑测试 + 真机 TC-Z4 |
| Z5 | 回填完成后筛选面板颜色选项与顶部统计刷新；原死代码类型移除、契约 PAIRS 指向新文件 | `grep` 代码检查 + `contract.test.mjs` + 真机 TC-Z5 |

## 8. 测试计划

- 新增 `src/colorBackfillLogic.ts` 纯函数，用 `node --experimental-strip-types --test` 跑（不引入 Vitest）。
- `tests/contract.test.mjs` 的 PAIRS 增 3 行（`ColorBackfillResult` / `ColorReport` / `CancelResult`）指向新 `.ts`，
  与 `src-tauri/tests/hardening.rs` 的 `assert_keys` 快照逐字对齐（`CancelResult` 的单字段结构按项目惯例可不入 PAIRS，
  以实际快照为准）。
- 真机 Z2–Z5 留用户（需真实历史库、真实点击），见 TESTPLAN §4；不拿构建通过代替。

## 9. 任务拆分

1. Y1 立规范（本文件 + 4 文档 + README/STATUS 登记）。
2. Y2 `colorBackfillLogic.ts` + node 测试 + `package.json`/`test-all.sh` 接入 + 契约同步。
3. Y3 `ColorBackfillPanel.vue` + App.vue 侧栏入口与刷新联动 + 删死代码。
4. Y4 验收（四条 DoD + check-specs）、文档回填。
5. Y5 构建 release 并打包。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 回填 2000 张阻塞 UI | 命令是 async；前端 `running` 禁用重复点击；P1-3 每张前检查取消标志 |
| 取消标志残留导致下次立刻停 | 后端 `backfill_colors` 开头已清零（P1-3 实现），前端不做额外状态机 |
| 回填后筛选选项不刷新 | `@changed` 回调显式刷新 `filter_options` 与统计，真机 Z5 复核 |
| 类型两处定义漂移 | 契约 PAIRS 指向 `colorBackfillLogic.ts`，App.vue 删死接口，`grep` 检查无重复声明 |
| 回滚 | 删面板与纯逻辑文件、撤 App.vue 入口、恢复 PAIRS；后端与主流程不受影响，已回填的主色列保留 |

**已知限制**：本版靠命令返回 + 重新拉报告，没有逐张进度事件（P1-3 CONTRACT §4 明确）；取消是「当前张跑完后停」，
不打断正在解码的那张；回填不会写 EXIF/XMP，也不会自动触发归档。
