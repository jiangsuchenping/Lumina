# TESTPLAN · 文件监听 F6 真机用例自动化（P1-21）

> 对应 [`SPEC.md`](./SPEC.md) §7。上游真机用例 P0-6 TC-F6（目录离线与恢复）的后端判定自动化，真机只做轻量复核。

| 项 | 值 |
|---|---|
| 最后更新 | 2026-12-09（真机 TC-F6-real 界面复核已过，证据 `C:\t\evidence\TC-F-group.txt`；2026-12-08 实现收口：W1/W2 全过，离线 29490ms、恢复 30235ms） |
| 用例总数 | 2（自动化 2 / 手工 1 复核） |
| 隔离 | ULID 临时库 + 真实 OS 事件；禁止触碰 `%APPDATA%` 与用户照片 |
| 运行时长 | 约 60 秒（30s 探测周期 ×2）；用例标 `#[ignore]`，默认 `cargo test` 跳过、`test-all.sh` L3 组用 `-- --ignored` 单独跑 |

## 1. 自动化用例

| 用例 | 覆盖 | 手段 | 断言要点 |
|---|---|---|---|
| TC-W1 | W1 | `cargo test --test watch_e2e tc_f6_offline_then_recover -- --ignored --nocapture` | 目录改名后 40s 内 `degraded()` 含该路径；无 panic；事件批次 < 20（无刷屏） |
| TC-W2 | W2 | 同上 | 改回后 60s 内出现 ScanDir 事件（`scans>=1`）、`is_missing=0`、photos 行不变 |

执行命令：

```bash
cd src-tauri
cargo test --test watch_e2e tc_f6_offline_then_recover -- --ignored --nocapture
```

## 2. 代码级检查

| 检查 | 期望 |
|---|---|
| `grep -n 'tc_f6_offline_then_recover' src-tauri/tests/watch_e2e.rs` | 存在且用 `Fixture` |
| `git diff --stat src-tauri/src` | 生产代码零改动（除 P1-19 已提交的修复） |
| `grep -n 'watch_e2e' scripts/test-all.sh` | F6 用例靠 filter 单独跑，L1 组仍跑其它三条 |

## 3. 真机复核（从上游继承，非本规范用例）

| 用例 | 用户操作 | 复核点 |
|---|---|---|
| TC-F6-real | 用户在自己的测试目录重命名/恢复 | 界面不卡死、不弹错误页；后端判定（degraded/is_missing）已自动化不用重验。**2026-12-09 已复核通过**：mv 离线 17,192ms 检测 degraded（≤30s）、mv 回 30,587ms 恢复（≤60s）、全程日志仅 +5 行无刷屏无 panic，证据 `C:\t\evidence\TC-F-group.txt` |

## 4. 证据留存

- e2e 用例 `eprintln!("[TC-F6] ...")` 打印离线耗时、degraded 内容、恢复耗时、事件批次序列；
- 完整输出写入 TASKS 完成记录。

## 5. 执行状态说明

- §3 真机复核已于 2026-12-09 执行通过（证据 `C:\t\evidence\TC-F-group.txt`），P0-6 `SPEC.md` 已翻「已验收」。
