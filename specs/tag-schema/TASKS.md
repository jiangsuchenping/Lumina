# TASKS · 标签数据模型与迁移（P1-1）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-1 |
| 当前进度 | **0 / 11** |
| 迁移编号占用 | **0006**（独占） |
| 依赖 | 无 |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 复核 0001 的 `tags` / `photo_tags` 实际 DDL，确认只加列不建表 — `migrations/0001_init.sql` — 验证：贴出两表定义
- [ ] **T0.2** 复核 `run_migrations` 与 `table_has_column`，确定事务插入点 — `src-tauri/src/db.rs` — 验证：贴出当前分支

## 阶段 1 · 迁移实现

- [ ] **T1.1** 新建 `migrations/0006_tag_schema.sql`（两个索引） — `migrations/0006_tag_schema.sql` — 验收 G1 — 验证：内存库执行成功
- [ ] **T1.2** `db.rs` 加常量、0006 事务、三个加列守卫、`SCHEMA_VERSION=6` — `src-tauri/src/db.rs` — 依赖 T1.1 — 验收 G1/G3 — 验证：`cargo check --lib`
- [ ] **T1.3** G1/G3 单测：列/索引/版本齐全 — `src-tauri/src/db.rs` — 依赖 T1.2 — 验证：`cargo test --lib migration_0006_`
- [ ] **T1.4** G2/G5 单测：预置标签与关联，重复迁移后逐字段比对 — `src-tauri/src/db.rs` — 依赖 T1.2 — 验证：数据不丢
- [ ] **T1.5** G4 单测：双向级联仍正常 — `src-tauri/src/db.rs` — 依赖 T1.2 — 验证：`photo_tags_cascade_both_directions`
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

> 全部任务未开始。实现时贴真实输出，禁止编造。

（待填）
