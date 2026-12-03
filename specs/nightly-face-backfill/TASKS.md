# TASKS · 人脸聚类夜间补漏（P1-5）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P1-5 |
| 当前进度 | **0 / 12** |
| 迁移编号占用 | 无（预计；若 jobs.kind 有 CHECK 约束需登记，见 T0.1） |
| 依赖 | 无（复用 P0-1 队列 + 现有人脸聚类） |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 复核 `jobs.rs`：`JobKind` 定义、`claim_next` 排序字段、`jobs.kind` 列是否有 CHECK 约束 — `src-tauri/src/jobs.rs` — 验证：贴出 `JobKind` 全部变体、`claim_next` 的 ORDER BY、迁移 0001 中 jobs 表 DDL；确认无需新迁移
- [ ] **T0.2** 复核 `face_cluster.rs`：簇心数据结构与余弦函数所在模块 — `src-tauri/src/face_cluster.rs` — 验证：贴出 `cosine_similarity` / 簇存储的字段与函数签名

## 阶段 1 · 后端 core（内存库可测）

- [ ] **T1.1** `jobs.rs` 加 `JobKind::FaceBackfill` + 低优先级映射 + runner 分派分支 — `src-tauri/src/jobs.rs` — 验收 K1 — 验证：`cargo check --lib` 通过
- [ ] **T1.2** `face_cluster.rs` 加 `backfill_one_core`（人工归属检查 + 余弦比对 + 条件分配 + NaN 兜底） — `src-tauri/src/face_cluster.rs` — 验收 K2/K3 — 验证：`cargo check --lib` 通过
- [ ] **T1.3** 单测 K2：造特征向量，≥0.42 分配、<0.42 保持未分配 — `face_cluster.rs` 测试模块 — 验收 K2 — 验证：`cargo test --lib backfill_assigns_by_cosine_threshold` 通过
- [ ] **T1.4** 单测 K3：`face_person` 已归属的人脸不被重新分配 — `face_cluster.rs` 测试模块 — 验收 K3 — 验证：`cargo test --lib backfill_preserves_manual_person_assignments` 通过
- [ ] **T1.5** 实现 `enqueue_backfill_core`（只选未分配且未人工归属的 faces）+ 单测 K1 — `src-tauri/src/face_cluster.rs` — 验收 K1 — 验证：`cargo test --lib backfill_enqueues_only_unassigned_faces` 通过

## 阶段 2 · 命令与前端

- [ ] **T2.1** `commands.rs` 加 3 命令 + 注册（模型未加载检查、入队、cancel 复用） — `commands.rs`、`lib.rs` — 依赖 T1.5 — 验收 K1/K4 — 验证：`cargo check --lib` 通过
- [ ] **T2.2** 单测 K4：cancel 置位后 ≤2s 停止、未处理项留 pending — `commands.rs`/`jobs.rs` 测试模块 — 依赖 T2.1 — 验收 K4 — 验证：`cargo test --lib backfill_cancel_stops_within_2s` 通过
- [ ] **T2.3** `App.vue` 加「开始补漏」按钮 + 任务中心显示 FaceBackfill 进度（复用 `job-progress`） — `src/App.vue` — 依赖 T2.1 — 验证：`npm run build` 通过

## 阶段 3 · 验收

- [ ] **T3.1** 临时库造 2000 条人脸记录跑补漏，断言未分配数下降、无重复分配（K5） — `src-tauri/tests/` 或 `face_cluster.rs` 测试 — 依赖 T1.2 — 验收 K5 — 验证：真实输出贴入完成记录
- [ ] **T3.2** 契约快照 + 前端 interface + 全量回归 — `hardening.rs`、`tests/contract.test.mjs` — 依赖 T2.1 — 验证：`npm run test:contract`、`cargo test --test hardening`、`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| K1 | T1.1、T1.5 | `cargo test --lib backfill_enqueues_only_unassigned_faces` |
| K2 | T1.3 | `cargo test --lib backfill_assigns_by_cosine_threshold` |
| K3 | T1.4 | `cargo test --lib backfill_preserves_manual_person_assignments` |
| K4 | T2.2 | `cargo test --lib backfill_cancel_stops_within_2s` |
| K5 | T3.1 | 临时库 2000 条实测输出 |

## 完成记录

> 全部任务未开始（草案阶段）。实现时把真实命令输出贴在这里，禁止编造。

（待填）
