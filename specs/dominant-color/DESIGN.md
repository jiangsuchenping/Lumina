# DESIGN · 主色提取与回填（P1-3）

> 上游：[`SPEC.md`](./SPEC.md)（P1-3）。本文件只写「怎么实现」，验收标准在 SPEC。
> 通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)，不重复。

| 项 | 值 |
|---|---|
| 对应规范 | P1-3 |
| 设计版本 | v1（2026-12-03） |
| 新增文件 | `migrations/0007_dominant_color.sql`、`src-tauri/src/dominant_color.rs` |
| 修改文件 | `db.rs`、`commands.rs`、`lib.rs`、`scanner.rs` |
| 新增依赖 | 无（复用 `image` crate） |

---

## 1. 模块划分

| 文件 | 职责 | 可见性 |
|---|---|---|
| `migrations/0007_dominant_color.sql` | 加列 DDL（守卫在 db.rs） | 文件级 |
| `dominant_color.rs::from_dynamic_image` | 纯函数：图片 → (hex, bucket) | `pub fn` |
| `dominant_color.rs::backfill_core` | 纯 DB 回填：遍历缺失照片 | `pub(crate) fn` |
| `commands.rs` | 2 个命令封装 | `pub` |
| `scanner.rs::index_one` | 增量写入两列（在 ensure_thumb 后） | 已有函数内改 |

## 2. 数据结构

```rust
// src-tauri/src/dominant_color.rs
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorBackfillResult {
    pub processed: i64,
    pub skipped: i64,
    pub failed: i64,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorReport {
    pub total: i64,
    pub with_color: i64,
    pub by_bucket: std::collections::BTreeMap<String, i64>,
}

/// 8 色桶，固定顺序便于筛选面板排序
pub const BUCKETS: [&str; 8] = [
    "red", "orange", "yellow", "green", "cyan", "blue", "purple", "monochrome",
];
```

前端 interface（`P1-4` 消费）：

```ts
export interface ColorBackfillResult { processed: number; skipped: number; failed: number }
export interface ColorReport { total: number; withColor: number; byBucket: Record<string, number> }
```

## 3. 关键流程

### 3.1 `from_dynamic_image`（纯函数，无 IO）

1. `img.resize(32, 32, FilterType::Triangle)` → `to_rgb8()`。
2. 逐像素累加 R/G/B（.getIntensity 权重可用简单平均，避免亮度偏差）。
3. 平均色转 HSL：`max/min` 求 L；S = (max-min)/(1-|2L-1|)；H 按最大分量分支计算，归一化 `[0,360)`。
4. 归类：`S < 0.15 || L < 0.08 || L > 0.95` → `monochrome`；否则 `H/45` 映射前 7 桶（0→red, 1→orange, ..., 6→purple），`H>=315` 归 red。
5. 返回 `(format!("#{:02X}{:02X}{:02X}", r,g,b), bucket)`。

### 3.2 回填 `backfill_core`

1. `SELECT id FROM photos WHERE dominant_color IS NULL LIMIT ?1`（`limit` 默认 200，上限 2000）。
2. 对每张：`thumb_path = thumb_dir(photo_id)`；若存在且能 `image::open` → 用之；否则读 `files.path` 原图；再失败记 `failed`。
3. 算 `(hex, bucket)` → `UPDATE photos SET dominant_color=?1, color_bucket=?2 WHERE id=?3`。
4. 累计返回 `ColorBackfillResult`。

### 3.3 增量写入

`scanner.rs::index_one` 在 `ensure_thumb(conn, &photo_id, path)` 之后，用已解码的 `DynamicImage` 直接调 `from_dynamic_image`，一次 `UPDATE`。**关键**：`ensure_thumb` 内部已解码，改造为返回 `Option<DynamicImage>` 复用，避免二次读盘；若改动成本高，退而求其次读缩略图文件（P95 增加约 5-10ms，仍在预算内）。

**线程与锁**：`backfill_colors` 标 `#[tauri::command(async)]`，用 `open_scan_conn(&state)` 独立连接（CONVENTIONS §6 长任务），不整段持有主连接锁；`color_report` 单条聚合，sync。

## 4. 核心算法 / 伪代码

```rust
pub fn from_dynamic_image(img: &DynamicImage) -> (String, &'static str) {
    let small = img.resize(32, 32, image::imageops::FilterType::Triangle).to_rgb8();
    let (mut r, mut g, mut b) = (0u64, 0u64, 0u64);
    for p in small.pixels() { r += p[0] as u64; g += p[1] as u64; b += p[2] as u64; }
    let n = (32 * 32) as u64;
    let (r, g, b) = ((r/n) as u8, (g/n) as u8, (b/n) as u8);
    let (h, s, l) = rgb_to_hsl(r, g, b);
    let bucket = if s < 0.15 || l < 0.08 || l > 0.95 { "monochrome" }
                 else { BUCKETS[(h / 45.0) as usize % 7] };
    (format!("#{:02X}{:02X}{:02X}", r, g, b), bucket)
}
```

⚠️ `h/45` 当 `h=360` 需先归一化到 `[0,360)`；`%7` 把 315-360 归 red（索引 0），符合色环。

## 5. 完整 SQL

```sql
-- 待回填队列（可重复调用直到返回 0）
SELECT id FROM photos WHERE dominant_color IS NULL ORDER BY id LIMIT ?1;

-- 缩略图路径优先读文件；原图路径兜底
SELECT path FROM files WHERE photo_id=?1 AND is_missing=0 ORDER BY id LIMIT 1;

-- 写入（增量与回填共用）
UPDATE photos SET dominant_color=?1, color_bucket=?2 WHERE id=?3;

-- 诊断报告
SELECT COUNT(*) AS total,
       SUM(CASE WHEN dominant_color IS NOT NULL THEN 1 ELSE 0 END) AS with_color,
       color_bucket, COUNT(*) AS n
FROM photos GROUP BY color_bucket;
```

## 6. 性能预算

| 操作 | 目标 | 测量方式 |
|---|---|---|
| `from_dynamic_image`（1024×768 → 32×32） | < 10ms | 单测 `Instant` 计时 |
| `index_one` 增量写入（含解码复用） | 相比现有 P95 77ms 增量 < 30ms | `perf-report.py --op index_one` 对比基线 |
| `backfill_colors` 200 张（缩略图路径） | < 6s | 临时库实测 |

## 7. 失败模式与处置

| 现象 | 检测点 | 处置 | 用户可见 |
|---|---|---|---|
| 缩略图文件存在但损坏 | `image::open` Err | 降级读原图 | 否 |
| 原图 missing | `is_missing=1` | 记 `skipped` | 否（回填结果里可见） |
| 两路都解码失败 | 两次 Err | 记 `failed`，继续下一条 | 是（结果数字） |
| 迁移加列与增量写入并发 | `table_has_column` 守卫 | 迁移只在启动执行，运行时列必存在 | 否 |

## 8. 实现顺序建议

1. 先写 `dominant_color.rs` 的纯函数 + I2/I3 单测（不依赖 DB、不依赖迁移）。
2. 再写迁移 0007 + db.rs 分支 + I1 单测。
3. 写 `backfill_core` + I4 单测（临时库）。
4. 最后接 `commands.rs` 命令与 `scanner.rs` 增量写入，跑 I5 真实扫描。
5. 全量回归 + 契约测试扩条目。

为什么先纯函数：颜色归类是本模块唯一有算法风险的部分，先钉住单测能防止后面混进 DB/IO 问题。
