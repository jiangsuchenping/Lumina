# SPEC · 文件监听 F3 真机用例自动化（P1-19）

| 项 | 值 |
|---|---|
| 编号 | P1-19 |
| 名称 | watcher-f3-automation |
| 状态 | 已验收（2026-12-09：真机 TC-F3-real 界面复核已过——删后 1060ms 界面消失、原字节放回 1056ms 恢复可见，证据 `C:\t\evidence\TC-F-group.txt`，库内判定仍由 `tc_f3_delete_and_restore` 自动化覆盖；2026-12-08 F3 自动化抓到 `scan_root_with_excludes` 的 is_missing 时序缺陷并修复） |
| 上游 | P0-6 `file-watcher-incremental-index` |
| 验收编号 | V1–V2 |
| 迁移编号 | 无（不改 schema） |

## 1. 问题与证据

P0-6 `TESTPLAN.md` §2.2 把 TC-F3（删除与放回）标为「⬜ 未执行，需用户真实目录删图片，按红线留用户」：

- 步骤：在测试根删 1 张 → 查库 → 放回 → 再查；
- 期望：删除后 `is_missing=1` 且 `photos` 行仍在，放回后 `is_missing=0`。

但 P0-6 已有的 `src-tauri/tests/watch_e2e.rs` 用**临时库 + 真实 OS 文件系统事件**（notify::RecommendedWatcher）跑通了 F1/F2/F4，其中 F4 已经证明「改名后旧路径 `is_missing=1`、photo_id 不变」。F3 的删除/放回判定同样落在 `files.is_missing` 与 `photos` 行上，完全可以在同一框架内自动化，**不需要用户真实目录、不碰用户原图**。

## 2. 目标

1. 在 `watch_e2e.rs` 增加 `tc_f3_delete_and_restore` 用例，覆盖 P0-6 TC-F3 的全部判定点。
2. 上游 `TESTPLAN.md` §2.2 把 F3 从「未执行」改为「已自动化实测 / 真机只复核什么」。
3. 真机手册批次 3 的 F3 条目标注自动化覆盖，用户只需轻量复核。

## 3. 非目标

- 不改后端代码（`mark_one_missing` / `index_one` / `scanner::scan_root_with_excludes` 全部沿用）。
- 不改 schema、不改契约、不加命令。
- 不自动化 F6（离线恢复，需 30s+60s 计时）、F7（CDP）、F9（UNC）——它们仍留真机。
- 不碰用户真实照片目录与真实 `%APPDATA%` 库。

## 4. 用户故事

作为维护者，我希望 F3 的「删除标缺失、放回恢复」判定能像 F1/F2/F4 一样在 CI 里可复跑，这样真机只剩「用户真的删了文件、界面真的没崩」的轻量复核。

## 5. 设计

复用 `watch_e2e.rs::Fixture`（ULID 临时目录 + 临时 SQLite 库 + 真实 watcher + 事件收集）：

1. `write_unique_png` 写 1 张唯一 PNG，等待索引（`photo_count()==1`），记录 `photo_id`、`files` 行数。
2. `std::fs::remove_file` 删除该文件 → 等 watcher flush → 断言：`files.is_missing=1`（按 path 精确匹配）、`photos` 行仍在、`photo_id` 不变。
3. `write_unique_png` 用**同一字节内容**写回同路径 → 等 watcher flush → 断言：`is_missing=0`、`photos` 计数不变、`photo_id` 不变。
4. 用 `Fixture::wait_for` 轮询，超时打 `event_batches()` 便于取证。

## 6. 红线与约束

- 只在 ULID 临时目录操作，禁止触碰 `%APPDATA%` 与用户真实照片目录。
- 断言「photos 行仍在」——删除只标缺失，不删行（索引可抛弃但删除必须可逆）。
- 放回必须用同内容字节，保证内容哈希一致、复用同一 `photo_id`（与 F4 同口径）。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| V1 | 删除后 `is_missing=1` 且 `photos` 行仍在、`photo_id` 不变 | `cargo test --test watch_e2e tc_f3_delete_and_restore`（连跑 3 轮稳定） |
| V2 | 放回后 `is_missing=0`、`photos` 计数与 `photo_id` 不变 | 同上；上游 TESTPLAN §2.2 与真机手册标注自动化覆盖 |

## 8. 测试计划

见 [`TESTPLAN.md`](./TESTPLAN.md)。

## 9. 任务拆分

见 [`TASKS.md`](./TASKS.md)。

## 10. 风险与回滚

- 若 watcher 事件在删除/放回间抖动导致误判，用 `wait_for` 轮询 + event_batches 取证，不放宽阈值。
- 本模块不改任何生产代码，回滚 = 删除新增 e2e 用例与文档标注；不影响 P0-6 验收结论，真机用例通过前 `SPEC.md` 不翻「已验收」。
