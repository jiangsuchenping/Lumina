# TESTPLAN · 索引报告 10 万条量级自动化（P1-20）

> 对应 [`SPEC.md`](./SPEC.md) §7。上游真机用例 P0-5 TC-E6（10 万条报告计时）的聚合部分自动化，真机只复核 CDP/IPC 后的总耗时。

| 项 | 值 |
|---|---|
| 最后更新 | 2026-12-09（真机回填：TC-E6-real 含 IPC 中位数 23ms 过；R1/R2 自动化保持全过，10 万条库内中位数 11ms） |
| 用例总数 | 2（自动化 2 / 手工 1 复核） |
| 隔离 | 内存 SQLite 库；禁止触碰 `%APPDATA%` |

## 1. 自动化用例

| 用例 | 覆盖 | 手段 | 断言要点 |
|---|---|---|---|
| TC-R1 | R1 | `cargo test --test index_report_scale_e2e` | 10 万条下 `build_index_report` 5 次中位数 < 200ms |
| TC-R2 | R2 | 同上 | `photos=100000`、当前版本 embeddings 组 count=100000、active=true |

执行命令：

```bash
cd src-tauri
cargo test --test index_report_scale_e2e -- --nocapture
```

## 2. 代码级检查

| 检查 | 期望 |
|---|---|
| `git diff --stat src-tauri/src` | 生产代码零改动 |
| `grep -n 'index_report_scale' scripts/test-all.sh` | 纳入统一入口 |

## 3. 真机复核（从上游继承，非本规范用例）

| 用例 | 用户操作 | 复核点 |
|---|---|---|
| TC-E6-real | 用户在 10 万条造数库上 CDP 计时 `invoke("index_report")` 5 次 | 中位数 < 200ms（含 IPC）；聚合部分已自动化不用重验 → ✅ 2026-12-09 实测 5 次 `[22,20,23,24,24]ms` 中位数 **23ms**（`C:\t\evidence\TC-E6.txt`，IPC 开销约 12ms，测完造数已清理） |

## 4. 证据留存

- e2e 用例 `eprintln!("[TC-E6] times={:?} median={}ms photos={} emb={}")`；
- 5 次原始耗时与中位数写入 TASKS 完成记录。

## 5. 执行说明

- §3 真机复核已于 2026-12-09 执行：含 IPC 中位数 **23ms** < 200ms（`C:\t\evidence\TC-E6.txt`），P0-5 `SPEC.md` 已同日翻「已验收」。
