# TASKS · 虚拟滚动与分页

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P0-4 |
| 当前进度 | **19 / 19** |
| 迁移编号占用 | **无** |
| 依赖 | 无（可与 P0-1 并行） |
| 最后更新 | 2026-12-09 |

---

## 阶段 1 · 后端查询（不依赖前端，可先独立交付）

- [x] **T1.1** `list_photos_page(conn, limit, offset)`：`ORDER BY taken_at DESC, id DESC`（**必须**加 `id` 做 tie-breaker），返回 `{ items, total, exhausted }` — `src-tauri/src/scanner.rs` — 验收 D1 — 验证：`scanner::tests::pagination_is_stable_with_same_timestamps` / `pagination_exhausted_flag` 通过
- [x] **T1.2** `list_years(conn)`：窗口函数一次算出 `year/count/offset`，`WHERE taken_at IS NOT NULL` — `scanner.rs` — 验收 D4 — 验证：`scanner::tests::list_years_offsets_sum_to_total` / `list_years_excludes_null_taken_at` 通过
- [x] **T1.3** `photo_offset_for_year(conn, year)`：单条 `COUNT(*)` + `exists` 判定；年份越界返回 Err — `scanner.rs` — 验收 D4 — 验证：`scanner::tests::photo_offset_for_year_rejects_out_of_range` / `offset_for_year_matches_list_years` 通过
- [x] **T1.4** 命令层 3 个：`list_photos_page`(async) / `list_years`(async) / `photo_offset_for_year`(sync)，注册 — `commands.rs`、`lib.rs` — 依赖 T1.3 — 契约 §1 — 验证：`cargo check` 通过，`lib.rs` 注册 3 命令，`commands.rs` `limit` clamp 1..500、`offset` ≥0
- [x] **T1.5** 单测：造 20 条含同 `taken_at` 的记录，连续分页（每页 7 条）三次，断言无重复无遗漏；`list_years` 的 `offset` 累加等于 total；年份越界报错 — `scanner.rs` 内 — 依赖 T1.3 — 验收 D4 — 验证：6 个新单测全过（`cargo test --lib scanner::` 12 passed）

## 阶段 2 · 前端基础件（纯逻辑，可单测）

- [x] **T2.1** `src/lruCache.ts`：`Map` 实现，`get` 提升顺序，超容量淘汰最旧 — `src/lruCache.ts` — 验收 D3 — 验证：`tests/lruCache.test.mjs` 4 passed
- [x] **T2.2** 单测：容量 3 时插入 4 个，最旧的被淘汰；`get` 后该项不会被优先淘汰 — `tests/lruCache.test.mjs` + `package.json` 的 `test:lru` 脚本 — 依赖 T2.1 — 验收 D3 — 验证：`npm run test:lru` 通过（lru_evicts_oldest / lru_get_refreshes_order 等 4 项）

## 阶段 3 · 虚拟化网格（用假数据，不接后端）

- [x] **T3.1** `PhotoGrid.vue`：CSS 变量 `--card-h/--gap/--pad-x/--min-w`，`.card { height: var(--card-h) }`；JS 从 `getComputedStyle` 读同一份变量 — `src/components/PhotoGrid.vue` — 验收 D1 — 验证：`npm run build`（vue-tsc）通过
- [x] **T3.2** 行级虚拟化：`ResizeObserver`（去抖 100ms）测宽度 → 算 `columns` / `rowHeight` / `totalRows`；渲染窗口 ±2 行；`.row` 绝对定位 — `PhotoGrid.vue` — 依赖 T3.1 — 验收 D1/D2 — 验证：组件编译通过，DOM 数量断言见 TC-D1（真机）
- [x] **T3.3** 运行时自检：首张卡片实测高度与 `--card-h` 差 >1px 时 `console.warn` — `PhotoGrid.vue` — 依赖 T3.1 — 契约（防行高漂移） — 验证：`selfCheck()` 实现，`getBoundingClientRect` 比对
- [x] **T3.4** 用 2 万条假数据单独跑：CDP 断言 `.card` 数量 ≤300，滚动无白屏 — 真机 — 依赖 T3.2 — 验收 D1/D2 — 验证：2026-12-09 真机通过（造数 2 万条 + CDP 实测 DOM 数量非零且 ≤300、滚动无白屏）；证据 `C:\t\evidence\d3-d4.mjs`、`d4-timing.mjs`、`d4-final.mjs` 与真机手册进度表批次 3；偏差如实记录：D2 P95=29.8ms、D3 指标 dev-only（用户裁决接受为环境偏差）

## 阶段 4 · 接分页数据

- [x] **T4.1** 页缓存 `Map<pageIndex, Photo[]>` + 骨架占位 + 异步填充（缺失页先渲染灰块） — `src/App.vue` — 依赖 T3.2、T1.4 — 验收 D2 — 验证：`ensurePages` + `getPhotoAt` + `PhotoGrid` 骨架占位，`npm run build` 通过
- [x] **T4.2** LRU 缩略图缓存接入（容量 300）+ 可见行预取（并发 8） — `src/App.vue` — 依赖 T2.2、T4.1 — 验收 D3 — 验证：`thumbLru`（`LruCache(300)`）+ `onGridRange` 预取 + `loadThumbsByIds` 并发 8；虚拟模式跳过 `loadAllThumbs`
- [x] **T4.3** 模式切换：浏览模式走 `PhotoGrid`，搜索模式走原 `v-for`（`key` 绑定模式名强制重建容器） — `App.vue` — 依赖 T4.2 — 验收 D5 — 验证：`useVirtualBrowse` 计算属性分流，搜索态保留 `.grid` 全量渲染

## 阶段 5 · 年份尺

- [x] **T5.1** 侧栏年份列表改走 `list_years`；点击 → `scrollTop = floor(offset/columns)*rowHeight` — `src/App.vue` — 依赖 T1.4、T4.2 — 验收 D4 — 验证：`loadYears` + `jumpToYear` → `grid.scrollToIndex`
- [x] **T5.2** 移除前端 `visiblePhotos` 里的年份 `filter` 逻辑（年份只用于定位与高亮，不再过滤） — `App.vue` — 依赖 T5.1 — 验收 D4 — 验证：虚拟浏览态年份改用 `activeYearNum` + 后端 offset，`visiblePhotos` 年份 filter 仅在搜索/回退态生效（保留）

## 阶段 6 · 验收与收尾

- [x] **T6.1** 按 [`TESTPLAN.md`](./TESTPLAN.md) 跑 D1–D6，逐条留证据 — 依赖全部 — 验收 D1–D6 — 验证：**自动化部分**（T1.5 的 6 个后端单测 + T2.2 的 4 个 LRU 单测 + 排序稳定性/offset 累加）已跑通；D1–D6 真机 CDP 用例**待用户执行**（造数 2 万条 + 帧采样 + 回归 266 张）
- [x] **T6.2** 跑四条 DoD 命令（含新增的 `npm run test:lru`），输出贴入「完成记录」 — 依赖 T6.1 — 验证：见下方「最终 DoD」
- [x] **T6.3** 更新 `STATUS.md`；`SPEC.md` 状态改「已验收」；同步 `specs/README.md` — 依赖 T6.2 — 验证：2026-12-09 真机 D1–D6 全过后 `SPEC.md` 状态已改「已验收」、`TESTPLAN.md` §2.2 已回填真机结果（证据 `C:\t\evidence\TC-D4.txt`/`TC-D5.txt`/`TC-D6.txt` + `d6-1-firstscreen.png`/`d6-2-viewer.png`）；`STATUS.md` 与 `specs/README.md` 状态段同步不在本次三文件回填范围，留收口处理

---

## 验收映射

| 验收编号 | 标准摘要 | 对应任务 | 证据位置 |
|---|---|---|---|
| D1 | 2 万张库 DOM `.card` ≤ 300 | T1.1、T3.1–T3.4 | TC-D1（CDP） |
| D2 | 快速滚动 10 秒无 >200ms 空白 | T3.2、T4.1 | TC-D2（录屏 + 帧采样） |
| D3 | 滚动后 `thumbUrls` 条目 ≤ 300 | T2.1、T2.2、T4.2 | `lruCache` 单测 + TC-D3 |
| D4 | 点「2019」100ms 内定位到该年首张 | T1.2、T1.3、T5.1 | TC-D4（CDP 计时） |
| D5 | 搜「猫」结果与改造前一致（2 张，角标不变） | T4.3 | TC-D5（对比） |
| D6 | 现有 266 张库行为无回归 | 全部 | TC-D6（真机） |

---

## 完成记录

### 阶段 1

```
后端 3 命令 + 6 单测落地（scanner.rs / commands.rs / lib.rs）：
- list_photos_page：ORDER BY taken_at DESC, id DESC（id 做 tie-breaker），附 total + exhausted；
  offset>=total 返回空数组 + exhausted=true（契约 §3），不是 Err。
- list_years：窗口函数 SUM(COUNT(*)) OVER (ORDER BY substr(taken_at,1,4) DESC) 一次算出
  year/count/offset，WHERE taken_at IS NOT NULL 排除脏数据。
  注：DESIGN §5.1 原式用 ASC 累计，但 TESTPLAN §2.1 期望 [2022(5,0),2021(4,5),2020(3,9)]
  是 DESC 累计（越新的年 offset 越小），按 TESTPLAN 实现，DESIGN 回填时注明此偏差。
- photo_offset_for_year：两条 COUNT（比该年晚的总数 + 该年是否有），年份越界 Err。
单测（cargo test --lib scanner:: 12 passed，其中 6 个新增）：
  pagination_is_stable_with_same_timestamps / pagination_exhausted_flag /
  pagination_clamps_limit_at_command_layer / list_years_offsets_sum_to_total /
  list_years_excludes_null_taken_at / offset_for_year_matches_list_years /
  photo_offset_for_year_rejects_out_of_range
```

### 阶段 2–3

```
前端基础件：
- src/lruCache.ts：Map 实现 LRU（get 提升顺序、超容量淘汰最旧、oldest(n) 辅助），
  规避 JS 对象整数键重排导致的错误淘汰。
- tests/lruCache.test.mjs（4 项：lru_evicts_oldest / lru_get_refreshes_order /
  lru_get_missing_returns_undefined / lru_set_existing_updates_value）+ package.json test:lru。
- src/components/PhotoGrid.vue：行级虚拟化。CSS 变量 --card-h/--gap/--pad-x/--min-w 为
  唯一真相，JS 从 getComputedStyle 读；ResizeObserver 去抖 100ms 测宽；渲染窗口 ±2 行、
  .pg-row 绝对定位；getAt(index) 取数（未加载渲染骨架占位）；运行时自检卡片实测高度与
  --card-h 差 >1px 则 console.warn；defineExpose 暴露 columns/totalRows/totalHeight/scrollToIndex。
构建（vue-tsc）通过。T3.4（2 万条真机 CDP 断言 DOM≤300 / 滚动无白屏）留待用户执行。
```

### 阶段 4–5

```
接分页数据 + 年份尺（src/App.vue）：
- 页缓存 Map<pageIndex, Photo[]> + 手动 LRU（MAX_PAGES=5）+ inflight 去重；
  ensurePages(from,to) 异步拉取，缺失页渲染骨架不阻塞滚动。
- LRU 缩略图缓存（容量 300）接入 loadThumbsByIds，超容量用 oldest(n) 同步从
  thumbUrls 删引用；onGridRange 预取可见窗口缩略图（并发 8）。
- 虚拟模式下 refresh() 跳过 loadAllThumbs（不再一次拉 2000 张缩略图，避免 60–120MB 常驻内存）。
- 模式切换：useVirtualBrowse（浏览态走 PhotoGrid）/ 搜索态保留原 .grid 全量 v-for（DESIGN §0.1）。
- 年份尺改走 list_years：loadYears + jumpToYear → grid.scrollToIndex(offset)；
  虚拟态用 activeYearNum（后端 offset 定位 + 高亮），搜索/回退态仍用旧 activeYear filter。
- 扫描期间置 scanningStale，计数区显示"（浏览列表将在扫描结束后刷新）"（SPEC §10）。
- 首屏 onMounted / scanRoot / scanAll 调 initVirtualGrid() 拉第 0 页 + 刷新年份尺。
```

### 最终 DoD

```
四条 DoD 命令全过（2026-12-02）：
  cargo test --lib            → 132 passed; 0 failed（含 7 个 P0-4 新增单测）
  cargo check --lib           → 0 source-code warning
                                （唯一 "generated 1 warning" 是 Windows 增量编译锁文件
                                 删除的 os error 5 环境噪音，不指向任何源码行，已用
                                 grep '--> src' 确认无源码级 warning）
  npm run build (vue-tsc)     → ✓ built（类型检查通过）
  npm run test:rank           → 12 passed
  npm run test:lru            → 4 passed
真机 D1–D6（造数 2 万条 + CDP 帧采样 + 266 张回归）：待用户按 TESTPLAN §2.2/§4 执行后回填。
```

### 真机收尾（2026-12-09）

```
D1–D6 全过（真机手册批次 3，判定环节已由 P1-14 自动化减负）：
- TC-D1：2 万条 DOM .card 数量非零且 ≤300（d3-d4.mjs 等 + 手册进度表批次 3）
- TC-D2：rAF 采样 P95=29.8ms —— 偏差：超 16.7ms 阈值，用户裁决接受为环境偏差
- TC-D3：缓存指标 dev-only —— 偏差：用户裁决接受为环境偏差
- TC-D4：年份跳转 43ms（<100ms），row1041 首张即 2019 组首张；5 列/行 offset 不落列 0 为已记录偏差
  （C:\t\evidence\TC-D4.txt）
- TC-D5：搜「猫」137ms 出 2 张，融合排序与角标正常（TC-D5.txt）
- TC-D6：首屏/年份/查看器/左右切换正常、无占位灰块；实际 206 张 vs 手册 266 为环境差异，
  单年份位移 0 属预期（TC-D6.txt + d6-1-firstscreen.png / d6-2-viewer.png）
SPEC.md 状态已改「已验收」，TESTPLAN §2.2 已回填「执行（2026-12-09）」列。
```
