# CONTRACT · XMP sidecar 写回（P1-8）

> 前后端接口契约。**实现前冻结**，任何改动需双方确认并升版本号。
> 命名/错误/事件规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §2–§4。

| 项 | 值 |
|---|---|
| 对应规范 | P1-8 |
| 契约版本 | v1 |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `xmp_set_enabled` | async | `enabled: boolean, confirm: boolean` | `{ enabled: boolean }` | 是 |
| `xmp_status` | sync | `photoId?: string` | `XmpStatus` | 是 |
| `xmp_write` | async | `photoIds?: string[], confirm: boolean` | `XmpWriteResult` | 是（重复写内容相同） |
| `xmp_import` | async | `photoIds?: string[], confirm: boolean` | `XmpImportResult` | 是（重复导入不重复打标） |

- `xmp_set_enabled` / `xmp_write` / `xmp_import` 都带 `confirm: boolean` **硬门槛**；`false` 或缺失一律 `Err`。
- `xmp_write` / `xmp_import` 还要求 `xmp_enabled=true`，否则 Err——**默认关闭**是安全基线。
- `photoIds` 省略时处理全部照片；上限 2000，超过报错。

## 2. 类型定义

### Rust

```rust
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmpStatus {
    pub enabled: bool,
    pub sidecar_count: i64,
    pub last_synced_at: Option<String>,   // null
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmpWriteResult { pub written: i64, pub skipped: i64, pub failed: i64 }

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmpImportResult {
    pub tags_imported: i64, pub ratings_imported: i64,
    pub skipped: i64, pub failed: i64,
}
```

### TypeScript

```ts
export interface XmpStatus {
  enabled: boolean; sidecarCount: number; lastSyncedAt: string | null;
}
export interface XmpWriteResult { written: number; skipped: number; failed: number }
export interface XmpImportResult {
  tagsImported: number; ratingsImported: number; skipped: number; failed: number;
}
```

## 3. 错误返回

| 场景 | `Err(String)` 内容 | 前端处理 |
|---|---|---|
| 未确认 | `"更改 XMP 设置需二次确认"` / `"写回 XMP 需二次确认"` / `"导入 XMP 需二次确认"` | 弹确认框 |
| 功能未开启 | `"XMP 写回未开启"` | 引导开启（开启也需确认） |
| photoIds 超限 | `"单次最多处理 2000 张照片"` | 分批 |
| 单文件写失败 | 不返回 Err，计入 `failed` | 展示失败数 |
| sidecar 格式异常 | 不返回 Err，计入 `failed`（不覆盖原文件） | 提示人工检查 |
| 符号链接越界 | 计入 `failed` | 提示检查原图目录 |

## 4. 事件

| 事件名 | payload | 触发时机 | 节流 |
|---|---|---|---|
| （无） | — | — | — |

写回/导入低频同步完成，前端直接读结果；不引入事件。

## 5. 兼容性

- **新列**：`photos.xmp_synced_at` 默认 NULL；旧版本 exe 忽略该列。
- **新增文件**：sidecar 是用户目录里的新文件（`.xmp`），watcher 已排除，不触发索引循环。
- **破坏性变更**：无。
- **灰度开关**：`xmp_enabled` 默认 false，是本项目「隐私/数据功能默认关闭 + 二次确认」纪律的直接落地。
- **契约冻结说明**：sidecar 命名规则与 XML 最小集（`dc:subject` / `xmp:Rating`）是不可变契约——已生成的文件必须能被未来版本读回；任何变更需提供迁移读取逻辑。
