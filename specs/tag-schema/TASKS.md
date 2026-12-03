# TASKS · 标签数据模型与迁移（P1-1）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P1-1 |
| 当前进度 | **0 / 10** |
| 迁移编号占用 | **0006**（独占，已登记） |
| 依赖 | 无 |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 复核 `db.rs:42-71` 的 `run_migrations` 现有分支结构与 `table_has_column` 用法，确认新分支插入点 — `src-tauri/src/db.rs` — 验证：贴出 `run_migrations` 当前 5 个分支的行号清单
- [ ] **T0.2** 复核 `migrations/0001_init.sql` 的 `photos` 表定义，确认 `color_bucket` 不与已有列重名 — `migrations/0001_init.sql` — 验证：`grep -n color_bucket migrations/*.sql` 无匹配

## 阶段 1 · 迁移实现

- [ ] **T1.1** 新建 `migrations/0006_tag_schema.sql`：两条 `CREATE TABLE IF NOT EXISTS` + 一条 `CREATE INDEX IF NOT EXISTS`（内容照 DESIGN §2） — `migrations/0006_tag_schema.sql` — 验收 G1 — 验证：`sqlite3 :memory: < 0006_tag_schema.sql` 建表成功（无 sqlite3 CLI 时用 Python sqlite3 模块）
- [ ] **T1.2** `db.rs` 加 `pub const MIGRATION_0006` + `run_migrations` 的 `current < 6` 分支 + `table_has_column` 守卫加 `color_bucket` 列 + `SCHEMA_VERSION=6` — `src-tauri/src/db.rs` — 依赖 T1.1 — 验收 G1/G3 — 验证：`cargo check --lib` 通过
- [ ] **T1.3** 单测 G1：空库从 v5 升 v6，断言两表一列存在、索引存在 — `db.rs` 测试模块 — 依赖 T1.2 — 验收 G1 — 验证：`cargo test --lib migration_0006_from_v5_creates_tag_schema` 通过
- [ ] **T1.4** 单测 G2：造 3 photos + 2 tags + 2 photo_tags，重复执行 0006 两次，断言数据不丢、无重复 — `db.rs` 测试模块 — 依赖 T1.2 — 验收 G2 — 验证：`cargo test --lib migration_0006_is_idempotent_and_keeps_data` 通过
- [ ] **T1.5** 单测 G3/G5：断言 `user_version` 与 `SCHEMA_VERSION` 都为 6，迁移前后 photos 行数与列值一致 — `db.rs` 测试模块 — 依赖 T1.2 — 验收 G3/G5 — 验证：`cargo test --lib migration_0006_bumps_schema_version` 与 `migration_0006_preserves_existing_photos` 通过
- [ ] **T1.6** 单测 G4：删 tag 级联清 photo_tags、删 photo 级联清 photo_tags，互不影响主表 — `db.rs` 测试模块 — 依赖 T1.2 — 验收 G4 — 验证：`cargo test --lib photo_tags_cascade_both_directions` 通过

## 阶段 2 · 回归与收口

- [ ] **T2.1** 扩 `hardening.rs` 的迁移链测试：空库跑两遍 v0→v6，每步 `integrity_check`，断言 13 张关键表 — `src-tauri/tests/hardening.rs` — 依赖 T1.2 — 验收 G1/G2 — 验证：`cargo test --test hardening migration_chain` 通过
- [ ] **T2.2** 全量回归：`test-all.sh` 全绿，`check-specs` 0 error，`STATUS.md` 状态更新 — 仓库根 — 依赖 T2.1 — 验证：`bash scripts/test-all.sh` 与 `node scripts/check-specs.mjs` 输出贴入完成记录

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| G1 | T1.1、T1.3、T2.1 | `cargo test --lib migration_0006_from_v5_creates_tag_schema` |
| G2 | T1.4、T2.1 | `cargo test --lib migration_0006_is_idempotent_and_keeps_data` |
| G3 | T1.5 | `cargo test --lib migration_0006_bumps_schema_version` |
| G4 | T1.6 | `cargo test --lib photo_tags_cascade_both_directions` |
| G5 | T1.5 | `cargo test --lib migration_0006_preserves_existing_photos` |

## 完成记录

> 全部任务未开始（草案阶段）。实现时把 §8 的真实命令输出贴在这里，禁止编造。

（待填）
