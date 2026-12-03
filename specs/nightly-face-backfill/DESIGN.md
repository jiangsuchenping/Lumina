# DESIGN · 人脸聚类夜间补漏（P1-5）

> 上游：[`SPEC.md`](./SPEC.md)（P1-5）。本文件只写「怎么实现」，验收标准在 SPEC。
> 通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)，不重复。

| 项 | 值 |
|---|---|
| 对应规范 | P1-5 |
| 设计版本 | v1（2026-12-03） |
| 新增文件 | 无（全部在既有文件内扩展） |
| 修改文件 | `jobs.rs`、`face_cluster.rs`、`commands.rs`、`lib.rs`、`App.vue` |
| 新增依赖 | 无 |

---

## 1. 模块划分

| 文件 | 职责 | 可见性 |
|---|---|---|
| `jobs.rs::JobKind` | 加 `FaceBackfill` 变体 + 低优先级 | `pub enum` |
| `face_cluster.rs::backfill_unassigned_core` | 纯逻辑：未分配人脸 → 簇心比对 → 分配 | `pub(crate) fn` |
| `commands.rs` | 3 命令 + runner 分派分支 | `pub` |
| `App.vue` | 「开始补漏」按钮 + 任务中心显示 | — |

## 2. 数据结构

```rust
// jobs.rs —— 加变体（不改 DB，kind 列存字符串）
pub enum JobKind { Embed, Ocr, Face, FaceBackfill }  // 新变体

impl JobKind {
    fn priority(&self) -> i32 {
        match self { Embed => 10, Ocr => 10, Face => 10, FaceBackfill => 50 } // 数字大 = 低优先级
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillResult {
    pub enqueued: i64,       // 入队任务数
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillStatus {
    pub pending: i64,
    pub running: i64,
    pub processed_total: i64,
    pub last_run_at: Option<String>,
}
```

⚠️ 需先确认 `jobs.rs` 的 `JobKind` 是否已有 `priority()` 与 `Display`（字符串化）——DESIGN v1 假设有；若无，按现有 `claim_next` 的排序字段补上，不引入 DB CHECK 约束。

## 3. 关键流程

### 3.1 入队（`run_face_backfill`）

1. 查模型状态：未加载 → `Err("请先加载人脸识别模型")`。
2. 查未分配人脸：`SELECT f.id FROM faces f WHERE f.cluster_id IS NULL AND NOT EXISTS (SELECT 1 FROM face_person fp WHERE fp.face_id=f.id)`。
   - 排除 `face_person` 里已人工归属的（K3）。
3. 每个 id 建一条 `JobKind::FaceBackfill` 任务，`priority=50`，入队。
4. 返回 `BackfillResult { enqueued }`。

### 3.2 处理单条（runner 分派）

1. 取 face 的 feature BLOB → 转 `Vec<f32>`。
2. 查所有簇心：`SELECT cluster_id, AVG(feature) ...` 或读预存簇心表（照 `face_cluster.rs` 现有结构）。
3. 算余弦相似度，取最大者：`max_sim >= 0.42` → `UPDATE faces SET cluster_id=? WHERE id=?`；否则保留 NULL。
4. 每 20 条 emit `job-progress { kind: "FaceBackfill", done, failed, pending, current }`。

### 3.3 取消

复用 P0-1 的 cancel 标志（AtomicBool + 队列 `cancel_pending`）；runner 每条处理前检查标志，置位即停，未处理项留在 `pending`（不删除）。≤2s 生效（单条推理 < 50ms）。

### 3.4 空闲自动触发（DESIGN 定稿）

**本轮不做自动触发**。理由：应用不是常驻服务，空闲计时器会在用户关闭应用时中断；先手动触发验证补漏正确性，V2 再考虑「启动时若距上次补漏 > 7 天则提示」。SPEC §2 的「二选一」在此定稿为**手动触发**。

**线程与锁**：3 命令中 `run_face_backfill` / `cancel_face_backfill` 标 async，走 `state.conn` 短锁；runner 在独立连接上处理（CONVENTIONS §6）。

## 4. 核心算法 / 伪代码

```rust
pub fn backfill_one_core(conn: &Connection, face_id: &str, threshold: f32) -> Result<bool, String> {
    // 1. 人工归属检查（双保险，入队时已过滤）
    let manual: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM face_person WHERE face_id=?1)", [face_id], |r| r.get(0))?;
    if manual { return Ok(false); } // 跳过，不分配

    let feat = load_feature(conn, face_id)?;       // Vec<f32>
    let centers = load_cluster_centers(conn)?;    // Vec<(String, Vec<f32>)>
    let best = centers.iter()
        .map(|(id, c)| (id, cosine(&feat, c)))
        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    match best {
        Some((id, sim)) if sim >= threshold => {
            conn.execute("UPDATE faces SET cluster_id=?1 WHERE id=?2", params![id, face_id])?;
            Ok(true)
        }
        _ => Ok(false), // 保持未分配，供人工确认
    }
}
```

⚠️ `partial_cmp` 遇 NaN 用 `Equal` 兜底，防止 panic（CLIP/人脸特征理论上无 NaN，但防御性编程）。

## 5. 完整 SQL

```sql
-- 待补漏人脸（排除人工归属）
SELECT f.id FROM faces f
WHERE f.cluster_id IS NULL
  AND NOT EXISTS (SELECT 1 FROM face_person fp WHERE fp.face_id = f.id);

-- 簇心（示例：按现有 face_cluster 存的结构取）
SELECT cluster_id, feature_blob FROM face_clusters WHERE cluster_id IS NOT NULL;

-- 写入分配
UPDATE faces SET cluster_id=?1 WHERE id=?2;

-- 状态查询
SELECT
  SUM(CASE WHEN status='pending' THEN 1 ELSE 0 END) AS pending,
  SUM(CASE WHEN status='running' THEN 1 ELSE 0 END) AS running
FROM jobs WHERE kind='FaceBackfill';
```

## 6. 性能预算

| 操作 | 目标 | 测量方式 |
|---|---|---|
| 入队 2000 条 | < 500ms | 单测 `Instant` |
| 单条补漏（余弦 vs 50 簇心） | < 5ms | 单测计时 |
| 2000 条全量补漏 | < 15s | 临时库实测 |
| 取消响应 | ≤ 2s | 真机/单测 |

## 7. 失败模式与处置

| 现象 | 检测点 | 处置 | 用户可见 |
|---|---|---|---|
| 模型未加载 | 命令入口检查 | Err 提示先加载模型 | 是 |
| 特征 BLOB 损坏 | `load_feature` Err | 计入 failed，走 P0-2 失败清单 | 是 |
| 无簇心（首次聚类未跑） | `centers` 空 | 全部保持未分配，`enqueued=0` | 是（提示先聚类） |
| 取消期间正在推理 | 每条前检查标志 | 完成后停，≤2s | 是（任务中心显示已取消） |
| 与增量 Face 任务并发 | 同 kind 队列串行 | claim 唯一性由 P0-1 保证 | 否 |

## 8. 实现顺序建议

1. 确认 `jobs.rs` 的 `JobKind` 结构与 `claim_next` 排序（T0）——这决定新变体怎么加。
2. `face_cluster.rs::backfill_one_core` + K2/K3 单测（纯向量 + 内存库，不碰模型）。
3. `jobs.rs` 加变体 + runner 分派分支。
4. `commands.rs` 3 命令 + 注册 + K1/K4 单测。
5. 前端按钮 + 任务中心；2000 条 K5 实测。
6. 全量回归。

为什么先 core：`backfill_one_core` 是唯一有算法风险的部分（余弦阈值 + 人工归属保护），先钉住 K2/K3 能防止后面把「误覆盖人工归属」当 UI bug。
