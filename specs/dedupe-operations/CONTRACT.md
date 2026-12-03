# CONTRACT · 去重决策与撤销闭环（P1-6）

> 前后端接口契约。**实现前冻结**，任何改动需双方确认并升版本号。
> 命名/错误/事件规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §2–§4。

| 项 | 值 |
|---|---|
| 对应规范 | P1-6 |
| 契约版本 | v1 |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `dedupe_apply` | sync | `DedupeApplyInput` | `DedupeApplyResult` | 否（重复调用会再建一条 action） |
| `dedupe_undo` | sync | `DedupeUndoInput` | `DedupeUndoResult` | 是（已撤销再调返回 Err） |
| `dedupe_history` | sync | — | `DedupeAction[]` | 是 |

- `dedupe_apply` / `dedupe_undo` 都带 `confirm: boolean` **硬门槛**；`false` 或缺失一律 `Err`，不改任何状态。
- 三个命令都是短事务（<50ms），保持 sync（CONVENTIONS §2.5 判定口径）。

## 2. 类型定义

### Rust

```rust
// 入参（Deserialize + camelCase）
pub struct DedupeApplyInput {
    pub group_hash: String,
    pub kind: String,           // "exact" | "similar"
    pub keep_photo_id: String,
    pub remove_photo_ids: Vec<String>,
    pub confirm: bool,
}
pub struct DedupeUndoInput { pub action_id: String, pub confirm: bool }

// 返回（Serialize + camelCase）
#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct DedupeApplyResult { pub action_id: String, pub removed: i64 }

#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct DedupeUndoResult { pub restored: i64 }

#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct DedupeAction {
    pub id: String,
    pub group_hash: String,
    pub kind: String,
    pub keep_photo_id: String,
    pub removed_ids: Vec<String>,
    pub created_at: String,
    pub undone_at: Option<String>,  // null = 未撤销
}
```

### TypeScript

```ts
export interface DedupeApplyInput {
  groupHash: string; kind: string; keepPhotoId: string;
  removePhotoIds: string[]; confirm: boolean;
}
export interface DedupeUndoInput { actionId: string; confirm: boolean }
export interface DedupeApplyResult { actionId: string; removed: number }
export interface DedupeUndoResult { restored: number }
export interface DedupeAction {
  id: string; groupHash: string; kind: string; keepPhotoId: string;
  removedIds: string[]; createdAt: string; undoneAt: string | null;
}
```

## 3. 错误返回

| 场景 | `Err(String)` 内容 | 前端处理 |
|---|---|---|
| apply 未确认 | `"移除照片需二次确认"` | 弹确认框（正常不会触发） |
| undo 未确认 | `"撤销移除需二次确认"` | 弹确认框 |
| 保留项同时被移除 | `"保留的照片不能同时移除"` | 前端禁用勾选 |
| 有照片不属于该组 | `"有照片不属于该分组"` | 刷新分组 |
| 操作已撤销 | `"该操作已撤销"` | 刷新历史 |
| 无移除项 | `"没有需要移除的照片"` | 前端禁用按钮 |
| 写库失败 | `"操作失败，已回滚: {原始错误}"` | 提示重试 |

⚠️ 所有面向用户的文案必须包含「仅从索引移除，不删除原图」的语义（在前端确认弹窗里呈现），后端错误串保持简洁。

## 4. 事件

| 事件名 | payload | 触发时机 | 节流 |
|---|---|---|---|
| （无） | — | — | — |

去重操作低频、同步完成，前端直接刷新视图，不引入事件。

## 5. 兼容性

- **新列**：`photos.dedupe_removed` 默认 0；旧版本 exe 忽略该列（显示全部照片，降级为无去重）。
- **新表**：`dedupe_actions` 独立，不与既有表冲突。
- **视图过滤影响**：`list_photos_page` / 搜索 / 年份尺 / 人物相册的返回条数在移除后减少——这是预期行为；空筛选仍与 `list_photos_page` 一致（J5 由 P1-4 覆盖，此处同步保持）。
- **破坏性变更**：无命令签名变化，无字段删除。
- **灰度开关**：无（操作由用户主动触发，不点不影响）。
- **契约冻结说明**：`confirm` 字段是安全硬门槛，**不可设为可选默认值 true**；任何契约升级都必须保留它。
