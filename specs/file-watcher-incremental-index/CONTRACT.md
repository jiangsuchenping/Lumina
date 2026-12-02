# CONTRACT · 文件监听与自动增量索引

> 前后端接口契约。**实现前冻结**，任何改动需双方确认并升版本号。
> 命名/错误/事件规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §2–§4。

| 项 | 值 |
|---|---|
| 对应规范 | P0-6 |
| 契约版本 | v1 |
| 冻结日期 | 2026-12-02 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§4 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| `watch_status` | **sync** | — | `WatchStatus` | 是 |
| `watch_start` | async | — | `WatchActionResult` | 是（重复调用不累积线程） |
| `watch_stop` | async | — | `WatchActionResult` | 是 |
| `watch_rescan` | async | `rootId: string` | `WatchActionResult` | 否（每次触发一次全扫） |
| `watch_set_autostart` | async | `on: boolean` | `{ ok: boolean }` | 是 |

`watch_status` 读内存，亚毫秒，保持同步。`watch_start` 要建 OS 句柄，必须 async（网络盘上 `watch()` 可能阻塞数百毫秒）。

---

## 2. 类型定义

### 2.1 Rust

```rust
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchStatus {
    pub active: bool,
    pub root_count: usize,
    /// 降级为轮询或建 watch 失败的根路径
    pub degraded: Vec<String>,
    pub last_event_at: Option<String>,
    pub last_error: Option<String>,
    /// 用户设置项 settings.watch.enabled
    pub autostart: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchActionResult {
    pub ok: bool,
    /// 本次实际建立监听的根数量
    pub roots: usize,
    /// 本次失败/降级的根，附原因
    pub failed: Vec<WatchFailure>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchFailure { pub path: String, pub reason: String }
```

### 2.2 TypeScript

```ts
export interface WatchStatus {
  active: boolean;
  rootCount: number;
  degraded: string[];
  lastEventAt: string | null;
  lastError: string | null;
  autostart: boolean;
}

export interface WatchFailure { path: string; reason: string }
export interface WatchActionResult { ok: boolean; roots: number; failed: WatchFailure[] }

export interface WatchProgressEvent {
  /** 本批新增/更新的文件数 */
  upserted: number;
  /** 本批标记缺失的文件数 */
  deleted: number;
  /** 本批触发的全扫次数（通常 0） */
  scans: number;
}
```

### 2.3 前端调用样例

```ts
const st = await invoke<WatchStatus>("watch_status");
if (!st.active && st.autostart) await invoke<WatchActionResult>("watch_start");

await invoke<WatchActionResult>("watch_rescan", { rootId });
await invoke("watch_set_autostart", { on: false });   // 关闭监听
```

---

## 3. 错误返回

| 场景 | `Err(String)` 内容 | 前端处理 |
|---|---|---|
| `watch_start` 时无扫描根 | `尚未添加扫描目录` | 提示先添加目录，不视为错误弹窗 |
| 所有根都建 watch 失败 | **不返回 Err**，返回 `{ok:false, roots:0, failed:[...]}` | 显示失败原因列表 |
| `watch_rescan` 的 `rootId` 不存在 | `扫描目录不存在: <id>` | 刷新目录列表 |
| 写 `settings` 失败 | `保存设置失败: <原始错误>` | 提示重试 |
| 数据库错误 | `监听状态读取失败: <原始错误>` | 状态栏显示「未知」 |

**约定**：部分根失败**不算命令失败**。监听是"尽力而为"的能力，一个网络盘不可用不应该让整个功能报错。用 `failed` 数组表达，由 UI 决定怎么提示。

---

## 4. 事件

### 4.1 新增 `watch-progress`

| 项 | 值 |
|---|---|
| 事件名 | `watch-progress` |
| 触发时机 | 每次 flush 之后（即防抖窗口到期） |
| 节流 | 天然节流（flush 本身就是批量的），不额外限制 |

payload：

```json
{ "upserted": 12, "deleted": 1, "scans": 0 }
```

**不用于驱动进度条**：监听处理通常几百毫秒完成，画进度条反而闪。这个事件只用于：① 状态栏「刚刚更新了 12 张」的轻提示；② 触发前端刷新列表（如果用户正停在顶部）。

### 4.2 与现有事件的关系

| 事件 | 关系 |
|---|---|
| `scan-progress` | **保留**。手动扫描与监听触发的 `ScanDir` 都会发它；前端已有监听逻辑，不需要改 |
| `job-progress` | 监听不直接产生，由 P0-1 的 runner 在消费新入队任务时发 |

---

## 5. 兼容性

| 变更 | 影响 |
|---|---|
| `AppState` 新增 `watch: Mutex<Option<WatchHandle>>` | 内部结构变更，不影响命令契约 |
| 新增 5 个命令 | 纯增量 |
| 修改 `mark_missing_files` 的 SQL | **行为变更**：不再误标兄弟目录。属于修 bug，无需兼容层 |
| 新增 `settings` 键 `watch.enabled` / `watch.debounce_ms` / `watch.poll_interval_s` | 首次启动默认 `enabled=true`（不监听等于功能没做）；`debounce_ms=800`；`poll_interval_s=60` |

**默认开启的理由**：SPEC 的用户故事是"我拷进去就能看到，不需要点按钮"。默认关闭等于功能形同虚设。但要在设置里给一个明确的开关（隐私/性能考虑）。

---

## 6. 契约自检清单

- [ ] `watch_start` 连调 3 次，`watch_status().rootCount` 不增长（幂等）
- [ ] `watch_stop` 后 `active=false`，且确实收不到新事件（拷一个文件进去验证）
- [ ] 部分根失败时返回 `ok:false` + `failed` 数组，**不是** Err
- [ ] `watch_status` 在 `AppState` 初始化失败时仍可调用（返回 `active:false`）
- [ ] 缩略图目录**不在**监听范围内（拷一张图进去，观察不会产生 `upserted` 循环增长）
- [ ] `watch-progress` 的 `upserted + deleted` 与 DB 实际变化量一致
