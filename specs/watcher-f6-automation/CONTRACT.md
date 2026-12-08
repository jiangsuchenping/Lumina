# CONTRACT · 文件监听 F6 真机用例自动化（P1-21）

## 1. 不变量

本模块**不新增、不修改**任何跨语言契约：

- 不新增 Tauri 命令，`generate_handler!` 不变；
- 不改 `WatchStatus` / `WatchActionResult` / `WatchFailure` 类型；
- 不改 `tests/contract.test.mjs` 的 `PAIRS`；
- 不改 schema。

## 2. 内部状态语义（仅 e2e 使用）

| 符号 | 来源 | 用途 |
|---|---|---|
| `WatchHandle::degraded()` | P0-6 既有方法 | 读降级路径列表，断言离线时含该根 |
| `watch-progress` 的 `scans` 字段 | P0-6 CONTRACT §2 | 断言恢复后触发了 ScanDir |
| `files.is_missing` | P0-6 既有字段 | 断言恢复后归零 |

## 3. 与 P1-19 的依赖

恢复补扫走 `scan_root_with_excludes`，其 is_missing 时序由 P1-19 修复（mark 移到 walk 前）。F6 用例同时是该修复的回归测试：若修复回退，恢复后 `is_missing` 不会被重置，W2 失败。
