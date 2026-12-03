# DESIGN · 主色提取与回填（P1-3）

> 上游：[`SPEC.md`](./SPEC.md)。通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-3 |
| 设计版本 | v2（2026-12-03） |
| 新增文件 | `migrations/0007_dominant_color.sql`、`src-tauri/src/dominant_color.rs` |
| 修改文件 | `db.rs`、`commands.rs`、`lib.rs`、`scanner.rs`、`AppState` |
| 新增依赖 | 无 |

---

## 1. 模块划分

| 文件 | 职责 |
|---|---|
| 0007 SQL | 状态表/索引/初始行；加列由 Rust 守卫 |
| `dominant_color.rs` | 直方图算法、HSL、回填 core、报告 |
| `commands.rs` | 3 命令、取消标志、注册 |
| `scanner.rs` | 缩略图生成后增量计算 |

## 2. 数据结构

```rust
pub const COLOR_VERSION: &str = "color-v1";
pub const BUCKETS: [&str; 8] = ["red","orange","yellow","green","cyan","blue","purple","monochrome"];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorBackfillResult {
    pub processed: i64,
    pub skipped: i64,
    pub failed: i64,
    pub cancelled: bool,
    pub remaining: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorReport {
    pub total: i64,
    pub with_color: i64,
    pub remaining: i64,
    pub by_bucket: BTreeMap<String, i64>,
}
```

## 3. 关键流程

### 3.1 直方图主色

```text
scale = 32 / max(width,height)
small = img.resize_exact(round(w*scale), round(h*scale), Triangle)
for each RGB:
  key = (r>>4, g>>4, b>>4)       // 4096 bins
  count[key] += 1
  sum[key] += (r,g,b)
winner = max count；并列时选 sum 亮度更高者，再按 key 字典序
hex = 平均值(winner sum / winner count)
bucket = hsl_bucket(hex)
```

必须使用实际像素数，不使用固定 1024。70/30 绿蓝分块会取绿色 bin。

### 3.2 回填状态机

```text
ensure items for dominant_color IS NULL
loop until limit or cancelled:
  item = next pending / retryable failed
  read thumbnail → fallback original
  success: UPDATE photos + item done
  missing: item skipped
  decode error: item failed, attempts+1, error_msg
  cancelled: stop, pending untouched
remaining = pending + failed(attempts<3)
```

`retryFailed=false` 时 failed 不自动重试；true 时只重试 attempts<3。

### 3.3 增量写入

`scanner::index_one` 生成缩略图后：

1. `image::open(thumb_path)` 成功 → 算主色。
2. 失败 → `image::open(original_path)`。
3. 成功 → `UPDATE photos SET dominant_color,color_bucket,color_version`。
4. 不影响照片入库结果；不把 `DynamicImage` 强行穿过 `Thumbnailer` trait。

**线程与锁**：回填命令 async，用独立扫描连接；每张短事务写回，不整段持有主连接锁。取消标志放 `AppState`，重启后默认 false。

## 4. 核心伪代码

```rust
pub fn from_dynamic_image(img: &DynamicImage) -> (String, &'static str) {
    let (w,h) = (img.width().max(1), img.height().max(1));
    let scale = 32.0 / w.max(h) as f32;
    let nw = (w as f32 * scale).round().max(1.0) as u32;
    let nh = (h as f32 * scale).round().max(1.0) as u32;
    let small = img.resize_exact(nw, nh, FilterType::Triangle).to_rgb8();
    let mut bins = HashMap::<u32, (u64,u64,u64,u64)>::new();
    for p in small.pixels() {
        let key = ((p[0]>>4) as u32)<<8 | ((p[1]>>4) as u32)<<4 | (p[2]>>4) as u32;
        let e = bins.entry(key).or_default();
        e.0 += 1; e.1 += p[0] as u64; e.2 += p[1] as u64; e.3 += p[2] as u64;
    }
    let (_,count,r,g,b) = bins.into_values()
        .max_by(|a,b| a.0.cmp(&b.0).then_with(|| (b.1+b.2+b.3).cmp(&(a.1+a.2+a.3))))
        .expect("至少一个像素");
    let rgb = ((r/count) as u8,(g/count) as u8,(b/count) as u8);
    (format!("#{:02X}{:02X}{:02X}",rgb.0,rgb.1,rgb.2), bucket_for(rgb))
}
```

## 5. 完整 SQL

```sql
INSERT OR IGNORE INTO color_backfill_items(photo_id,status,attempts,updated_at)
SELECT id,'pending',0,?1 FROM photos WHERE dominant_color IS NULL;

SELECT i.photo_id,i.attempts FROM color_backfill_items i
WHERE i.status='pending' OR (?1=1 AND i.status='failed' AND i.attempts<3)
ORDER BY i.photo_id LIMIT ?2;

UPDATE photos SET dominant_color=?1,color_bucket=?2,color_version=?3 WHERE id=?4;
UPDATE color_backfill_items SET status=?1,attempts=?2,error_msg=?3,updated_at=?4 WHERE photo_id=?5;

SELECT COUNT(*) FROM color_backfill_items
WHERE status='pending' OR (status='failed' AND attempts<3);
```

## 6. 性能预算

| 操作 | 目标 |
|---|---|
| 单张算法（1024×768） | < 10ms |
| 缩略图路径单张 | P95 < 30ms |
| 200 张回填 | < 6s |

## 7. 失败模式与处置

| 现象 | 处置 |
|---|---|
| 非正方形误除 | 使用实际像素数 + I3 测试 |
| 混合色误判 | 直方图取主簇 |
| 失败无限重试 | attempts<3 + retryFailed 显式 |
| 取消后丢进度 | item 状态持久化 |
| 缩略图损坏 | 回退原图 |

## 8. 实现顺序建议

1. 纯函数与 I2/I3。
2. 0007 与 I1。
3. 状态机/命令与 I4/I5。
4. scanner 增量与 I6。
5. 契约与全量回归。
