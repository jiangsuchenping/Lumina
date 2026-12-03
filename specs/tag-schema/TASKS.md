# TASKS · 标签数据模型与迁移（P1-1）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-1 |
| 当前进度 | **7 / 11** |
| 迁移编号占用 | **0006**（独占） |
| 依赖 | 无 |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [x] **T0.1** 复核 0001 的 `tags` / `photo_tags` 实际 DDL，确认只加列不建表 — `migrations/0001_init.sql` — 验证：贴出两表定义
- [x] **T0.2** 复核 `run_migrations` 与 `table_has_column`，确定事务插入点 — `src-tauri/src/db.rs` — 验证：贴出当前分支

## 阶段 1 · 迁移实现

- [x] **T1.1** 新建 `migrations/0006_tag_schema.sql`（两个索引） — `migrations/0006_tag_schema.sql` — 验收 G1 — 验证：内存库执行成功
- [x] **T1.2** `db.rs` 加常量、0006 事务、三个加列守卫、`SCHEMA_VERSION=6` — `src-tauri/src/db.rs` — 依赖 T1.1 — 验收 G1/G3 — 验证：`cargo check --lib`
- [x] **T1.3** G1/G3 单测：列/索引/版本齐全 — `src-tauri/src/db.rs` — 依赖 T1.2 — 验证：`cargo test --lib migration_0006_`
- [x] **T1.4** G2/G5 单测：预置标签与关联，重复迁移后逐字段比对 — `src-tauri/src/db.rs` — 依赖 T1.2 — 验证：数据不丢
- [x] **T1.5** G4 单测：双向级联仍正常 — `src-tauri/src/db.rs` — 依赖 T1.2 — 验证：`photo_tags_cascade_both_directions`
- [ ] **T1.6** G6 故障注入：制造索引失败，断言列/索引/版本全部回滚 — `src-tauri/src/db.rs` — 依赖 T1.2 — 验证：`migration_0006_rolls_back_on_failure`

## 阶段 2 · 回归

- [ ] **T2.1** `hardening.rs` 迁移链扩到 v6，跑两遍并 `integrity_check` — `src-tauri/tests/hardening.rs` — 依赖 T1.2 — 验收 G1/G2 — 验证：`cargo test --test hardening migration_chain`
- [ ] **T2.2** 启动 E2E 使用 v6 临时库，冷/温启动不退化 — `src-tauri/tests/startup_e2e.rs` — 依赖 T2.1 — 验证：启动测试通过
- [ ] **T2.3** 全量回归 + 规范校验 — 仓库根 — 依赖 T2.1/T2.2 — 验证：`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| G1 | T1.1/T1.3/T2.1 | 迁移测试 |
| G2 | T1.4/T2.1 | 幂等测试 |
| G3 | T1.3 | 版本断言 |
| G4 | T1.5 | 级联测试 |
| G5 | T1.4 | 数据比对 |
| G6 | T1.6 | 故障注入 |

## 完成记录

> T0.1–T0.2、T1.1–T1.5 已完成（2026-12-03）。T1.6 / T2.x 未做。

**T0.1** `migrations/0001_init.sql` 已有 `tags(id, name UNIQUE, kind DEFAULT 'auto', source, confidence)` 与 `photo_tags(photo_id, tag_id, confidence, source, PK, 双向 ON DELETE CASCADE)`。0006 不建表。

**T0.2** 原 `run_migrations` 在 0005 之后统一 `PRAGMA user_version = SCHEMA_VERSION`（当时为 5）。0006 改为单独事务：索引 → 三个 `table_has_column` 守卫 → `user_version=6` → commit。`StartupError::Database` 在代码里不存在；失败仍返回 `rusqlite::Error`，`startup.rs` 映射为 `migrationFailed`。

**T1.5** 仓库里没有既有的 `photo_tags_cascade_both_directions`，本次在 `db.rs` 新增该测试（v5 预置关联 → 升到 v6 → 删 tag / 删 photo）。

真实输出（2026-12-03，`src-tauri`）：

```
cargo test --lib migration_0006_
running 3 tests
test db::tests::migration_0006_is_idempotent_and_keeps_data ... ok
test db::tests::migration_0006_from_v5_extends_tag_schema ... ok
test db::tests::migration_0006_preserves_existing_tags ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 188 filtered out; finished in 0.02s

cargo test --lib photo_tags_cascade_both_directions
running 1 test
test db::tests::photo_tags_cascade_both_directions ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 190 filtered out; finished in 0.01s

cargo check --lib
Finished `dev` profile [unoptimized + debuginfo] target(s) in 12.89s
```

未跑：T1.6 故障注入、`hardening.rs`（仍断言 `user_version == 5`，全量回归会红，留给 T2.1）、`test-all.sh`。
