# CONTRACT · 崩溃恢复与 WAL 自愈

> 前后端接口契约。**实现前冻结**，任何改动需双方确认并升版本号。
> 命名/错误/事件规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §2–§4。

| 项 | 值 |
|---|---|
| 对应规范 | P0-3 |
| 契约版本 | v1 |
| 冻结日期 | 2026-12-02 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§4 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 | 可用前提 |
|---|---|---|---|---|---|
| `startup_status` | **sync** | — | `StartupStatus` | 是 | **任何情况下都必须可用** |
| `rebuild_index_db` | async | `confirm: boolean` | `RebuildResult` | 是（重复调用只是重写标记） | 仅 `state=corrupted` 时有意义 |
| `open_data_dir` | async | — | `{ ok: boolean }` | 是 | 任何情况 |

### 1.1 `startup_status` 的特殊地位

其它所有命令在初始化失败时都会因 `AppState` 未 manage 而报 `state not managed`。`startup_status` **必须**只依赖 `Mutex<StartupStatus>`，而这个状态在 `setup` 里**无条件** manage（成功或失败都 manage）。

前端启动逻辑：

```ts
const st = await invoke<StartupStatus>("startup_status");
if (st.state !== "ok") { showStartupErrorPage(st); return; }
// 正常流程
```

这条调用是前端**第一个** invoke，必须能成功。它是整个错误处理链的地基。

---

## 2. 类型定义

### 2.1 Rust

```rust
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupStatus {
    /// ok | dbOpenFailed | migrationFailed | corrupted | locked
    pub state: String,
    pub message: Option<String>,
    pub data_dir: String,
    pub can_rebuild: bool,
    pub other_pid: Option<u32>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RebuildResult {
    pub ok: bool,
    /// true = 已写重建标记，需重启生效
    pub need_restart: bool,
}
```

⚠️ `data_dir` 字段用 `#[serde(rename_all = "camelCase")]` 后会变成 `dataDir`。字段名写成 `data_dir` 是 Rust 侧习惯，序列化后是 `dataDir`——两者都要对。

### 2.2 TypeScript

```ts
export type StartupState =
  | "ok" | "dbOpenFailed" | "migrationFailed" | "corrupted" | "locked";

export interface StartupStatus {
  state: StartupState;
  message: string | null;
  dataDir: string;
  canRebuild: boolean;
  otherPid: number | null;
}

export interface RebuildResult { ok: boolean; needRestart: boolean }
```

### 2.3 各状态的前端呈现

| `state` | 标题 | 正文 | 按钮 |
|---|---|---|---|
| `ok` | — | — | 进入主界面 |
| `dbOpenFailed` | 无法打开索引库 | `message` + 数据目录路径 | 重试 / 打开数据目录 / 退出 |
| `migrationFailed` | 索引库升级失败 | `message` + 数据目录路径 | 打开数据目录 / 退出 |
| `corrupted` | 索引库损坏 | 「原图不受影响，可重建索引」+ `message` | **重建索引**（二次确认）/ 打开数据目录 / 退出 |
| `locked` | 已有一个 Lumina 在运行 | `otherPid` 有值时显示「进程 ID: N」 | 退出 |

**文案红线**：`corrupted` 页必须出现「不影响原图」字样——这是用户最关心的一句。`locked` 页**不得**提供"强制继续"按钮（SPEC 旧方案有，新方案靠 OS 锁，不应存在绕过的入口）。

---

## 3. 错误返回

| 场景 | `Err(String)` 内容 | 前端处理 |
|---|---|---|
| `rebuild_index_db(confirm=false)` | `重建索引需要确认` | 不应发生（前端先弹确认）；若发生说明有 bug |
| `rebuild_index_db` 写标记失败（无权限） | `无法写入重建标记: <原始错误>` | 提示检查数据目录权限 |
| `open_data_dir` 启动 explorer 失败 | `无法打开数据目录: <原始错误>` | 退化为「复制路径」按钮 |
| 非 corrupted 状态调用 rebuild | `当前状态不需要重建索引` | 提示并刷新 `startup_status` |

**注意**：`startup_status` **不返回 Err**。任何内部异常都转成 `state` 字段（如读状态锁中毒时返回 `dbOpenFailed` + 说明）。它是唯一保证不失败的命令。

---

## 4. 事件

**本规范不新增事件。**

启动失败是"一次性状态"，不是"流"。前端一次 `startup_status` 就够；重建需要重启，重启后自然重新读状态。

---

## 5. 兼容性

| 变更 | 影响 | 处理 |
|---|---|---|
| `lib.rs` 的 `.setup` 不再返回 `Err` | 应用从"起不来"变为"起得来但显示错误页" | 无破坏 |
| 删除 `.expect("Lumina 启动失败")` | 崩溃时不再有 panic 日志 | 改为 `eprintln!` 输出真实错误，不丢信息 |
| 新增 `data_dir/lumina.lock` | 用户可能看到这个文件 | 零字节，无需解释；文档不提 |
| 新增 `data_dir/rebuild.pending` | 同上 | 重建完成后自动删除 |

**破坏性变更**：无。所有新命令都是新增。

**重启能力**：`rebuild_index_db` 返回 `needRestart=true` 后，前端用 `getCurrentWindow().close()` 关闭窗口（`@tauri-apps/api/window`，已装依赖，不是新插件）。**不得**在代码或契约中出现 `app.exit(0)`——项目未安装 `@tauri-apps/plugin-process`，照此实现会卡在"提示重启但按钮无效"。窗口关闭失败时降级为提示用户手动重启。

---

## 6. 与其它规范的边界

| 职责 | 归属 |
|---|---|
| `reset_stale_running` 的 SQL | P0-1（`jobs.rs`）；P0-3 只负责"在启动序列的正确位置调用" |
| `reset_stale_scan_state` 的实际语义 | P0-6（`scan_state` 表由它开始写入）；P0-3 只留调用点 |
| 整库重建（`rebuild_index_db`） | P0-3 |
| 单类索引重建（`rebuild_index(kind)`） | P0-5 |

两个"重建"名字相近但完全不同，**不得合并**：整库重建是把 `lumina.db` 改名后新建（丢全部衍生数据）；单类重建是删某一类数据后重新入队（保留其它）。

---

## 7. 契约自检清单

- [ ] 初始化失败时 `startup_status` 仍可调用（手工改坏数据目录权限验证）
- [ ] `state` 的 5 个取值与前端 `StartupState` 联合类型逐一对应
- [ ] `corrupted` 页文案含「不影响原图」
- [ ] `locked` 页**没有**"强制继续"按钮
- [ ] `rebuild_index_db(false)` 返回 Err 且未写标记文件
- [ ] `rebuild_index_db(true)` 后 `data_dir/rebuild.pending` 存在，重启后消失且库已新建
