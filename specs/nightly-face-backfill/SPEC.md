# SPEC · 人脸聚类夜间补漏（P1-5）

| 项 | 值 |
|---|---|
| 规范 ID | P1-5 |
| 状态 | 已验收（2026-12-04：TASKS 15 / 15，真机补漏取消续跑走查留用户） |
| 优先级 | P1（独立后端模块） |
| 依赖 | P0-1 队列；现有人脸三表与聚类实现 |
| 参考 | Immich（夜间补漏思路，AGPL-3.0，不拷贝代码） |
| 影响模块 | `jobs.rs`、`face_cluster.rs`、`face_store.rs`、`commands.rs`、`lib.rs`、P0-2 失败计数契约 |
| 迁移编号 | 无 |
| 验收编号 | K1–K6 |

---

## 1. 问题与证据

现有人脸模型是 `faces.vector` + `persons.centroids/is_locked` + `face_person(source)`，不存在 `faces.cluster_id`、`face_clusters` 或 `feature_blob`。未分配人脸的准确定义是：当前模型版本、未排除、非低质量，且没有任何 `face_person` 记录。

P0-1 队列以 `(kind, photo_id)` 为活跃任务唯一键，runner 默认按 `photo_id` 找主文件并调用 `process_one`。因此补漏不能“一张脸一条任务”，也不能复用普通 Face 推理路径；它只读取已有向量，不做模型推理。

## 2. 目标

1. 新增 `JobKind::FaceBackfill`，优先级为 1（低于普通任务的 5，`claim_next` 按 `priority DESC`）。
2. 每张照片最多一条补漏任务，`payload_json` 保存版本与脸内游标；同照片多脸在一个任务内顺序处理。
3. 候选：`faces.model_version=当前版本`、`quality_rejected=0`、`is_excluded=0`、无 `face_person`。
4. 只与 `persons.is_locked=0` 且有有效 `centroids` 的人物簇比较；余弦 ≥ 0.42 时写入 `face_person(source='auto')`，否则保持未分配。
5. 不覆盖任何 `source='user'` 归属，不向锁定簇挂接新成员，不重建簇。
6. 取消 ≤2s：停止当前任务的脸间循环，保存游标并把任务结算回 pending；后续可续跑。
7. 手动触发，默认不自动运行；必须已启用人脸隐私功能，但不要求模型已加载（本模块无推理）。

## 3. 非目标

- 不重跑 YuNet/SFace，不读取原图，不修改人脸向量。
- 不做全量 DBSCAN 重建。
- 不做 OS 级夜间定时器。
- 不自动命名、合并或锁定人物簇。
- 不删人脸、人物或原图。

## 4. 用户故事

- 分批导入后总有几张脸留在待确认区，希望空闲时补一次。
- 我已命名/锁定的人物簇不能被打乱。
- 点取消后应在 2 秒内停住，稍后能从未处理的脸继续。

## 5. 设计

### 5.1 数据模型

无新表。`jobs` 新增 kind 字符串 `face_backfill`；`payload_json` 示例：

```json
{"task":"face_backfill","version":1,"cursor":0}
```

每张照片一条任务，避免 `idx_jobs_active(kind,photo_id)` 冲突。`enqueue_missing(FaceBackfill)` 必须返回 0，防止低于阈值的人脸在队列空时被无限自动重入。

### 5.2 接口

- `run_face_backfill({ limit? })` → `{ enqueuedJobs, candidateFaces }`（async，只入队并启动 runner）
- `face_backfill_status()` → `BackfillStatus`（sync）
- `cancel_face_backfill()` → `{ cancelled: boolean }`（async）

### 5.3 流程

1. 检查 `settings.face_enabled=true`，否则拒绝且不入队。
2. 查询有候选人脸的照片，按 `photo_id` 排序；每张照片插入一条 `face_backfill` pending 任务，priority=1。
3. runner 在查主文件路径之前分派 FaceBackfill，调用 `backfill_photo_core(conn, photo_id, payload)`。
4. core 按 `face_id` 排序读取候选，从 cursor 开始逐脸比较；每张脸处理前检查取消标志。
5. 取消时返回 `Interrupted { cursor }`，队列保存 payload 并置回 pending，attempts 不增加。
6. 正常结束置 done，并更新 `settings.face_backfill_last_run_at`。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| 人脸功能未启用 | `Err("人脸识别未启用，请先在设置中确认启用")` |
| 无候选脸或无可用簇心 | `enqueuedJobs=0`，返回候选数 |
| 向量损坏/维度不符 | 该任务失败，进入 P0-2 失败清单 |
| 取消 | 当前任务回 pending 并保存 cursor；其余 pending 不动 |
| 写库 BUSY | 复用 `db::with_retry` |

## 6. 红线与约束

- 人脸是敏感数据：日志不得包含向量、坐标、人物名或原图路径。
- 人工归属优先：候选查询排除任何 `face_person`；写入前再次检查 `source='user'`。
- 锁定簇不接收新成员。
- 原图只读；本模块不做模型推理。
- 不引入新依赖。
- P0-2 `FailureCounts` 必须新增 `faceBackfill`，`total = embed + ocr + face + faceBackfill`，前端 interface 同步。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| K1 | 只为有候选脸的照片入队，每照片最多一条；已分配/排除/低质/旧模型脸不入队 | `backfill_enqueues_only_eligible_photos` |
| K2 | 余弦 ≥0.42 写入 auto 归属，<0.42 保持未分配 | `backfill_assigns_by_cosine_threshold` |
| K3 | `source='user'` 归属与 `persons.is_locked=1` 簇均不被改动 | `backfill_preserves_manual_and_locked` |
| K4 | 取消 ≤2s，当前任务保存 cursor 回 pending，未处理脸可续跑 | `backfill_cancel_resumes_from_cursor` |
| K5 | 2000 张脸、500 张照片的临时库压测无重复归属，未分配数下降 | `backfill_2000_faces_no_duplicates` |
| K6 | 契约快照与前端 TS interface 一致，FailureCounts 新字段完整 | `contract.test.mjs` + `hardening.rs` |

## 8. 测试计划

- 固定 f32 向量造数，不加载模型；一张照片放多张脸验证任务唯一性。
- 临时库压测 500 照片 × 每张 4 脸 = 2000 脸。
- 取消测试使用可控 barrier，在两张脸之间置取消，断言 cursor 与 pending 状态。
- 不碰真实库。

## 9. 任务拆分

1. `jobs.rs` 新 kind、priority、parse/display、FaceBackfill 专用取消/续跑结算。
2. `face_cluster.rs` 候选查询、单照片补漏 core、人工/锁定保护。
3. runner 在主文件查询前分派 FaceBackfill。
4. 命令、状态、前端入口与 P0-2 失败计数扩展。
5. K1–K6 与全量回归。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 同照片多脸任务互相冲突 | 每照片一条任务 + payload cursor |
| 低优先级数字写反 | 固定 priority=1，并测试普通任务先被 claim |
| 取消把 pending 永久 cancelled | FaceBackfill 专用取消路径，保留 pending |
| 误覆盖人工归属 | 候选排除 + 写入前二次检查 |
| 队列空时无限重入低于阈值脸 | `enqueue_missing(FaceBackfill)=0` |
| 回滚 | 保留 kind 兼容历史行；旧 runner 遇到未知 kind 不处理，不损坏数据 |

**已知限制**：补漏只挂接已有非锁定簇，不创建新簇；初始聚类完全失败时仍需未来“重建人物簇”功能。
