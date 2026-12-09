# SPEC · 手动重扫目录入口（P1-18）

| 项 | 值 |
|---|---|
| 规范 ID | P1-18 |
| 状态 | 已验收（2026-12-09：真机 U 组全过——U2/U4b 批次 2 过（2026-12-07：下拉列全部根、连点「重扫中…」disabled 挡第二次）、U3/U4a 过（2026-12-09：▶ 扫描「新增 1」进库、失效根「扫描失败: 目录不存在」不静默，证据 `C:\t\evidence\u3-phase.mjs`/`u3-rescan.mjs`/`u4a-scan.mjs`，手册进度表 L69 有记录）；2026-12-07 补前端入口；**2026-12-08 UI 入口合并**：与目录行 ▶ /「全部扫描」功能重复，删除监听区下拉，`watch_rescan` 与 `watchRescanLogic.ts` 保留但无 UI 调用方，TC-U2～U4 改为对 ▶ 复核） |
| 优先级 | P1（补断链，不改后端） |
| 依赖 | P0-6 `file-watcher-incremental-index`（命令与契约） |
| 影响模块 | `src/watchRescanLogic.ts`（新增）、`src/App.vue`、`tests/watchRescanLogic.test.mjs`（新增）、`package.json`、`scripts/test-all.sh`、`docs/真机验收操作手册.md` |
| 迁移编号 | 无 |
| 验收编号 | U1–U4 |

---

## 1. 问题与证据

P0-6 注册了 5 个监听命令。全量盘点前后端命令覆盖时发现 `watch_rescan` 前端零调用：

- `commands.rs:2721` 的 `watch_rescan({rootId})` 已实现「按 rootId 查 `scan_roots.path` → 触发一次全扫」，
  且注释明确**不受监听暂停影响**；
- 前端监听 UI（`App.vue` 的 `.watch-row` + `.watch-toggle`）只有状态显示与自动监听开关，
  没有任何手动重扫入口；
- 两条同类命令 `watch_start` / `watch_stop` 中，`watch_stop` 由 `watch_set_autostart(false)`
  等价替代（后端 `*guard=None`），不算缺口；`watch_rescan` 无替代路径。

后果：监听降级（UNC 轮询 60s）、暂停期间的文件变更、或 watcher 漏事件后，用户只能关开监听或重启应用，
无法对指定目录立即补扫。P0-6 的 `WatchStatus` 不返回 rootId，但 `list_roots` 已返回 `{id,path,enabled,lastScanAt}`
且前端已有 `roots` 数据——入口可以纯前端实现，**不必改后端契约**。

## 2. 目标

1. 在监听状态行加「重扫」入口，用已有 `roots` 列出可重扫的目录（显示 path，携带 id）。
2. 选中后调 `watch_rescan({rootId})`，显示成功（roots 数）或失败项（path + reason）。
3. 暂停监听状态下仍可重扫（后端语义保证），前端不额外禁用。
4. 纯逻辑（结果文案、失败项格式化、空 roots 提示）抽到 `src/watchRescanLogic.ts` 并 node 直测。

## 3. 非目标

- 不改任何后端命令签名、不改 `WatchStatus` / `WatchActionResult` 契约、不改 schema。
- 不做「一键重扫全部根目录」（避免一次触发多次全扫；用户逐个选）。
- 不做重扫进度条（P0-6 无对应事件，`watch-progress` 语义不同）。
- 不改变自动监听开关行为，不自动触发重扫。

## 4. 用户故事

- 我把监听暂停了两天，现在想补扫「照片」目录，点「重扫 → 照片」立刻开始，不必重启应用。
- 监听降级成轮询的 UNC 目录里刚拷了新照片，我点「重扫」马上能看到它们，不用等 60 秒。
- 某个根已被删除/不可访问，重扫返回失败项，面板显示具体路径和原因，而不是静默失败。
- 没有任何扫描根目录时，「重扫」按钮禁用并提示「请先添加扫描目录」。

## 5. 设计

### 5.1 纯逻辑 `src/watchRescanLogic.ts`

```ts
export interface WatchFailure { path: string; reason: string }
export interface WatchActionResult {
  ok: boolean; roots: number; failed: WatchFailure[];
}

export function rescanTitle(r: WatchActionResult): string
  // ok=true 且 failed=[] → `已安排重扫 ${r.roots} 个目录`
  // ok=false 且 failed=[] → `重扫失败`
  // 有 failed → `已安排重扫 ${r.roots} 个目录，${n} 个失败`
export function rescanFailureLines(r: WatchActionResult): string[]
  // failed 逐条 `${path}：${reason}`
export function rescanDisabledReason(roots: { id: string }[] | null): string | null
  // null/空 → `请先添加扫描目录`；否则 null
```

复用 P0-6 `CONTRACT.md` §2 的 `WatchFailure` / `WatchActionResult` 形状（App.vue 已有同名接口，
本模块把文案判定抽出来，类型仍由 App.vue 持有，避免契约 PAIRS 冲突）。

### 5.2 UI 形态

在 `.watch-row` 后面加一个轻量控件：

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

- `roots` 来自已有 `const roots = ref<Root[]>([])`（`App.vue:483` 的 `list_roots` 结果），不新增后端调用。
- `rescanBusy` 防止重复触发；命令返回后复位。
- 成功提示走已有 `message.value`（与 `toggleWatchAutostart` 一致），失败项拼进同一条提示。
- 重扫完成后刷新 `watchStatus`（`lastEventAt` 可能更新），不主动 `refresh()` 整个网格。

### 5.3 错误处理

| 场景 | 处置 |
|---|---|
| 无根目录 | 按钮禁用 + `title` 提示「请先添加扫描目录」 |
| `watch_rescan` 返回 Err | `message = 重扫失败: {e}`，`rescanBusy` 复位 |
| `ok:false` 且有 failed | `rescanTitle` + `rescanFailureLines` 拼进提示，逐条列路径与原因 |
| 监听未启动 | 不禁用（后端命令不依赖 watcher 存活），由后端决定语义 |

## 6. 红线与约束

- 三条后端监听命令签名、`generate_handler!`、`WatchStatus` / `WatchActionResult` 契约都不动。
- 不新增后端调用拿 rootId，复用 `list_roots` 已有的 `roots`。
- 不做自动重扫、不做全部根目录批量重扫。
- 不复制 `WatchActionResult` 类型声明到两处（App.vue 已有，纯逻辑只做文案）。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| U1 | 纯逻辑覆盖结果标题（成功/失败/部分失败）、失败项逐条格式化、无根禁用原因 | `npm run test:watch-rescan`（node 测试） |
| U2 | 监听状态区出现「重扫目录…」下拉，列出已有 `roots` 的 path，选项携带 id | `npm run build` + 真机 TC-U2 |
| U3 | 选中根点「重扫」调 `watch_rescan({rootId})`，成功提示含 roots 数 | node 文案测试 + 真机 TC-U3 |
| U4 | `ok:false` 有 failed 时逐条显示 path 与 reason；暂停监听状态下仍可重扫 | node 文案测试 + 真机 TC-U4 |

## 8. 测试计划

- `src/watchRescanLogic.ts` 纯函数用 `node --experimental-strip-types --test` 直测（不引入 Vitest）。
- 契约不变，`contract.test.mjs` / `hardening.rs` 均无需改动。
- 真机 U2–U4 留用户（需真实目录与真实点击），见 TESTPLAN §4。

## 9. 任务拆分

1. 立规范（本文件 + 4 文档 + README/STATUS 登记）。
2. `watchRescanLogic.ts` + node 测试 + `package.json`/`test-all.sh` 接入。
3. `App.vue` 监听状态区加重扫下拉/按钮 + 结果与失败提示。
4. 验收（四条 DoD + check-specs）、文档回填。
5. 构建 release 并打包。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 重扫触发两次 | `rescanBusy` 禁用按钮 + select 同时禁用 |
| 用户误以为立即完成 | 文案用「已安排重扫」而非「重扫完成」（后端是触发一次全扫，异步执行） |
| 失败项被吞 | `rescanFailureLines` 逐条列出 path + reason，拼进 `message` |
| 大目录全扫耗时 | 命令是 async；不改后端；真机 U3 复核 UI 不卡死 |
| 回滚 | 删纯逻辑/测试/UI 控件、撤脚本；后端与主流程不受影响 |

**已知限制**：一次只能重扫一个根；没有逐张进度（P0-6 无对应事件）；重扫是「安排一次全扫」，
不是同步等待完成；`watch_status` 不返回 rootId，下拉依赖 `list_roots` 的本地缓存。
