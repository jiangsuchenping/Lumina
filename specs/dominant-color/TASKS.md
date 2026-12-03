# TASKS · 主色提取与回填（P1-3）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-3 |
| 当前进度 | **0 / 16** |
| 迁移编号占用 | **0007**（独占） |
| 依赖 | 无 |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 复核 `scanner::index_one` 缩略图生成位置，确认增量读取点 — `src-tauri/src/scanner.rs` — 验证：贴出生成与入库代码
- [ ] **T0.2** 复核 `image` crate resize API 与现有性能埋点 — `src-tauri/Cargo.toml`、`src-tauri/src/logging.rs` — 验证：确认无需新依赖

## 阶段 1 · 算法与迁移

- [ ] **T1.1** 新建 `dominant_color.rs`：8 桶、RGB/HSL、直方图主色 — `src-tauri/src/dominant_color.rs` — 验收 I2/I3 — 验证：`cargo check --lib`
- [ ] **T1.2** I2 单测：纯红/蓝/灰/近黑/近白 — `src-tauri/src/dominant_color.rs` — 验收 I2 — 验证：`dominant_color_classifies_pure_colors`
- [ ] **T1.3** I3 单测：70/30 绿蓝 + 非正方形 — `src-tauri/src/dominant_color.rs` — 验收 I3 — 验证：`dominant_color_histogram_and_aspect_ratio`
- [ ] **T1.4** 0007 SQL + db.rs 事务/加列守卫/`SCHEMA_VERSION=7` — `migrations/0007_dominant_color.sql`、`src-tauri/src/db.rs` — 验收 I1 — 验证：`cargo check --lib`
- [ ] **T1.5** I1 迁移测试：列/表/版本、幂等、数据保留、失败回滚 — `src-tauri/src/db.rs` — 依赖 T1.4 — 验证：`migration_0007_`

## 阶段 2 · 回填状态机

- [ ] **T2.1** 实现 items 初始化、批处理、状态更新、remaining — `src-tauri/src/dominant_color.rs` — 依赖 T1.4 — 验收 I4/I5 — 验证：`cargo check --lib`
- [ ] **T2.2** I4 单测：20 张含 missing/损坏，计数和=20，重复调用不重做 — `src-tauri/src/dominant_color.rs` — 依赖 T2.1 — 验证：`backfill_colors_counts_every_photo`
- [ ] **T2.3** I5 取消/续跑单测：pending 保留、remaining 最终 0 — `src-tauri/src/dominant_color.rs` — 依赖 T2.1 — 验证：`backfill_colors_cancel_and_resume`
- [ ] **T2.4** 实现 `ColorBackfillResult` / `ColorReport` — `src-tauri/src/dominant_color.rs` — 依赖 T2.1 — 验证：`cargo check --lib`

## 阶段 3 · 命令与增量

- [ ] **T3.1** `commands.rs` 3 命令 + AppState 取消标志 + 注册 — `src-tauri/src/commands.rs`、`lib.rs` — 依赖 T2.4 — 验证：`cargo check --lib`
- [ ] **T3.2** `scanner::index_one` 缩略图/原图回退增量写主色 — `src-tauri/src/scanner.rs` — 依赖 T1.1/T1.4 — 验收 I6 — 验证：scanner 测试通过
- [ ] **T3.3** I6 真实扫描 20 张 + perf 日志聚合 — `src-tauri/tests/perf_e2e.rs` — 依赖 T3.2 — 验证：覆盖率 20/20、P95<30ms
- [ ] **T3.4** 前端 interface + contract/hardening — `src/`、`tests/contract.test.mjs`、`src-tauri/tests/hardening.rs` — 依赖 T3.1 — 验证：契约测试通过
- [ ] **T3.5** 全量回归 + 规范校验 — 仓库根 — 依赖 T3.4 — 验证：`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| I1 | T1.4/T1.5 | 迁移测试 |
| I2 | T1.2 | 纯色测试 |
| I3 | T1.3 | 直方图/宽高比 |
| I4 | T2.2 | 计数测试 |
| I5 | T2.3 | 取消续跑 |
| I6 | T3.2/T3.3 | 真实扫描性能 |

## 完成记录

> 全部任务未开始。实现时贴真实输出，禁止编造。

（待填）
