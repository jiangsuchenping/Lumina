# TASKS · 虚拟滚动与分页

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P0-4 |
| 当前进度 | **0 / 19** |
| 迁移编号占用 | **无** |
| 依赖 | 无（可与 P0-1 并行） |
| 最后更新 | 2026-12-02 |

---

## 阶段 1 · 后端查询（不依赖前端，可先独立交付）

- [ ] **T1.1** `list_photos_page(conn, limit, offset)`：`ORDER BY taken_at DESC, id DESC`（**必须**加 `id` 做 tie-breaker），返回 `{ items, total, exhausted }` — `src-tauri/src/scanner.rs` — 验收 D1
- [ ] **T1.2** `list_years(conn)`：窗口函数一次算出 `year/count/offset`，`WHERE taken_at IS NOT NULL` — `scanner.rs` — 验收 D4
- [ ] **T1.3** `photo_offset_for_year(conn, year)`：单条 `COUNT(*)` + `exists` 判定；年份越界返回 Err — `scanner.rs` — 验收 D4
- [ ] **T1.4** 命令层 3 个：`list_photos_page`(async) / `list_years`(async) / `photo_offset_for_year`(sync)，注册 — `commands.rs`、`lib.rs` — 依赖 T1.3 — 契约 §1
- [ ] **T1.5** 单测：造 20 条含同 `taken_at` 的记录，连续分页（每页 7 条）三次，断言无重复无遗漏；`list_years` 的 `offset` 累加等于 total；年份越界报错 — `scanner.rs` 内 — 依赖 T1.3 — 验收 D4

## 阶段 2 · 前端基础件（纯逻辑，可单测）

- [ ] **T2.1** `src/lruCache.ts`：`Map` 实现，`get` 提升顺序，超容量淘汰最旧 — `src/lruCache.ts` — 验收 D3
- [ ] **T2.2** 单测：容量 3 时插入 4 个，最旧的被淘汰；`get` 后该项不会被优先淘汰 — `tests/lruCache.test.mjs` + `package.json` 的 `test:lru` 脚本 — 依赖 T2.1 — 验收 D3

## 阶段 3 · 虚拟化网格（用假数据，不接后端）

- [ ] **T3.1** `PhotoGrid.vue`：CSS 变量 `--card-h/--gap/--pad-x/--min-w`，`.card { height: var(--card-h) }`；JS 从 `getComputedStyle` 读同一份变量 — `src/components/PhotoGrid.vue` — 验收 D1
- [ ] **T3.2** 行级虚拟化：`ResizeObserver`（去抖 100ms）测宽度 → 算 `columns` / `rowHeight` / `totalRows`；渲染窗口 ±2 行；`.row` 绝对定位 — `PhotoGrid.vue` — 依赖 T3.1 — 验收 D1/D2
- [ ] **T3.3** 运行时自检：首张卡片实测高度与 `--card-h` 差 >1px 时 `console.warn` — `PhotoGrid.vue` — 依赖 T3.1 — 契约（防行高漂移）
- [ ] **T3.4** 用 2 万条假数据单独跑：CDP 断言 `.card` 数量 ≤300，滚动无白屏 — 真机 — 依赖 T3.2 — 验收 D1/D2

## 阶段 4 · 接分页数据

- [ ] **T4.1** 页缓存 `Map<pageIndex, Photo[]>` + 骨架占位 + 异步填充（缺失页先渲染灰块） — `src/App.vue` — 依赖 T3.2、T1.4 — 验收 D2
- [ ] **T4.2** LRU 缩略图缓存接入（容量 300）+ 可见行 ±1 行预取（并发 8） — `src/App.vue` — 依赖 T2.2、T4.1 — 验收 D3
- [ ] **T4.3** 模式切换：浏览模式走 `PhotoGrid`，搜索模式走原 `v-for`（`key` 绑定模式名强制重建容器） — `App.vue` — 依赖 T4.2 — 验收 D5

## 阶段 5 · 年份尺

- [ ] **T5.1** 侧栏年份列表改走 `list_years`；点击 → `scrollTop = floor(offset/columns)*rowHeight` — `src/App.vue` — 依赖 T1.4、T4.2 — 验收 D4
- [ ] **T5.2** 移除前端 `visiblePhotos` 里的年份 `filter` 逻辑（年份只用于定位与高亮，不再过滤） — `App.vue` — 依赖 T5.1 — 验收 D4

## 阶段 6 · 验收与收尾

- [ ] **T6.1** 按 [`TESTPLAN.md`](./TESTPLAN.md) 跑 D1–D6，逐条留证据 — 依赖全部 — 验收 D1–D6
- [ ] **T6.2** 跑四条 DoD 命令（含新增的 `npm run test:lru`），输出贴入「完成记录」 — 依赖 T6.1
- [ ] **T6.3** 更新 `STATUS.md`；`SPEC.md` 状态改「已验收」；同步 `specs/README.md` — 依赖 T6.2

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
（待填）
```

### 阶段 2–3

```
（待填）
```

### 阶段 4–5

```
（待填）
```

### 最终 DoD

```
（待填）
```
