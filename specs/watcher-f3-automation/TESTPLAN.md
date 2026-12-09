# TESTPLAN · 文件监听 F3 真机用例自动化（P1-19）

> 对应 [`SPEC.md`](./SPEC.md) §7。上游真机用例 P0-6 TC-F3（删 1 张 → 查库 → 放回 → 再查）的判定环节自动化，真机只做轻量复核。

| 项 | 值 |
|---|---|
| 最后更新 | 2026-12-09（真机 TC-F3-real 界面复核已过，证据 `C:\t\evidence\TC-F-group.txt`；2026-12-08 实现收口：V1/V2 全过，F3 连跑 3 轮稳定，抓到并修复 `scan_root_with_excludes` is_missing 时序缺陷） |
| 用例总数 | 2（自动化 2 / 手工 1 复核） |
| 隔离 | ULID 临时目录 + 临时 SQLite 库；禁止触碰 `%APPDATA%` 与用户照片 |

## 1. 自动化用例

| 用例 | 覆盖 | 手段 | 断言要点 |
|---|---|---|---|
| TC-V1 | V1 | `cargo test --test watch_e2e tc_f3_delete_and_restore` | 删除后 `files.is_missing=1`、`photos` 行仍在、`photo_id` 不变 |
| TC-V2 | V2 | 同上 | 放回后 `is_missing=0`、`photos` 计数不变、`photo_id` 不变 |

执行命令：

```bash
cd src-tauri
cargo test --test watch_e2e tc_f3_delete_and_restore -- --nocapture
# 连跑 3 轮确认稳定
```

## 2. 代码级检查

| 检查 | 期望 |
|---|---|
| `grep -n 'tc_f3_delete_and_restore' src-tauri/tests/watch_e2e.rs` | 存在且用 `Fixture` |
| `grep -n 'temp_dir' src-tauri/tests/watch_e2e.rs` | 仍在 ULID 临时目录，不碰真库 |
| `git diff --stat src-tauri/src` | 生产代码零改动 |

## 3. 真机复核（从上游继承，非本规范用例）

| 用例 | 用户操作 | 复核点 |
|---|---|---|
| TC-F3-real | 用户在自己的测试目录删 1 张、放回 | 界面删除后图消失、放回后恢复；库内判定不用重验（自动化已覆盖）。**2026-12-09 已复核通过**：删后 1060ms 界面消失、原字节放回 1056ms 恢复可见（同 photo_id），证据 `C:\t\evidence\TC-F-group.txt` |

## 4. 证据留存

- e2e 用例 `eprintln!("[TC-F3] ...")` 打印 `photo_id`、`is_missing` 前后值与 `event_batches()`；
- 连跑 3 轮的输出摘要写入 TASKS 完成记录。

## 5. 执行状态说明

- §3 真机复核已于 2026-12-09 执行通过（证据 `C:\t\evidence\TC-F-group.txt`），P0-6 `SPEC.md` 已翻「已验收」。
