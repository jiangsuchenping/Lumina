# TASKS · 主色提取与回填（P1-3）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P1-3 |
| 当前进度 | **0 / 13** |
| 迁移编号占用 | **0007**（独占，已登记） |
| 依赖 | P1-1（`photos.color_bucket` 列） |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 确认 P1-1 已落地：`photos.color_bucket` 列存在、`SCHEMA_VERSION=6` — `src-tauri/src/db.rs` — 验证：`cargo test --lib migration_0006_from_v5_creates_tag_schema` 通过
- [ ] **T0.2** 读 `scanner.rs::index_one` 与 `ensure_thumb`：确认 `DynamicImage` 在哪一步可拿到、是否需改签名 — `src-tauri/src/scanner.rs` — 验证：贴出 `ensure_thumb` 签名与调用处行号

## 阶段 1 · 纯函数（无 DB 依赖）

- [ ] **T1.1** 建 `dominant_color.rs`：8 色桶常量 + `rgb_to_hsl` + `from_dynamic_image` — `src-tauri/src/dominant_color.rs` — 验收 I2/I3 — 验证：`cargo check --lib` 通过
- [ ] **T1.2** 单测 I2：纯红 `#FF0000→red`、纯蓝 `→blue`、灰 `→monochrome`、近黑/近白边界 — `dominant_color.rs` 测试模块 — 验收 I2 — 验证：`cargo test --lib dominant_color_classifies_pure_colors` 通过
- [ ] **T1.3** 单测 I3：70% 绿 + 30% 蓝混合图，主色为 `green`；验证 32×32 缩放不改变归类 — `dominant_color.rs` 测试模块 — 验收 I3 — 验证：`cargo test --lib dominant_color_weighted_by_pixels` 通过

## 阶段 2 · 迁移与回填

- [ ] **T2.1** 建 `migrations/0007_dominant_color.sql`（加列语句单列）+ `db.rs` 常量/分支/守卫/`SCHEMA_VERSION=7` — `migrations/0007_dominant_color.sql`、`src-tauri/src/db.rs` — 验收 I1 — 验证：`cargo check --lib` 通过
- [ ] **T2.2** 单测 I1：v6→v7 加列、幂等、数据不丢 — `db.rs` 测试模块 — 依赖 T2.1 — 验收 I1 — 验证：`cargo test --lib migration_0007_from_v6_adds_dominant_color` 通过
- [ ] **T2.3** 实现 `backfill_core`（缩略图优先 + 原图兜底 + 计数）+ `ColorBackfillResult`/`ColorReport` — `src-tauri/src/dominant_color.rs` — 依赖 T1.1、T2.1 — 验收 I4 — 验证：`cargo check --lib` 通过
- [ ] **T2.4** 单测 I4：临时库 20 张（含 1 missing + 1 损坏），断言 `processed+skipped+failed=20` — `dominant_color.rs` 测试模块 — 依赖 T2.3 — 验收 I4 — 验证：`cargo test --lib backfill_colors_counts_every_photo` 通过

## 阶段 3 · 命令与增量接入

- [ ] **T3.1** `commands.rs` 加 `backfill_colors`(async) / `color_report`(sync) + 注册 — `commands.rs`、`lib.rs` — 依赖 T2.3 — 验证：`cargo check --lib` 通过
- [ ] **T3.2** `scanner.rs::index_one` 增量写入两列（复用 ensure_thumb 解码） — `src-tauri/src/scanner.rs` — 依赖 T1.1、T2.1 — 验收 I5 — 验证：`cargo test --lib scanner::` 全部通过
- [ ] **T3.3** 实测 I5：临时库真实扫描 20 张 + `perf-report.py --op index_one` 对比 P95 增量 < 30ms — `src-tauri/tests/perf_e2e.rs` — 依赖 T3.2 — 验收 I5 — 验证：真实输出贴入完成记录
- [ ] **T3.4** 契约快照 + 前端 interface + 全量回归 — `hardening.rs`、`tests/contract.test.mjs` — 依赖 T3.1 — 验证：`npm run test:contract`、`cargo test --test hardening`、`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| I1 | T2.1、T2.2 | `cargo test --lib migration_0007_from_v6_adds_dominant_color` |
| I2 | T1.2 | `cargo test --lib dominant_color_classifies_pure_colors` |
| I3 | T1.3 | `cargo test --lib dominant_color_weighted_by_pixels` |
| I4 | T2.4 | `cargo test --lib backfill_colors_counts_every_photo` |
| I5 | T3.2、T3.3 | `perf-report.py --op index_one` 真实输出 |

## 完成记录

> 全部任务未开始（草案阶段）。实现时把真实命令输出贴在这里，禁止编造。

（待填）
