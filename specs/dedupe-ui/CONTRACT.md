# CONTRACT · 去重前端流程与二次确认（P1-7）

> 前后端接口契约。**实现前冻结**，任何改动需双方确认并升版本号。
> 命名/错误/事件规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §2–§4。

| 项 | 值 |
|---|---|
| 对应规范 | P1-7 |
| 契约版本 | v1 |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

本模块**不新增命令**，消费 P1-6 与现状命令：

| 命令 | 用途 | 本模块调用方式 |
|---|---|---|
| `duplicate_groups` | 加载完全相同组 | `invoke`，只读 |
| `similar_groups` | 加载相似组 | `invoke`，只读 |
| `dedupe_apply` | 移除其余项 | **仅在确认回调里** `confirm: true` |
| `dedupe_undo` | 撤销 | **仅在确认回调里** `confirm: true` |
| `dedupe_history` | 操作历史 | `invoke`，只读 |

⚠️ `confirm: true` 只允许出现在 `ConfirmDialog` 的确认回调中；取消路径不得构造这个参数。这是本契约的**安全不变量**。

## 2. 类型定义

### TypeScript（消费侧）

```ts
export interface DuplicateGroup {
  contentHash: string; count: number; name: string; paths: string[]; photoId: string;
}
export interface DedupeApplyInput {
  groupHash: string; kind: string; keepPhotoId: string;
  removePhotoIds: string[]; confirm: boolean;
}
export interface DedupeApplyResult { actionId: string; removed: number }
export interface DedupeUndoInput { actionId: string; confirm: boolean }
export interface DedupeUndoResult { restored: number }
export interface DedupeAction {
  id: string; groupHash: string; kind: string; keepPhotoId: string;
  removedIds: string[]; createdAt: string; undoneAt: string | null;
}
```

### Rust

本模块无 Rust 代码；上述 TS interface 的 Rust 对应方定义在 P1-6 的 `CONTRACT.md` §2。两侧由 `tests/contract.test.mjs` 反向读源码交叉校验。

## 3. 错误返回

消费 P1-6 的错误串（`CONVENTIONS.md` §4 分类），前端统一 `toUserMessage` 转中文：

| 场景 | 后端 Err | 前端展示 |
|---|---|---|
| 未确认（不应发生） | `"移除照片需二次确认"` | 「操作需要确认，请重新点击确认按钮」 |
| 分组变化 | `"有照片不属于该分组"` | 「分组已变化，请刷新后重试」 |
| 保留项被移除 | `"保留的照片不能同时移除"` | 前端已禁用，不应出现 |
| 已撤销 | `"该操作已撤销"` | 「该操作已撤销，请刷新」 |

## 4. 事件

| 事件名 | payload | 触发时机 | 节流 |
|---|---|---|---|
| （无新事件） | — | — | — |

组件通过 emit 与父组件通信：`@changed`（apply/undo 成功后）、`@cancel`（用户取消确认框）。这些是 Vue 组件事件，不是 Tauri 事件。

## 5. 兼容性

- **ConfirmDialog.vue**：复用既有组件，不改其 props/emit 契约；若 ConfirmDialog 升级，本模块自动跟随。
- **P1-6 契约**：本模块是 P1-6 的纯消费方；`dedupe_apply` / `dedupe_undo` 的 `confirm` 字段若为可选或默认值变化，本契约须立即升版本（安全不变量被破坏）。
- **破坏性变更**：无。
- **灰度开关**：无（面板是增量入口，不用的用户看不到）。
