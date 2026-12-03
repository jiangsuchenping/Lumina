# TASKS · 人脸聚类夜间补漏（P1-5）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-5 |
| 当前进度 | **15 / 15** |
| 迁移编号占用 | 无 |
| 依赖 | P0-1；联动 P0-2 FailureCounts |
| 最后更新 | 2026-12-04 |

---

## 阶段 0 · 前置

- [x] **T0.1** 复核 `faces/persons/face_person` 真实列、向量 BLOB 编解码与锁定语义 — `src-tauri/src/face_store.rs`、`face_cluster.rs` — 验证：贴出字段与函数签名——`persons` 主键为 `id`（非 person_id）、`centroids` BLOB 由本地 `decode_vector(&[u8]) -> Option<Vec<f32>>`（小端 4 字节对齐）解码、锁定语义 `is_locked=0` 才接收新成员；`assign_face_to_person(conn, face_id, person_id, Some(score), "auto")`
- [x] **T0.2** 复核 `JobKind`、`claim_next` 排序、runner 分派与取消实现 — `src-tauri/src/jobs.rs`、`commands.rs` — 验证：确认 priority DESC 与主文件查询顺序——`claim_next` 按 `priority DESC, created_at ASC`；`run_loop` 在 `primary_path_for_photo` 之前分派 FaceBackfill（不查主文件）；`cancel_runner` 对 FaceBackfill 只置取消标志、不动 pending

## 阶段 1 · 队列与 core

- [x] **T1.1** `jobs.rs` 新增 `FaceBackfill` kind、priority=1、parse/as_str — `src-tauri/src/jobs.rs` — 验收 K1 — 验证：单测普通任务优先被 claim——`cargo test --lib backfill_priority_lower_than_normal_tasks` → ok
- [x] **T1.2** 新增 payload 解析与 `reschedule_interrupted`，取消不改 pending 为 cancelled — `src-tauri/src/jobs.rs` — 验收 K4 — 验证：`cargo test --lib jobs::` → `backfill_cancel_resumes_from_cursor` ok（payload 四字段 task/version/faceEngineVersion/cursor，损坏文案「任务负载损坏: 」）
- [x] **T1.3** `face_cluster.rs` 实现候选照片/候选脸查询与有效簇心加载 — `src-tauri/src/face_cluster.rs` — 验收 K1/K2 — 验证：`cargo check --lib` → Finished（`unlocked_centers` 按 `is_locked=0 AND centroids IS NOT NULL`，坏向量跳过）
- [x] **T1.4** 实现 `backfill_photo_core`：cursor、逐脸取消、余弦阈值、auto 归属 — `src-tauri/src/face_cluster.rs` — 依赖 T1.3 — 验收 K2/K4 — 验证：`cargo check --lib` → Finished（阈值 `CLUSTER_SIMILARITY_THRESHOLD=0.42`，`assigned_round=Dense(3)`）
- [x] **T1.5** K2/K3 单测：阈值边界、user 归属、锁定簇 — `src-tauri/src/face_cluster.rs` — 依赖 T1.4 — 验证：`cargo test --lib backfill_` → 12 passed 0 failed（含 attaches_above_threshold 0.72→auto、below_threshold 0.30 保持、never_touches_user_assignment、never_attaches_to_locked_person）

## 阶段 2 · 入队与 runner

- [x] **T2.1** 实现显式入队，每照片一条；`enqueue_missing(FaceBackfill)=0` — `src-tauri/src/jobs.rs` — 验收 K1 — 验证：`backfill_enqueues_only_eligible_photos` ok（4 脸→1 条、已分配/低质/去重隐藏不入、连入两次 1 条活跃、enqueue_missing=0）
- [x] **T2.2** runner 在主文件查询前分派 FaceBackfill — `src-tauri/src/commands.rs` — 依赖 T1.4/T2.1 — 验收 K2 — 验证：无主文件照片也能处理——真实模型 E2E `LUMINA_E2E=1 cargo test --test face_pipeline_e2e e2e_face_backfill_attaches_orphans` → 1 passed（7.97s）
- [x] **T2.3** K4 取消/续跑单测：barrier 置取消，cursor 保存、pending 保留、再次运行从 cursor 继续 — `src-tauri/src/commands.rs`、`jobs.rs` — 依赖 T1.2/T2.2 — 验证：`backfill_cancel_resumes_from_cursor` + `backfill_cancel_midway_resumes_without_loss` ok（barrier 第 40 脸中断 <2s，续跑 60 脸，100 脸各 1 条归属）
- [x] **T2.4** K5 压测：500 照片 × 4 脸，断言无重复归属、未分配数下降 — `src-tauri/tests/` — 依赖 T2.2 — 验证：`backfill_stress_500_photos_no_duplicate_assignments` ok（2000 脸 → 0 未分配、0 重复）

## 阶段 3 · 命令与契约

- [x] **T3.1** `commands.rs` 3 命令 + `lib.rs` 注册；检查 face_enabled，不要求模型 loaded — `src-tauri/src/commands.rs`、`lib.rs` — 依赖 T2.1 — 验证：`cargo check --lib` → Finished——`run_face_backfill`（门禁文案/limit 1..=2000/默认 500/返回 `FaceBackfillResult`）、`face_backfill_status`（sync）、`cancel_face_backfill`（`{cancelled: bool}`）均已注册
- [x] **T3.2** P0-2 `FailureCounts` 增加 `faceBackfill` 并同步 SPEC/CONTRACT/TESTPLAN/前端 interface — `specs/failure-visibility-and-retry/`、`src/` — 验收 K6 — 验证：`npm run test:contract` → 2 pass 0 fail
- [x] **T3.3** 前端任务中心显示 face_backfill 进度与手动入口 — `src/App.vue` 或组件 — 依赖 T3.1 — 验证：`npm run build` → vue-tsc 通过、✓ built in 1.35s——侧栏「人脸补漏 · 手动」入口、`runFaceBackfill` 解析 `FaceBackfillResult`、取消走 `cancel_face_backfill`、队列条 `kindZh` 标签
- [x] **T3.4** K6 契约快照 + 全量回归 — `hardening.rs`、`tests/contract.test.mjs` — 依赖 T3.2 — 验证：`cargo test --test hardening` → 14 passed（含 `contract_snapshot_face_backfill_types`）、`node scripts/check-specs.mjs` → 全部通过、`bash scripts/test-all.sh` → 见完成记录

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

> 实现时贴真实输出，禁止编造。

- 2026-12-04 `cargo check --lib` → `Finished dev profile [unoptimized + debuginfo] target(s) in 20.19s`
- 2026-12-04 `cargo test --lib backfill_` → `12 passed; 0 failed`（face_cluster 6 + jobs 3 + dominant_color 3）
- 2026-12-04 `LUMINA_E2E=1 cargo test --test face_pipeline_e2e e2e_face_backfill_attaches_orphans` → `1 passed`（7.97s，真实 YuNet+SFace）
- 2026-12-04 `cargo test --test hardening` → `14 passed; 0 failed`（新增 `contract_snapshot_face_backfill_types`）
- 2026-12-04 `npm run test:contract` → `# pass 2 # fail 0`
- 2026-12-04 `npm run build` → `✓ built in 1.35s`（vue-tsc --noEmit 通过）
- 2026-12-04 `node scripts/check-specs.mjs` → `✅ 全部通过`
- 2026-12-04 `bash scripts/test-all.sh` → 通过 13 组，失败 0 组（真实模型 E2E 无跳过）
- 契约版本：CONTRACT v2.1（2026-12-04 类型改名 `Face` 前缀，避开 image-hash `BackfillResult` 冲突，字段与行为不变）
- 真机用例（TESTPLAN §4：开始补漏→取消→再次开始→检查命名簇未变）**留用户**执行
