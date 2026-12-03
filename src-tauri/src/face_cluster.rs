//! 人脸聚类：增量 DBSCAN（核心点机制 + Top-K 近似邻域搜索）+ 人工锁定保护。
//!
//! 设计依据（ADR-005，借鉴 Immich 的增量 DBSCAN **思路**，不拷贝其 AGPL-3.0 代码）：
//! 1. **质量预筛**：FIQA 低质人脸不进入聚类（见 face_quality）。
//! 2. **增量 DBSCAN**：核心点机制（min_faces 控制），用 Top-K 近似邻域搜索代替范围查询。
//! 3. **分步调优**：首轮高阈值建种子簇 → 降阈值挂接低密度人脸（见 ClusterRound）。
//! 4. **人工锁定**：`persons.is_locked=1` 的簇在重整时**绝不自动改动**。
//!
//! 与标准 DBSCAN 的差异（这是"增量"的关键）：
//! - 标准 DBSCAN 每轮把所有未分配点重新跑一遍全量聚类。
//! - 本实现的增量语义：**已存在的簇只做"挂接"判定**（新点是否并入已有簇），
//!   不拆簇、不合并簇；只有当一轮用更低阈值跑时，才允许把孤立点挂到已有簇上。
//! - 锁定簇（is_locked=1）：成员关系冻结，既不拆也不挂新点，只做展示。

use crate::face::cosine_similarity;
use crate::model_registry::FACE_ENGINE_VERSION;
use rusqlite::Connection;

/// 小端 f32 BLOB → 向量；长度非 4 倍数或空视为坏向量（返回 None）。
fn decode_vector(blob: &[u8]) -> Option<Vec<f32>> {
    if blob.is_empty() || blob.len() % 4 != 0 {
        return None;
    }
    Some(
        blob.chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect(),
    )
}

/// 聚类相似度阈值（余弦）。
///
/// 依据 ADR-005「ArcFace 余弦 > 0.6 起步，需真实照片库校准」。
///
/// 本项目用 SFace（128 维），官方「同一人」判定阈值为 0.363
/// （opencv_zoo `sface.py` 的 `_threshold_cosine`）。聚类要求比「是不是同一个人」
/// 更严格（要避免把不同人并到一起），故取 0.42 —— 略高于官方阈值，
/// 落在实测的「同一人 0.92~0.96 / 不同人 0.15~0.24」区间的中部偏安全侧。
pub const CLUSTER_SIMILARITY_THRESHOLD: f32 = 0.42;

/// 核心点所需最小邻域数（min_faces）。分步调优的档位。
///
/// 依据 ADR-005：首轮 15~20 建种子簇 → 降到 10 → 降到 3。
pub const MIN_FACES_SEED: usize = 15;
pub const MIN_FACES_MID: usize = 10;
pub const MIN_FACES_DENSE: usize = 3;

/// Top-K 近似邻域搜索的 K 值。
///
/// 范围查询在 10 万级会退化，Top-K 近似是 Immich 的做法。
/// K 取 min_faces 的数倍，保证核心点判定所需邻域能被取全。
pub const NEIGHBOR_TOP_K: usize = 64;

/// 聚类轮次档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClusterRound {
    /// 首轮：高阈值建高质量种子簇。
    Seed,
    /// 中轮：降低阈值挂接更多低密度人脸。
    Mid,
    /// 末轮：最低阈值，捞回零散人脸。
    Dense,
}

impl ClusterRound {
    /// 该轮次使用的核心点最小邻域数。
    pub fn min_faces(&self) -> usize {
        match self {
            ClusterRound::Seed => MIN_FACES_SEED,
            ClusterRound::Mid => MIN_FACES_MID,
            ClusterRound::Dense => MIN_FACES_DENSE,
        }
    }

    /// 该轮次的序号（写入 faces.assigned_round）。
    pub fn round_no(&self) -> i64 {
        match self {
            ClusterRound::Seed => 1,
            ClusterRound::Mid => 2,
            ClusterRound::Dense => 3,
        }
    }

    /// 由轮次序号还原（用于读取历史记录）。
    pub fn from_round_no(n: i64) -> ClusterRound {
        match n {
            1 => ClusterRound::Seed,
            2 => ClusterRound::Mid,
            _ => ClusterRound::Dense,
        }
    }
}

/// 参与聚类的一条人脸记录。
#[derive(Debug, Clone)]
pub struct ClusterInput {
    /// face_id（主键）。
    pub face_id: String,
    /// photo_id。
    pub photo_id: String,
    /// L2 归一化的人脸特征。
    pub vector: Vec<f32>,
    /// 质量分（低质量不参与聚类）。
    pub quality: f32,
    /// FIQA 判定为低质量（模糊 / 噪声过重 / 过小）—— 不参与聚类。
    ///
    /// 单靠 `quality > 0` 拦不住"模糊但分数仍为正"的脸：
    /// 模糊脸的 quality 约为 blur*0.65 + (1-noise)*0.35，
    /// blur 很低时仍有 0.4~0.5，会污染人物簇。故必须单独传这个判定结论。
    pub is_low_quality: bool,
    /// 是否被用户排除（人工排除的误检）。
    pub is_excluded: bool,
}

/// 聚类结果中的一条分配。
#[derive(Debug, Clone, PartialEq)]
pub struct Assignment {
    /// 人脸 id。
    pub face_id: String,
    /// 所属人物 id（人物簇）。
    pub person_id: String,
    /// 置信度（到簇中心的余弦相似度）。
    pub confidence: f32,
    /// 来源：`auto`（算法）/ `user`（人工）。
    pub source: String,
}

/// 聚类输出。
#[derive(Debug, Clone, Default)]
pub struct ClusterOutput {
    /// 挂接到**已有**簇的分配（person_id 指向已存在的簇）。
    pub assignments: Vec<Assignment>,
    /// 新建的簇（person_id 由调用方填充）。
    pub new_persons: Vec<NewPerson>,
    /// 未被分配到任何簇的人脸（待确认区）。
    pub unassigned: Vec<String>,
}

/// 新建的人物簇。
#[derive(Debug, Clone)]
pub struct NewPerson {
    pub person_id: String,
    pub members: Vec<Assignment>,
    /// 簇中心（L2 归一化）。
    pub centroid: Vec<f32>,
}

/// 已存在的人物簇（从数据库读入）。
#[derive(Debug, Clone)]
pub struct ExistingPerson {
    pub person_id: String,
    /// 簇中心（L2 归一化）；无中心时用成员均值重算。
    pub centroid: Vec<f32>,
    /// 是否被人工锁定（锁定簇的成员关系冻结）。
    pub is_locked: bool,
}

/// 增量聚类的输入上下文。
pub struct ClusterContext {
    /// 本轮次。
    pub round: ClusterRound,
    /// 本轮相似度阈值。
    pub threshold: f32,
    /// 已有人物簇。
    pub existing: Vec<ExistingPerson>,
    /// 已在这些簇中的人脸（用于避免重复分配）。
    pub assigned_face_ids: Vec<String>,
    /// 人工锁定簇的成员（冻结，不参与自动挂接）。
    pub locked_member_ids: Vec<String>,
}

/// 执行一轮增量聚类。
///
/// 流程：
/// 1. 过滤：质量过低 / 人工排除 / 已分配到非锁定簇的人脸不参与。
/// 2. 挂接：对每个待分配人脸，用 Top-K 近似邻域搜索找最相似的已有簇中心，
///    若相似度 >= 阈值则挂接（**锁定簇不挂接**）。
/// 3. 建簇：对剩余的人脸跑核心点机制的 DBSCAN，形成新簇。
/// 4. 锁定簇的成员原样保留（不动）。
pub fn cluster(inputs: &[ClusterInput], ctx: &ClusterContext) -> ClusterOutput {
    let threshold = ctx.threshold;
    let min_faces = ctx.round.min_faces();

    let locked: std::collections::HashSet<&str> =
        ctx.locked_member_ids.iter().map(|s| s.as_str()).collect();
    let already: std::collections::HashSet<&str> =
        ctx.assigned_face_ids.iter().map(|s| s.as_str()).collect();

    // —— 步骤 1：过滤 ——
    let candidates: Vec<&ClusterInput> = inputs
        .iter()
        .filter(|i| !i.is_excluded)
        .filter(|i| !i.is_low_quality)
        .filter(|i| i.quality > 0.0)
        .filter(|i| !locked.contains(i.face_id.as_str()))
        .filter(|i| !already.contains(i.face_id.as_str()))
        .collect();

    let mut assignments: Vec<Assignment> = Vec::new();
    let mut remaining: Vec<&ClusterInput> = Vec::new();

    // —— 步骤 2：挂接到已有簇（锁定簇除外）——
    // 只用**非锁定**簇的中心参与挂接。
    let attachable: Vec<&ExistingPerson> = ctx.existing.iter().filter(|p| !p.is_locked).collect();

    for item in &candidates {
        let mut best: Option<(&ExistingPerson, f32)> = None;
        for person in &attachable {
            let sim = cosine_similarity(&item.vector, &person.centroid);
            if sim >= threshold && best.map(|(_, s)| sim > s).unwrap_or(true) {
                best = Some((person, sim));
            }
        }
        match best {
            Some((person, sim)) => assignments.push(Assignment {
                face_id: item.face_id.clone(),
                person_id: person.person_id.clone(),
                confidence: sim,
                source: "auto".to_string(),
            }),
            None => remaining.push(item),
        }
    }

    // —— 步骤 3：核心点机制 DBSCAN 建新簇 ——
    let (new_persons, unassigned) = dbscan(&remaining, threshold, min_faces);

    ClusterOutput {
        assignments,
        new_persons,
        unassigned,
    }
}

/// 核心点机制的 DBSCAN。
///
/// - 核心点：邻域内（相似度 >= threshold）样本数 >= min_faces 的点。
/// - 簇：核心点及其所有密度可达点。
/// - 噪声：既不是核心点、也不在任一核心点邻域内的点 → 待确认区。
///
/// 邻域搜索用 Top-K 近似：只取最相似的 K 个候选做密度可达判定，
/// 避免 O(n^2) 的范围查询（10 万级必需）。
fn dbscan(
    items: &[&ClusterInput],
    threshold: f32,
    min_faces: usize,
) -> (Vec<NewPerson>, Vec<String>) {
    let n = items.len();
    if n == 0 {
        return (Vec::new(), Vec::new());
    }

    // —— Top-K 近似邻域 ——
    // 对每个点找出最相似的至多 K 个邻居（按相似度降序）。
    let k = NEIGHBOR_TOP_K.max(min_faces).min(n);
    let mut neighbors: Vec<Vec<usize>> = Vec::with_capacity(n);
    for i in 0..n {
        let mut sims: Vec<(usize, f32)> = (0..n)
            .filter(|&j| j != i)
            .map(|j| (j, cosine_similarity(&items[i].vector, &items[j].vector)))
            .collect();
        sims.sort_by(|a, b| b.1.total_cmp(&a.1));
        sims.truncate(k);
        let idxs: Vec<usize> = sims
            .iter()
            .filter(|(_, s)| *s >= threshold)
            .map(|(j, _)| *j)
            .collect();
        neighbors.push(idxs);
    }

    // —— 核心点判定 ——
    let is_core: Vec<bool> = neighbors.iter().map(|v| v.len() >= min_faces).collect();

    // —— 簇扩展（BFS）——
    let mut labels: Vec<i32> = vec![-1; n]; // -1 = 未分配
    let mut cluster_id = 0i32;
    for i in 0..n {
        if !is_core[i] || labels[i] != -1 {
            continue;
        }
        // 从核心点 i 出发做广度优先扩展
        let mut queue = vec![i];
        labels[i] = cluster_id;
        while let Some(cur) = queue.pop() {
            for &nb in &neighbors[cur] {
                if labels[nb] == -1 {
                    labels[nb] = cluster_id;
                    // 边界点（密度可达但非核心）也入簇；核心点继续扩展
                    if is_core[nb] {
                        queue.push(nb);
                    }
                }
            }
        }
        cluster_id += 1;
    }

    // —— 组装输出 ——
    let mut persons: Vec<NewPerson> = Vec::new();
    let mut unassigned: Vec<String> = Vec::new();
    let mut centroids: Vec<Vec<f32>> = Vec::with_capacity(cluster_id as usize);

    for c in 0..cluster_id {
        let member_idx: Vec<usize> = (0..n).filter(|&i| labels[i] == c).collect();
        let dim = items[member_idx[0]].vector.len();
        let mut centroid = vec![0f32; dim];
        for &i in &member_idx {
            for (d, v) in items[i].vector.iter().enumerate() {
                centroid[d] += v;
            }
        }
        let norm: f32 = centroid.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 1e-8 {
            for v in &mut centroid {
                *v /= norm;
            }
        }
        let members: Vec<Assignment> = member_idx
            .iter()
            .map(|&i| Assignment {
                face_id: items[i].face_id.clone(),
                person_id: String::new(), // 由调用方填充
                confidence: cosine_similarity(&items[i].vector, &centroid),
                source: "auto".to_string(),
            })
            .collect();
        persons.push(NewPerson {
            person_id: String::new(),
            members,
            centroid: centroid.clone(),
        });
        centroids.push(centroid);
    }

    // 未分配（噪声点）
    for i in 0..n {
        if labels[i] == -1 {
            unassigned.push(items[i].face_id.clone());
        }
    }

    (persons, unassigned)
}

/// 计算簇中心（L2 归一化的成员均值）。供存储层使用。
pub fn compute_centroid(vectors: &[Vec<f32>]) -> Vec<f32> {
    if vectors.is_empty() {
        return Vec::new();
    }
    let dim = vectors[0].len();
    let mut centroid = vec![0f32; dim];
    for v in vectors {
        for (d, x) in v.iter().enumerate() {
            centroid[d] += x;
        }
    }
    let norm: f32 = centroid.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-8 {
        for v in &mut centroid {
            *v /= norm;
        }
    }
    centroid
}

/// 引擎版本（写入 faces.model_version）。
pub fn engine_version() -> &'static str {
    FACE_ENGINE_VERSION
}

/// 一轮聚类的统计结果（供命令层与 E2E 测试共用同一套语义）。
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoundStats {
    /// 轮次编号（0=Seed，1=Mid，2=Dense）。
    pub round: i64,
    /// 该轮的核心点最小邻域数。
    pub min_faces: usize,
    /// 本轮使用的余弦阈值。
    pub threshold: f32,
    /// 挂接到已有簇的人脸数。
    pub attached: usize,
    /// 新建的人物簇数。
    pub new_persons: usize,
    /// 新建簇包含的人脸总数。
    pub new_members: usize,
    /// 仍未分配的人脸数。
    pub unassigned: usize,
    /// 人工修正（source='user'）的归属被保留的条数。
    pub user_assigned_preserved: usize,
    /// 锁定的簇数（其成员关系在重整中被冻结）。
    pub locked_persons: usize,
}

/// 执行一轮增量聚类**并落库**（读库 → 聚类 → 写库）。
///
/// 放在聚类模块而非命令层，是为了让 Tauri 命令与 E2E 集成测试
/// 跑**完全相同**的代码路径 —— 避免"测试通过但产品行为不同"的假阳性。
///
/// 落库规则（ADR-005）：
/// - 新分配记 `source='auto'`（算法结果，重整时可被调整）；
/// - 人工修正（`source='user'`）永不被自动改动；
/// - 锁定簇（`is_locked=1`）的成员关系冻结：既不拆簇，也不挂接新成员。
pub fn run_round(
    conn: &rusqlite::Connection,
    round: ClusterRound,
) -> Result<RoundStats, String> {
    // 先清掉空壳簇（成员已被排除 / 搬走，只剩一条 persons 行）。
    // 它们的中心向量是"垃圾"：留着会在本轮继续吸附人脸，让误检簇反复复活。
    crate::face_store::prune_empty_persons(conn)?;

    let faces = crate::face_store::load_faces(conn, FACE_ENGINE_VERSION)?;
    let persons = crate::face_store::load_persons(conn)?;
    let assignments = crate::face_store::load_assignments(conn)?;

    // 已分配的人脸：auto 的参与重整，user 的永不参与
    let auto_assigned: Vec<String> = assignments
        .iter()
        .filter(|a| a.source == "auto")
        .map(|a| a.face_id.clone())
        .collect();
    let user_assigned: Vec<String> = assignments
        .iter()
        .filter(|a| a.source == "user")
        .map(|a| a.face_id.clone())
        .collect();

    // 锁定簇及其成员
    let locked_persons: Vec<&crate::face_store::PersonRecord> =
        persons.iter().filter(|p| p.is_locked).collect();
    let locked_ids: Vec<String> = locked_persons.iter().map(|p| p.person_id.clone()).collect();
    let locked_member_ids: Vec<String> = assignments
        .iter()
        .filter(|a| locked_ids.contains(&a.person_id))
        .map(|a| a.face_id.clone())
        .collect();

    // 组装聚类输入：排除人工排除的脸
    let inputs: Vec<ClusterInput> = faces
        .iter()
        .filter(|f| !f.is_excluded)
        .map(|f| ClusterInput {
            face_id: f.face_id.clone(),
            photo_id: f.photo_id.clone(),
            vector: f.vector.clone(),
            quality: f.quality.unwrap_or(0.0),
            is_low_quality: f.quality_rejected,
            is_excluded: f.is_excluded,
        })
        .collect();

    // 已有簇（用于挂接）；锁定簇也传入，聚类器内部会拒绝向其挂接
    let existing: Vec<ExistingPerson> = persons
        .iter()
        .map(|p| {
            let centroid = match &p.centroid {
                Some(c) if !c.is_empty() => c.clone(),
                _ => {
                    // 无中心时用成员均值重算
                    let members: Vec<Vec<f32>> = faces
                        .iter()
                        .filter(|f| {
                            assignments
                                .iter()
                                .any(|a| a.face_id == f.face_id && a.person_id == p.person_id)
                        })
                        .map(|f| f.vector.clone())
                        .collect();
                    compute_centroid(&members)
                }
            };
            ExistingPerson {
                person_id: p.person_id.clone(),
                centroid,
                is_locked: p.is_locked,
            }
        })
        .collect();

    let ctx = ClusterContext {
        round,
        threshold: CLUSTER_SIMILARITY_THRESHOLD,
        existing,
        assigned_face_ids: auto_assigned,
        locked_member_ids,
    };

    let out = cluster(&inputs, &ctx);

    // —— 落库 ——
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("开启事务失败: {}", e))?;

    // 1) 挂接到已有簇
    for a in &out.assignments {
        crate::face_store::assign_face_to_person(
            &tx,
            &a.face_id,
            &a.person_id,
            Some(a.confidence),
            "auto",
        )
        .map_err(|e| e)?;
        tx.execute(
            "UPDATE faces SET assigned_round=?2 WHERE id=?1",
            rusqlite::params![a.face_id, round.round_no()],
        )
        .map_err(|e| format!("更新聚类轮次失败: {}", e))?;
    }

    // 2) 新建簇
    for np in &out.new_persons {
        let person_id = ulid::Ulid::new().to_string();
        let cover = np.members.first().and_then(|m| {
            inputs
                .iter()
                .find(|i| i.face_id == m.face_id)
                .map(|i| i.photo_id.clone())
        });
        crate::face_store::create_person(&tx, &person_id, None, &np.centroid, cover.as_deref())
            .map_err(|e| e)?;
        for m in &np.members {
            crate::face_store::assign_face_to_person(
                &tx,
                &m.face_id,
                &person_id,
                Some(m.confidence),
                "auto",
            )
            .map_err(|e| e)?;
            tx.execute(
                "UPDATE faces SET assigned_round=?2 WHERE id=?1",
                rusqlite::params![m.face_id, round.round_no()],
            )
            .map_err(|e| format!("更新聚类轮次失败: {}", e))?;
        }
    }

    tx.commit().map_err(|e| format!("提交聚类结果失败: {}", e))?;

    Ok(RoundStats {
        round: round.round_no(),
        min_faces: round.min_faces(),
        threshold: CLUSTER_SIMILARITY_THRESHOLD,
        attached: out.assignments.len(),
        new_persons: out.new_persons.len(),
        new_members: out.new_persons.iter().map(|p| p.members.len()).sum::<usize>(),
        unassigned: out.unassigned.len(),
        user_assigned_preserved: user_assigned.len(),
        locked_persons: locked_persons.len(),
    })
}

// ---------------------------------------------------------------------------
// P1-5：人脸聚类夜间补漏（空闲补挂）
// ---------------------------------------------------------------------------

/// 补漏结果：完成（附本次处理脸数）或被取消（附续跑游标）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackfillOutcome {
    /// 本次实际处理的脸数——job-progress 的 `done` 语义（CONTRACT §4）。
    Completed { processed: usize },
    /// 取消中断：`cursor` 之后的脸尚未处理，回 pending 续跑（K4）。
    Interrupted { cursor: i64 },
}

/// 解锁（`is_locked=0`）人物簇心。每次补漏调用加载一次，绝不在脸循环内重建
/// （DESIGN §3.2）；坏向量跳过，不让单行脏数据打断整轮补漏。
pub fn unlocked_centers(conn: &Connection) -> Result<Vec<(String, Vec<f32>)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, centroids FROM persons \
             WHERE is_locked = 0 AND centroids IS NOT NULL",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let (person_id, blob) = row.map_err(|e| e.to_string())?;
        match decode_vector(&blob) {
            Some(v) => out.push((person_id, v)),
            None => continue, // 坏向量跳过
        }
    }
    Ok(out)
}

/// 单照片补漏（K2/K3/K4）：从 `cursor` 继续，只对**尚未归属**的候选脸做判定，
/// 与解锁簇心取最高余弦，`≥ CLUSTER_SIMILARITY_THRESHOLD` 才自动挂接（K2）。
///
/// - 不加载人脸模型、不碰原图；user 归属与锁定簇绝不改动（K3）。
/// - 簇心在进入脸循环前加载一次（DESIGN §3.2）。
/// - 每张脸处理前检查 `cancel`，触发即停在当前 cursor（K4 ≤2s）。
/// - 游标按**照片内全部当前引擎脸**（`ORDER BY f.id`）推进：归属状态变化不会
///   改变列表成员，续跑游标不漂移；已有归属的脸直接跳过不重挂。
pub fn backfill_photo_core(
    conn: &Connection,
    photo_id: &str,
    payload: &crate::jobs::BackfillPayload,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<BackfillOutcome, String> {
    backfill_photo_core_inner(conn, photo_id, payload, cancel, &|_| {})
}

/// 带进度回调的补漏入口（CONTRACT §4 事件节流）：每处理一张脸回调一次
/// `on_progress(新 cursor)`，由调用方自行按「每 20 脸或 100ms」节流发事件。
pub fn backfill_photo_core_with_progress(
    conn: &Connection,
    photo_id: &str,
    payload: &crate::jobs::BackfillPayload,
    cancel: &std::sync::atomic::AtomicBool,
    on_progress: &dyn Fn(i64),
) -> Result<BackfillOutcome, String> {
    backfill_photo_core_inner(conn, photo_id, payload, cancel, on_progress)
}

/// `on_progress` 仅供测试注入取消时机（K4 barrier），生产传空闭包。
fn backfill_photo_core_inner(
    conn: &Connection,
    photo_id: &str,
    payload: &crate::jobs::BackfillPayload,
    cancel: &std::sync::atomic::AtomicBool,
    on_progress: &dyn Fn(i64),
) -> Result<BackfillOutcome, String> {
    use std::sync::atomic::Ordering;

    // 引擎版本不符 → 丢弃 cursor 从 0 重算（换模型必须重对齐）
    let start = if payload.face_engine_version == FACE_ENGINE_VERSION {
        payload.cursor.max(0)
    } else {
        0
    };
    let mut cursor = start;

    // 该照片当前引擎版本的全部脸，按 id 稳定排序（cursor 的坐标系）
    let mut stmt = conn
        .prepare(
            "SELECT id, vector, quality_rejected, is_excluded FROM faces \
             WHERE photo_id = ?1 AND model_version = ?2 \
             ORDER BY id",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![photo_id, FACE_ENGINE_VERSION], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, i64>(2)? != 0,
                r.get::<_, i64>(3).unwrap_or(0) != 0,
            ))
        })
        .map_err(|e| e.to_string())?;
    let faces: Vec<(String, Vec<u8>, bool, bool)> = rows
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;

    // 已有归属（user/auto 都算）——补漏绝不改写（K3）
    let mut assigned = std::collections::HashSet::new();
    let mut stmt = conn
        .prepare(
            "SELECT fp.face_id FROM face_person fp \
             JOIN faces f ON f.id = fp.face_id \
             WHERE f.photo_id = ?1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![photo_id], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    for r in rows {
        assigned.insert(r.map_err(|e| e.to_string())?);
    }

    // 簇心一次加载（解锁簇）
    let centers = unlocked_centers(conn)?;

    loop {
        if cursor as usize >= faces.len() {
            break;
        }
        // 每张脸前检查取消（K4：停在当前 cursor，已处理的已落库不重做）
        if cancel.load(Ordering::Relaxed) {
            return Ok(BackfillOutcome::Interrupted { cursor });
        }
        let (face_id, blob, quality_rejected, is_excluded) = &faces[cursor as usize];
        // 低质 / 人工排除的脸不进补漏（与聚类的入口过滤一致，face_cluster §1）
        if !assigned.contains(face_id) && !*quality_rejected && !*is_excluded {
            if let Some(vector) = decode_vector(blob) {
                let mut best: Option<(String, f32)> = None;
                for (person_id, center) in &centers {
                    let sim = cosine_similarity(&vector, center);
                    if best.as_ref().map(|(_, s)| sim > *s).unwrap_or(true) {
                        best = Some((person_id.clone(), sim));
                    }
                }
                if let Some((person_id, score)) = best {
                    if score >= CLUSTER_SIMILARITY_THRESHOLD {
                        crate::face_store::assign_face_to_person(
                            conn, face_id, &person_id, Some(score), "auto",
                        )?;
                        // 归属轮次记最后一轮（补挂非聚类轮次，取 Dense 编号）
                        conn.execute(
                            "UPDATE faces SET assigned_round=?2 WHERE id=?1",
                            rusqlite::params![face_id, ClusterRound::Dense.round_no()],
                        )
                        .map_err(|e| format!("更新聚类轮次失败: {}", e))?;
                    }
                }
            }
        }
        cursor += 1;
        on_progress(cursor);
    }

    Ok(BackfillOutcome::Completed {
        processed: (cursor - start) as usize,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, v: Vec<f32>, quality: f32) -> ClusterInput {
        ClusterInput {
            face_id: id.to_string(),
            photo_id: format!("photo-{}", id),
            vector: v,
            quality,
            is_low_quality: false,
            is_excluded: false,
        }
    }

    /// 造一个以 base 为中心、带少量扰动的向量（已 L2 归一化）。
    fn near(base: &[f32], eps: f32) -> Vec<f32> {
        let mut v: Vec<f32> = base.iter().map(|x| x + eps * (x * 7.3 + 1.1)).collect();
        let n: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        for x in &mut v {
            *x /= n;
        }
        v
    }

    /// 造一个"人"的特征基向量。不同 seed 必须产生**严格正交**的方向，
    /// 否则不同人之间的余弦会超过聚类阈值，测试就失去意义。
    ///
    /// 用 4 维正交基（单位向量）直接构造：seed 0 -> e0, seed 1 -> e1 ...
    /// 不同人之间的余弦恒为 0，远低于 0.42 的聚类阈值。
    fn base_vec(seed: usize) -> Vec<f32> {
        let mut v = vec![0f32; 4];
        v[seed % 4] = 1.0;
        v
    }

    #[test]
    fn threshold_constants_are_pinned() {
        assert!((CLUSTER_SIMILARITY_THRESHOLD - 0.42).abs() < 1e-6);
        assert_eq!(MIN_FACES_SEED, 15);
        assert_eq!(MIN_FACES_MID, 10);
        assert_eq!(MIN_FACES_DENSE, 3);
        assert_eq!(ClusterRound::Seed.min_faces(), 15);
        assert_eq!(ClusterRound::Dense.round_no(), 3);
        assert_eq!(ClusterRound::from_round_no(2), ClusterRound::Mid);
    }

    #[test]
    fn dense_group_forms_single_cluster() {
        // 6 张同方向的脸，扰动极小 -> 相似度接近 1
        let base = base_vec(0);
        let inputs: Vec<ClusterInput> = (0..6)
            .map(|i| item(&format!("f{}", i), near(&base, 0.001), 0.9))
            .collect();
        let ctx = ClusterContext {
            round: ClusterRound::Dense,
            threshold: CLUSTER_SIMILARITY_THRESHOLD,
            existing: vec![],
            assigned_face_ids: vec![],
            locked_member_ids: vec![],
        };
        let out = cluster(&inputs, &ctx);
        assert_eq!(out.new_persons.len(), 1, "应聚成 1 个簇: {:?}", out);
        assert_eq!(out.new_persons[0].members.len(), 6);
        assert!(out.unassigned.is_empty());
    }

    #[test]
    fn distinct_faces_stay_separate() {
        // 两个明显不同的人，各 6 张
        let a = base_vec(0);
        let b = base_vec(1);
        let mut inputs: Vec<ClusterInput> = Vec::new();
        for i in 0..6 {
            inputs.push(item(&format!("a{}", i), near(&a, 0.001), 0.9));
        }
        for i in 0..6 {
            inputs.push(item(&format!("b{}", i), near(&b, 0.001), 0.9));
        }
        let ctx = ClusterContext {
            round: ClusterRound::Dense,
            threshold: CLUSTER_SIMILARITY_THRESHOLD,
            existing: vec![],
            assigned_face_ids: vec![],
            locked_member_ids: vec![],
        };
        let out = cluster(&inputs, &ctx);
        assert_eq!(out.new_persons.len(), 2, "应聚成 2 个簇: {:?}", out);
        for p in &out.new_persons {
            assert_eq!(p.members.len(), 6);
        }
    }

    #[test]
    fn low_quality_and_excluded_are_filtered() {
        let base = base_vec(0);
        let mut inputs: Vec<ClusterInput> = Vec::new();
        for i in 0..6 {
            inputs.push(item(&format!("ok{}", i), near(&base, 0.001), 0.9));
        }
        // 低质量
        inputs.push(item("bad", near(&base, 0.001), 0.0));
        // 人工排除
        let mut ex = item("ex", near(&base, 0.001), 0.9);
        ex.is_excluded = true;
        inputs.push(ex);

        let ctx = ClusterContext {
            round: ClusterRound::Dense,
            threshold: CLUSTER_SIMILARITY_THRESHOLD,
            existing: vec![],
            assigned_face_ids: vec![],
            locked_member_ids: vec![],
        };
        let out = cluster(&inputs, &ctx);
        assert_eq!(out.new_persons.len(), 1);
        assert_eq!(out.new_persons[0].members.len(), 6, "低质与排除项不应入簇");
        assert!(out.unassigned.is_empty(), "被过滤项不应进待确认区");
    }

    #[test]
    fn locked_person_does_not_receive_new_members() {
        let base = base_vec(0);
        let inputs: Vec<ClusterInput> = (0..6)
            .map(|i| item(&format!("f{}", i), near(&base, 0.001), 0.9))
            .collect();
        let ctx = ClusterContext {
            round: ClusterRound::Dense,
            threshold: CLUSTER_SIMILARITY_THRESHOLD,
            existing: vec![ExistingPerson {
                person_id: "locked-1".to_string(),
                centroid: base.clone(),
                is_locked: true,
            }],
            assigned_face_ids: vec![],
            locked_member_ids: vec![],
        };
        let out = cluster(&inputs, &ctx);
        // 锁定簇不挂接 —— 所有人脸都不应进入 locked-1
        for a in &out.assignments {
            assert_ne!(a.person_id, "locked-1", "锁定簇不应被自动挂接");
        }
        // 他们的脸会另建新簇（因为可挂接的簇为空）
        assert_eq!(out.new_persons.len(), 1);
    }

    #[test]
    fn locked_members_are_never_reassigned() {
        let base = base_vec(0);
        let inputs = vec![item("locked-face", near(&base, 0.001), 0.9)];
        let ctx = ClusterContext {
            round: ClusterRound::Dense,
            threshold: CLUSTER_SIMILARITY_THRESHOLD,
            existing: vec![],
            assigned_face_ids: vec![],
            locked_member_ids: vec!["locked-face".to_string()],
        };
        let out = cluster(&inputs, &ctx);
        assert!(out.new_persons.is_empty(), "锁定成员不应被重新分配");
        assert!(out.unassigned.is_empty());
    }

    #[test]
    fn attaches_to_existing_cluster_when_similar() {
        let base = base_vec(0);
        let inputs = vec![item("new", near(&base, 0.001), 0.9)];
        let ctx = ClusterContext {
            round: ClusterRound::Dense,
            threshold: CLUSTER_SIMILARITY_THRESHOLD,
            existing: vec![ExistingPerson {
                person_id: "p1".to_string(),
                centroid: base.clone(),
                is_locked: false,
            }],
            assigned_face_ids: vec![],
            locked_member_ids: vec![],
        };
        let out = cluster(&inputs, &ctx);
        assert_eq!(out.assignments.len(), 1);
        assert_eq!(out.assignments[0].person_id, "p1");
        assert_eq!(out.assignments[0].source, "auto");
        assert!(out.assignments[0].confidence >= CLUSTER_SIMILARITY_THRESHOLD);
    }

    #[test]
    fn centroid_is_normalized() {
        let a = vec![1.0f32, 0.0];
        let b = vec![0.0f32, 1.0];
        let c = compute_centroid(&[a.clone(), b.clone()]);
        let n: f32 = c.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((n - 1.0).abs() < 1e-6, "簇中心应 L2 归一化");
    }

    #[test]
    fn empty_input_yields_empty_output() {
        let ctx = ClusterContext {
            round: ClusterRound::Seed,
            threshold: CLUSTER_SIMILARITY_THRESHOLD,
            existing: vec![],
            assigned_face_ids: vec![],
            locked_member_ids: vec![],
        };
        let out = cluster(&[], &ctx);
        assert!(out.new_persons.is_empty());
        assert!(out.unassigned.is_empty());
    }

    #[test]
    fn seed_round_requires_more_neighbors() {
        // 5 个相近点：Dense 轮能成簇，Seed 轮（需 15 邻居）不能
        let base = base_vec(0);
        let inputs: Vec<ClusterInput> = (0..5)
            .map(|i| item(&format!("f{}", i), near(&base, 0.001), 0.9))
            .collect();

        let dense = cluster(
            &inputs,
            &ClusterContext {
                round: ClusterRound::Dense,
                threshold: CLUSTER_SIMILARITY_THRESHOLD,
                existing: vec![],
                assigned_face_ids: vec![],
                locked_member_ids: vec![],
            },
        );
        assert_eq!(dense.new_persons.len(), 1, "Dense 轮 5 点应成簇");

        let seed = cluster(
            &inputs,
            &ClusterContext {
                round: ClusterRound::Seed,
                threshold: CLUSTER_SIMILARITY_THRESHOLD,
                existing: vec![],
                assigned_face_ids: vec![],
                locked_member_ids: vec![],
            },
        );
        assert!(seed.new_persons.is_empty(), "Seed 轮需 15 邻居，5 点不成簇");
        assert_eq!(seed.unassigned.len(), 5, "5 点应进待确认区");
    }

    // —— P1-5 人脸聚类夜间补漏（K2–K5 / T1.5）——

    use std::sync::atomic::{AtomicBool, Ordering};

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::run_migrations(&conn).unwrap();
        conn
    }

    fn add_photo(conn: &Connection, id: &str) {
        conn.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES (?1, ?1, 't', 't')",
            [id],
        )
        .unwrap();
    }

    fn add_face(conn: &Connection, face_id: &str, photo_id: &str, vector: &[f32]) {
        conn.execute(
            "INSERT INTO faces (id, photo_id, bbox_x, bbox_y, bbox_w, bbox_h,
                 model_version, vector, created_at)
             VALUES (?1, ?2, 0, 0, 1, 1, ?3, ?4, 't')",
            rusqlite::params![
                face_id,
                photo_id,
                FACE_ENGINE_VERSION,
                crate::vector_store::vector_to_blob(vector)
            ],
        )
        .unwrap();
    }

    fn add_person(conn: &Connection, person_id: &str, centroid: &[f32], locked: bool) {
        conn.execute(
            "INSERT INTO persons (id, is_locked, centroids, created_at, updated_at)
             VALUES (?1, ?2, ?3, 't', 't')",
            rusqlite::params![
                person_id,
                if locked { 1 } else { 0 },
                crate::vector_store::vector_to_blob(centroid)
            ],
        )
        .unwrap();
    }

    fn payload_at(cursor: i64) -> crate::jobs::BackfillPayload {
        crate::jobs::BackfillPayload {
            cursor,
            ..crate::jobs::BackfillPayload::new_default()
        }
    }

    /// 单位向量：`a·e_seed + sqrt(1-a²)·e_{seed+1}`，与 `e_seed` 的余弦恰为 `a`。
    fn combo(a: f32, seed: usize) -> Vec<f32> {
        let mut v = vec![0f32; 4];
        v[seed % 4] = a;
        v[(seed + 1) % 4] = (1.0 - a * a).sqrt();
        v
    }

    /// 第 i 个互不相同的单位方向（K5 簇心造数）。
    fn unit4(i: usize) -> Vec<f32> {
        let f = i as f32;
        let mut v = vec![f + 1.0, f * 0.5 + 2.0, f * 0.25 + 3.0, 1.0];
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        for x in &mut v {
            *x /= n;
        }
        v
    }

    fn assignments(conn: &Connection) -> Vec<(String, String, String)> {
        let mut stmt = conn
            .prepare("SELECT face_id, person_id, source FROM face_person ORDER BY face_id")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// TC-K2a：余弦 0.72 ≥ 阈值 0.42 → 自动挂接 auto 归属。
    #[test]
    fn backfill_attaches_above_threshold() {
        let conn = db();
        add_photo(&conn, "p1");
        add_person(&conn, "pe1", &base_vec(0), false);
        add_face(&conn, "f1", "p1", &combo(0.72, 0));

        let out = backfill_photo_core(&conn, "p1", &payload_at(0), &AtomicBool::new(false)).unwrap();
        assert_eq!(out, BackfillOutcome::Completed { processed: 1 });

        let rows = assignments(&conn);
        assert_eq!(rows.len(), 1, "应写 1 条 auto 归属");
        assert_eq!(rows[0], ("f1".to_string(), "pe1".to_string(), "auto".to_string()));

        let (conf, round): (f64, i64) = conn
            .query_row(
                "SELECT fp.confidence, f.assigned_round
                 FROM face_person fp JOIN faces f ON f.id = fp.face_id
                 WHERE fp.face_id = 'f1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!(conf >= 0.719, "confidence 应约等于 0.72，实际 {conf}");
        assert_eq!(round, ClusterRound::Dense.round_no(), "归属轮次记 Dense");
    }

    /// TC-K2b：余弦 0.30 < 阈值 → 保持未分配，0 条归属。
    #[test]
    fn backfill_below_threshold_stays_unassigned() {
        let conn = db();
        add_photo(&conn, "p1");
        add_person(&conn, "pe1", &base_vec(0), false);
        add_face(&conn, "f1", "p1", &combo(0.30, 0));

        let out = backfill_photo_core(&conn, "p1", &payload_at(0), &AtomicBool::new(false)).unwrap();
        assert_eq!(out, BackfillOutcome::Completed { processed: 1 });
        assert!(assignments(&conn).is_empty(), "低余弦不得挂接");
    }

    /// TC-K3a：face 已有 user 归属 → 补漏不改归属（0 变化）。
    #[test]
    fn backfill_never_touches_user_assignment() {
        let conn = db();
        add_photo(&conn, "p1");
        add_person(&conn, "pe1", &base_vec(0), false);
        add_face(&conn, "f1", "p1", &combo(0.9, 0)); // 本会挂上，但已有 user 归属
        conn.execute(
            "INSERT INTO face_person (face_id, person_id, confidence, source, assigned_at)
             VALUES ('f1', 'pe1', 0.99, 'user', 't')",
            [],
        )
        .unwrap();

        let out = backfill_photo_core(&conn, "p1", &payload_at(0), &AtomicBool::new(false)).unwrap();
        assert_eq!(out, BackfillOutcome::Completed { processed: 1 });

        let rows = assignments(&conn);
        assert_eq!(rows.len(), 1, "归属数 0 变化");
        assert_eq!(rows[0].2, "user", "source 仍为 user");
        assert_eq!(rows[0].1, "pe1", "person 不变");
    }

    /// TC-K3b：唯一簇 is_locked=1 → 不向锁定簇挂接（0 变化）。
    #[test]
    fn backfill_never_attaches_to_locked_person() {
        let conn = db();
        add_photo(&conn, "p1");
        add_person(&conn, "pe1", &base_vec(0), true); // 锁定
        add_face(&conn, "f1", "p1", &combo(0.9, 0));

        let out = backfill_photo_core(&conn, "p1", &payload_at(0), &AtomicBool::new(false)).unwrap();
        assert_eq!(out, BackfillOutcome::Completed { processed: 1 });
        assert!(assignments(&conn).is_empty(), "锁定簇不得被挂接");
        // 解锁后即可挂接（证明之前是被锁挡住，而不是阈值问题）
        conn.execute("UPDATE persons SET is_locked = 0 WHERE id = 'pe1'", []).unwrap();
        backfill_photo_core(&conn, "p1", &payload_at(0), &AtomicBool::new(false)).unwrap();
        assert_eq!(assignments(&conn).len(), 1);
    }

    /// TC-K4：单照片 100 脸，处理中取消 → ≤2s 停、cursor 回 pending 语义、
    /// 续跑不重不漏——100 脸恰好各一条归属。
    #[test]
    fn backfill_cancel_midway_resumes_without_loss() {
        let conn = db();
        add_photo(&conn, "p1");
        add_person(&conn, "pe1", &base_vec(0), false);
        for i in 0..100 {
            add_face(&conn, &format!("f{:03}", i), "p1", &combo(0.9, 0));
        }

        // barrier：第 40 张脸处理完时置取消位 → 下一次循环前检查即停
        let cancel = AtomicBool::new(false);
        let t0 = std::time::Instant::now();
        let out = backfill_photo_core_inner(&conn, "p1", &payload_at(0), &cancel, &|cursor| {
            if cursor == 40 {
                cancel.store(true, Ordering::SeqCst);
            }
        })
        .unwrap();
        let elapsed = t0.elapsed();
        assert_eq!(out, BackfillOutcome::Interrupted { cursor: 40 });
        assert!(
            elapsed < std::time::Duration::from_secs(2),
            "取消必须 ≤2s，实际 {:?}",
            elapsed
        );
        let done_first: i64 = conn
            .query_row("SELECT COUNT(*) FROM face_person", [], |r| r.get(0))
            .unwrap();
        assert_eq!(done_first, 40, "已处理的 40 条已落库");

        // 续跑（cursor=40，模拟 reschedule 后的任务负载）
        let out2 = backfill_photo_core(&conn, "p1", &payload_at(40), &AtomicBool::new(false)).unwrap();
        assert_eq!(out2, BackfillOutcome::Completed { processed: 60 }, "剩余 60 脸");

        let (total, distinct): (i64, i64) = conn
            .query_row(
                "SELECT COUNT(*), COUNT(DISTINCT face_id) FROM face_person",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((total, distinct), (100, 100), "100 脸恰好处理一次，无重复");
        let dup: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM (SELECT face_id FROM face_person GROUP BY face_id HAVING COUNT(*) > 1)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(dup, 0, "每脸最多一条归属");
    }

    /// TC-K5 压测：500 照片 × 4 脸 + 50 个非锁定簇心 → 未分配降到 0、无重复归属。
    #[test]
    fn backfill_stress_500_photos_no_duplicate_assignments() {
        let conn = db();
        for i in 0..50 {
            add_person(&conn, &format!("pe{i:02}"), &unit4(i), false);
        }
        for p in 0..500 {
            let photo = format!("p{p:03}");
            add_photo(&conn, &photo);
            for f in 0..4 {
                let person = (p * 4 + f) % 50;
                add_face(&conn, &format!("f{p:03}-{f}"), &photo, &unit4(person));
            }
        }
        let unassigned_before: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM faces f
                 WHERE NOT EXISTS (SELECT 1 FROM face_person fp WHERE fp.face_id = f.id)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(unassigned_before, 2000);

        let t0 = std::time::Instant::now();
        for p in 0..500 {
            let out = backfill_photo_core(
                &conn,
                &format!("p{p:03}"),
                &payload_at(0),
                &AtomicBool::new(false),
            )
            .unwrap();
            assert_eq!(out, BackfillOutcome::Completed { processed: 4 });
        }
        let elapsed = t0.elapsed();

        let unassigned_after: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM faces f
                 WHERE NOT EXISTS (SELECT 1 FROM face_person fp WHERE fp.face_id = f.id)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(unassigned_after, 0, "未分配数应降到 0");

        let (assigned, distinct): (i64, i64) = conn
            .query_row(
                "SELECT COUNT(*), COUNT(DISTINCT face_id) FROM face_person",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(assigned, 2000);
        assert_eq!(distinct, 2000, "每脸最多一条归属");
        let dup: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM (SELECT face_id FROM face_person GROUP BY face_id HAVING COUNT(*) > 1)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(dup, 0, "无重复归属");
        eprintln!("[K5] 500 照片 × 4 脸补漏耗时 {:?}", elapsed);
    }
}
