# CONTRACT · XMP sidecar 写回（P1-8）

> 前后端接口契约。通用规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-8 |
| 契约版本 | v2（2026-12-03） |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `xmp_set_enabled` | async | `{enabled,confirm}` | `{enabled}` | 是 |
| `xmp_status` | sync | — | `XmpStatus` | 是 |
| `xmp_write` | async | `{photoIds?,confirm}` | `XmpWriteResult` | 是 |
| `xmp_import` | async | `{photoIds?,confirm}` | `XmpImportResult` | 是 |

开启、写回、导入的 `confirm` 均为必填硬门槛；写回/导入还要求 `xmp_enabled=true`。photoIds 省略处理全部，1..2000。

## 2. 类型定义

### Rust

```rust
#[derive(Serialize)] #[serde(rename_all="camelCase")]
pub struct XmpStatus { pub enabled: bool, pub sidecar_count: i64, pub last_synced_at: Option<String> }
#[derive(Serialize)] #[serde(rename_all="camelCase")]
pub struct XmpWriteResult { pub written: i64, pub skipped: i64, pub failed: i64 }
#[derive(Serialize)] #[serde(rename_all="camelCase")]
pub struct XmpImportResult {
    pub tags_imported: i64, pub ratings_imported: i64, pub skipped: i64, pub failed: i64,
}
```

### TypeScript

```ts
export interface XmpStatus { enabled: boolean; sidecarCount: number; lastSyncedAt: string | null }
export interface XmpWriteResult { written: number; skipped: number; failed: number }
export interface XmpImportResult {
  tagsImported: number; ratingsImported: number; skipped: number; failed: number;
}
```

## 3. 错误返回

| 场景 | `Err(String)` |
|---|---|
| 开启未确认 | `"更改 XMP 设置需二次确认"` |
| 写回未确认 | `"写回 XMP 需二次确认"` |
| 导入未确认 | `"导入 XMP 需二次确认"` |
| 功能未开启 | `"XMP 写回未开启"` |
| photoIds 超限 | `"单次最多处理 2000 张照片"` |

单文件失败不返回命令 Err，计入 failed；原 sidecar 不覆盖。

## 4. 事件

无 Tauri 事件；前端直接展示返回计数。

## 5. 兼容性

- 新增 `photos.xmp_synced_at`，旧版本忽略。
- sidecar 命名 `<完整原图文件名>.xmp` 与备份 `<sidecar>.bak-<UTC>` 为稳定契约。
- 未知 XMP 字段只保留不解释。
- confirm 不可改为可选。
