# CONTRACT · 去重决策与撤销闭环（P1-6）

> 前后端接口契约。通用命名/错误规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-6 |
| 契约版本 | v2（2026-12-03） |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `dedupe_apply` | async | `DedupeApplyInput` | `DedupeApplyResult` | 否；重复调用会因重叠被拒 |
| `dedupe_undo` | async | `DedupeUndoInput` | `DedupeUndoResult` | 是；已撤销返回 Err |
| `dedupe_history` | async | — | `DedupeAction[]` | 是 |

`confirm` 是必填 boolean 硬门槛，false/缺失一律拒绝且零副作用。

## 2. 类型定义

### Rust

```rust
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeApplyInput {
    pub group_key: String,
    pub kind: String,                 // exact | similar
    pub keep_file_id: Option<String>,
    pub remove_file_ids: Vec<String>,
    pub keep_photo_id: Option<String>,
    pub remove_photo_ids: Vec<String>,
    pub confirm: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeUndoInput { pub action_id: String, pub confirm: bool }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeTarget { pub target_kind: String, pub target_id: String }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeAction {
    pub id: String;
    pub group_key: String;
    pub kind: String;
    pub keep_kind: String;
    pub keep_id: String;
    pub targets: Vec<DedupeTarget>;
    pub created_at: String;
    pub undone_at: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeApplyResult { pub action_id: String, pub removed: i64 }
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeUndoResult { pub restored: i64 }
```

### 既有分组类型扩展

```rust
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateFile { pub file_id: String, pub path: String }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub content_hash: String,
    pub photo_id: String,
    pub name: String,
    pub paths: Vec<String>,          // 保留，兼容旧前端
    pub files: Vec<DuplicateFile>,   // 新增，exact 操作使用
    pub count: usize,
}
```

### TypeScript

```ts
export interface DuplicateFile { fileId: string; path: string }
export interface DuplicateGroup {
  contentHash: string; photoId: string; name: string;
  paths: string[]; files: DuplicateFile[]; count: number;
}
export interface DedupeApplyInput {
  groupKey: string; kind: "exact" | "similar";
  keepFileId?: string; removeFileIds: string[];
  keepPhotoId?: string; removePhotoIds: string[];
  confirm: boolean;
}
export interface DedupeUndoInput { actionId: string; confirm: boolean }
export interface DedupeTarget { targetKind: "file" | "photo"; targetId: string }
export interface DedupeAction {
  id: string; groupKey: string; kind: "exact" | "similar";
  keepKind: "file" | "photo"; keepId: string; targets: DedupeTarget[];
  createdAt: string; undoneAt: string | null;
}
export interface DedupeApplyResult { actionId: string; removed: number }
export interface DedupeUndoResult { restored: number }
```

## 3. 错误返回

| 场景 | `Err(String)` |
|---|---|
| apply 未确认 | `"移除照片需二次确认"` |
| undo 未确认 | `"撤销移除需二次确认"` |
| 参数与 kind 混用 | `"去重参数与类型不匹配"` |
| 保留项同时被移除 | `"保留的文件不能同时移除"` / `"保留的照片不能同时移除"` |
| 成员校验失败 | `"有目标不属于该分组"` |
| 活跃操作重叠 | `"所选目标已在另一条未撤销操作中"` |
| 已撤销 | `"该操作已撤销"` |
| 写库失败 | `"操作失败，已回滚: {原始错误}"` |

## 4. 事件

无 Tauri 事件。前端在命令成功后刷新分组、历史和主视图。

## 5. 兼容性

- `DuplicateGroup.paths` 保留，新增 `files`；旧前端忽略新增字段。
- 新列默认 0；旧版本忽略新列/表，显示全部照片。
- `confirm` 不可改为可选或默认 true。
- exact 与 similar 的目标 ID 命名空间不同，前端禁止凭字符串猜类型。
