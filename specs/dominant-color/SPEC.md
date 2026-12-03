# SPEC · 主色提取与回填（P1-3）

| 项 | 值 |
|---|---|
| 规范 ID | P1-3 |
| 状态 | 草案 |
| 优先级 | P1（第一梯队，多维筛选前置） |
| 依赖 | P1-1（`photos.color_bucket` 列） |
| 参考 | PhotoPrism（主色筛选，只借鉴思路不抄代码，AGPL-3.0） |
| 影响模块 | `migrations/0007_dominant_color.sql`、`src-tauri/src/dominant_color.rs`（新增）、`src-tauri/src/commands.rs` |
| 迁移编号 | 0007（已登记，未落地） |
| 验收编号 | I1–I5 |

---

## 1. 问题与证据

`grep -nE 'color|palette' src-tauri/src/scanner.rs` 无匹配：`image` crate 已在缩略图生成路径中解码图片（`Thumbnailer` trait），但**只输出缩略图文件，不提取任何颜色信息**。

P1-1 预留了 `photos.color_bucket` 空列，但没人回填；P1-4 的多维筛选若支持「按主色筛选」，需要一个稳定、可索引、可解释的颜色维度。

证据：现有 `scanner.rs::ensure_thumb` 已把图片解码为 `DynamicImage`（`image` crate），主色提取可复用这一次解码，无需二次读盘。

## 2. 目标

1. 定义 8 个粗粒度色桶：`red / orange / yellow / green / cyan / blue / purple / monochrome`（含灰阶/黑白），写入 `photos.color_bucket`。
2. 用 HSL 色彩空间做归类：低饱和度（S < 0.15）归 `monochrome`，其余按色相 H 均分 7 段。
3. 提供回填命令 `backfill_colors`：扫描已有照片，从缩略图（优先）或原图提取主色，低优先级、可中断、可断点续跑（复用 P0-1 队列或独立游标）。
4. 增量扫描时顺带提取：新照片在 `ensure_thumb` 路径上算出 color_bucket，不额外读盘。
5. 迁移 0007 加 `photos.dominant_color TEXT` 列（存 `#RRGGBB` 精确值，`color_bucket` 存粗桶），满足 `CONVENTIONS.md` §5 幂等约定。

## 3. 非目标

- 不做调色板（palette）提取或颜色聚类（k-means）——只要一个主色。
- 不做按主色的语义搜索（那是 CLIP 的事）。
- 不做颜色筛选 UI（P1-4）。
- 不写 XMP（P1-8）。
- 不改缩略图生成逻辑本身（只在同一次解码里多算一个值）。
- 不动原图。

## 4. 用户故事

- 我想找「那张蓝调的海边照片」，按颜色筛比按文件名/年份快。
- 我库里有 266 张老照片，希望一次性回填主色，不用重新扫描原图。
- 我新加的照片希望能自动有主色，不需要手动触发回填。

## 5. 设计

### 5.1 数据模型

迁移 0007：`ALTER TABLE photos ADD COLUMN dominant_color TEXT`（`NULL` 允许）。`color_bucket` 来自 P1-1 的 0006。两列分工：

| 列 | 含义 | 写入方 |
|---|---|---|
| `dominant_color` | `#RRGGBB` 精确主色 | 本模块 |
| `color_bucket` | 8 色桶枚举 | 本模块 |

### 5.2 接口

- `backfill_colors({ limit?: number })` → `ColorBackfillResult { processed, skipped, failed }`（async）
- `color_report()` → `{ total, withColor, byBucket: Record<string, number> }`（sync，诊断用）
- 增量路径：`ensure_thumb` 内部调用 `dominant_color::from_dynamic_image(&img)`（非命令）

### 5.3 流程

**增量**：`index_one` → `ensure_thumb` 解码 `DynamicImage` → 同时 `dominant_color::from_dynamic_image` → `UPDATE photos SET dominant_color=?, color_bucket=? WHERE id=?`。

**回填**：`backfill_colors` → 查 `SELECT ... FROM photos WHERE dominant_color IS NULL LIMIT ?` → 对每张：优先读缩略图文件（若存在且能解码）→ 否则读原图 → 算主色 → 写两列 → 下一条。失败累计 `failed`，不中断整批。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| 缩略图损坏 | 降级读原图；仍失败记 `failed`，跳过 |
| 原图不存在（`is_missing`） | 记 `skipped`，不改列 |
| 图片无法解码 | 记 `failed`，`error_msg` 截断 500 入库（如用队列） |
| color_bucket 枚举之外 | 不会出现（算法封闭输出） |

## 6. 红线与约束

- 遵守 `CONVENTIONS.md` §5：加列用 `table_has_column` 守卫；禁止重建表。
- 回填只写 `photos` 的两列，**不碰原图**（红线 1）。
- 索引可抛弃：主色可从缩略图/原图重算，删列后能重建（红线 2）。
- 不引入新依赖：`image` crate 已在依赖中（`to_rgb8` / `resize` 已可用），HSL 换算自己写约 30 行（避免引入 `palette` crate，需走依赖核查）。
- 源图读取走现有只读路径，不写 mtime。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| I1 | 迁移 0007 加 `dominant_color` 列，幂等可重复执行，v6→v7 数据不丢 | 单测：`migration_0007_from_v6_adds_dominant_color` |
| I2 | 纯色图（红/蓝/灰）主色归类正确：`#FF0000→red`、`#0000FF→blue`、灰阶→`monochrome` | 单测：`dominant_color_classifies_pure_colors` |
| I3 | 混合色图（70% 绿 + 30% 蓝）主色为 `green` | 单测：`dominant_color_weighted_by_pixels` |
| I4 | 回填跳过 missing/损坏照片，`processed+skipped+failed` = 扫描总数 | 单测：`backfill_colors_counts_every_photo` |
| I5 | 266 张真实库回填 100% 覆盖，P95 单张 < 30ms（缩略图路径） | 临时库真实扫描 + `perf-report.py` 聚合 |

## 8. 测试计划

- 内存库造纯色/混合色 PNG（用 `image` crate 的 `RgbImage::from_pixel`，如 `clip_e2e.rs` 的造图写法），直接调 `from_dynamic_image` 测 I2/I3。
- 临时库造 20 张图跑 `backfill_colors`，验证 I4/I5。
- `perf-report.py` 聚合真实 `index_one` 埋点的 P95（现有 P95 基线 77ms，主色提取增量应 < 30ms）。

## 9. 任务拆分

1. `migrations/0007_dominant_color.sql`（加列语句单列，守卫在 db.rs）。
2. `db.rs`：`MIGRATION_0007` + `run_migrations` 分支 + `SCHEMA_VERSION=7` + 加列守卫。
3. `dominant_color.rs`：`from_dynamic_image`（HSL 换算 + 8 桶归类）+ `ColorBackfillResult` / `ColorReport`。
4. `commands.rs`：`backfill_colors`（async）+ `color_report`（sync）+ 注册。
5. `scanner.rs::index_one`：在 `ensure_thumb` 后写入两列（增量）。
6. 单测 I1–I4 + 临时库实测 I5 + 全量回归。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| HSL 换算浮点边界（H=360 vs H=0） | 归一化到 `[0,360)`，`H==360` 视作 0；单测钉边界 |
| 主色算法受压缩噪声影响 | 先缩到 32×32 再做像素统计，抑制噪声；色桶是粗粒度，容错高 |
| 回填期间用户删图 | 逐张查存在性，缺失记 `skipped`；不中断整批 |
| 回填与原图扫描并发写同一列 | 两处都写相同值（幂等），不冲突；SQLite 写锁串行化 |
| 回滚 | 迁移只加列，删除 0007 文件、回退 `SCHEMA_VERSION`；已填值留在库中不影响旧版本 |

**已知限制**：主色基于整图统计，不做主体分割——大面积背景（如纯白天空）会主导结果。这是「主色」不是「主体色」，筛选结果用于粗定位，不保证语义准确。
