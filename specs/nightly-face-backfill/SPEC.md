# SPEC · 人脸聚类夜间补漏（P1-5）

| 项 | 值 |
|---|---|
| 规范 ID | P1-5 |
| 状态 | 草案 |
| 优先级 | P1（第一梯队，独立可并行） |
| 依赖 | 无（复用 P0-1 任务队列 + 现有人脸聚类基础设施） |
| 参考 | Immich（增量 DBSCAN 分批导入次优，官方建议夜间作业补漏，只借鉴思路不抄代码，AGPL-3.0） |
| 影响模块 | `src-tauri/src/jobs.rs`、`src-tauri/src/face_cluster.rs`、`src-tauri/src/commands.rs`（新增）、`src/App.vue` |
| 迁移编号 | 无（如确需新 JobKind 枚举值，不涉及 DB schema） |
| 验收编号 | K1–K5 |

---

## 1. 问题与证据

技术方案 `docs/Lumina-技术评审与修订方案.md:196` 明确记录坑位：

> 增量 DBSCAN 在分批导入时聚类次优 —— Immich 官方文档承认：若导入太慢或处理快于上传，结果次优；需夜间作业补漏。Lumina 规避措施：分步阈值调优 + 夜间补漏任务。

现状代码：`face_cluster.rs` 有 DBSCAN 增量实现（`labels` 中 `-1` = 未分配，见 `face_cluster.rs:263,325`），但**没有补漏作业**——新批次导入后，早期簇里 `label=-1` 的点永远不会被重新评估。

`jobs.rs` 有 `JobKind`（Embed/Ocr/Face），但无 `FaceBackfill` 类型，也无低优先级定时任务。

## 2. 目标

1. 新增 `JobKind::FaceBackfill`（低优先级，`priority` 低于常规 Embed/Ocr/Face），复用 P0-1 队列的 claim/重试/断点续跑机制。
2. 触发方式二选一（DESIGN 定稿）：**手动触发**（`run_face_backfill` 命令）+ **空闲自动**（应用空闲 N 分钟后入队一次，默认关闭，需显式开启）。
3. 补漏逻辑：找出所有 `faces` 中 `cluster_id IS NULL` 或 `label=-1` 的人脸，与现有簇心重新比对，命中则分配，否则保留未分配供人工确认。
4. 不覆盖人工归属：`face_person` 表中已由用户命名/归属的人脸**不参与**重新分配。
5. 可中断、可续跑：复用队列的 cancel 语义（≤2s），中断后未处理项留在队列。

## 3. 非目标

- 不重跑全量 DBSCAN（本模块是补漏，不是重建聚类——全量重建属未来「人物相册重建」）。
- 不改 YuNet/SFace 模型或阈值（余弦 0.42 已实测够用）。
- 不做「夜间定时到点自动跑」的 OS 级调度（应用不是常驻服务）。
- 不引入新依赖。
- 不删人脸数据、不碰原图。

## 4. 用户故事

- 我分批导入了 2000 张照片，早期导入的人脸有几张一直显示「未识别」，希望应用空闲时自动补一次。
- 我给某个人脸簇命名了「爸爸」，补漏不能把这个簇里的人脸重新分配走。
- 我点「开始补漏」后想反悔，取消要在 2 秒内生效。

## 5. 设计

### 5.1 数据模型

无新表。`jobs.rs::JobKind` 加 `FaceBackfill` 变体（Rust 枚举，不改 DB——jobs 表的 kind 列存字符串，新值自动兼容）。如现有 `JobKind` 用 `CHECK` 约束则需加迁移（DESIGN 确认，预计不需要）。

### 5.2 接口

- `run_face_backfill({ confirm? })` → `{ enqueued: number }`（async）——入队，不立即执行
- `face_backfill_status()` → `{ pending, running, processedTotal, lastRunAt }`（sync）
- `cancel_face_backfill()` → `{ cancelled: boolean }`（async）——复用队列取消

### 5.3 流程

1. `run_face_backfill` 扫描 `faces` 中未分配项，为每个建一条 `JobKind::FaceBackfill` 任务（低优先级）。
2. runner 按优先级 claim（P0-1 的 `claim_next` 已按 `priority ASC, created_at ASC`），逐条处理。
3. 单条处理：取该 face 特征向量 → 与 `face_person` 各簇心算余弦 → `>=0.42` 且簇未被用户改名为人工归属 → 分配 `cluster_id`；否则保留未分配。
4. 每处理 20 条 emit `job-progress`（沿用 P0-2 的节流约定），前端任务中心显示。
5. 完成写 `lastRunAt` 到 settings（或 `jobs` 元数据）。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| 模型未加载 | 返回提示「请先加载人脸识别模型」，不入队 |
| 无未分配人脸 | `enqueued=0`，提示「没有需要补漏的人脸」 |
| 单条推理失败 | 计入 `failed`，走 P0-2 失败清单，可重试 |
| 取消 | 复用队列 cancel（≤2s） |

## 6. 红线与约束

- 遵守 `CONVENTIONS.md` §3：事件 `job-progress` 复用，不新增事件；emit 失败 `let _ =` 不 unwrap。
- 遵守 §6：长任务走 `open_scan_conn` 独立连接。
- **不覆盖人工归属**：`face_person` 中已命名的簇是用户数据，补漏只读不写。
- 不碰原图、不删人脸。
- 默认纯 CPU：补漏复用已加载模型，不触发 GPU。
- 不引入新依赖。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| K1 | `run_face_backfill` 只为未分配人脸入队；已分配/已人工归属的不入队 | 单测：`backfill_enqueues_only_unassigned_faces` |
| K2 | 补漏后，与簇心余弦 ≥ 0.42 的未分配人脸被分配，< 0.42 的保持未分配 | 单测：`backfill_assigns_by_cosine_threshold`（造特征向量，无需真实模型） |
| K3 | 人工归属簇（`face_person` 已命名）内人脸不被重新分配 | 单测：`backfill_preserves_manual_person_assignments` |
| K4 | 取消在 ≤2s 内生效，未处理项留在队列可续跑 | 单测（复用 P0-1 cancel 语义） + 真机 |
| K5 | 2000 张库补漏后，未分配人脸数下降且无重复分配 | 临时库造数 + 单测 |

## 8. 测试计划

- 内存库造 `faces` / `face_person` / 特征向量（用固定 f32 数组模拟，不加载模型），测 K1–K3。
- 临时库造 2000 条人脸记录测 K5（纯向量运算，无需图片）。
- K4 复用 P0-1 的 cancel 单测 + 真机确认。

## 9. 任务拆分

1. `jobs.rs`：加 `JobKind::FaceBackfill` + 低优先级常量。
2. `face_cluster.rs`：加 `backfill_unassigned_core`（纯向量 + DB）。
3. `commands.rs`：3 命令 + 注册；runner 分派加 `FaceBackfill` 分支。
4. 空闲自动触发开关（默认关）：settings + 计时器（DESIGN 定稿是否本轮做）。
5. 前端任务中心显示补漏任务 + 「开始补漏」按钮。
6. 单测 K1–K5 + 全量回归。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 补漏把人脸错误并入簇（误分配） | 阈值 0.42 与现有聚类一致；只分配≥阈值，保守；人工归属绝不覆盖 |
| 与增量聚类并发写 `cluster_id` | 同一连接串行化；补漏任务在队列里与普通 Face 任务互斥（同 kind 不并发） |
| 空闲自动触发打扰用户 | 默认关闭 + 显式开启；且只提示不入队，需用户确认 |
| 队列 kind 字符串未纳入 CHECK | DESIGN 确认；若有 CHECK 需加迁移（登记编号） |
| 回滚 | 删 JobKind 变体与命令；已分配的 cluster_id 保留（不影响旧版本） |

**已知限制**：补漏不是聚类重建——若初始 DBSCAN 参数完全错误（阈值过高导致大量散点），补漏无法修复，需未来「重建人物簇」功能。本模块只在「分批导入导致次优」的场景下有效。
