# CONTRACT · 主色提取与回填（P1-3）

> 前后端接口契约。通用规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-3 |
| 契约版本 | v2（2026-12-03） |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `backfill_colors` | async | `{limit?,retryFailed?}` | `ColorBackfillResult` | 是 |
| `cancel_color_backfill` | async | — | `{cancelled:boolean}` | 是 |
| `color_report` | sync | — | `ColorReport` | 是 |

`limit` 默认 200、范围 1..2000；`retryFailed` 默认 false。

## 2. 类型定义

### Rust

```rust
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorBackfillResult {
    pub processed: i64, pub skipped: i64, pub failed: i64,
    pub cancelled: bool, pub remaining: i64,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorReport {
    pub total: i64, pub with_color: i64, pub remaining: i64,
    pub by_bucket: BTreeMap<String, i64>,
}
```

### TypeScript

```ts
export interface ColorBackfillResult {
  processed: number; skipped: number; failed: number;
  cancelled: boolean; remaining: number;
}
export interface ColorReport {
  total: number; withColor: number; remaining: number;
  byBucket: Record<string, number>;
}
```

## 3. 错误返回

| 场景 | `Err(String)` |
|---|---|
| limit 非法 | `"limit 必须在 1 到 2000 之间"` |
| 数据库失败 | `"主色回填失败: {原始错误}"` |

单张 missing/解码失败不返回命令 Err，计入 skipped/failed。

## 4. 事件

本版不新增 Tauri 事件；前端可用 `color_report` 轮询 remaining。批处理命令返回时已完成/取消。

## 5. 兼容性

- 新增 3 列与 2 张状态表，旧版本忽略。
- 8 色桶名与 `color-v1` 是契约的一部分。
- 取消只停止循环，不删除 items。
