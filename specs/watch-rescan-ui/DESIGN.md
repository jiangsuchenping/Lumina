# DESIGN · 手动重扫目录入口（P1-18）

> 对应 [`SPEC.md`](./SPEC.md) §5。只设计与本模块新增/修改有关的细节。

## 1. 总体思路

后端 `watch_rescan({rootId})` 已实现且语义清晰（指定根一次全扫，不受监听暂停影响），
前端缺入口且缺 rootId 来源。本模块用已有的 `roots`（来自 `list_roots`）提供下拉，
纯逻辑只负责文案，不改任何契约、不新增后端调用。

## 2. 影响面

| 文件 | 改动 |
|---|---|
| `src/watchRescanLogic.ts` | **新增**：`rescanTitle` / `rescanFailureLines` / `rescanDisabledReason` + `WatchFailure` / `WatchActionResult` 文案用类型 |
| `tests/watchRescanLogic.test.mjs` | **新增**：node 测试 |
| `src/App.vue` | 监听状态区加下拉与按钮 + `rescanRoot()` + `rescanBusy` / `rescanRootId` 状态 |
| `package.json` / `scripts/test-all.sh` | 加 `test:watch-rescan` 并接入 L2 组 |
| `specs/README.md` / `STATUS.md` / `docs/真机验收操作手册.md` | 登记 P1-18 与 U 组真机用例 |

## 3. 纯逻辑设计

### 3.1 类型

与 P0-6 `CONTRACT.md` §2 的 `WatchFailure` / `WatchActionResult` 形状一致，
但**只在纯逻辑文件里声明用于文案函数**，App.vue 保留既有 interface（避免契约 PAIRS 重复指向）。

```ts
export interface WatchFailure { path: string; reason: string }
export interface WatchActionResult {
  ok: boolean; roots: number; failed: WatchFailure[];
}
```

### 3.2 `rescanTitle(r)`

- `failed.length === 0 && r.ok` → `已安排重扫 ${r.roots} 个目录`
- `failed.length === 0 && !r.ok` → `重扫失败`
- `failed.length > 0` → `已安排重扫 ${r.roots} 个目录，${failed.length} 个失败`

> 用词「已安排」而非「已完成」：后端是触发一次全扫，命令返回不代表扫完（SPEC §10）。

### 3.3 `rescanFailureLines(r)`

`failed.map(f => `${f.path}：${f.reason}`)`；入参为 null/undefined 时返回 `[]`。

### 3.4 `rescanDisabledReason(roots)`

- `roots == null || roots.length === 0` → `请先添加扫描目录`
- 否则 `null`（按钮是否可用还取决于是否选中 root 与 `rescanBusy`，由模板处理）

## 4. UI 设计

### 4.1 位置与状态

放在 `.watch-row` 与 `.watch-toggle` 之间，沿用侧栏既有紧凑布局：

```vue
<div class="watch-rescan">
  <select v-model="rescanRootId" :disabled="!roots.length || rescanBusy"
          title="对指定目录立即触发一次全扫（监听暂停时也可执行）">
    <option value="">重扫目录…</option>
    <option v-for="r in roots" :key="r.id" :value="r.id">{{ r.path }}</option>
  </select>
  <button :disabled="!rescanRootId || !!rescanDisabledReason || rescanBusy"
          @click="rescanRoot">重扫</button>
</div>
```

### 4.2 `rescanRoot()`

```ts
async function rescanRoot() {
  if (!rescanRootId.value || rescanBusy.value) return;
  rescanBusy.value = true;
  try {
    const r = await invoke<WatchActionResult>("watch_rescan", { rootId: rescanRootId.value });
    const lines = [rescanTitle(r), ...rescanFailureLines(r)];
    message.value = lines.join("；");
    await refreshWatchStatus();
  } catch (e) {
    message.value = `重扫失败: ${e}`;
  } finally {
    rescanBusy.value = false;
  }
}
```

- `message.value` 与 `toggleWatchAutostart` 共用同一条顶部提示，不新造提示组件。
- 不调用 `refresh()`：重扫是异步安排，网格数据由既有监听/`watch-progress` 链路更新。

### 4.3 禁用态

- `roots` 为空 → select 与按钮都禁用，select 的 `title` 说明原因。
- `rescanBusy` → 两者都禁用，防止重复触发（后端标注「非幂等，每次触发一次全扫」）。
- 未选中 root（`rescanRootId === ""`）→ 按钮禁用。
- **监听未启动不禁用**：后端命令不依赖 watcher 存活。

## 5. 红线

- 三条后端监听命令、`WatchStatus` / `WatchActionResult` 契约都不动。
- 不新增后端调用拿 rootId，复用 `list_roots` 已有的 `roots`。
- 不做自动重扫、不做全部根目录批量重扫、不做逐张进度条。
- 文案函数不产生副作用，node 可直接测。
