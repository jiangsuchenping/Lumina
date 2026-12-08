# CONTRACT · 文件监听 F3 真机用例自动化（P1-19）

## 1. 不变量

本模块**不新增、不修改**任何跨语言契约：

- 不新增 Tauri 命令，`src-tauri/src/lib.rs` 的 `generate_handler!` 不变；
- 不改 `WatchStatus` / `WatchActionResult` / `WatchFailure` / `StartupStatus` 等 TS 类型；
- 不改 `tests/contract.test.mjs` 的 `PAIRS`；
- 不改 SQLite schema，不占用迁移号。

## 2. 内部查询契约（仅 e2e 内部使用）

`tc_f3_delete_and_restore` 依赖以下库中字段语义（来自 P0-6 既有实现，非新契约）：

| 字段 | 语义 | 断言 |
|---|---|---|
| `files.is_missing` | 0=文件存在，1=文件缺失（标缺失不删行） | 删后 1、放回后 0 |
| `files.path` | 绝对路径，与 watcher 事件 path 一致 | 按 path 精确匹配 |
| `photos.id` | 内容哈希派生的稳定 id | 删除/放回全程不变 |
| `photos` 行 | 删除文件不删行（可逆） | 删后仍存在 |

## 3. 与上游契约的关系

P0-6 `CONTRACT.md` §2 定义 `watch-progress` 事件 payload 为 `{ upserted, deleted, scans }`。本模块只读取这些事件做取证（`event_batches()`），不新增事件类型、不改 payload 形状。
