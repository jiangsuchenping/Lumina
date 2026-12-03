# DESIGN · 多维筛选查询与面板（P1-4）

> 上游：[`SPEC.md`](./SPEC.md)（P1-4）。本文件只写「怎么实现」，验收标准在 SPEC。
> 通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)，不重复。

| 项 | 值 |
|---|---|
| 对应规范 | P1-4 |
| 设计版本 | v1（2026-12-03） |
| 新增文件 | `src-tauri/src/filter.rs`、`src/components/FilterPanel.vue` |
| 修改文件 | `commands.rs`、`lib.rs`、`App.vue`、`tests/contract.test.mjs`、`hardening.rs` |
| 新增依赖 | 无 |

---

## 1. 模块划分

| 文件 | 职责 | 可见性 |
|---|---|---|
| `filter.rs::FilterInput` | 条件解析与归一化（trim、去重、范围校验） | `pub` |
| `filter.rs::filter_photos_core` | 动态 SQL + 执行 + 返回 `PhotoPage` | `pub(crate)` |
| `filter.rs::filter_options_core` | 各维度可选值聚合 | `pub(crate)` |
| `commands.rs` | 2 命令封装 | `pub` |
| `FilterPanel.vue` | 筛选控件 UI | 组件 |
| `App.vue` | 筛选态编排、分页重置、网格协同 | — |

分层理由：`FilterInput` 是纯逻辑（可单测），SQL 构造只依赖 `Connection`（内存库可测），命令层只加锁——与 `P1-2` 的 core/command 分层一致。

## 2. 数据结构

```rust
// src-tauri/src/filter.rs
#[derive(Default)]
pub struct FilterInput {
    pub year: Option<i32>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub color_bucket: Option<String>,   // 8 桶之一（P1-3::BUCKETS）
    pub tag_ids: Vec<String>,           // 内部 OR
    pub taken_from: Option<String>,     // RFC3339 日期前缀
    pub taken_to: Option<String>,
    pub limit: i64,                     // 默认 200，clamp 1..500
    pub offset: i64,                    // 默认 0，max(0)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterOptions {
    pub years: Vec<YearCount>,          // { year, count }
    pub cameras: Vec<ValueCount>,       // { value, count }（make + model 组合展示）
    pub lenses: Vec<ValueCount>,
    pub color_buckets: Vec<ValueCount>,
    pub tags: Vec<ValueCount>,          // { value: tagId, label: tagName, count }
}
```

前端 interface（`src/components/FilterPanel.vue`）：

```ts
export interface FilterOptions {
  years: { year: number; count: number }[];
  cameras: { value: string; count: number }[];
  lenses: { value: string; count: number }[];
  colorBuckets: { value: string; count: number }[];
  tags: { value: string; label: string; count: number }[];
}
```

## 3. 关键流程

### 3.1 `filter_photos_core` 动态 SQL 构造

```
sql = "SELECT p.* FROM photos p WHERE 1=1"
args = []
if year:          sql += " AND substr(p.taken_at,1,4)=?"; args.push(format!("{:04}", year))
if camera_make:   sql += " AND p.camera_make=?"; args.push(make)
if camera_model:  sql += " AND p.camera_model=?"; args.push(model)
if lens_model:    sql += " AND p.lens_model=?"; args.push(lens)
if color_bucket:  sql += " AND p.color_bucket=?"; args.push(bucket)
if taken_from:    sql += " AND p.taken_at>=?"; args.push(from)
if taken_to:      sql += " AND p.taken_at<=?"; args.push(to)
if tag_ids:       sql += " AND EXISTS (SELECT 1 FROM photo_tags pt WHERE pt.photo_id=p.id AND pt.tag_id IN (...))"
sql += " ORDER BY p.taken_at DESC, p.id DESC LIMIT ? OFFSET ?"
```

total 用同一套 WHERE 的另一条 `SELECT COUNT(*)`（简单可靠，优先于窗口函数；两次查询都在同一短锁内）。

### 3.2 `filter_options_core`

5 条聚合 SQL，全部 `GROUP BY ... ORDER BY count DESC, value ASC`：

```sql
SELECT substr(taken_at,1,4) AS year, COUNT(*) AS n FROM photos
WHERE taken_at IS NOT NULL GROUP BY year ORDER BY n DESC;
SELECT camera_model AS value, COUNT(*) AS n FROM photos
WHERE camera_model IS NOT NULL AND camera_model<>'' GROUP BY value ORDER BY n DESC;
SELECT color_bucket AS value, COUNT(*) AS n FROM photos
WHERE color_bucket IS NOT NULL GROUP BY value ORDER BY n DESC;
SELECT t.id AS value, t.name AS label, COUNT(pt.photo_id) AS n
FROM tags t LEFT JOIN photo_tags pt ON pt.tag_id=t.id
GROUP BY t.id ORDER BY n DESC;
```

**年份尺协同（SPEC 悬而未决项，本设计定稿为方案 A）**：筛选态下 `App.vue` 用 `filter_options().years` 重绘年份尺，点击年份写入 `FilterInput.year` 重新筛选；清空筛选时恢复 `list_years()`。理由：保持「筛选态只有一个数据源」，避免两套年份集合混用。

### 3.3 前端编排

1. `FilterPanel` 控件变化 → emit `change(FilterInput)`。
2. `App.vue` 收到 → `filter.value = input`、`page = 0`、`grid.clear()`。
3. 调 `filter_photos({ ...filter, limit, offset })` → 填网格。
4. 若 `total=0` 显示空态；否显示命中数。
5. 「清空」按钮 → `filter = {}` → 走回 `list_photos_page` 全量路径。

**线程与锁**：`filter_photos` 标 `#[tauri::command(async)]`（可能有大库聚合），`filter_options` 也标 async；两者都走 `state.conn`，拿到数据立即释放。

## 4. 核心算法 / 伪代码

```rust
impl FilterInput {
    fn normalize(mut self) -> Result<Self, String> {
        // 全空白 → None；trim；tagIds 去重；year 范围；limit/offset clamp
        self.camera_make = clean(self.camera_make);
        self.tag_ids.sort(); self.tag_ids.dedup();
        if self.tag_ids.len() > 500 { return Err("最多 500 个标签".into()); }
        if let Some(y) = self.year { if !(1900..=2100).contains(&y) { return Err("年份超出范围".into()); } }
        self.limit = self.limit.clamp(1, 500);
        self.offset = self.offset.max(0);
        Ok(self)
    }
}
```

⚠️ color_bucket 必须校验属于 `P1-3::BUCKETS`，否则 `IN` 集合外的值会静默返回空；选择拒绝并提示。

## 5. 完整 SQL

见 §3.1 / §3.2。所有值一律 `?` 绑定；`tagIds` 的 `IN (?,?,...)` 占位符由 `vec!["?"; n].join(",")` 生成（只拼占位符，不拼值）。

## 6. 性能预算

| 操作 | 目标 | 测量方式 |
|---|---|---|
| `filter_photos`（266 张，5 条件） | < 100ms | 单测 `Instant` |
| `filter_photos`（2 万张，5 条件） | < 300ms | 临时库造数 2 万条 |
| `filter_options`（2 万张） | < 200ms | 临时库造数 + 计时 |
| 前端筛选切换（含渲染） | < 300ms | 真机计时 |

## 7. 失败模式与处置

| 现象 | 检测点 | 处置 | 用户可见 |
|---|---|---|---|
| 无结果 | `total=0` | 返回空 `PhotoPage` | 是（空态提示） |
| tagIds 超限 | normalize | Err「最多 500 个标签」 | 是 |
| 非法 colorBucket | normalize | Err「颜色值无效」 | 是 |
| SQL 执行失败 | `prepare` Err | 转中文错误，保留原文 | 是 |
| 筛选态与扫描并发 | 分页排序稳定 + `taken_at/id` tie-breaker | 与前页可能有边界重叠，扫描结束后刷新 | 轻微 |

## 8. 实现顺序建议

1. `filter.rs::FilterInput` + normalize + 单测（纯逻辑）。
2. `filter_photos_core` + 单测 J1–J5（内存库，不依赖 UI）。
3. `filter_options_core` + 单测。
4. `commands.rs` 2 命令 + 注册。
5. `FilterPanel.vue` + `App.vue` 协同（先假数据后接真实命令）。
6. 契约交叉校验 + 真机 J6 + 全量回归。

为什么先后端 core：筛选的正确性在 SQL 构造，UI 只是条件收集器；先钉死 J1–J5 能防止把 SQL bug 误判成 UI bug。
