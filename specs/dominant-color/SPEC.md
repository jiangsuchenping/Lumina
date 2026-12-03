# SPEC · 主色提取与回填（P1-3）

| 项 | 值 |
|---|---|
| 规范 ID | P1-3 |
| 状态 | 已验收（2026-12-04：TASKS 16/16，I1–I6 全由自动化覆盖，test-all 12 组 0 失败；本模块无 UI，TESTPLAN §4 颜色筛选真机归 P1-4，届时一并真机复验） |
| 优先级 | P1（多维筛选前置） |
| 依赖 | 无；0007 独立于 P1-1 |
| 参考 | PhotoPrism（主色筛选思路，不拷贝代码） |
| 影响模块 | `migrations/0007_dominant_color.sql`、`src-tauri/src/dominant_color.rs`（新增）、`db.rs`、`commands.rs`、`scanner.rs`、`lib.rs` |
| 迁移编号 | 0007 |
| 验收编号 | I1–I6 |

---

## 1. 问题与证据

当前没有主色列或回填状态机。P1-4 需要稳定色桶，但原草案有两个问题：`image::resize(32,32)` 保持宽高比，非正方形图并非 1024 像素；简单 RGB 均值也不能保证“70% 绿 + 30% 蓝”归 green。

本模块改为**缩略图直方图主色**：先按比例缩到最长边 32，再量化 RGB 统计占比最高的颜色簇。

## 2. 目标

1. 定义 8 色桶：`red/orange/yellow/green/cyan/blue/purple/monochrome`。
2. 计算 `#RRGGBB` 主色与色桶，算法版本 `color-v1`。
3. 0007 增加 `photos.dominant_color/color_bucket/color_version`，并建回填状态表。
4. 新扫描照片增量写主色；已有照片通过可取消、可续跑、有终止条件的回填命令处理。
5. 失败项持久化，不重复无限重试；`remaining` 提供明确进度。

## 3. 非目标

- 不做调色板、k-means、主体分割或语义颜色搜索。
- 不做颜色筛选 UI（P1-4）。
- 不写 XMP、不改原图。
- 不引入新依赖。

## 4. 用户故事

- 我新加的照片自动带主色。
- 老照片可以分批回填，取消后下次继续。
- 混合色图按占比归类，不被简单平均色误导。

## 5. 设计

### 5.1 数据模型

0007：

```sql
ALTER TABLE photos ADD COLUMN dominant_color TEXT;
ALTER TABLE photos ADD COLUMN color_bucket TEXT;
ALTER TABLE photos ADD COLUMN color_version TEXT;

CREATE TABLE IF NOT EXISTS color_backfill_state (
  id INTEGER PRIMARY KEY CHECK(id=1),
  cancelled INTEGER NOT NULL DEFAULT 0,
  last_run_at TEXT
);
CREATE TABLE IF NOT EXISTS color_backfill_items (
  photo_id TEXT PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
  status TEXT NOT NULL,              -- pending|done|skipped|failed
  attempts INTEGER NOT NULL DEFAULT 0,
  error_msg TEXT,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_color_backfill_status ON color_backfill_items(status,photo_id);
INSERT OR IGNORE INTO color_backfill_state(id,cancelled) VALUES(1,0);
```

加列由 `table_has_column` 守卫；DDL、加列、版本号在 0007 事务内。

### 5.2 接口

- `backfill_colors({ limit?, retryFailed? })` → `ColorBackfillResult`
- `cancel_color_backfill()` → `{ cancelled: boolean }`
- `color_report()` → `ColorReport`

### 5.3 流程

**初始化**：首次回填把 `dominant_color IS NULL` 的照片插入 items（pending）。

**批处理**：选 pending，或 retryFailed=true 时选 attempts<3 的 failed；按 photo_id 排序，逐张读缩略图（优先）或原图；写两列与 version；更新 item 状态/attempts/error。每张前检查取消标志。

**终止条件**：没有 pending 且没有符合重试条件的 failed。`remaining` 返回 pending + 可重试 failed 数量；skipped/failed 终态不阻塞其他照片。

**增量**：缩略图生成成功后读取缩略图算主色；缩略图失败则读原图；两条都失败不影响照片入库，只不写颜色。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| 原图 missing | item=skipped |
| 缩略图损坏 | 回退原图 |
| 两路解码失败 | item=failed，error_msg 截断 500 |
| 取消 | 当前张处理完后停止，返回 cancelled=true |
| 非正 limit | Err |

## 6. 红线与约束

- 只读原图，只写索引。
- 回填状态可抛弃；删库后可从原图重算。
- 不引入新依赖。
- 取消不是删除：pending/failed 状态保留。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| I1 | v6→v7 加 3 列、2 状态表，幂等且数据不丢 | `migration_0007_from_v6_adds_color_schema` |
| I2 | 纯红/蓝/灰/近黑/近白分类正确 | `dominant_color_classifies_pure_colors` |
| I3 | 70% 绿+30% 蓝归 green；非正方形图除数正确 | `dominant_color_histogram_and_aspect_ratio` |
| I4 | 20 张（18 正常+1 missing+1 损坏）计数和=20，重复调用不重做成功项 | `backfill_colors_counts_every_photo` |
| I5 | 取消后 pending 保留，再次调用从剩余项继续；remaining 最终归零 | `backfill_colors_cancel_and_resume` |
| I6 | 临时库真实扫描 20 张，主色覆盖率 100%，单张 P95 <30ms | `perf_e2e.rs` + `perf-report.py` |

## 8. 测试计划

- 纯函数用 64×64、1024×768、768×1024 图片。
- 回填用临时库 20 张真实 PNG，含 missing/损坏各 1。
- 性能证据来自真实扫描日志，不用合成数据。

## 9. 任务拆分

1. 0007 迁移与 I1。
2. 直方图算法与 I2/I3。
3. 回填状态机、命令与 I4/I5。
4. scanner 增量接入与 I6。
5. 契约与全量回归。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| resize 后像素数不是 1024 | 使用实际 `width*height`，测试非正方形 |
| 平均色误判 | 4bit/通道直方图取占比最高簇 |
| 回填无限循环 | items 状态机 + attempts 上限 + remaining |
| 取消无效 | 每张前检查，状态持久化 |
| 回滚 | 保留迁移；已填颜色可重算 |

**已知限制**：主色是整图统计，不是主体色；大面积背景可能主导结果。
