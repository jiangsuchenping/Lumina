# DESIGN · 人脸聚类夜间补漏（P1-5）

> 上游：[`SPEC.md`](./SPEC.md)。通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-5 |
| 设计版本 | v2（2026-12-03） |
| 新增文件 | 无 |
| 修改文件 | `jobs.rs`、`face_cluster.rs`、`face_store.rs`、`commands.rs`、`lib.rs`、前端任务中心、P0-2 契约 |
| 新增依赖 | 无 |

---

## 1. 模块划分

| 文件 | 职责 |
|---|---|
| `jobs.rs` | `FaceBackfill` kind、priority=1、payload 解析、取消/续跑结算 |
| `face_cluster.rs` | 候选照片查询、单照片补漏、阈值比较 |
| `face_store.rs` | 复用 `load_faces` / `load_persons` / `load_assignments` / `assign_face_to_person` |
| `commands.rs` | runner 早期分派、3 个命令、状态聚合 |
| `lib.rs` | 命令注册 |

## 2. 数据结构

```rust
pub enum JobKind { Embed, Ocr, Face, FaceBackfill }

impl JobKind {
    pub fn as_str(self) -> &'static str {
        match self { /* ... */ JobKind::FaceBackfill => "face_backfill" }
    }
    pub fn priority(self) -> i32 {
        match self { JobKind::FaceBackfill => 1, _ => 5 }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillResult { pub enqueued_jobs: i64, pub candidate_faces: i64 }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillStatus {
    pub pending_jobs: i64,
    pub running_jobs: i64,
    pub candidate_faces: i64,
    pub last_run_at: Option<String>,
}
```

`FailureCounts` 新增 `face_backfill: i64`，`total` 为四种 kind 之和。

## 3. 关键流程

### 3.1 入队

```sql
INSERT INTO jobs (id,kind,photo_id,payload_json,priority,status,attempts,created_at)
SELECT lower(hex(randomblob(16))),'face_backfill',p.id,
       json_object('task','face_backfill','version',1,'cursor',0),
       1,'pending',0,?1
FROM photos p
WHERE EXISTS (
  SELECT 1 FROM faces f
  WHERE f.photo_id=p.id AND f.model_version=?2
    AND f.quality_rejected=0 AND f.is_excluded=0
    AND NOT EXISTS (SELECT 1 FROM face_person fp WHERE fp.face_id=f.id)
)
AND NOT EXISTS (
  SELECT 1 FROM jobs j WHERE j.kind='face_backfill' AND j.photo_id=p.id
    AND j.status IN ('pending','running')
)
ORDER BY p.id
LIMIT ?3;
```

`limit` 为照片数，默认 500、上限 2000。候选脸数单独聚合返回。

### 3.2 单照片补漏

```text
load payload → cursor
faces = SELECT ... WHERE photo_id=? AND model_version=? AND quality_rejected=0
        AND is_excluded=0 AND NOT EXISTS(face_person) ORDER BY id
persons = SELECT id,centroids FROM persons WHERE is_locked=0
valid_centers = 解码 centroids 为 Vec<Vec<f32>>，维度与 face.vector 一致
for face in faces[cursor..]:
  if cancel -> Interrupted(cursor)
  if face 已有 user 归属 -> continue（双保险）
  best = max cosine(face.vector, center)
  if best >= 0.42:
    在事务内再次确认无 user 归属 → assign_face_to_person(source='auto')
    更新 faces.assigned_round
  cursor += 1
return Completed(cursor)
```

`persons.centroids` 是 f32 little-endian BLOB，复用 `vector_store` 的编解码函数；禁止使用不存在的 `feature_blob`。

### 3.3 取消与续跑

- `cancel_face_backfill` 设置该 runner 的 cancel flag，并记录需要特殊结算。
- 当前 `backfill_photo_core` 在每张脸前检查，≤2s 返回 `Interrupted`。
- 新增 `jobs::reschedule_interrupted(conn, job_id, payload)`：status='pending'、started_at/finished_at=NULL、attempts 不变、priority 不变、payload 更新。
- pending 任务不批量改 cancelled。
- 用户再次调用 `run_face_backfill` 时复用已有 pending 任务并启动 runner，从 cursor 继续。

### 3.4 runner 分派顺序

```text
claim_next(FaceBackfill)
if kind == FaceBackfill:
    backfill_photo_core(...)          // 不查主文件、不加载模型
else:
    primary_path_for_photo(...)
    process_one(...)
```

`enqueue_missing(FaceBackfill)` 固定返回 `Ok(0)`，只有显式命令能入队。

## 4. 核心伪代码

```rust
pub fn backfill_photo_core(
    conn: &Connection,
    photo_id: &str,
    payload: &str,
    cancelled: &AtomicBool,
) -> Result<BackfillOutcome, String> {
    let mut cursor = parse_cursor(payload)?;
    let faces = eligible_faces_for_photo(conn, photo_id, FACE_ENGINE_VERSION)?;
    let centers = unlocked_centers(conn, FACE_ENGINE_VERSION)?;
    while cursor < faces.len() {
        if cancelled.load(Ordering::SeqCst) {
            return Ok(BackfillOutcome::Interrupted { cursor });
        }
        let face = &faces[cursor];
        if let Some((person_id, score)) = best_match(&face.vector, &centers) {
            if score >= CLUSTER_SIMILARITY_THRESHOLD {
                assign_if_still_unassigned(conn, face, &person_id, score)?;
            }
        }
        cursor += 1;
    }
    Ok(BackfillOutcome::Completed { cursor })
}
```

## 5. 完整 SQL

```sql
-- 状态
SELECT
  SUM(CASE WHEN status='pending' THEN 1 ELSE 0 END),
  SUM(CASE WHEN status='running' THEN 1 ELSE 0 END)
FROM jobs WHERE kind='face_backfill';

-- 候选脸数
SELECT COUNT(*) FROM faces f
WHERE f.model_version=?1 AND f.quality_rejected=0 AND f.is_excluded=0
  AND NOT EXISTS (SELECT 1 FROM face_person fp WHERE fp.face_id=f.id);

-- 写入前人工保护
SELECT source FROM face_person WHERE face_id=?1;
-- source='user' 存在则跳过
```

## 6. 性能预算

| 操作 | 目标 |
|---|---|
| 入队 500 照片 | < 500ms |
| 单脸 vs 50 簇心 | < 5ms |
| 2000 脸 | < 15s |
| 取消响应 | ≤ 2s |

## 7. 失败模式与处置

| 现象 | 处置 |
|---|---|
| 人脸功能关闭 | 拒绝入队 |
| 无有效簇心 | 不入队，提示先聚类 |
| 向量维度不一致 | 任务失败，不写入 |
| 取消 | 保存 cursor，回 pending |
| 与普通 Face 任务并发 | kind 独立；DB 写锁串行 |
| 低于阈值脸被重复入队 | 显式命令才入队；自动补队返回 0 |

## 8. 实现顺序建议

1. `jobs.rs` kind/priority/parse 与 FailureCounts 契约。
2. 纯向量 core + K2/K3 单测。
3. 入队与 runner 分派 + K1。
4. 取消/续跑 + K4。
5. 命令、前端、K5/K6 与全量回归。
