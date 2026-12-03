# DESIGN · 去重前端流程与二次确认（P1-7）

> 上游：[`SPEC.md`](./SPEC.md)（P1-7）。本文件只写「怎么实现」，验收标准在 SPEC。
> 通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)，不重复。

| 项 | 值 |
|---|---|
| 对应规范 | P1-7 |
| 设计版本 | v1（2026-12-03） |
| 新增文件 | `src/components/DuplicatesPanel.vue` |
| 修改文件 | `src/App.vue` |
| 新增依赖 | 无（不引入 Vitest；组件级验证走真机 + 契约） |

---

## 1. 模块划分

| 文件 | 职责 | 可见性 |
|---|---|---|
| `DuplicatesPanel.vue` | 分组加载、缩略图、保留单选、apply/undo 确认流程 | 组件 |
| `ConfirmDialog.vue` | 复用既有确认组件（**不改**） | 既有组件 |
| `App.vue` | 挂载入口 + 操作后刷新 | — |

## 2. 数据结构

```ts
// 消费 P1-6 / 现状命令的返回类型（定义在组件内或抽到 src/types.ts）
interface DuplicateGroup {
  contentHash: string; count: number; name: string; paths: string[]; photoId: string;
}
interface SimilarGroup { /* 照 commands.rs::SimilarGroup 的 serde 键名 */ }
interface DedupeAction {
  id: string; groupHash: string; kind: string; keepPhotoId: string;
  removedIds: string[]; createdAt: string; undoneAt: string | null;
}
```

⚠️ TS interface 字段必须与 Rust serde 键名逐字一致（手写泛型无运行时校验，已踩过 `undefined` 坑）——由 `tests/contract.test.mjs` 反向读源码验证。

## 3. 关键流程

### 3.1 加载分组

```
onMounted:
  const [exact, similar] = await Promise.all([
    invoke<DuplicateGroup[]>("duplicate_groups"),
    invoke<SimilarGroup[]>("similar_groups"),
  ])
  groups = merge(exact, similar)  // exact 标 kind='exact'，similar 标 kind='similar'
  // 分页：每页 50 组，groups.slice(page*50, (page+1)*50)
  await loadThumbsByIds(visibleGroupPhotoIds)  // 复用现有批并发，并发 8
```

### 3.2 apply（二次确认，核心流程）

```
用户点「移除其余」:
  if (!selectedKeepId) return            // 按钮本应禁用，双保险
  confirmState = {
    title: "从索引移除重复照片",
    message: "仅从索引移除，不删除原图；可随时在历史中撤销。确定继续？",
    onConfirm: async () => {
      try {
        const res = await invoke<DedupeApplyResult>("dedupe_apply", {
          groupHash, kind, keepPhotoId: selectedKeepId,
          removePhotoIds: groupIds.filter(x => x !== selectedKeepId),
          confirm: true,                    // 硬门槛：只有确认回调里才为 true
        })
        await refresh()                     // 重新加载分组 + 主视图
        emit("changed", res)
      } catch (e) { showError(toUserMessage(e)) }
    },
  }
  confirmOpen.value = true

用户点取消 / Esc / 遮罩:
  confirmOpen.value = false                // 不发任何命令，不改状态
```

### 3.3 undo

```
点某条未撤销 action 的「撤销」:
  ConfirmDialog(message="恢复这些照片到索引视图？")
  onConfirm: invoke("dedupe_undo", { actionId: action.id, confirm: true }) → refresh()
```

### 3.4 确认组件契约

复用 `ConfirmDialog.vue`：其 `emit("confirm")` 只在用户明确点确认按钮时触发；`emit("cancel")` 在取消/Esc/遮罩时触发。本组件的 `@confirm` 绑定 `onConfirm`、`@cancel` 只关弹窗。这与阶段 4 已验证的行为一致（点取消不触发 applyEnable）。

**线程**：全部命令走 Tauri invoke（异步），组件内 `await`；无主线程阻塞。

## 4. 核心算法 / 伪代码

```ts
function toUserMessage(e: unknown): string {
  const s = String(e);
  if (s.includes("需二次确认")) return "操作需要确认，请重新点击确认按钮";
  if (s.includes("不属于该分组")) return "分组已变化，请刷新后重试";
  return `操作失败: ${s}`;   // 保留原始错误，符合 CONVENTIONS §4.3
}
```

## 5. 完整 SQL

本模块无 SQL（纯前端，消费 P1-6 命令）。

## 6. 性能预算

| 操作 | 目标 | 测量方式 |
|---|---|---|
| 50 组缩略图加载 | < 1s（批并发 8） | 真机计时 |
| apply 后刷新 | < 500ms | 真机计时 |
| DOM 节点（50 组 × 3 张） | ≤ 300（分页保证） | 真机 DOM 计数 |

## 7. 失败模式与处置

| 现象 | 检测点 | 处置 | 用户可见 |
|---|---|---|---|
| 命令返回 Err | `try/catch` | `toUserMessage` 转中文，本地状态不变 | 是 |
| 缩略图缺失 | `read_thumbnail` 失败 | 走占位（复用现有逻辑） | 轻微 |
| 分组加载失败 | `Promise.all` reject | 显示「加载失败，重试」 | 是 |
| 用户未选保留项 | 按钮 disabled | 无法点击 | 是 |
| 取消误发命令 | M3 埋点验证 | 确认回调才发 `confirm:true` | 否（不应发生） |

## 8. 实现顺序建议

1. `DuplicatesPanel.vue` 骨架：分组加载 + 分页 + 缩略图（先只读展示）。
2. 加保留单选 + 「移除其余」按钮（暂用假数据跑 UI）。
3. 接 `ConfirmDialog.vue` + apply 命令（先打通确认流程）。
4. 接 `dedupe_history` + undo 命令。
5. `App.vue` 挂载入口 + 操作后刷新。
6. 契约交叉校验 + 真机 M3 埋点 + 全量回归。

为什么先只读展示：分组与缩略图的 UI 风险（布局、分页、占位）与二次确认的操作风险相互独立，先让展示稳定，再叠加操作，能在真机埋点里干净地观察到「确认/取消」事件时序。
