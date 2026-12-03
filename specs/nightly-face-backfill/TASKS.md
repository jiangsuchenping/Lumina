# TASKS · 人脸聚类夜间补漏（P1-5）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-5 |
| 当前进度 | **0 / 15** |
| 迁移编号占用 | 无 |
| 依赖 | P0-1；联动 P0-2 FailureCounts |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 复核 `faces/persons/face_person` 真实列、向量 BLOB 编解码与锁定语义 — `src-tauri/src/face_store.rs`、`face_cluster.rs` — 验证：贴出字段与函数签名
- [ ] **T0.2** 复核 `JobKind`、`claim_next` 排序、runner 分派与取消实现 — `src-tauri/src/jobs.rs`、`commands.rs` — 验证：确认 priority DESC 与主文件查询顺序

## 阶段 1 · 队列与 core

- [ ] **T1.1** `jobs.rs` 新增 `FaceBackfill` kind、priority=1、parse/as_str — `src-tauri/src/jobs.rs` — 验收 K1 — 验证：单测普通任务优先被 claim
- [ ] **T1.2** 新增 payload 解析与 `reschedule_interrupted`，取消不改 pending 为 cancelled — `src-tauri/src/jobs.rs` — 验收 K4 — 验证：`cargo test --lib jobs::`
- [ ] **T1.3** `face_cluster.rs` 实现候选照片/候选脸查询与有效簇心加载 — `src-tauri/src/face_cluster.rs` — 验收 K1/K2 — 验证：`cargo check --lib`
- [ ] **T1.4** 实现 `backfill_photo_core`：cursor、逐脸取消、余弦阈值、auto 归属 — `src-tauri/src/face_cluster.rs` — 依赖 T1.3 — 验收 K2/K4 — 验证：`cargo check --lib`
- [ ] **T1.5** K2/K3 单测：阈值边界、user 归属、锁定簇 — `src-tauri/src/face_cluster.rs` — 依赖 T1.4 — 验证：`cargo test --lib backfill_`

## 阶段 2 · 入队与 runner

- [ ] **T2.1** 实现显式入队，每照片一条；`enqueue_missing(FaceBackfill)=0` — `src-tauri/src/jobs.rs` — 验收 K1 — 验证：`backfill_enqueues_only_eligible_photos`
- [ ] **T2.2** runner 在主文件查询前分派 FaceBackfill — `src-tauri/src/commands.rs` — 依赖 T1.4/T2.1 — 验收 K2 — 验证：无主文件照片也能处理
- [ ] **T2.3** K4 取消/续跑单测：barrier 置取消，cursor 保存、pending 保留、再次运行从 cursor 继续 — `src-tauri/src/commands.rs`、`jobs.rs` — 依赖 T1.2/T2.2 — 验证：`backfill_cancel_resumes_from_cursor`
- [ ] **T2.4** K5 压测：500 照片 × 4 脸，断言无重复归属、未分配数下降 — `src-tauri/tests/` — 依赖 T2.2 — 验证：真实输出贴入完成记录

## 阶段 3 · 命令与契约

- [ ] **T3.1** `commands.rs` 3 命令 + `lib.rs` 注册；检查 face_enabled，不要求模型 loaded — `src-tauri/src/commands.rs`、`lib.rs` — 依赖 T2.1 — 验证：`cargo check --lib`
- [ ] **T3.2** P0-2 `FailureCounts` 增加 `faceBackfill` 并同步 SPEC/CONTRACT/TESTPLAN/前端 interface — `specs/failure-visibility-and-retry/`、`src/` — 验收 K6 — 验证：`npm run test:contract`
- [ ] **T3.3** 前端任务中心显示 face_backfill 进度与手动入口 — `src/App.vue` 或组件 — 依赖 T3.1 — 验证：`npm run build`
- [ ] **T3.4** K6 契约快照 + 全量回归 — `hardening.rs`、`tests/contract.test.mjs` — 依赖 T3.2 — 验证：`cargo test --test hardening`、`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| K1 | T1.1/T1.3/T2.1 | 入队单测 |
| K2 | T1.3/T1.4/T1.5/T2.2 | 阈值单测 |
| K3 | T1.5 | 人工/锁定保护 |
| K4 | T1.2/T1.4/T2.3 | 取消续跑 |
| K5 | T2.4 | 2000 脸压测 |
| K6 | T3.2/T3.4 | 契约与回归 |

## 完成记录

> 全部任务未开始。实现时贴真实输出，禁止编造。

（待填）
