# DESIGN · 文件监听 F3 真机用例自动化（P1-19）

## 1. 复用框架

`src-tauri/tests/watch_e2e.rs` 的 `Fixture` 已经提供：

- ULID 临时根目录 `root`，内含 `data/`（临时 SQLite）、`thumbs/`、`src/`（监听根）；
- `conn`：`db::open_database` + `run_migrations`，`busy_timeout=15000`；
- `events`：收集 `watch-progress` 事件，`event_batches()` 返回 `(upserted, deleted, scans)` 批次序列；
- `wait_for(timeout, pred)`：轮询直到谓词成立或超时；
- `write_unique_png(path, i)`：写内容唯一的 PNG（避免 content_hash 碰撞导致 photos 只 +1）。

F3 用例直接复用这些设施，与 F1/F2/F4 保持同一取证口径。

## 2. 判定查询

删除后（按 path 精确匹配）：

```sql
SELECT is_missing FROM files WHERE path=?1          -- 期望 1
SELECT COUNT(*) FROM photos WHERE id=?1             -- 期望 1（行仍在）
```

放回后：

```sql
SELECT is_missing FROM files WHERE path=?1          -- 期望 0
SELECT COUNT(*) FROM photos                         -- 期望不变
SELECT id FROM photos WHERE display_name=?1         -- 期望同一 photo_id
```

`photo_id` 用 `Fixture::photo_id_for(name)` 取（内部按 display_name 查）。

## 3. 事件时序

1. 写文件 → watcher Upsert → `index_one` → photos +1、files 写入（`is_missing=0`）。
2. 删文件 → watcher Delete → `mark_one_missing` → files 行标 `is_missing=1`，photos 行保留。
3. 写回同内容 → watcher Upsert → `index_one` 幂等复用 photo_id，重置 `is_missing=0`。

每一步都用 `wait_for(3s)` 轮询，超时打印 `event_batches()`。

## 4. 与原真机用例的对应

| 原真机步骤 | 自动化实现 | 真机只复核 |
|---|---|---|
| 在测试根删 1 张 | `std::fs::remove_file` | 用户真的在界面上看不到该图 |
| 查库 `is_missing=1`、photos 行仍在 | SQL 断言 | 无需复核（库内判定） |
| 放回 | `write_unique_png` 同内容写回 | 用户放回文件后界面恢复 |
| 查库 `is_missing=0` | SQL 断言 | 无需复核 |

## 5. 边界

- 不用 `photos` 全表计数断言「放回后不变」以外的东西，避免其它后台任务（embed/OCR）并发入队干扰计数。
- 放回用同 `i` 值的 `write_unique_png`，保证字节一致 → content_hash 一致 → photo_id 复用。
- 用例在 `Fixture::drop` 时自动清理临时目录，不残留。
