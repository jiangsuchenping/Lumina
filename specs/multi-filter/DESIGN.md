# DESIGN · 多维筛选查询与面板（P1-4）

> 上游：[`SPEC.md`](./SPEC.md)。通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-4 |
| 设计版本 | v2（2026-12-03） |
| 新增文件 | `src-tauri/src/filter.rs`、`src/components/FilterPanel.vue` |
| 修改文件 | `commands.rs`、`lib.rs`、`App.vue`、契约测试 |
| 新增依赖 | 无 |

---

## 1. 模块划分

| 文件 | 职责 |
|---|---|
| `filter.rs` | FilterInput、normalize、动态 SQL、options 聚合 |
| `commands.rs` | 2 命令薄封装 |
| `FilterPanel.vue` | 条件控件、chips、清空 |
| `App.vue` | 筛选态、分页重置、年份尺禁用 |

## 2. 数据结构

```rust
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterInput {
    pub year: Option<i32>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub color_bucket: Option<String>,
    pub tag_ids: Vec<String>,
    pub taken_from: Option<String>,   // YYYY-MM-DD
    pub taken_to: Option<String>,     // YYYY-MM-DD
    pub limit: i64,
    pub offset: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterOptions {
    pub years: Vec<YearCount>,
    pub cameras: Vec<CameraOption>,
    pub lenses: Vec<ValueCount>,
    pub color_buckets: Vec<ValueCount>,
    pub tags: Vec<TagOption>,
}
#[derive(Serialize)] #[serde(rename_all="camelCase")]
pub struct CameraOption { pub make: Option<String>, pub model: Option<String>, pub count: i64 }
```

## 3. 关键流程

### 3.1 动态 SQL

```text
SELECT p.*, m.camera_make, m.camera_model, m.lens_model
FROM photos p
LEFT JOIN metadata m ON m.photo_id=p.id
WHERE <P1-6 可见性 SQL>
  AND substr(p.taken_at,1,4)=?
  AND m.camera_make=?
  AND m.camera_model=?
  AND m.lens_model=?
  AND p.color_bucket=?
  AND substr(p.taken_at,1,10)>=?
  AND substr(p.taken_at,1,10)<=?
  AND EXISTS (SELECT 1 FROM photo_tags pt WHERE pt.photo_id=p.id AND pt.tag_id IN (...))
ORDER BY p.taken_at DESC,p.id DESC LIMIT ? OFFSET ?
```

相机/镜头空字符串归一化为 None；日期只接受严格 `YYYY-MM-DD` 并校验真实日历日期。

### 3.2 filter_options

```sql
SELECT substr(p.taken_at,1,4) AS year,COUNT(*) AS n
FROM photos p WHERE <visible> AND p.taken_at IS NOT NULL
GROUP BY year ORDER BY n DESC,year DESC;

SELECT m.camera_make,m.camera_model,COUNT(*) AS n
FROM photos p JOIN metadata m ON m.photo_id=p.id
WHERE <visible> AND (m.camera_make IS NOT NULL OR m.camera_model IS NOT NULL)
GROUP BY m.camera_make,m.camera_model ORDER BY n DESC,m.camera_make,m.camera_model;

SELECT m.lens_model AS value,COUNT(*) AS n
FROM photos p JOIN metadata m ON m.photo_id=p.id
WHERE <visible> AND m.lens_model IS NOT NULL AND m.lens_model<>''
GROUP BY m.lens_model ORDER BY n DESC,m.lens_model;

SELECT p.color_bucket AS value,COUNT(*) AS n
FROM photos p WHERE <visible> AND p.color_bucket IS NOT NULL
GROUP BY p.color_bucket ORDER BY n DESC,p.color_bucket;

SELECT t.id AS value,t.name AS label,COUNT(pt.photo_id) AS n
FROM tags t JOIN photo_tags pt ON pt.tag_id=t.id
JOIN photos p ON p.id=pt.photo_id
WHERE <visible>
GROUP BY t.id ORDER BY n DESC,t.name COLLATE NOCASE,t.id;
```

### 3.3 前端编排

1. FilterPanel emit change。
2. App.vue 保存 filter、page=0、清网格。
3. 调 `filter_photos`。
4. 筛选态隐藏/禁用年份尺，显示 chips。
5. 清空 → filter={} → 调 `list_photos_page` 并恢复年份尺。

**线程与锁**：两命令 async，短锁；total 与 items 在同一锁范围内完成，避免并发扫描导致总数漂移。

## 4. normalize 伪代码

```rust
fn normalize(mut self) -> Result<Self,String> {
    self.camera_make = clean(self.camera_make);
    self.camera_model = clean(self.camera_model);
    self.lens_model = clean(self.lens_model);
    self.color_bucket = clean(self.color_bucket);
    self.tag_ids.sort(); self.tag_ids.dedup();
    if self.tag_ids.len()>500 { return Err("最多 500 个标签".into()); }
    if let Some(y)=self.year { if !(1900..=2100).contains(&y) { return Err("年份超出范围".into()); } }
    if let Some(c)=&self.color_bucket { if !BUCKETS.contains(&c.as_str()) { return Err("颜色值无效".into()); } }
    validate_date_pair(&self.taken_from,&self.taken_to)?;
    self.limit=self.limit.clamp(1,500); self.offset=self.offset.max(0);
    Ok(self)
}
```

## 5. 性能预算

| 操作 | 目标 |
|---|---|
| filter_photos（2 万张、5 条件） | <300ms |
| filter_options（2 万张） | <200ms |
| 前端切换 | <300ms（真机留用户） |

## 6. 失败模式与处置

| 现象 | 处置 |
|---|---|
| 相机零结果 | 确认 metadata 已索引 |
| 日期边界漏 | 子串包含两端 + J7 日期用例 |
| 标签重复 | EXISTS |
| 去重遗漏 | 复用 P1-6 SQL |
| 年份尺冲突 | 筛选态禁用 |

## 7. 实现顺序建议

1. FilterInput/normalize。
2. filter_photos_core + J1–J5。
3. filter_options + J6。
4. 命令、UI、J7。
5. 契约与全量回归。
