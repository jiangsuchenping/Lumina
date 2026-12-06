# CONTRACT · 照片星级设置（P1-10）

> 纯增量契约：两个新命令，不改任何既有命令的入参与返回。
> 通用规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-10 |
| 契约版本 | v1（2026-12-06） |
| 冻结日期 | 2026-12-06 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `photo_rating` | sync | `{ photoId }` | `i64` | 是 |
| `set_photo_rating` | async | `{ photoId, rating }` | `RatingResult` | 是（写同值结果相同） |

### 1.1 入参约束

- `photoId`：照片主键（`photos.id`），必须存在。
- `rating`：整数 **0–5**；0 表示未评分。越界由后端拒绝，前端控件本身只产生 0–5（第二道校验）。

## 2. 类型定义

### Rust

```rust
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RatingResult {
    pub photo_id: String,
    pub rating: i64,
}
```

### TypeScript

```ts
export interface RatingResult {
  photoId: string;
  rating: number;
}
```

> `photo_rating` 直接返回 `i64`（Tauri 序列化为 number），不包结构体——单值没必要造壳。
> `RatingResult` 目前**不进** `tests/contract.test.mjs` 的 PAIRS：它只有一个 photoId + 一个
> 数字，且 `photo_id` 的 camelCase 转换已由其他结构体反复验证；若后续返回字段增加，必须补 PAIRS。

## 3. 错误返回

| 场景 | `Err(String)` |
|---|---|
| rating < 0 或 > 5 | `"星级只能是 0 到 5"` |
| 照片不存在（读） | `"照片不存在"` |
| 照片不存在（写，`rows_affected == 0`） | `"照片不存在"` |
| 数据库错误 | 原始 `rusqlite` 错误字符串 |

## 4. 事件

无 Tauri 事件。前端写入成功后更新本地缓存，不需要广播。

## 5. 兼容性

- 两个命令均为新增，不影响旧版本。
- 不改 `Photo`（列表 JSON）、`FilterInput`（筛选入参）、`archive_rules` 表结构。
- `photos.rating` 列自迁移 0001 存在，**无需迁移**；`SCHEMA_VERSION` 不变（仍为 10）。
- 与 P1-8 的 XMP 导入写同一列：后写者生效，属预期。
