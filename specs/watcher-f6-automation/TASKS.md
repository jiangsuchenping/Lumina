# TASKS · 文件监听 F6 真机用例自动化（P1-21）

| 项 | 值 |
|---|---|
| 对应规范 | P1-21 |
| 当前进度 | **9 / 9** |
| 迁移编号占用 | 无 |
| 前置 | P0-6 file-watcher-incremental-index、P1-19（is_missing 时序修复） |
| 验收编号 | W1–W2，见 [`TESTPLAN.md`](./TESTPLAN.md) |

> 勾选规则：完成一项就勾一项并写「验证：」证据（CONVENTIONS §9 硬要求）。
> 证据必须与 `- [x]` **同一行**，写在缩进子项里校验器不认。

---

## 阶段 1 · 立规范

- [x] **W1.1** 新建 `specs/watcher-f6-automation/` 五件套（SPEC/DESIGN/CONTRACT/TASKS/TESTPLAN），验收编号 W1–W2 —— **验证：** 五文件落地，`node scripts/check-specs.mjs` 识别为第 28 个目录
- [x] **W1.2** 登记 `specs/README.md` 表行与段落 —— **验证：** README 表加 `watcher-f6-automation/` 行（W1–W2）、正文加 P1-21 段；顺带把 P1-20 段「实现进行中」改为收口；`check-specs` 28 目录 0 警告

## 阶段 2 · e2e 实现与验证

- [x] **W2.1** `watch_e2e.rs` 新增 `tc_f6_offline_then_recover`：目录改名 → degraded 含路径 → 改回 → 新增 ScanDir + is_missing 归零 + degraded 清空 —— **验证：** 用例落地，ULID 临时库 + 真实 OS 事件，不碰真库；`grep -n` 命中
- [x] **W2.2** 单独跑用例（不进 L1 轻量组），确认离线无 panic/无刷屏、恢复补扫 —— **验证：** `cargo test --test watch_e2e tc_f6_offline_then_recover -- --nocapture` 1 passed / 60.63s；`[TC-F6] 离线确认 elapsed=29490ms degraded=["...\\src: 目录离线"] photos=1`、`PASS 恢复确认 elapsed=30235ms is_missing=0 photos=1 batches=[(1,0,1),(0,0,1)]`；其它 4 个 F 用例回归 4 passed（`--skip tc_f6`）
- [x] **W2.3** P1-22 补强：`#[ignore]` 标记 + `test-all.sh` 独立 L3 组，防止 60s 用例拖慢秒级 L1 —— **验证：** 默认 `cargo test --test watch_e2e -- --test-threads=1` **4 passed / 1 ignored / 14.71s**；`-- --ignored` 只跑 F6 **1 passed / 60.66s**；`test-all.sh` 加 L3 组且注释更新为 6 个二进制

## 阶段 3 · 回填与收口

- [x] **W3.1** 上游 P0-6 `TESTPLAN.md` §2.2 的 F6 行改为「已自动化实测」 —— **验证：** F6 行标注 `watch_e2e.rs::tc_f6_offline_then_recover`，真机只核界面不卡死
- [x] **W3.2** 真机手册批次 3 的 F6 标注自动化覆盖、只留轻量复核 —— **验证：** 手册 F6 条加「后端判定已自动化，真机只核界面」
- [x] **W3.3** 四条 DoD + `check-specs` 全绿 —— **验证：** `cargo test --lib` **282 passed**、`cargo check --lib` 0 源码 warning、`npm run build` ✓ 1.95s、`check-specs` **28 目录 0 警告**
- [x] **W3.4** `STATUS.md` / 当日日志 / 长期记忆回填 —— **验证：** STATUS 完成表加 P1-21 行 + 阶段 6 + 最后更新；当日日志追加；MEMORY.md 加 P1-21 条目

---

## 完成记录

- **2026-12-08 · W1/W2 F6 自动化**：P0-6 TC-F6 此前标「需让目录不可访问 ≥30s，按红线留用户」，但 degraded/is_missing/ScanDir 判定全在后端。用 `watch_e2e` 临时库把 `src/` 改名为 `.offline` 模拟离线：`degraded()` 29.5s 内含「目录离线」，事件批次仅 2（无刷屏）、photos 行不变；改回后 30.2s 内新增 ScanDir、`is_missing=0`、degraded 清空。恢复补扫走 `scan_root_with_excludes`，同时回归 P1-19 的 is_missing 时序修复。**第一次跑失败是测试断言写错**（用「历史有 scans」判定恢复，而初始索引本身也产生过 ScanDir，导致 0.9s 就误判恢复成功、degraded 未清空即断言）；改为记录 `scans_before` 并要求 `scans > scans_before && degraded_clear` 后通过。这是**测试缺陷不是生产缺陷**，如实记录。
- **2026-12-08 · W3 收口**：四条 DoD 全绿（lib 282 passed、check 0 warning、build 1.95s、check-specs 28 目录）。用例 60s 较长，**不纳入 `test-all.sh` L1 轻量组**。真机 TC-F6-real 只留用户「界面不卡死」复核，后端判定不用重验；P0-6 SPEC 不因此翻「已验收」。本轮无生产代码改动，真库未动。
- **2026-12-09 · 真机复核收口**：TC-F6-real 界面复核已过——mv 离线 17,192ms 检测 degraded（「目录离线」，≤30s）、mv 回 30,587ms 恢复（degraded 清空、照片恢复可见，≤60s）、全程日志仅 +5 行无刷屏无 panic，证据 `C:\t\evidence\TC-F-group.txt`；后端判定仍由 `tc_f6_offline_then_recover` 自动化覆盖。本规范 9/9，P0-6 `SPEC.md` 已翻「已验收（2026-12-09：…）」。
- **2026-12-08 · W2.3 P1-22 补强（发现自身疏漏）**：上一轮口头承诺「F6 不进 L1 轻量组」，但 `test-all.sh` 用 `cargo test --test watch_e2e`（无 filter），实际会把 60s 的 F6 跑进去，`--no-e2e` 秒级回归被拖成 70s。**修法**：给用例加 `#[ignore = "60s ..."]`，test-all.sh 加独立 L3 组用 `-- --ignored` 单独跑，并更新过时注释（原写「3 个 F 用例 / 4 个二进制」）。验证：默认 4 passed / 1 ignored / 14.71s，`--ignored` 单跑 F6 1 passed / 60.66s。**教训**：口头声称「不进某组」必须落到执行入口（filter/ignore），不能只写文档。
