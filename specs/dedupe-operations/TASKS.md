# TASKS · 去重决策与撤销闭环（P1-6）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-6 |
| 当前进度 | **0 / 16** |
| 迁移编号占用 | **0008**（独占） |
| 依赖 | 无 |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 复核 `DuplicateGroup` / `SimilarGroup` 真实字段与分组 SQL，确认 exact 是文件粒度 — `src-tauri/src/commands.rs` — 验证：贴出结构与 `content_hash UNIQUE` 证据
- [ ] **T0.2** 列出所有照片视图查询点，登记需接入可见性 SQL 的位置 — `src-tauri/src/*.rs` — 验证：输出查询点清单

## 阶段 1 · 迁移与分组契约

- [ ] **T1.1** 新建 `migrations/0008_dedupe_actions.sql`（两张表 + 索引） — `migrations/0008_dedupe_actions.sql` — 验收 L2/L4 — 验证：内存库执行成功
- [ ] **T1.2** `db.rs` 加迁移常量、事务分支、两个加列守卫、`SCHEMA_VERSION=8` — `src-tauri/src/db.rs` — 依赖 T1.1 — 验证：`cargo check --lib`
- [ ] **T1.3** 迁移测试：v7→v8、重复执行、数据保留、故障回滚 — `src-tauri/src/db.rs` — 依赖 T1.2 — 验证：`cargo test --lib migration_0008_`
- [ ] **T1.4** 扩展 `DuplicateGroup.files`，保留 `paths`，更新契约快照 — `src-tauri/src/commands.rs`、`src-tauri/tests/hardening.rs` — 验收 L7/L8 — 验证：契约测试通过

## 阶段 2 · 后端 core

- [ ] **T2.1** `dedupe.rs` 定义类型、分组键、成员校验、活跃重叠检查 — `src-tauri/src/dedupe.rs` — 验收 L5 — 验证：`cargo check --lib`
- [ ] **T2.2** 实现 `apply_core`：exact 写 files、similar 写 photos，事务内写 action/targets — `src-tauri/src/dedupe.rs` — 依赖 T2.1 — 验收 L2/L4 — 验证：单测通过
- [ ] **T2.3** 实现 `undo_core` / `history_core`，undo 做其他活跃引用检查 — `src-tauri/src/dedupe.rs` — 依赖 T2.1 — 验收 L4/L5 — 验证：单测通过
- [ ] **T2.4** L1/L5 单测：confirm 硬门槛、重叠拒绝、重复 undo 拒绝 — `src-tauri/src/dedupe.rs` — 依赖 T2.2/T2.3 — 验证：`cargo test --lib dedupe_`

## 阶段 3 · 视图与命令

- [ ] **T3.1** 实现统一可见性 SQL 与主文件路径回退 — `src-tauri/src/dedupe.rs` — 依赖 T1.2 — 验收 L3/L6 — 验证：`cargo check --lib`
- [ ] **T3.2** 接入分页/年份/统计/OCR/语义/人物视图 — `scanner.rs`、`ocr_store.rs`、`vector_store.rs`、`face_store.rs` — 依赖 T3.1 — 验收 L6 — 验证：L6 测试通过
- [ ] **T3.3** L2/L3/L4/L7 单测：真实扫描造 exact 组、部分/全部隐藏、similar 恢复、原图 SHA256 — `src-tauri/src/dedupe.rs`、`src-tauri/tests/` — 依赖 T2.2/T3.2 — 验证：真实输出贴入完成记录
- [ ] **T3.4** `commands.rs` 3 命令 + `lib.rs` 注册 — `src-tauri/src/commands.rs`、`src-tauri/src/lib.rs` — 依赖 T2.3 — 验证：`cargo check --lib`

## 阶段 4 · 收口

- [ ] **T4.1** 前端 TS interface + `contract.test.mjs` + `hardening.rs` 双向校验 — `src/`、`tests/contract.test.mjs`、`src-tauri/tests/hardening.rs` — 依赖 T1.4/T3.4 — 验收 L8 — 验证：`npm run test:contract`、`cargo test --test hardening`
- [ ] **T4.2** 全量回归与规范校验 — 仓库根 — 依赖 T4.1 — 验证：`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| L1 | T2.4 | confirm 单测 |
| L2 | T1.1/T1.2/T2.2/T3.3 | exact 部分隐藏 + SHA256 |
| L3 | T3.1/T3.3 | exact 全部隐藏 |
| L4 | T2.2/T2.3/T3.3 | similar undo |
| L5 | T2.1/T2.4 | 重叠与重复 undo |
| L6 | T3.1/T3.2 | 全视图测试 |
| L7 | T1.4/T3.3 | 真实扫描造数 |
| L8 | T4.1 | 契约双向测试 |

## 完成记录

> 全部任务未开始。实现时贴真实命令输出，禁止编造。

（待填）
