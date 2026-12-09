# TASKS · 文件监听 F3 真机用例自动化（P1-19）

| 项 | 值 |
|---|---|
| 对应规范 | P1-19 |
| 当前进度 | **10 / 10** |
| 迁移编号占用 | 无 |
| 前置 | P0-6 file-watcher-incremental-index（watch_e2e 框架） |
| 验收编号 | V1–V2，见 [`TESTPLAN.md`](./TESTPLAN.md) |

> 勾选规则：完成一项就勾一项并写「验证：」证据（CONVENTIONS §9 硬要求）。
> 证据必须与 `- [x]` **同一行**，写在缩进子项里校验器不认。

---

## 阶段 1 · 立规范

- [x] **V1.1** 新建 `specs/watcher-f3-automation/` 五件套（SPEC/DESIGN/CONTRACT/TASKS/TESTPLAN），验收编号 V1–V2 —— **验证：** 五文件落地，`node scripts/check-specs.mjs` 识别为第 26 个目录
- [x] **V1.2** 登记 `specs/README.md` 表行与段落 —— **验证：** README 表加 `watcher-f3-automation/` 行（V1–V2）、正文加 P1-19 段；`check-specs` 26 目录 0 警告

## 阶段 2 · e2e 实现与验证

- [x] **V2.1** `watch_e2e.rs` 新增 `tc_f3_delete_and_restore`：删文件 → `is_missing=1` 且 photos 行在 → 放回 → `is_missing=0` —— **验证：** 用例落地，ULID 临时库 + 真实 OS 事件，不碰真库；`grep -n 'tc_f3_delete_and_restore'` 命中
- [x] **V2.2** `cargo test --test watch_e2e` 全过，F3 连跑 3 轮稳定 —— **验证：** `cargo test --test watch_e2e` **4 passed**（F1/F2/F3/F4）；F3 单独连跑 3 轮 `1 passed` ×3，批次序列一致 `[(1,0,1),(0,0,1),(1,0,1)]`，`[TC-F3] PASS 放回确认 is_missing=0 photos=1 id=<ULID>`

## 阶段 3 · 回填与收口

- [x] **V3.1** 上游 P0-6 `TESTPLAN.md` §2.2 的 F3 行改为「已自动化实测」，§2.1 追加用例索引 —— **验证：** F3 行标注 `watch_e2e.rs::tc_f3_delete_and_restore`，真机只复核界面消失/恢复
- [x] **V3.2** 真机手册批次 3 的 F3 标注自动化覆盖、只留轻量复核 —— **验证：** 手册 F3 条加「自动化已覆盖库内判定，真机只看界面」
- [x] **V3.3** 四条 DoD + `check-specs` 全绿 —— **验证：** `cargo test --lib` **282 passed**、`cargo check --lib` 0 源码 warning、`npm run build` ✓ 3.71s、15 个 node 组全 OK、`check-specs` **26 目录 0 警告**
- [x] **V3.4** `STATUS.md` / 当日日志 / 长期记忆回填 —— **验证：** STATUS 完成表加 P1-19 行 + 「最后更新」段；当日日志 `.workbuddy-ai/memory/2026-12-08.md` 新建并追加；MEMORY.md 加 P1-19 条目
- [x] **V3.5** 补直接回归单测 `scan_marks_only_absent_files_missing`（钉死「存在 vs 消失」语义） —— **验证：** `cargo test --lib scanner::tests::scan_marks_only_absent_files_missing` 1 passed / 0.05s；**反向验证**：临时把 `mark_missing_files` 调回 walk 后，单测立刻失败（`首扫后 p0 应存在`），恢复后全量 lib **283 passed**
- [x] **V3.6** 补边界单测 `excludes_make_previously_indexed_files_missing`（排除目录与 mark_missing 交互） —— **验证：** 先无 excludes 扫两张 → 再加 excludes=[skip] 扫 → keep 仍 `is_missing=0`、skip 变 `1`、photos 行不删；1 passed / 0.05s；全量 lib **284 passed**

---

## 完成记录

- **2026-12-08 · V1/V2 F3 自动化抓到真实生产缺陷**：新增 `tc_f3_delete_and_restore` 后第一次跑即失败——删除阶段 `is_missing=1` 正常，放回后 `is_missing` 始终不归 0。诊断发现放回触发的是 **ScanDir**（事件 `scans=1`）而非单文件 Upsert；最小验证 `scan_root_with_excludes` 扫描盘上存在的 1 张图后 `is_missing=1`（期望 0）。根因：`scanner.rs` 的 `scan_root_with_excludes` 把 `mark_missing_files` 放在 walk **之后**——walk 中 `index_one` 逐个把见到文件重置为 0，结束时 `mark_missing_files` 又把该根下所有 `is_missing=0` 的文件**全标成 1**，与「本次是否见到」无关。**修复**：把 `mark_missing_files` 调用移到 walk 开始前，先集中标缺失、再由 walk 逐个重置。修复后 F3 3 轮全过，F1/F2/F4 回归全过。
- **2026-12-08 · V3 收口**：四条 DoD 全绿（lib 282 passed、check 0 warning、build 3.71s、15 node 组、check-specs 26 目录）。真机 TC-F3-real 只留用户「界面删/放回」轻量复核，库内判定不用重验；P0-6 SPEC 不因此翻「已验收」。**本轮有生产代码改动 `src-tauri/src/scanner.rs`**（仅移动一处调用），真库未动、备份 `backup-20261208-pre-e2e-1036` 仍完好。
- **2026-12-08 · V3.5 补直接回归单测**：P1-19 修复靠 F3/F6 e2e 间接验证（慢），缺毫秒级直接单测。新增 `scan_marks_only_absent_files_missing`：同根 3 张图 → 删 p1 → 再扫 → 断言 p0/p2 `is_missing=0`、p1 `=1`、photos 行不删。**反向验证**：临时把 `mark_missing_files` 调回 walk 后（旧缺陷顺序），单测立刻 `FAILED`（`首扫后 p0 应存在`），证明它真能抓住缺陷；恢复后全量 lib 283 passed。生产代码已恢复为正确顺序，无临时标记残留。
- **2026-12-09 · 真机复核收口**：TC-F3-real 界面复核已过——删后 1060ms 界面照片消失、原字节放回 1056ms 恢复可见（同 photo_id），证据 `C:\t\evidence\TC-F-group.txt`；库内判定仍由 `tc_f3_delete_and_restore` 自动化覆盖。本规范 10/10，P0-6 `SPEC.md` 已翻「已验收（2026-12-09：…）」。
- **2026-12-08 · V3.6 排除目录边界**：探明并固化 P1-19 修复与 excludes 的交互——`mark_missing_files` 按根前缀标缺失（不识别 excludes），walk 跳过 excludes 不重置其文件。新增 `excludes_make_previously_indexed_files_missing`：先无 excludes 扫两张都入库 → 再加 excludes=[skip] 扫 → keep 仍 `is_missing=0`、skip 变 `1`（用户主动排除 = 该目录从索引消失）、photos 行不删。1 passed，全量 lib 284 passed。这是**语义固化**非缺陷修复（行为符合产品意图），防止未来优化 mark_missing 时误破坏。
