# CONTRACT · 标签增删改与照片打标（P1-2）

> 前后端接口契约。通用规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-2 |
| 契约版本 | v2（2026-12-03） |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `list_tags` | sync | — | `TagInfo[]` | 是 |
| `create_tag` | async | `{name,kind?}` | `TagInfo` | 否；重名报错 |
| `rename_tag` | async | `{id,name}` | `TagInfo` | 是 |
| `delete_tag` | async | `{id,confirm}` | `DeleteTagResult` | 是 |
| `tag_photos` | async | `{photoIds,tagId,source?}` | `TagChange` | 是 |
| `untag_photos` | async | `{photoIds,tagId,source?,confirm}` | `TagChange` | 是 |
| `tags_for_photo` | sync | `{photoId}` | `TagInfo[]` | 是 |

`kind` / `source` 合法值为 `manual`（默认）或 `auto`。`delete_tag` 与 `untag_photos` 的 `confirm` 为必填硬门槛。

## 2. 类型定义

### Rust

```rust
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagInfo {
    pub id: String, pub name: String, pub kind: String,
    pub color: Option<String>, pub photo_count: i64,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagChange { pub changed: i64 }
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteTagResult { pub removed_relations: i64 }
```

### TypeScript

```ts
export interface TagInfo {
  id: string; name: string; kind: "manual" | "auto";
  color: string | null; photoCount: number;
}
export interface TagChange { changed: number }
export interface DeleteTagResult { removedRelations: number }
```

## 3. 错误返回

| 场景 | `Err(String)` |
|---|---|
| 空名 | `"标签名不能为空"` |
| 重名 | `"标签「X」已存在"` |
| 标签不存在 | `"标签不存在"` |
| 照片不存在 | `"有 N 张照片不存在，未执行操作"` |
| 删标签未确认 | `"删除标签需二次确认"` |
| 去标未确认 | `"移除标签关联需二次确认"` |
| source 非法 | `"标签来源只能是 manual 或 auto"` |
| 超限 | `"单次最多处理 500 张照片"` |

## 4. 事件

无 Tauri 事件；前端成功后刷新标签列表与照片标签。

## 5. 兼容性

- 均为新增命令。
- `delete_tag` / `untag_photos` 的 confirm 不可改为可选。
- 老库由 P1-1 补齐列后命令才可用。
