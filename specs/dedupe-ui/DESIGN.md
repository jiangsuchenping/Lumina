# DESIGN · 去重前端流程与二次确认（P1-7）

> 上游：[`SPEC.md`](./SPEC.md)。通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-7 |
| 设计版本 | v2（2026-12-03） |
| 新增文件 | `src/dedupeLogic.ts`、`tests/dedupeLogic.test.mjs`（`DuplicatesPanel.vue` 改为扩展 `DuplicateFinder.vue`，见 SPEC §11 偏差记录） |
| 修改文件 | `src/components/DuplicateFinder.vue`、`src/App.vue`、`package.json`、`scripts/test-all.sh`、前端类型、契约测试 |
| 新增依赖 | 无 |

---

## 1. 模块划分

| 文件 | 职责 |
|---|---|
| `dedupeLogic.ts` | exact/similar 入参构造、分页、取消状态纯函数 |
| `DuplicateFinder.vue` | 分组展示、保留选择、确认流程、历史（原 DuplicatesPanel 职责，见 SPEC §11） |
| `ConfirmDialog.vue` | 复用，不修改 |
| `App.vue` | 入口与刷新 |

## 2. 数据结构

```ts
export interface DuplicateFile { fileId: string; path: string }
export interface DuplicateGroup {
  contentHash: string; photoId: string; name: string;
  paths: string[]; files: DuplicateFile[]; count: number;
}
export interface SimilarMatch { photoId: string; name: string; path: string; distance: number }
export interface SimilarGroup { photoId: string; name: string; path: string; matches: SimilarMatch[] }
export interface DedupeTarget { targetKind: "file" | "photo"; targetId: string }
export interface DedupeAction {
  id: string; groupKey: string; kind: "exact" | "similar";
  keepKind: "file" | "photo"; keepId: string; targets: DedupeTarget[];
  createdAt: string; undoneAt: string | null;
}
```

## 3. 关键流程

### 3.1 加载与分页

```text
Promise.all(duplicate_groups, similar_groups)
exactPage = groups.slice(page*20, page*20+20)
每组文件再 slice(filePage*50, ...)
只给当前可见 photoId 批量加载缩略图（并发 8）
```

### 3.2 apply 入参构造

```ts
function buildApplyInput(group: DuplicateGroup, keepFileId: string): DedupeApplyInput {
  return {
    groupKey: `exact:${group.contentHash}`,
    kind: "exact",
    keepFileId,
    removeFileIds: group.files.filter(f => f.fileId !== keepFileId).map(f => f.fileId),
    removePhotoIds: [],
    confirm: true, // 只允许在确认回调中调用本函数
  };
}
function buildSimilarApplyInput(group: SimilarGroup, threshold: number, keepPhotoId: string): DedupeApplyInput {
  const ids = [group.photoId, ...group.matches.map(m => m.photoId)];
  return {
    groupKey: `similar:v1:${threshold}:${group.photoId}`,
    kind: "similar",
    keepPhotoId,
    removePhotoIds: ids.filter(id => id !== keepPhotoId),
    removeFileIds: [],
    confirm: true,
  };
}
```

similar 的 threshold 必须与加载 `similar_groups` 时一致，组件内保存，禁止默认猜 8。

### 3.3 确认与取消

```text
点按钮 → 打开 ConfirmDialog
确认回调 → buildApplyInput(confirm=true) → invoke → refresh
取消/Esc/遮罩 → 只关闭弹窗，不构造 confirm=true，不 invoke
```

### 3.4 undo

历史项展示 targets 数量与时间；未撤销项可操作。确认后 invoke `dedupe_undo`，成功后刷新。

## 4. 纯逻辑测试

`dedupeLogic.test.mjs` 覆盖：

- exact 只生成 fileId，不生成 photoId。
- similar 只生成 photoId，groupKey 含 threshold。
- 保留项不会进入 remove 列表。
- 空选择返回 null/禁用。
- 分页切片不越界。

## 5. 性能预算

| 操作 | 目标 |
|---|---|
| 20 组缩略图 | <1s |
| apply 后刷新 | <500ms |
| DOM 节点 | ≤300 |

## 6. 失败模式与处置

| 现象 | 处置 |
|---|---|
| exact 字段错用 | 类型分派 + 纯逻辑测试 |
| 取消误调用 | 确认回调外无 invoke |
| 分组变化 | 后端 Err→刷新 |
| DOM 超限 | 双层分页 |
| GUI 无法隔离 | 真机留用户 |

## 7. 实现顺序建议

1. 纯逻辑与测试。
2. 只读分组/缩略图。
3. apply 确认。
4. undo/历史。
5. App.vue、契约与回归。
