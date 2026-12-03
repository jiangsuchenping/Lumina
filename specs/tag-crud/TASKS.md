# TASKS · 标签增删改与照片打标（P1-2）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-2 |
| 当前进度 | **0 / 14** |
| 迁移编号占用 | 无（复用 0006） |
| 依赖 | P1-1 |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 确认 P1-1 已落地，tags/photo_tags 新列存在 — `src-tauri/src/db.rs` — 验证：`migration_0006_` 测试通过
- [ ] **T0.2** 复核现有 core/command 分层与事务写法 — `src-tauri/src/commands.rs` — 验证：贴出参考函数

## 阶段 1 · 后端 core

- [ ] **T1.1** 新建 `tags.rs`：3 个返回结构 + source/kind 解析 — `src-tauri/src/tags.rs` — 验收 H7 — 验证：`cargo check --lib`
- [ ] **T1.2** list/create/rename core + H1/H2/H5 单测 — `src-tauri/src/tags.rs` — 验收 H1/H2/H5 — 验证：`cargo test --lib tags::`
- [ ] **T1.3** tag_photos core + H3/H4 单测（幂等、来源优先级） — `src-tauri/src/tags.rs` — 验收 H3/H4 — 验证：`tag_source_precedence`
- [ ] **T1.4** untag_photos core（source 过滤、事务、changed） — `src-tauri/src/tags.rs` — 验收 H6 — 验证：`cargo check --lib`
- [ ] **T1.5** delete_tag core（统计关联 + 级联） — `src-tauri/src/tags.rs` — 验收 H5 — 验证：`cargo check --lib`
- [ ] **T1.6** tags_for_photo core — `src-tauri/src/tags.rs` — 验收 H1 — 验证：`cargo check --lib`

## 阶段 2 · 命令与确认

- [ ] **T2.1** `commands.rs` 7 命令 + async + delete/untag confirm 硬门槛 — `src-tauri/src/commands.rs` — 依赖 T1.5 — 验收 H5/H6 — 验证：confirm=false 零副作用
- [ ] **T2.2** `lib.rs` 注册 7 命令 — `src-tauri/src/lib.rs` — 依赖 T2.1 — 验证：`cargo check --lib`
- [ ] **T2.3** H6 单测：去标未确认被拒、确认后按 source 删除 — `src-tauri/src/commands.rs`/`tags.rs` — 依赖 T2.1 — 验证：`untag_requires_confirm_and_filters_source`

## 阶段 3 · 契约与回归

- [ ] **T3.1** 前端 TS interface + `contract.test.mjs` — `src/`、`tests/contract.test.mjs` — 验收 H7 — 验证：`npm run test:contract`
- [ ] **T3.2** `hardening.rs` 3 个 serde 快照 — `src-tauri/tests/hardening.rs` — 依赖 T3.1 — 验收 H7 — 验证：`cargo test --test hardening`
- [ ] **T3.3** 全量回归 + 规范校验 — 仓库根 — 依赖 T3.2 — 验证：`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| H1 | T1.2/T1.6 | create/list/photo 单测 |
| H2 | T1.2 | 空名/重名 |
| H3 | T1.3 | 幂等 |
| H4 | T1.3 | 来源优先级 |
| H5 | T1.2/T1.5/T2.1 | rename/delete |
| H6 | T1.4/T2.1/T2.3 | untag 确认与 source |
| H7 | T3.1/T3.2 | 契约 |

## 完成记录

> 全部任务未开始。实现时贴真实输出，禁止编造。

（待填）
