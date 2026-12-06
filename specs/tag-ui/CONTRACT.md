# CONTRACT · 标签管理面板与打标入口（P1-9）

> 本模块是**纯前端**，不新增命令、不改 P1-2 契约。
> 本文件只声明「消费哪些命令、怎么传参、错误怎么呈现」，通用规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-9 |
| 契约版本 | v1（2026-12-06） |
| 冻结日期 | 2026-12-06 |
| 上游契约 | [`../tag-crud/CONTRACT.md`](../tag-crud/CONTRACT.md) v2（**只读消费，不修改**） |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 消费的命令

| 命令 | 线程 | 本模块入参 | 返回 | 触发时机 |
|---|---|---|---|---|
| `list_tags` | sync | — | `TagInfo[]` | 面板打开 / picker 打开 / 打标成功后刷新 |
| `create_tag` | async | `{ name, kind: "manual" }` | `TagInfo` | 管理面板新建 |
| `rename_tag` | async | `{ id, name }` | `TagInfo` | 管理面板行内重命名 |
| `delete_tag` | async | `{ id, confirm: true }` | `DeleteTagResult` | 删除确认框**确认后** |
| `tag_photos` | async | `{ photoIds: [photoId], tagId, source: "manual" }` | `TagChange` | picker 保存且 `toAdd` 非空 |
| `untag_photos` | async | `{ photoIds: [photoId], tagId, source: null, confirm: true }` | `TagChange` | picker 保存且 `toRemove` 非空，**确认后** |
| `tags_for_photo` | sync | `{ photoId }` | `TagInfo[]` | picker 打开 / 查看器切换照片 |

### 1.1 入参约束

- `name` 必须先过 `normalizeTagName`（trim + 折叠连续空白），为空则**不调用**。
- `kind` 固定 `"manual"`：界面上创建的都是人工标签，不得传 `auto`。
- `source`：**打标固定 `"manual"`**（人工打标不得被标成自动来源，P1-2 H4 的优先级方向）；
  **去标传 `null`**，让任意来源（含 `auto`）的关联都能被移除 —— 用户明确取消勾选就是要去掉它，
  若按 `manual` 过滤，自动标签会「取消不掉」。
- `confirm` 固定 `true`，且只在 `ConfirmDialog` 的 `confirm` 回调里构造；`cancel` 回调不构造任何入参。
- `photoIds` 长度恒为 1（单张打标）；批量上限 500 由后端兜底，前端不传超量数组。

---

## 2. 类型

前端类型集中在 `src/tagLogic.ts`（与后端 `#[serde(rename_all = "camelCase")]` 一一对应）：

```ts
export interface TagInfo {
  id: string;
  name: string;
  kind: "manual" | "auto";
  color: string | null;
  photoCount: number;
}
export interface TagChange { changed: number }
export interface DeleteTagResult { removedRelations: number }
```

> 这三个 interface 原声明在 `src/App.vue:471-479`（从未使用）。本次迁到 `src/tagLogic.ts` 并同步把
> `tests/contract.test.mjs` 的 `PAIRS` 源文件从 `src/App.vue` 改为 `src/tagLogic.ts`，
> **契约校验强度不变**（仍与 Rust `hardening.rs` 快照逐字比对），只是定义点唯一化，避免两处漂移。

---

## 3. 错误返回（原样透传）

| 场景 | 后端 `Err(String)` | 前端呈现 |
|---|---|---|
| 空名 | `"标签名不能为空"` | 输入框下红字（前端通常已拦截） |
| 重名 | `"标签「X」已存在"` | 输入框下红字 |
| 标签不存在 | `"标签不存在"` | 面板红字 + 建议刷新 |
| 照片不存在 | `"有 N 张照片不存在，未执行操作"` | picker 红字 |
| 删标签未确认 | `"删除标签需二次确认"` | 不应出现（前端恒传 true），出现即 bug |
| 去标未确认 | `"移除标签关联需二次确认"` | 同上 |
| source 非法 | `"标签来源只能是 manual 或 auto"` | 同上（前端恒传 manual） |
| 超限 | `"单次最多处理 500 张照片"` | 不应出现（单张打标） |

前端**不重写**错误文案，只加前缀（如「保存失败：」）后展示，保留后端原始信息。

---

## 4. 事件

本模块不新增 Tauri 事件。

前端内部事件（组件 emit，非 Tauri）：

| 组件 | 事件 | 载荷 | 消费者 |
|---|---|---|---|
| `TagPanel` | `close` | — | `App.vue` 关闭面板 |
| `TagPanel` | `changed` | — | `App.vue` 重拉 `filter_options` |
| `TagPicker` | `close` | — | `App.vue` 关闭弹层 |
| `TagPicker` | `saved` | — | `App.vue` 刷新查看器 chips + `filter_options` |
| `PhotoContextMenu` | `tag` | `photoId: string` | `App.vue` 打开 picker |

---

## 5. 兼容性

- 无新增命令、无迁移、无 schema 变更。
- 旧版本（无本模块）与当前后端完全兼容：后端 7 命令早已存在。
- 本模块回滚只需删两个组件与侧栏入口，已写入的标签与关联数据保留。
- `tests/contract.test.mjs` 的 `PAIRS` 变更属测试源文件迁移，不改变断言内容。
