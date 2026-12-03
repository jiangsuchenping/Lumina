# CONTRACT · 主色提取与回填（P1-3）

> 前后端接口契约。**实现前冻结**，任何改动需双方确认并升版本号。
> 命名/错误/事件规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §2–§4。

| 项 | 值 |
|---|---|
| 对应规范 | P1-3 |
| 契约版本 | v1 |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `backfill_colors` | async | `limit?: number` | `ColorBackfillResult` | 是（只处理 `dominant_color IS NULL`） |
| `color_report` | sync | — | `ColorReport` | 是 |

- `limit` 默认 200，上限 2000（超过截断，不报错）。
- 回填是**可重复调用**的：每次处理一批缺失照片，直到 `processed=0` 为止。
- 增量写入不是命令，走 `scanner.rs::index_one` 内部路径，前端无感。

## 2. 类型定义

### Rust

```rust
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorBackfillResult {
    pub processed: i64,   // 成功写入两列的张数
    pub skipped: i64,     // 原图 missing 跳过的张数
    pub failed: i64,      // 解码失败的张数
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorReport {
    pub total: i64,                              // photos 总数
    pub with_color: i64,                         // dominant_color 非空数
    pub by_bucket: std::collections::BTreeMap<String, i64>, // 8 桶计数（含 0）
}
```

### TypeScript

```ts
export interface ColorBackfillResult { processed: number; skipped: number; failed: number }
export interface ColorReport {
  total: number; withColor: number; byBucket: Record<string, number>;
}
```

⚠️ `byBucket` 是 Rust `BTreeMap` 序列化的 JSON object，键为色桶名。前端不得假设固定顺序；`null` 不出现（计数为 0 时键仍在，值为 0）。

## 3. 错误返回

| 场景 | `Err(String)` 内容 | 前端处理 |
|---|---|---|
| limit 非正数 | `"limit 必须为正数"` | 前端输入约束 |
| 数据库锁 | `db::with_retry` 后仍失败 → `"回填失败: {原始错误}"` | 提示重试 |
| 单张解码失败 | **不返回 Err**，计入 `failed` | 展示失败数，允许重试该批 |
| 原图 missing | **不返回 Err**，计入 `skipped` | 展示跳过数 |

## 4. 事件

| 事件名 | payload | 触发时机 | 节流 |
|---|---|---|---|
| （无） | — | — | — |

回填每批最多 2000 张、同步等待命令返回；不引入 progress 事件（避免与 `CONVENTIONS.md` §3 的既有事件表冲突），前端可用 `color_report` 轮询查看进度。

## 5. 兼容性

- **旧命令**：无对应旧命令。
- **数据列**：新增 `dominant_color` / `color_bucket`，旧版本 exe 忽略这两列仍可正常运行。
- **破坏性变更**：无。
- **灰度开关**：回填由用户手动触发（`backfill_colors`），增量写入默认开启但只写两列，不影响既有查询。
- **契约冻结说明**：8 色桶名称（`BUCKETS`）是契约的一部分；改名称须升契约版本并同步 P1-4 筛选面板的色桶映射。
