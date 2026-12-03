# TASKS · 去重决策与撤销闭环（P1-6）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P1-6 |
| 当前进度 | **0 / 13** |
| 迁移编号占用 | **0008**（独占，已登记） |
| 依赖 | 无（复用 `duplicate_groups` / `similar_groups`） |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 复核 `duplicate_groups_core` / `similar_groups_core` 的分组键与返回结构，确认 `groupHash` / `kind` 取值 — `src-tauri/src/commands.rs` — 验证：贴出 `DuplicateGroup` / `SimilarGroup` 字段与分组 SQL
- [ ] **T0.2** 列出所有 `SELECT ... FROM photos` 的视图查询点（供 §3.3 过滤清单） — `src-tauri/src/*.rs` — 验证：`grep -rn 'FROM photos' src-tauri/src` 输出贴入，逐条标注是否需加 `dedupe_removed=0`

## 阶段 1 · 迁移

- [ ] **T1.1** 建 `migrations/0008_dedupe_actions.sql`（建表 + 索引；加列语句单列） — `migrations/0008_dedupe_actions.sql` — 验收 L2 — 验证：Python sqlite3 内存库执行建表成功
- [ ] **T1.2** `db.rs`：`MIGRATION_0008` + `current < 8` 分支 + `table_has_column` 守卫加 `dedupe_removed` + `SCHEMA_VERSION=8` — `src-tauri/src/db.rs` — 依赖 T1.1 — 验收 L2 — 验证：`cargo check --lib` 通过
- [ ] **T1.3** 迁移单测：v7→v8 建表/加列、幂等、数据不丢 — `db.rs` 测试模块 — 依赖 T1.2 — 验证：`cargo test --lib migration_0008_*` 通过

## 阶段 2 · 后端 core

- [ ] **T2.1** 建 `dedupe.rs`：`DedupeAction` + 3 结果结构 + `apply_core`（confirm 门槛放在命令层）+ 组成员校验 — `src-tauri/src/dedupe.rs` — 验收 L1/L2 — 验证：`cargo check --lib` 通过
- [ ] **T2.2** 单测 L1：`dedupe_apply(confirm=false)` 被拒、DB 无变化 — `commands.rs`/`dedupe.rs` 测试 — 验收 L1 — 验证：`cargo test --lib dedupe_apply_requires_confirm` 通过
- [ ] **T2.3** 单测 L2：apply 后标记位=1，临时目录真实图片文件 SHA256 前后一致（证明原图未动） — `dedupe.rs` 测试 — 依赖 T2.1 — 验收 L2 — 验证：`cargo test --lib dedupe_apply_never_touches_files` 通过
- [ ] **T2.4** 实现 `undo_core` + `history_core` + 单测 L3/L4（撤销恢复标签/归属/向量；confirm 门槛；一次性） — `dedupe.rs` — 依赖 T2.1 — 验收 L3/L4 — 验证：`cargo test --lib dedupe_undo_restores_everything` 与 `dedupe_undo_requires_confirm_and_is_once` 通过

## 阶段 3 · 视图过滤与命令

- [ ] **T3.1** 逐视图加 `dedupe_removed=0` 过滤（DESIGN §3.3 清单：list_photos_page / list_years / get_stats / 搜索 / 人物相册） — `scanner.rs`、`ocr_store.rs`、`vector_store.rs`、`face_cluster.rs` — 依赖 T1.2 — 验收 L5 — 验证：`grep -rn 'dedupe_removed=0'` 覆盖 T0.2 清单全部视图
- [ ] **T3.2** 单测 L5：移除后各视图均不返回移除项，撤销后恢复 — `dedupe.rs`/`scanner.rs` 测试 — 依赖 T3.1 — 验收 L5 — 验证：`cargo test --lib dedupe_removed_hidden_from_all_views` 通过
- [ ] **T3.3** `commands.rs` 加 3 命令（confirm 硬门槛）+ `lib.rs` 注册 — `commands.rs`、`lib.rs` — 依赖 T2.4 — 验证：`cargo check --lib` 通过
- [ ] **T3.4** 契约快照 + 前端 interface + 全量回归 — `hardening.rs`、`tests/contract.test.mjs` — 依赖 T3.3 — 验收 L6 — 验证：`npm run test:contract`、`cargo test --test hardening`、`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| L1 | T2.2、T3.3 | `cargo test --lib dedupe_apply_requires_confirm` |
| L2 | T1.1、T1.2、T2.3 | `cargo test --lib dedupe_apply_never_touches_files` |
| L3 | T2.4 | `cargo test --lib dedupe_undo_restores_everything` |
| L4 | T2.4 | `cargo test --lib dedupe_undo_requires_confirm_and_is_once` |
| L5 | T3.1、T3.2 | `cargo test --lib dedupe_removed_hidden_from_all_views` |
| L6 | T3.4 | `npm run test:contract` + `cargo test --test hardening` |

## 完成记录

> 全部任务未开始（草案阶段）。实现时把真实命令输出贴在这里，禁止编造。

（待填）
