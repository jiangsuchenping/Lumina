# CONTRACT · 去重前端流程与二次确认（P1-7）

> 前后端接口契约。通用规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-7 |
| 契约版本 | v2（2026-12-03） |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

| 命令 | 用途 | 调用约束 |
|---|---|---|
| `duplicate_groups` | exact 分组 | 只读 |
| `similar_groups` | similar 分组 | 只读；threshold 与 apply 一致 |
| `dedupe_apply` | 隐藏目标 | 仅确认回调 `confirm:true` |
| `dedupe_undo` | 撤销 | 仅确认回调 `confirm:true` |
| `dedupe_history` | 历史 | 只读 |

## 2. 类型定义

```ts
export interface DuplicateFile { fileId: string; path: string }
export interface DuplicateGroup {
  contentHash: string; photoId: string; name: string;
  paths: string[]; files: DuplicateFile[]; count: number;
}
export interface SimilarMatch { photoId: string; name: string; path: string; distance: number }
export interface SimilarGroup { photoId: string; name: string; path: string; matches: SimilarMatch[] }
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

| 后端 Err | 前端展示 |
|---|---|
| `"移除照片需二次确认"` | 操作需要确认，请重试 |
| `"有目标不属于该分组"` | 分组已变化，请刷新 |
| `"所选目标已在另一条未撤销操作中"` | 目标已被其他操作处理，请刷新历史 |
| `"该操作已撤销"` | 已撤销，请刷新 |

## 4. 事件

无新 Tauri 事件。Vue 组件 `changed` 在 apply/undo 成功后 emit，`cancel` 只关闭弹窗。

## 5. 兼容性

- `DuplicateGroup.paths` 保留，操作必须用 `files[].fileId`。
- similar groupKey 必须含 threshold。
- confirm 不可改为可选。
- ConfirmDialog props/emit 不变。
