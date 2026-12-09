# SPEC · 文件监听 F6 真机用例自动化（P1-21）

| 项 | 值 |
|---|---|
| 编号 | P1-21 |
| 名称 | watcher-f6-automation |
| 状态 | 已验收（2026-12-09：真机 TC-F6-real 界面复核已过——离线 17.2s 检测 degraded、恢复 30.6s 界面不卡死、全程日志仅 +5 行无刷屏，证据 `C:\t\evidence\TC-F-group.txt`，后端判定由 `tc_f6_offline_then_recover` 自动化覆盖；2026-12-08 自动化：离线 29.5s 检测 degraded、恢复 30.2s ScanDir + is_missing 归零；`#[ignore]` + L3 组隔离 60s 用例） |
| 上游 | P0-6 `file-watcher-incremental-index` |
| 验收编号 | W1–W2 |
| 迁移编号 | 无（不改 schema） |

## 1. 问题与证据

P0-6 `TESTPLAN.md` §2.2 把 TC-F6（目录离线与恢复）标为「⬜ 未执行，需让目录不可访问 ≥30s，按红线留用户」：

- 步骤：`mv /c/t/watchtest /c/t/watchtest.offline` → 等 30 秒 → `mv` 回来；
- 期望：离线期间不 panic、不刷屏，`watch_status().degraded` 含该路径；恢复后 ≤60s 自动 ScanDir、`is_missing` 归零。

这些判定全部落在后端状态（`degraded()` / `files.is_missing` / watch-progress 事件），不需要 GUI。已有的 `watch_e2e.rs` 框架（临时库 + 真实 notify 事件）可以直接复用：把 `watch_root` 改名模拟离线，观察 `handle.degraded()`，再改回观察 ScanDir 与 is_missing 恢复。

**额外价值**：恢复走 `scan_root_with_excludes`，正好回归验证 P1-19 修复的 is_missing 时序缺陷（旧实现会把扫描到的文件全标缺失，导致恢复后 is_missing 永不归零）。

## 2. 目标

1. 在 `watch_e2e.rs` 增加 `tc_f6_offline_then_recover`，覆盖 F6 的后端判定点。
2. 上游 `TESTPLAN.md` §2.2 把 F6 从「未执行」改为「已自动化实测 / 真机只复核什么」。
3. 真机手册批次 3 的 F6 条目标注自动化覆盖。

## 3. 非目标

- 不改后端代码（V6 的 30s 离线探测/恢复逻辑全部沿用）。
- 不改 schema、不改契约、不加命令。
- 不自动化 F7（CDP）、F9（UNC）——仍留真机。
- 不碰用户真实照片目录与真实 `%APPDATA%` 库。
- **不纳入 `test-all.sh` L1 轻量组**（用例需 60–90 秒，单独跑）。

## 4. 用户故事

作为维护者，我希望 F6 的「离线不崩 + 恢复自动补扫」判定能在临时库里可复跑，这样真机只剩「用户真的重命名目录、界面没卡死」的轻量复核。

## 5. 设计

复用 `watch_e2e.rs::Fixture`：

1. 写 1 张唯一 PNG → 等索引（`photo_count()==1`），确认 `is_missing=0`、`degraded()` 为空。
2. `std::fs::rename(watch_root, watch_root.with_extension("offline"))` 模拟离线 → 等 `handle.degraded()` 含该路径（30s 探测周期，留 40s 超时）。
3. 断言进程未 panic（测试进程活着即证）、无刷屏（事件批次数量有上界，<20）。
4. `std::fs::rename` 改回 → 等 `is_missing=0` 且有 ScanDir 事件（`scans>=1`，30s 周期 + flush，留 60s 超时）。
5. `Fixture::drop` 时 `root` 整树（含 `.offline` 若残留）自动清理。

## 6. 红线与约束

- 只在 ULID 临时目录操作，禁止触碰 `%APPDATA%` 与用户真实照片目录。
- 离线期间不删除任何 DB 行（photos 行仍在，仅文件标缺失）。
- 恢复必须靠 watcher 自动探测，不手工调 `scan_root_with_excludes`。
- 超时阈值按 30s 探测周期给足余量（离线 40s、恢复 60s），不放宽到"跳过断言"。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| W1 | 目录离线后 `degraded()` 含该路径、无 panic、无事件刷屏 | `cargo test --test watch_e2e tc_f6_offline_then_recover -- --nocapture` |
| W2 | 目录恢复后自动 ScanDir、`is_missing` 归零、photos 行不变 | 同上；上游 TESTPLAN §2.2 与真机手册标注自动化覆盖 |

## 8. 测试计划

见 [`TESTPLAN.md`](./TESTPLAN.md)。

## 9. 任务拆分

见 [`TASKS.md`](./TASKS.md)。

## 10. 风险与回滚

- 用例约 60–90 秒，不纳入 L1 轻量组；CI 上若超时可调 `wait_for` 余量但不放宽判定。
- Windows 上对已 watch 的目录 rename 可能触发 OS 事件抖动 → 用 `degraded()` 状态为准，不用事件数做硬判定（只做上界）。
- 本模块不改生产代码，回滚 = 删除用例与文档标注；真机用例通过前 P0-6 `SPEC.md` 不翻「已验收」。
