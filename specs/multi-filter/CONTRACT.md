# CONTRACT · 多维筛选查询与面板（P1-4）

> 前后端接口契约。**实现前冻结**，任何改动需双方确认并升版本号。
> 命名/错误/事件规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §2–§4。

| 项 | 值 |
|---|---|
| 对应规范 | P1-4 |
| 契约版本 | v1 |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `filter_photos` | async | `FilterInput`（见下） | `PhotoPage` | 是（纯读） |
| `filter_options` | async | — | `FilterOptions` | 是（纯读） |

`PhotoPage` 直接复用 P0-4 的既有类型（`{ items, total, exhausted }`），**不另定义**——这是本契约与 P0-4 的关键衔接点。

## 2. 类型定义

### Rust

```rust
// 入参（camelCase 映射到 snake_case 字段）
pub struct FilterInput {
    pub year: Option<i32>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub color_bucket: Option<String>,
    pub tag_ids: Vec<String>,
    pub taken_from: Option<String>,
    pub taken_to: Option<String>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterOptions {
    pub years: Vec<YearCount>,
    pub cameras: Vec<ValueCount>,
    pub lenses: Vec<ValueCount>,
    pub color_buckets: Vec<ValueCount>,
    pub tags: Vec<TagOption>,
}
#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct YearCount { pub year: i32, pub count: i64 }
#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct ValueCount { pub value: String, pub count: i64 }
#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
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
  years: { year: number; count: number }[];
  cameras: { value: string; count: number }[];
  lenses: { value: string; count: number }[];
  colorBuckets: { value: string; count: number }[];
  tags: { value: string; label: string; count: number }[];
}
```

⚠️ `FilterInput` 是入参，Rust 侧需 `#[derive(serde::Deserialize)]` 且 `#[serde(rename_all = "camelCase")]`；`FilterOptions` 及其子结构是返回值，需 `Serialize`。两端 interface 由 `tests/contract.test.mjs` 双向校验。

## 3. 错误返回

| 场景 | `Err(String)` 内容 | 前端处理 |
|---|---|---|
| tagIds > 500 | `"最多 500 个标签"` | 提示减少标签 |
| year 越界 | `"年份超出范围"` | 输入约束 |
| colorBucket 非法 | `"颜色值无效"` | 下拉约束，不应出现 |
| 写库/查询失败 | `"筛选失败: {原始错误}"` | 提示重试 |
| 无结果 | **不是 Err**，返回 `total=0` 的空 `PhotoPage` | 显示空态 |

## 4. 事件

| 事件名 | payload | 触发时机 | 节流 |
|---|---|---|---|
| （无） | — | — | — |

筛选由前端主动调用命令，不高频、不需推送；沿用 P0-4 的虚拟网格刷新机制。

## 5. 兼容性

- **复用类型**：`PhotoPage` 与 P0-4 同源，前端两种模式（全量 / 筛选）共用渲染代码——若改 `PhotoPage` 字段必须同时改两处消费方。
- **旧命令保留**：`list_photos_page` / `list_years` 继续存在，空筛选时前端走原路径，保证行为一致（J5）。
- **破坏性变更**：无。
- **灰度开关**：无（筛选面板是纯增量 UI，不用的用户看不到）。
- **契约冻结说明**：`FilterInput` 的维度集合是契约的一部分，新增维度须升版本并同步 Rust struct / TS interface / 面板控件三处。
