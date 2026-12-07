# CONTRACT · 崩溃恢复真机用例自动化（P1-13）

> 上游：[`../crash-recovery-and-wal/CONTRACT.md`](../crash-recovery-and-wal/CONTRACT.md)。本模块**不改动**任何既有命令与序列化契约。

## 1. 既有契约（保持不变）

`StartupStatus` 序列化键（camelCase）仍为：

| Rust 字段 | JSON 键 | 类型 |
|---|---|---|
| `state` | `state` | `ok \| dbOpenFailed \| migrationFailed \| corrupted \| locked` |
| `message` | `message` | `string \| null` |
| `data_dir` | `dataDir` | `string` |
| `can_rebuild` | `canRebuild` | `boolean` |
| `other_pid` | `otherPid` | `number \| null` |

`startup_status`、`rebuild_index_db` 两个命令的签名与返回结构不变。

⚠️ 唯一改变的是 **TS interface 的声明位置**：从 `src/components/StartupError.vue` 移到 `src/startupStatusModel.ts`。字段逐字不变，`tests/contract.test.mjs` 的 `PAIRS` 源文件路径同步更新，Rust 侧 `hardening.rs` 快照不动。

## 2. 新增的纯逻辑契约（仅前端内部）

`src/startupStatusModel.ts` 导出：

| 符号 | 签名 | 语义 |
|---|---|---|
| `StartupStatus` | `interface` | 与 Rust 快照逐字一致的 5 键 |
| `StartupButton` | `"retry" \| "rebuild" \| "openDataDir" \| "quit"` | 错误页可能出现的按钮 id |
| `startupTitle` | `(s: StartupStatus) => string` | 标题，逐字沿用原 `.vue` switch |
| `startupBody` | `(s: StartupStatus) => string` | 正文，逐字沿用原 `.vue` switch |
| `startupButtons` | `(s: StartupStatus) => StartupButton[]` | 按钮列表，按 DOM 顺序；`quit` 恒在末尾 |

按钮组合表（测试钉死）：

| state | canRebuild | dataDir | 按钮 |
|---|---|---|---|
| `dbOpenFailed` | false | 有 | `retry, openDataDir, quit` |
| `corrupted` | true | 有 | `rebuild, openDataDir, quit` |
| `corrupted` | false | 有 | `openDataDir, quit` |
| `locked` | false | 有 | `quit`（无重建、无强制继续） |
| `migrationFailed` | false | 有 | `openDataDir, quit` |
| `ok` | false | 有 | `openDataDir, quit`（兜底，正常不渲染错误页） |

## 3. 启动状态分类契约

| 场景 | `state` | `canRebuild` | message 特征 |
|---|---|---|---|
| 数据目录被同名文件占位 | `dbOpenFailed` | false | 含数据目录绝对路径 |
| 真正双开（目录存在、锁被占） | `locked` | false | 含「另一个 Lumina 实例」 |
| 库截断到 100 字节 | `corrupted` | true | 含「原图不受影响」 |
| 迁移脚本失败 | `migrationFailed` | false | 含「升级失败」 |

## 4. e2e 测试约定

- 临时目录命名 `lumina-crash-e2e-<tag>-<ULID>`，`Drop` 时 `remove_dir_all`。
- 数据库以 WAL 模式打开，`busy_timeout=10000`；写操作统一走 `db::with_retry`。
- 并发测试的主连接必须活到所有子线程 join 之后，避免最后一个连接关闭时 checkpoint 造成 `-shm`/`-wal` 竞态。
- 中断模拟：claim 后**不 settle** → `drop(conn)` → `try_init`，不调用任何 graceful shutdown。
