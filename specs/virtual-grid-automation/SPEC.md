# SPEC · 虚拟滚动真机用例自动化（P1-14）

| 项 | 值 |
|---|---|
| 对应规范 | P1-14 |
| 状态 | 已验收（2026-12-09：真机 D 组 D1–D6 全过——D1 DOM 上界达标、D2 帧采样 P95=29.8ms、D3 缓存指标 dev-only、D4 row1041 43ms、D5 搜索 137ms 出 2 张、D6 首屏/年份/查看器视觉走查全过（单年份 206 张，手册写 266 为环境差异）；证据 `C:\t\evidence\TC-D4.txt` / `TC-D5.txt` / `TC-D6.txt` + `d6-1-firstscreen.png` / `d6-2-viewer.png`，D1–D3 见脚本 `d3-d4.mjs` / `d4-timing.mjs` / `d4-final.mjs` 与真机手册进度表批次 3。**偏差：D2 P95=29.8ms 与 D3 指标 dev-only 经用户裁决接受为环境偏差**，D4 5 列/行 offset 不落列 0 为已记录偏差。此前 2026-12-07：TASKS 13/13，W1–W5 自动化全过，D 组真机缩为「DOM 实测 / 真实滚动内存 / 跳转耗时 / 画面复核」） |
| 上游 | [`../virtual-scroll-and-paging/SPEC.md`](../virtual-scroll-and-paging/SPEC.md)（P0-4，不改其验收结论） |
| 前置 | P0-4 虚拟滚动、P1-13 纯逻辑测试范式 |
| 验收编号 | W1–W5，见 [`TESTPLAN.md`](./TESTPLAN.md) |

---

## 1. 问题与证据

P0-4 的 [`TESTPLAN.md`](../virtual-scroll-and-paging/TESTPLAN.md) §2.2 留了 6 条真机用例（TC-D1～D6），要造 2 万条照片、带 `--remote-debugging-port=9222` 起应用、用 CDP 采样 10 秒 rAF 帧。§2.1 已有 8 条单测，但真机判定里仍有大块**可在无浏览器环境验证**的逻辑：

- **D1 DOM 数量 ≤300**：`PhotoGrid.vue:68-102` 的 `columns` / `rowHeight` / `totalRows` / `totalHeight` / `firstRow` / `lastRow` / `renderRows` 全是纯计算，却写在 `<script setup>` 里，node 测不到。当前没有任何「2 万条时渲染窗口上界」的断言。
- **D3 缓存 ≤300**：`App.vue:449-450` 的淘汰代码是**死代码**——`LruCache.set`（`lruCache.ts:31-40`）内部 `while (size > capacity)` 已把容量钳到 300，所以 `if (thumbLru.size > 300)` 永远为 false，`thumbUrls` 只增不减。TC-D3 真机**必然失败**。这条此前只靠人工滚动发现。
- **D3 调试接口缺失**：`PhotoGrid.vue:169-180` 的 `defineExpose` 没有 TESTPLAN §4.4 要求的 `window.__debugCacheSize`，真机脚本无法读缓存大小。
- **D4 年份跳转**：`App.vue:577-587` 拿到后端 `offset` 后调 `grid.scrollToIndex(offset)`；`PhotoGrid.vue:176-179` 用 `floor(index/columns)*rowHeight` 算 scrollTop。这段定位计算可纯测，「<100ms 含 IPC + 渲染」只能真机。
- **D1/D4 量级空白**：`scanner.rs` 现有分页单测只有 20 条数据，全仓无 2 万条量级的正确性/性能证据，与 TESTPLAN §3.1 的造数要求不匹配。

## 2. 目标

1. 把虚拟网格的列数、行高、总高、可见行区间、渲染卡片上界、offset→scrollTop 抽成纯 `.ts`，用 node:test 断言 2 万条场景下 DOM 数量上界 < 300。
2. 修复 `thumbUrls` 无限增长（D3 真机必挂缺陷）：淘汰计算改为在 `LruCache.set` **之前**算出要删的 key，抽纯函数 + 400 条模拟测试证明渲染源与 LRU 都被钳到 300。
3. 补 dev 构建下的 `window.__debugCacheSize`，让 TESTPLAN §4.4 的 CDP 脚本可读。
4. 补 2 万条量级的后端分页/年份 offset 测试（无重无漏、20 年累加守恒、耗时阈值）。
5. 回填 P0-4 TESTPLAN：把 D1/D3/D4 拆成「已自动化覆盖 / 真机复核」，D2/D5/D6 保留完整真机。

## 3. 非目标

- 不引入 CDP / Playwright / Vitest 等新依赖；沿用 `node:test` + 库内直调。
- 不自动化 rAF 帧率（D2）、截图逐项对比（D5）、266 张全链路回归（D6）——这些必须真实浏览器与画面。
- 不改动 P0-4 的验收编号与结论；不改数据库 schema、不改命令签名。
- 不碰用户真实库；造数用内存库/临时目录。

## 4. 用户故事

- 作为开发者，我希望「2 万条时渲染多少张卡」是可计算的，不用每次靠 CDP 数 DOM。
- 作为开发者，我希望缩略图缓存泄漏在单测里就暴露，而不是真机滚到底才发现内存爆掉。
- 作为验收者，我希望 D1/D3/D4 的判定已有证据，真机只做画面与性能复核。

## 5. 设计

见 [`DESIGN.md`](./DESIGN.md) §3：W1 几何纯函数、W2 缓存泄漏修复、W3 年份定位、W4 量级测试、W5 回填。

## 6. 红线与约束

- `thumbUrls` 是渲染源，淘汰必须**同时**删 LRU 与渲染源，否则缓存上限形同虚设。
- 纯函数与组件/App 必须共用同一份实现，不在测试里复制第二套算法。
- dev 调试接口只在 `import.meta.env.DEV` 下挂到 window，发布版不暴露。
- 2 万条测试用 `{ .. }` 内存库造数，耗时断言留足余量，避免慢机器误报。
- 证据「验证：」必须写在 TASKS 勾选行**同一行**。

## 7. 验收标准

| 编号 | 判定 |
|---|---|
| W1 | `src/virtualGridLogic.ts` 提供几何纯函数；`PhotoGrid.vue` 改为薄调用；node 测试证明 1440×900 / 2 万条下渲染卡片上界 ≤300、总高 >100000，且边界（0 条、末行、滚动中）正确 |
| W2 | `thumbUrls` 泄漏修复：`thumbEvictions` 纯函数 + 400 次 set 模拟证明 LRU 与渲染源都 ≤300、最旧被淘汰；dev 构建暴露 `window.__debugCacheSize` |
| W3 | `scrollTopForIndex` 纯测：年份 offset 落在该年首行、跨行 floor 边界、index=0 与越界正确 |
| W4 | 2 万条后端 e2e：分页无重无漏、20 年份 offset 累加守恒、耗时阈值合理 |
| W5 | P0-4 TESTPLAN §2.2 标注自动化覆盖；`check-specs` 0 警告；四条 DoD 与 release 打包全绿 |

## 8. 测试计划

见 [`TESTPLAN.md`](./TESTPLAN.md)：自动化用例 W1–W4 与回填 W5，含命令与证据位置。

## 9. 任务拆分

见 [`TASKS.md`](./TASKS.md)，13 项，按阶段执行。

## 10. 风险与回滚

| 风险 | 处置 |
|---|---|
| 几何函数抽出后与 CSS 变量不同步 | `readLayoutVars` 仍从 CSS 变量读取，只把**计算**交给纯函数；默认值常量集中在一处 |
| 缓存淘汰与并发加载交错 | 每个 `invoke` 回调内先算淘汰再 `set`，同步执行无竞态；400 次模拟覆盖 |
| 2 万条测试拖慢 CI | 用内存库 + 单条递归 SQL 造数；阈值只做宽松上界（如 <5s） |
| `__debugCacheSize` 类型报错 | 只在 `import.meta.env.DEV` 下挂 window，用类型断言收窄，构建时由 `vue-tsc` 兜底 |
| 回滚 | 不改 schema、不改命令；回滚只需还原 `virtualGridLogic.ts` 的调用点与 `App.vue` 淘汰代码 |
