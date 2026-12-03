# CONTRACT · 标签增删改与照片打标（P1-2）

> 前后端接口契约。**实现前冻结**，任何改动需双方确认并升版本号。
> 命名/错误/事件规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §2–§4。

| 项 | 值 |
|---|---|
| 对应规范 | P1-2 |
| 契约版本 | v1 |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `list_tags` | sync | — | `TagInfo[]` | 是 |
| `create_tag` | sync | `name: string, kind?: string` | `TagInfo` | 否（重名报错） |
| `rename_tag` | sync | `id: string, name: string, confirm?: boolean` | `TagInfo` | 是 |
| `delete_tag` | sync | `id: string, confirm: boolean` | `DeleteTagResult` | 是 |
| `tag_photos` | async | `photoIds: string[], tagId: string, source?: string` | `TagChange` | 是 |
| `untag_photos` | async | `photoIds: string[], tagId: string, source?: string` | `TagChange` | 是 |
| `tags_for_photo` | sync | `photoId: string` | `TagInfo[]` | 是 |

- `kind` / `source` 合法值均为 `"manual"`（默认）| `"auto"`，其它值返回 Err。
- `photoIds` 上限 500，超过报错。
- `tag_photos` / `untag_photos` 因批量 DB 写标 async；其余为短查询保持 sync。

## 2. 类型定义

### Rust

```rust
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagInfo {
    pub id: String,           // ULID
    pub name: String,         // 展示名（trim 后）
    pub kind: String,         // "manual" | "auto"
    pub color: Option<String>,// null 或 "#RRGGBB"
    pub photo_count: i64,     // 关联照片数
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagChange { pub changed: i64 }  // 实际变更行数

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteTagResult {
    pub removed_relations: i64,  // 被级联清除的关联数
}
```

### TypeScript

```ts
export interface TagInfo {
  id: string; name: string; kind: string; color: string | null; photoCount: number;
}
export interface TagChange { changed: number }
export interface DeleteTagResult { removedRelations: number }
```

前端 interface 是本契约的**下游镜像**：`tests/contract.test.mjs` 会反向读前端源码验证键名，禁止只改一侧。

## 3. 错误返回

| 场景 | `Err(String)` 内容 | 前端处理 |
|---|---|---|
| 标签名为空 | `"标签名不能为空"` | 输入框红字提示 |
| 重名 | `"标签「X」已存在"` | 提示换名 |
| 标签不存在 | `"标签不存在"` | 刷新列表 |
| 有照片不存在 | `"有 N 张照片不存在，未打标"` | 提示后重新选择 |
| 删标签未确认 | `"删除标签需二次确认"` | 弹确认框（正常不会触发） |
| source 非法 | `"标签来源只能是 manual 或 auto"` | 前端下拉约束，不应出现 |
| photoIds 超限 | `"单次最多处理 500 张照片"` | 分批调用 |
| 写库失败 | `"打标失败: {原始错误}"`（保留原文） | 重试 |

## 4. 事件

| 事件名 | payload | 触发时机 | 节流 |
|---|---|---|---|
| （无） | — | — | — |

标签变更不高频，前端在同一视图内直接刷新列表即可；不引入新事件（避免与 `CONVENTIONS.md` §3 的既有事件表冲突）。

## 5. 兼容性

- **旧命令**：无对应旧命令，不涉及移除。
- **新增字段**：`TagInfo.photoCount` 为新增，前端 interface 必须同步声明，否则 `contract.test.mjs` 失败。
- **破坏性变更**：无。
- **灰度开关**：无（标签功能本身是可选使用，不用的用户看不到 UI）。
- **二次确认兜底**：`delete_tag` 的服务端 `confirm` 是硬门槛，前端弹窗只是 UX；点取消/Esc/遮罩时前端不调用该命令。
