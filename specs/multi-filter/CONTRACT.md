# CONTRACT · 多维筛选查询与面板（P1-4）

> 前后端接口契约。通用规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-4 |
| 契约版本 | v2（2026-12-03） |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `filter_photos` | async | `FilterInput` | `PhotoPage` | 是 |
| `filter_options` | async | — | `FilterOptions` | 是 |

`PhotoPage` 直接复用 P0-4：`{items,total,exhausted}`。

## 2. 类型定义

### Rust

```rust
#[derive(Default,Deserialize)]
#[serde(rename_all="camelCase")]
pub struct FilterInput {
    pub year: Option<i32>, pub camera_make: Option<String>, pub camera_model: Option<String>,
    pub lens_model: Option<String>, pub color_bucket: Option<String>, pub tag_ids: Vec<String>,
    pub taken_from: Option<String>, pub taken_to: Option<String>, pub limit: i64, pub offset: i64,
}
#[derive(Serialize)] #[serde(rename_all="camelCase")]
pub struct FilterOptions {
    pub years: Vec<YearCount>, pub cameras: Vec<CameraOption>, pub lenses: Vec<ValueCount>,
    pub color_buckets: Vec<ValueCount>, pub tags: Vec<TagOption>,
}
#[derive(Serialize)] #[serde(rename_all="camelCase")]
pub struct YearCount { pub year: i32, pub count: i64 }
#[derive(Serialize)] #[serde(rename_all="camelCase")]
pub struct CameraOption { pub make: Option<String>, pub model: Option<String>, pub count: i64 }
#[derive(Serialize)] #[serde(rename_all="camelCase")]
pub struct ValueCount { pub value: String, pub count: i64 }
#[derive(Serialize)] #[serde(rename_all="camelCase")]
pub struct TagOption { pub value: String, pub label: String, pub count: i64 }
```

### TypeScript

```ts
export interface FilterInput {
  year?: number; cameraMake?: string; cameraModel?: string; lensModel?: string;
  colorBucket?: string; tagIds?: string[]; takenFrom?: string; takenTo?: string;
  limit: number; offset: number;
}
export interface FilterOptions {
  years: {year:number;count:number}[];
  cameras: {make:string|null;model:string|null;count:number}[];
  lenses: {value:string;count:number}[];
  colorBuckets: {value:string;count:number}[];
  tags: {value:string;label:string;count:number}[];
}
```

## 3. 错误返回

| 场景 | `Err(String)` |
|---|---|
| tagIds >500 | `"最多 500 个标签"` |
| year 越界 | `"年份超出范围"` |
| colorBucket 非法 | `"颜色值无效"` |
| 日期格式错误 | `"日期格式应为 YYYY-MM-DD"` |
| from>to | `"开始日期不能晚于结束日期"` |
| 查询失败 | `"筛选失败: {原始错误}"` |

无结果是正常空 `PhotoPage`。

## 4. 事件

无 Tauri 事件；前端主动调用。

## 5. 兼容性

- 旧命令保留。
- `FilterOptions.cameras` 从 value 字符串改为 make/model 组合，是本版本首次冻结，无旧消费者。
- 日期字段语义固定为本地日历日期，不做时区转换。
- 空筛选必须与 `list_photos_page` 一致。
