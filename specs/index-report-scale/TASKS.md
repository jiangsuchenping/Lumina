# TASKS · 索引报告 10 万条量级自动化（P1-20）

| 项 | 值 |
|---|---|
| 对应规范 | P1-20 |
| 当前进度 | **8 / 8** |
| 迁移编号占用 | 无 |
| 前置 | P0-5 index-diagnostics-and-rebuild |
| 验收编号 | R1–R2，见 [`TESTPLAN.md`](./TESTPLAN.md) |

> 勾选规则：完成一项就勾一项并写「验证：」证据（CONVENTIONS §9 硬要求）。
> 证据必须与 `- [x]` **同一行**，写在缩进子项里校验器不认。

---

## 阶段 1 · 立规范

- [x] **R1.1** 新建 `specs/index-report-scale/` 五件套（SPEC/DESIGN/CONTRACT/TASKS/TESTPLAN），验收编号 R1–R2 —— **验证：** 五文件落地，`node scripts/check-specs.mjs` 识别为第 27 个目录
- [x] **R1.2** 登记 `specs/README.md` 表行与段落 —— **验证：** README 表加 `index-report-scale/` 行（R1–R2）、正文加 P1-20 段并同步修正 P1-19 段为收口状态；`check-specs` 27 目录 0 警告

## 阶段 2 · e2e 实现与验证

- [x] **R2.1** 新增 `src-tauri/tests/index_report_scale_e2e.rs`：10 万条造数 + 5 次计时中位数 —— **验证：** `cargo test --test index_report_scale_e2e -- --nocapture` 1 passed；`[TC-E6] 造数 10 万条耗时 7831ms`、`times=[9, 10, 11, 11, 12] median=11ms`（阈值 200ms）
- [x] **R2.2** 数字断言防假达标（photos=100000、embeddings=100000）+ 纳入 `test-all.sh` —— **验证：** 断言 `report.photos==100000`、active 组 `count==100000` 且 version=`cn-clip-vit-b16-onnx-v2-preproc2`；`test-all.sh` L1 组加入 `watch_e2e` 与 `index_report_scale_e2e`，单独复跑 6 个 e2e 共 **18 passed**（3+6+1+2+2+4）

## 阶段 3 · 回填与收口

- [x] **R3.1** 上游 P0-5 `TESTPLAN.md` §2.2 的 E6 行标注「聚合已自动化 / 真机只核 IPC」 —— **验证：** E6 行标注 `index_report_scale_e2e`，5 次中位数 11ms；真机只核 CDP/IPC 后总耗时
- [x] **R3.2** 真机手册 TC-E6 标注自动化覆盖 —— **验证：** 手册 E6 条加「库内聚合计时已自动化，真机只测含 IPC 的总耗时」
- [x] **R3.3** 四条 DoD + `check-specs` 全绿 —— **验证：** `cargo test --lib` **282 passed**、`cargo check --lib` 0 源码 warning、`npm run build` ✓ 4.20s、`cargo test --test index_report_scale_e2e` 1 passed、`check-specs` **27 目录 0 警告**
- [x] **R3.4** `STATUS.md` / 当日日志 / 长期记忆回填 —— **验证：** STATUS 完成表加 P1-20 行 + 阶段 6 + 最后更新；当日日志 `.workbuddy-ai/memory/2026-12-08.md` 追加；MEMORY.md 加 P1-20 条目

---

## 完成记录

- **2026-12-08 · R1/R2 E6 量级自动化**：P0-5 TC-E6 此前只靠真机 CDP 计时，从未自动化。用内存库造 10 万 photos + embeddings（`randomblob(2048)`），`build_index_report` 预热 1 次后跑 5 次取中位数——**实测 `times=[9,10,11,11,12]ms`、中位数 11ms**，远低于 200ms 阈值；配数字断言（photos=100000、active embeddings=100000）挡住「空查询假达标」。造数 7831ms 可接受。
- **2026-12-08 · R3 收口**：四条 DoD 全绿（lib 282 passed、check 0 warning、build 4.20s、check-specs 27 目录）；`test-all.sh` L1 组补进 `watch_e2e` 与 `index_report_scale_e2e`（此前 watch_e2e 未纳入统一入口），单独复跑 6 个 e2e 共 18 passed。`bash scripts/test-all.sh --no-e2e` 整脚本在沙箱被 SIGTERM 中断（已知环境问题），按纪律逐组复跑并如实记录。**本轮无生产代码改动**，真库未动。真机 TC-E6-real 只留用户测含 IPC 总耗时；批量性能数字受机器差异影响，真机值以用户实测为准。
- **2026-12-09 · 真机 TC-E6-real 复核**：发布版 `lumina.exe`（CDP 9222）真实库造 `ir-` 10 万 photos + 10 万 embeddings，CDP 计时 `invoke("index_report")` 含 Tauri IPC 5 次 `times=[22,20,23,24,24]ms`，中位数 **23ms** < 200ms（IPC 开销约 12ms，与库内自动化 11ms 同量级）；防假达标核对 photos=100206 / embeddings=100205，测完造数已清理（photos 回 206、orphans=0）。证据 `C:\t\evidence\TC-E6.txt`；本规范 `SPEC.md` 状态翻「已验收」，上游 P0-5 同日收口。
