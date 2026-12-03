# CONTRACT · 标签数据模型与迁移（P1-1）

> 本模块无前后端命令契约；以下为后续 P1-2/P1-3 必须遵守的数据库契约。

| 项 | 值 |
|---|---|
| 对应规范 | P1-1 |
| 契约版本 | v2（2026-12-03） |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

无。

## 2. 数据契约

| 表 | 既有列（保留） | 0006 新增列 |
|---|---|---|
| `tags` | `id,name,kind,source,confidence` | `color TEXT NULL`、`created_at TEXT NOT NULL DEFAULT ''` |
| `photo_tags` | `photo_id,tag_id,confidence,source` | `created_at TEXT NOT NULL DEFAULT ''` |

- `tags.name` 继续大小写敏感 UNIQUE。
- `tags.kind` 既有默认值仍是 `auto`；P1-2 创建人工标签必须显式写 `manual`。
- `created_at=''` 仅表示升级前未知；新数据必须 RFC3339。
- `photos.color_bucket` 不属于本迁移，由 P1-3 的 0007 添加。

## 3. 错误返回

无命令错误；迁移失败走 `StartupError::Database`。

## 4. 事件

无。

## 5. 兼容性

- v5 老库原地升级，既有数据保留。
- 旧版本忽略新增列/索引。
- 后续模块若改列定义必须升版本并同步 SPEC/DESIGN/CONTRACT。
