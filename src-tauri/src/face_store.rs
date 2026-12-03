//! 人脸存储层：faces / persons / face_person 三表的读写。
//!
//! Schema 见 `migrations/0001_init.sql`（阶段 0 已建，25 张表之一组）：
//! - `faces`：人脸检测记录（bbox + 质量分 + 特征向量 + 聚类轮次）
//! - `persons`：人物簇（可命名、可锁定、可隐藏）
//! - `face_person`：人脸到人物的归属（多对多，支持人工修正 source='user'）
//!
//! 红线（AGENTS.md）：
//! - 人脸是**高敏感隐私数据**：向量入库但绝不写进日志/崩溃报告。
//! - 人工修正（source='user'）优先于算法结果（source='auto'）：
//!   重整聚类时**绝不自动改动**用户已确认的归属与已锁定的簇。
//! - `model_version` 随特征一起存，换模型即失效旧特征。

use rusqlite::Connection;
use std::collections::HashMap;

/// 一条 faces 记录。
#[derive(Debug, Clone)]
pub struct FaceRecord {
    pub face_id: String,
    pub photo_id: String,
    pub bbox_x: f32,
    pub bbox_y: f32,
    pub bbox_w: f32,
    pub bbox_h: f32,
    pub quality: Option<f32>,
    pub blur_score: Option<f32>,
    pub noise_score: Option<f32>,
    /// FIQA 判定为低质量（模糊 / 噪声过重 / 过小）—— 此类人脸不参与聚类。
    pub quality_rejected: bool,
    pub model_version: String,
    pub vector: Vec<f32>,
    pub is_excluded: bool,
    pub assigned_round: i64,
}

/// 一个人物簇。
#[derive(Debug, Clone)]
pub struct PersonRecord {
    pub person_id: String,
    pub display_name: Option<String>,
    pub is_locked: bool,
    pub is_hidden: bool,
    pub centroid: Option<Vec<f32>>,
    pub cover_photo_id: Option<String>,
}

/// 人脸到人物的归属记录。
#[derive(Debug, Clone)]
pub struct FacePersonRecord {
    pub face_id: String,
    pub person_id: String,
    pub confidence: Option<f32>,
    pub source: String,
}

/// 人物簇成员（前端人工修正用）。
///
/// 相比 `PersonWithMembers.member_photo_ids`（照片粒度），
/// 这里保留**人脸粒度**：`face_id` 是「改归属 / 排除」的最小操作单元
/// —— 一张照片可能有多张脸，只按 photo_id 操作会误伤同图的其他脸。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FaceMember {
    pub face_id: String,
    pub photo_id: String,
    pub quality: Option<f32>,
    pub blur_score: Option<f32>,
    pub noise_score: Option<f32>,
    pub is_excluded: bool,
    /// 归属来源：`auto`（算法）或 `user`（人工修正）。
    /// `user` 的归属在重整聚类时不会被自动改动。
    pub source: String,
}

/// 人物簇及其成员（供前端展示）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonWithMembers {
    pub person_id: String,
    pub display_name: Option<String>,
    pub is_locked: bool,
    pub is_hidden: bool,
    pub face_count: i64,
    pub cover_photo_id: Option<String>,
    pub member_photo_ids: Vec<String>,
    /// 人脸粒度的成员明细。
    pub members: Vec<FaceMember>,
}

/// 人物簇列表 + 未分配人脸（前端人物相册一次性取全）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FaceAlbum {
    pub persons: Vec<PersonWithMembers>,
    /// 未归入任何人物簇的人脸（供人工归类）。
    pub unassigned: Vec<FaceMember>,
    /// 人脸总数（含已排除）。
    pub face_total: i64,
}

/// 人脸特征写入（覆盖同一 photo_id + model_version 下的旧记录）。
///
/// 同一张照片可能检测到多张人脸，故主键用 face_id（ULID），
/// 而 photo_id 上有索引以便按照片反查。
pub fn upsert_face(
    conn: &Connection,
    face: &FaceRecord,
) -> Result<(), String> {
    let blob = crate::vector_store::vector_to_blob(&face.vector);
    conn.execute(
        "INSERT INTO faces (id, photo_id, bbox_x, bbox_y, bbox_w, bbox_h, \
             quality, blur_score, noise_score, quality_rejected, model_version, vector, is_excluded, assigned_round, created_at) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15) \
         ON CONFLICT(id) DO UPDATE SET \
             photo_id=excluded.photo_id, bbox_x=excluded.bbox_x, bbox_y=excluded.bbox_y, \
             bbox_w=excluded.bbox_w, bbox_h=excluded.bbox_h, quality=excluded.quality, \
             blur_score=excluded.blur_score, noise_score=excluded.noise_score, \
             quality_rejected=excluded.quality_rejected, \
             model_version=excluded.model_version, vector=excluded.vector, \
             is_excluded=excluded.is_excluded, assigned_round=excluded.assigned_round",
        rusqlite::params![
            face.face_id,
            face.photo_id,
            face.bbox_x,
            face.bbox_y,
            face.bbox_w,
            face.bbox_h,
            face.quality,
            face.blur_score,
            face.noise_score,
            if face.quality_rejected { 1 } else { 0 },
            face.model_version,
            blob,
            if face.is_excluded { 1 } else { 0 },
            face.assigned_round,
            chrono::Utc::now().to_rfc3339(),
        ],
    )
    .map_err(|e| format!("写入 face 记录失败: {}", e))?;
    Ok(())
}

/// 读取指定模型版本的所有人脸记录。
pub fn load_faces(
    conn: &Connection,
    model_version: &str,
) -> Result<Vec<FaceRecord>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, photo_id, bbox_x, bbox_y, bbox_w, bbox_h, quality, blur_score, \
                    noise_score, quality_rejected, model_version, vector, is_excluded, assigned_round \
             FROM faces WHERE model_version=?1 ORDER BY id",
        )
        .map_err(|e| format!("查询 faces 失败: {}", e))?;
    let rows = stmt
        .query_map([model_version], |row| {
            let id: String = row.get(0)?;
            let photo_id: String = row.get(1)?;
            let bbox_x: f32 = row.get(2)?;
            let bbox_y: f32 = row.get(3)?;
            let bbox_w: f32 = row.get(4)?;
            let bbox_h: f32 = row.get(5)?;
            let quality: Option<f32> = row.get(6)?;
            let blur_score: Option<f32> = row.get(7)?;
            let noise_score: Option<f32> = row.get(8)?;
            let quality_rejected: i64 = row.get(9)?;
            let mv: String = row.get(10)?;
            let blob: Vec<u8> = row.get(11)?;
            let is_excluded: i64 = row.get(12)?;
            let assigned_round: i64 = row.get(13)?;
            Ok((
                id,
                photo_id,
                bbox_x,
                bbox_y,
                bbox_w,
                bbox_h,
                quality,
                blur_score,
                noise_score,
                quality_rejected,
                mv,
                blob,
                is_excluded,
                assigned_round,
            ))
        })
        .map_err(|e| format!("读取 faces 失败: {}", e))?;

    let mut out = Vec::new();
    for row in rows {
        let (id, photo_id, bbox_x, bbox_y, bbox_w, bbox_h, quality, blur_score, noise_score, quality_rejected, mv, blob, is_excluded, assigned_round) =
            row.map_err(|e| format!("解析 face 记录失败: {}", e))?;
        if blob.len() % 4 != 0 {
            return Err(format!("人脸向量 BLOB 长度非法: {}", blob.len()));
        }
        let vector: Vec<f32> = blob
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        out.push(FaceRecord {
            face_id: id,
            photo_id,
            bbox_x,
            bbox_y,
            bbox_w,
            bbox_h,
            quality,
            blur_score,
            noise_score,
            quality_rejected: quality_rejected != 0,
            model_version: mv,
            vector,
            is_excluded: is_excluded != 0,
            assigned_round,
        });
    }
    Ok(out)
}

/// 统计已索引的人脸数量。
pub fn count_faces(conn: &Connection, model_version: &str) -> Result<i64, String> {
    conn.query_row(
        "SELECT COUNT(*) FROM faces WHERE model_version=?1",
        [model_version],
        |r| r.get(0),
    )
    .map_err(|e| format!("统计 faces 失败: {}", e))
}

/// 删除某张照片在指定模型版本下的全部人脸记录（重新识别前清理）。
pub fn delete_faces_for_photo(
    conn: &Connection,
    photo_id: &str,
    model_version: &str,
) -> Result<usize, String> {
    let n = conn
        .execute(
            "DELETE FROM faces WHERE photo_id=?1 AND model_version=?2",
            rusqlite::params![photo_id, model_version],
        )
        .map_err(|e| format!("清理旧人脸记录失败: {}", e))?;
    Ok(n)
}

/// 读取所有人物簇。
pub fn load_persons(conn: &Connection) -> Result<Vec<PersonRecord>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, display_name, is_locked, is_hidden, centroids, cover_photo_id \
             FROM persons ORDER BY created_at",
        )
        .map_err(|e| format!("查询 persons 失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            let id: String = row.get(0)?;
            let display_name: Option<String> = row.get(1)?;
            let is_locked: i64 = row.get(2)?;
            let is_hidden: i64 = row.get(3)?;
            let centroids: Option<Vec<u8>> = row.get(4)?;
            let cover_photo_id: Option<String> = row.get(5)?;
            Ok((
                id,
                display_name,
                is_locked,
                is_hidden,
                centroids,
                cover_photo_id,
            ))
        })
        .map_err(|e| format!("读取 persons 失败: {}", e))?;

    let mut out = Vec::new();
    for row in rows {
        let (id, display_name, is_locked, is_hidden, centroids, cover_photo_id) =
            row.map_err(|e| format!("解析 person 记录失败: {}", e))?;
        let centroid = centroids.map(|blob| {
            blob.chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect::<Vec<f32>>()
        });
        out.push(PersonRecord {
            person_id: id,
            display_name,
            is_locked: is_locked != 0,
            is_hidden: is_hidden != 0,
            centroid,
            cover_photo_id,
        });
    }
    Ok(out)
}

/// 创建一个新的人物簇。
pub fn create_person(
    conn: &Connection,
    person_id: &str,
    display_name: Option<&str>,
    centroid: &[f32],
    cover_photo_id: Option<&str>,
) -> Result<(), String> {
    let blob = if centroid.is_empty() {
        Vec::new()
    } else {
        crate::vector_store::vector_to_blob(centroid)
    };
    conn.execute(
        "INSERT INTO persons (id, display_name, is_locked, is_hidden, centroids, cover_photo_id, created_at, updated_at) \
         VALUES (?1,?2,0,0,?3,?4,?5,?5)",
        rusqlite::params![
            person_id,
            display_name,
            blob,
            cover_photo_id,
            chrono::Utc::now().to_rfc3339(),
        ],
    )
    .map_err(|e| format!("创建人物簇失败: {}", e))?;
    Ok(())
}

/// 写入人脸归属（face_person）。
///
/// `source='auto'` 表示算法分配，`source='user'` 表示人工确认。
/// 人工记录用 `ON CONFLICT DO UPDATE` 覆盖同一人脸的 auto 归属。
pub fn assign_face_to_person(
    conn: &Connection,
    face_id: &str,
    person_id: &str,
    confidence: Option<f32>,
    source: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO face_person (face_id, person_id, confidence, source, assigned_at) \
         VALUES (?1,?2,?3,?4,?5) \
         ON CONFLICT(face_id, person_id) DO UPDATE SET \
             confidence=excluded.confidence, source=excluded.source, assigned_at=excluded.assigned_at",
        rusqlite::params![
            face_id,
            person_id,
            confidence,
            source,
            chrono::Utc::now().to_rfc3339()
        ],
    )
    .map_err(|e| format!("写入人脸归属失败: {}", e))?;
    Ok(())
}

/// 更新人脸归属（人工修正）：先清掉该人脸的 auto 归属，再写入新归属。
///
/// 人工修正必须能覆盖算法结果，因此显式删除 source='auto' 的旧记录。
pub fn reassign_face(
    conn: &Connection,
    face_id: &str,
    person_id: &str,
    confidence: Option<f32>,
) -> Result<(), String> {
    conn.execute(
        "DELETE FROM face_person WHERE face_id=?1 AND source='auto'",
        [face_id],
    )
    .map_err(|e| format!("清除自动归属失败: {}", e))?;
    assign_face_to_person(conn, face_id, person_id, confidence, "user")?;
    // 搬走的可能是源簇的最后一张脸 → 源簇变空壳，清掉
    prune_empty_persons(conn)?;
    Ok(())
}

/// 人工修正：把一张人脸**移出**人物簇（回到"未分配"待确认区）。
///
/// 与 `reassign_face` 对称：删掉该人脸的全部归属记录（auto 与 user 都删）。
/// 移出后该人脸不会参与下一次聚类重建（聚类只处理未分配且未被排除的人脸）。
pub fn unassign_face(conn: &Connection, face_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM face_person WHERE face_id=?1", [face_id])
        .map_err(|e| format!("清除人脸归属失败: {}", e))?;
    // 移出的可能是该簇最后一张脸 → 清掉空壳簇
    prune_empty_persons(conn)?;
    Ok(())
}

/// 读取所有归属记录。
pub fn load_assignments(conn: &Connection) -> Result<Vec<FacePersonRecord>, String> {
    let mut stmt = conn
        .prepare("SELECT face_id, person_id, confidence, source FROM face_person")
        .map_err(|e| format!("查询 face_person 失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<f32>>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(|e| format!("读取 face_person 失败: {}", e))?;
    let mut out = Vec::new();
    for row in rows {
        let (face_id, person_id, confidence, source) =
            row.map_err(|e| format!("解析 face_person 失败: {}", e))?;
        out.push(FacePersonRecord {
            face_id,
            person_id,
            confidence,
            source,
        });
    }
    Ok(out)
}

/// 锁定一个人物簇（人工确认后锁定，重整时绝不自动改动）。
pub fn set_person_locked(
    conn: &Connection,
    person_id: &str,
    locked: bool,
) -> Result<(), String> {
    conn.execute(
        "UPDATE persons SET is_locked=?2, updated_at=?3 WHERE id=?1",
        rusqlite::params![person_id, if locked { 1 } else { 0 }, chrono::Utc::now().to_rfc3339()],
    )
    .map_err(|e| format!("更新人物锁定状态失败: {}", e))?;
    Ok(())
}

/// 设置人物簇名称。
pub fn set_person_name(
    conn: &Connection,
    person_id: &str,
    display_name: Option<&str>,
) -> Result<(), String> {
    conn.execute(
        "UPDATE persons SET display_name=?2, updated_at=?3 WHERE id=?1",
        rusqlite::params![person_id, display_name, chrono::Utc::now().to_rfc3339()],
    )
    .map_err(|e| format!("更新人物名称失败: {}", e))?;
    Ok(())
}

/// 排除一张人脸（误检，如画作/雕像），不再参与聚类。
pub fn set_face_excluded(
    conn: &Connection,
    face_id: &str,
    excluded: bool,
) -> Result<(), String> {
    conn.execute(
        "UPDATE faces SET is_excluded=?2 WHERE id=?1",
        rusqlite::params![face_id, if excluded { 1 } else { 0 }],
    )
    .map_err(|e| format!("更新人脸排除状态失败: {}", e))?;
    // 同时清掉它的自动归属，避免出现在人物相册里
    conn.execute(
        "DELETE FROM face_person WHERE face_id=?1 AND source='auto'",
        [face_id],
    )
    .map_err(|e| format!("清除自动归属失败: {}", e))?;
    // 排除的是某簇最后一张脸时，该簇会变成 0 成员的空壳 → 顺手清掉
    prune_empty_persons(conn)?;
    Ok(())
}

/// 列出人物簇及其成员照片（前端人物相册用）。
pub fn list_persons_with_members(
    conn: &Connection,
    model_version: &str,
) -> Result<Vec<PersonWithMembers>, String> {
    Ok(load_face_album(conn, model_version)?.persons)
}

/// 一次性读取人物相册数据：人物簇（含人脸粒度成员）+ 未分配人脸。
///
/// `model_version` 限定当前引擎版本，避免旧模型残留的人脸混进结果。
pub fn load_face_album(
    conn: &Connection,
    model_version: &str,
) -> Result<FaceAlbum, String> {
    // P1-6：人物相册成员必须遵守统一可见性规则 —— 隐藏照片的人脸不出现在相册。
    let visible = crate::dedupe::visible_photo_ids(conn)?;
    let persons = load_persons(conn)?;
    let assignments = load_assignments(conn)?;
    let mut faces = load_faces(conn, model_version)?;
    faces.retain(|f| visible.contains(&f.photo_id));

    // face_id -> FaceRecord
    let face_map: HashMap<String, &FaceRecord> =
        faces.iter().map(|f| (f.face_id.clone(), f)).collect();

    // person_id -> 成员 face_id
    let mut member_map: HashMap<String, Vec<String>> = HashMap::new();
    for a in &assignments {
        member_map
            .entry(a.person_id.clone())
            .or_default()
            .push(a.face_id.clone());
    }
    // face_id -> source（auto / user）
    let source_map: HashMap<String, String> =
        assignments.iter().map(|a| (a.face_id.clone(), a.source.clone())).collect();

    let mut out = Vec::new();
    for p in persons {
        let member_faces = member_map.get(&p.person_id).cloned().unwrap_or_default();
        let mut member_photo_ids: Vec<String> = Vec::new();
        let mut members: Vec<FaceMember> = Vec::new();
        for fid in &member_faces {
            let Some(f) = face_map.get(fid) else { continue };
            if !member_photo_ids.contains(&f.photo_id) {
                member_photo_ids.push(f.photo_id.clone());
            }
            members.push(FaceMember {
                face_id: f.face_id.clone(),
                photo_id: f.photo_id.clone(),
                quality: f.quality,
                blur_score: f.blur_score,
                noise_score: f.noise_score,
                is_excluded: f.is_excluded,
                source: source_map.get(fid).cloned().unwrap_or_else(|| "auto".to_string()),
            });
        }
        // 空壳簇不展示：成员归属已被删光（排除 / 移出），或成员的人脸记录
        // 不属于当前引擎版本（换模型后旧特征失效）。历史库里可能残留这类行。
        if members.is_empty() {
            continue;
        }
        // P1-6：封面指向隐藏照片时回退到首个可见成员，避免相册卡片展示隐藏图。
        let cover = p
            .cover_photo_id
            .filter(|c| visible.contains(c))
            .or_else(|| member_photo_ids.first().cloned());
        out.push(PersonWithMembers {
            person_id: p.person_id.clone(),
            display_name: p.display_name.clone(),
            is_locked: p.is_locked,
            is_hidden: p.is_hidden,
            // 用真实渲染出的成员数，而不是归属行数：后者可能含指向已删人脸的孤儿记录
            face_count: members.len() as i64,
            cover_photo_id: cover,
            member_photo_ids,
            members,
        });
    }
    out.sort_by(|a, b| b.face_count.cmp(&a.face_count));

    // 未分配人脸：有 face 记录但不在任何 face_person 里的
    let assigned_ids: std::collections::HashSet<&String> =
        assignments.iter().map(|a| &a.face_id).collect();
    let mut unassigned: Vec<FaceMember> = faces
        .iter()
        .filter(|f| !assigned_ids.contains(&f.face_id))
        .map(|f| FaceMember {
            face_id: f.face_id.clone(),
            photo_id: f.photo_id.clone(),
            quality: f.quality,
            blur_score: f.blur_score,
            noise_score: f.noise_score,
            is_excluded: f.is_excluded,
            source: "none".to_string(),
        })
        .collect();
    unassigned.sort_by(|a, b| b.quality.unwrap_or(0.0).total_cmp(&a.quality.unwrap_or(0.0)));

    Ok(FaceAlbum {
        face_total: faces.len() as i64,
        persons: out,
        unassigned,
    })
}

/// 统计人物簇数量（只算**有成员**的簇）。
///
/// 不能直接 `COUNT(*) FROM persons`：簇内人脸被逐一排除 / 移出后，
/// `face_person` 的归属记录会被删光，但 `persons` 行还留着（"空壳簇"）。
/// 2026-12-02 实测：7 张误检脸被全部排除后，留下 1 个 0 成员的空壳簇，
/// 状态栏显示"1 个人物簇"而相册里一张都看不到。
pub fn count_persons(conn: &Connection) -> Result<i64, String> {
    conn.query_row(
        "SELECT COUNT(*) FROM persons p WHERE EXISTS \
         (SELECT 1 FROM face_person fp WHERE fp.person_id = p.id)",
        [],
        |r| r.get(0),
    )
    .map_err(|e| format!("统计 persons 失败: {}", e))
}

/// 清理"空壳簇"：没有任何成员归属的 persons 行。
///
/// 归属被删光（排除 / 移出 / 改归属）后，簇本身已无意义：
/// - 状态栏会多算一个簇，相册里却出现 0 张脸的空卡片；
/// - 更糟的是它的中心向量还留在库里，下一轮聚类会拿这个"垃圾中心"
///   继续吸附人脸 —— 被排除的误检簇会反复复活。
pub fn prune_empty_persons(conn: &Connection) -> Result<usize, String> {
    conn.execute(
        "DELETE FROM persons WHERE NOT EXISTS \
         (SELECT 1 FROM face_person fp WHERE fp.person_id = persons.id)",
        [],
    )
    .map_err(|e| format!("清理空人物簇失败: {}", e))
}

/// 统计未分配到任何人物簇的人脸数（待确认区）。
pub fn count_unassigned_faces(conn: &Connection, model_version: &str) -> Result<i64, String> {
    conn.query_row(
        "SELECT COUNT(*) FROM faces f \
         WHERE f.model_version=?1 AND f.is_excluded=0 \
           AND NOT EXISTS (SELECT 1 FROM face_person fp WHERE fp.face_id=f.id)",
        [model_version],
        |r| r.get(0),
    )
    .map_err(|e| format!("统计未分配人脸失败: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 建立阶段 0 迁移里人脸相关的三张表（最小可用集）。
    /// P1-6：补 `photos.dedupe_removed` 列与 `files` 表 —— 人物相册要走统一可见性 SQL。
    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE photos (id TEXT PRIMARY KEY, content_hash TEXT, display_name TEXT, \
                 width INT, height INT, taken_at TEXT, primary_file_id TEXT, updated_at TEXT, created_at TEXT, \
                 dedupe_removed INTEGER NOT NULL DEFAULT 0); \
             CREATE TABLE files ( \
                 id TEXT PRIMARY KEY, \
                 photo_id TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE, \
                 path TEXT NOT NULL UNIQUE, \
                 size_bytes INTEGER NOT NULL, \
                 mtime TEXT NOT NULL, \
                 file_type TEXT NOT NULL, \
                 role TEXT DEFAULT 'primary', \
                 is_missing INTEGER DEFAULT 0, \
                 indexed_at TEXT, \
                 dedupe_removed INTEGER NOT NULL DEFAULT 0); \
             CREATE TABLE faces ( \
                 id TEXT PRIMARY KEY, \
                 photo_id TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE, \
                 bbox_x REAL NOT NULL, bbox_y REAL NOT NULL, bbox_w REAL NOT NULL, bbox_h REAL NOT NULL, \
                 quality REAL, blur_score REAL, noise_score REAL, \
                 quality_rejected INTEGER NOT NULL DEFAULT 0, \
                 model_version TEXT NOT NULL, vector BLOB NOT NULL, \
                 is_excluded INTEGER DEFAULT 0, assigned_round INTEGER DEFAULT 0, created_at TEXT NOT NULL); \
             CREATE INDEX idx_faces_photo ON faces(photo_id); \
             CREATE TABLE persons ( \
                 id TEXT PRIMARY KEY, display_name TEXT, is_locked INTEGER DEFAULT 0, \
                 is_hidden INTEGER DEFAULT 0, centroids BLOB, \
                 cover_photo_id TEXT REFERENCES photos(id) ON DELETE SET NULL, \
                 created_at TEXT NOT NULL, updated_at TEXT NOT NULL); \
             CREATE TABLE face_person ( \
                 face_id TEXT NOT NULL REFERENCES faces(id) ON DELETE CASCADE, \
                 person_id TEXT NOT NULL REFERENCES persons(id) ON DELETE CASCADE, \
                 confidence REAL, source TEXT NOT NULL, assigned_at TEXT NOT NULL, \
                 PRIMARY KEY (face_id, person_id));"
        )
        .unwrap();
        conn
    }

    fn sample_face(id: &str, photo: &str) -> FaceRecord {
        FaceRecord {
            face_id: id.to_string(),
            photo_id: photo.to_string(),
            bbox_x: 10.0,
            bbox_y: 20.0,
            bbox_w: 100.0,
            bbox_h: 120.0,
            quality: Some(0.85),
            blur_score: Some(0.7),
            noise_score: Some(0.2),
            quality_rejected: false,
            model_version: "v1".to_string(),
            vector: vec![0.6, 0.8],
            is_excluded: false,
            assigned_round: 1,
        }
    }

    #[test]
    fn upsert_and_load_faces() {
        let conn = setup();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        upsert_face(&conn, &sample_face("f1", "p1")).unwrap();
        upsert_face(&conn, &sample_face("f2", "p1")).unwrap();
        let faces = load_faces(&conn, "v1").unwrap();
        assert_eq!(faces.len(), 2);
        assert_eq!(faces[0].face_id, "f1");
        assert_eq!(faces[0].vector, vec![0.6, 0.8]);
        assert_eq!(count_faces(&conn, "v1").unwrap(), 2);
    }

    #[test]
    fn upsert_overwrites_same_face_id() {
        let conn = setup();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        upsert_face(&conn, &sample_face("f1", "p1")).unwrap();
        let mut f = sample_face("f1", "p1");
        f.quality = Some(0.2);
        f.vector = vec![1.0, 0.0];
        upsert_face(&conn, &f).unwrap();
        let faces = load_faces(&conn, "v1").unwrap();
        assert_eq!(faces.len(), 1, "同 face_id 应覆盖");
        assert_eq!(faces[0].quality, Some(0.2));
        assert_eq!(faces[0].vector, vec![1.0, 0.0]);
    }

    #[test]
    fn delete_faces_for_photo_removes_all() {
        let conn = setup();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        upsert_face(&conn, &sample_face("f1", "p1")).unwrap();
        upsert_face(&conn, &sample_face("f2", "p1")).unwrap();
        let n = delete_faces_for_photo(&conn, "p1", "v1").unwrap();
        assert_eq!(n, 2);
        assert_eq!(count_faces(&conn, "v1").unwrap(), 0);
    }

    #[test]
    fn person_lifecycle_and_lock() {
        let conn = setup();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        create_person(&conn, "person-1", Some("张三"), &[0.6, 0.8], Some("p1")).unwrap();
        let persons = load_persons(&conn).unwrap();
        assert_eq!(persons.len(), 1);
        assert_eq!(persons[0].display_name.as_deref(), Some("张三"));
        assert!(!persons[0].is_locked);
        assert_eq!(persons[0].centroid.as_ref().unwrap(), &vec![0.6f32, 0.8]);

        set_person_locked(&conn, "person-1", true).unwrap();
        let persons = load_persons(&conn).unwrap();
        assert!(persons[0].is_locked, "锁定状态应持久化");

        set_person_name(&conn, "person-1", Some("李四")).unwrap();
        let persons = load_persons(&conn).unwrap();
        assert_eq!(persons[0].display_name.as_deref(), Some("李四"));
    }

    #[test]
    fn assignment_and_manual_reassign_overrides_auto() {
        let conn = setup();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        upsert_face(&conn, &sample_face("f1", "p1")).unwrap();
        create_person(&conn, "p1", None, &[1.0, 0.0], None).unwrap();
        create_person(&conn, "p2", None, &[0.0, 1.0], None).unwrap();

        assign_face_to_person(&conn, "f1", "p1", Some(0.9), "auto").unwrap();
        let a = load_assignments(&conn).unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].source, "auto");

        // 人工修正：应覆盖 auto 归属
        reassign_face(&conn, "f1", "p2", Some(1.0)).unwrap();
        let a = load_assignments(&conn).unwrap();
        assert_eq!(a.len(), 1, "人工修正后应只剩一条: {:?}", a);
        assert_eq!(a[0].person_id, "p2");
        assert_eq!(a[0].source, "user");
    }

    #[test]
    fn excluded_face_loses_auto_assignment() {
        let conn = setup();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        upsert_face(&conn, &sample_face("f1", "p1")).unwrap();
        create_person(&conn, "p1", None, &[1.0, 0.0], None).unwrap();
        assign_face_to_person(&conn, "f1", "p1", Some(0.9), "auto").unwrap();

        set_face_excluded(&conn, "f1", true).unwrap();
        let a = load_assignments(&conn).unwrap();
        assert!(a.is_empty(), "排除后应清掉自动归属");
        let faces = load_faces(&conn, "v1").unwrap();
        assert!(faces[0].is_excluded);
    }

    #[test]
    fn list_persons_with_members_counts_photos() {
        let conn = setup();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        conn.execute("INSERT INTO photos (id) VALUES ('p2')", []).unwrap();
        upsert_face(&conn, &sample_face("f1", "p1")).unwrap();
        upsert_face(&conn, &sample_face("f2", "p2")).unwrap();
        create_person(&conn, "person-1", Some("A"), &[1.0, 0.0], Some("p1")).unwrap();
        assign_face_to_person(&conn, "f1", "person-1", Some(0.9), "auto").unwrap();
        assign_face_to_person(&conn, "f2", "person-1", Some(0.8), "auto").unwrap();

        let list = list_persons_with_members(&conn, "v1").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].face_count, 2);
        assert_eq!(list[0].member_photo_ids.len(), 2);
        assert_eq!(list[0].display_name.as_deref(), Some("A"));
        // 人脸粒度成员：应有 2 条，且带 face_id 与来源标记
        assert_eq!(list[0].members.len(), 2);
        assert!(list[0].members.iter().all(|m| m.source == "auto"));
    }

    #[test]
    fn album_reports_unassigned_faces() {
        let conn = setup();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        conn.execute("INSERT INTO photos (id) VALUES ('p2')", []).unwrap();
        upsert_face(&conn, &sample_face("f1", "p1")).unwrap();
        upsert_face(&conn, &sample_face("f2", "p2")).unwrap();
        create_person(&conn, "person-1", Some("A"), &[1.0, 0.0], Some("p1")).unwrap();
        assign_face_to_person(&conn, "f1", "person-1", Some(0.9), "auto").unwrap();

        let album = load_face_album(&conn, "v1").unwrap();
        assert_eq!(album.face_total, 2);
        assert_eq!(album.persons.len(), 1);
        // f2 没有归属，应出现在未分配区
        assert_eq!(album.unassigned.len(), 1);
        assert_eq!(album.unassigned[0].face_id, "f2");
        assert_eq!(album.unassigned[0].source, "none");
    }

    /// 前后端字段契约：`list_persons` 命令的 JSON 结构被前端
    /// `src/components/FaceAlbum.vue` 直接消费。**改这里必须同步改前端**，
    /// 否则前端会静默拿到 undefined（vue-tsc 检查不到，运行时才发现）。
    #[test]
    fn album_json_contract_matches_frontend_expectation() {
        let conn = setup();
        conn.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) \
             VALUES ('p1','h1','t','t')",
            [],
        )
        .unwrap();
        upsert_face(&conn, &sample_face("f1", "p1")).unwrap();
        create_person(&conn, "person-1", Some("奥巴马"), &[1.0, 0.0], Some("p1")).unwrap();
        assign_face_to_person(&conn, "f1", "person-1", Some(0.9), "auto").unwrap();

        let v = serde_json::to_value(load_face_album(&conn, "v1").unwrap()).unwrap();

        // 顶层字段
        for key in ["persons", "unassigned", "faceTotal"] {
            assert!(
                v.get(key).is_some(),
                "顶层缺少字段 {}（前端 FaceAlbum.vue 依赖）",
                key
            );
        }

        // 人物簇字段（camelCase，与前端 FaceAlbum.vue 的 TS 接口一致）
        let p = &v["persons"][0];
        for key in [
            "personId",
            "displayName",
            "isLocked",
            "isHidden",
            "faceCount",
            "coverPhotoId",
            "memberPhotoIds",
            "members",
        ] {
            assert!(p.get(key).is_some(), "人物簇缺少字段 {}", key);
        }
        assert_eq!(p["displayName"], "奥巴马");

        // 人脸成员字段
        let m = &p["members"][0];
        for key in [
            "faceId",
            "photoId",
            "quality",
            "blurScore",
            "noiseScore",
            "isExcluded",
            "source",
        ] {
            assert!(m.get(key).is_some(), "人脸成员缺少字段 {}", key);
        }
        assert_eq!(m["source"], "auto");
    }

    #[test]
    fn album_ignores_other_model_versions() {        let conn = setup();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        let mut other = sample_face("f-old", "p1");
        other.model_version = "v0".to_string();
        upsert_face(&conn, &other).unwrap();
        upsert_face(&conn, &sample_face("f-new", "p1")).unwrap();

        let album = load_face_album(&conn, "v1").unwrap();
        assert_eq!(album.face_total, 1);
        assert_eq!(album.unassigned.len(), 1);
        assert_eq!(album.unassigned[0].face_id, "f-new");
    }

    #[test]
    fn unassigned_face_count_is_tracked() {
        let conn = setup();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        upsert_face(&conn, &sample_face("f1", "p1")).unwrap();
        upsert_face(&conn, &sample_face("f2", "p1")).unwrap();
        create_person(&conn, "person-1", None, &[1.0, 0.0], None).unwrap();
        assert_eq!(count_unassigned_faces(&conn, "v1").unwrap(), 2);
        assign_face_to_person(&conn, "f1", "person-1", Some(0.9), "auto").unwrap();
        assert_eq!(count_unassigned_faces(&conn, "v1").unwrap(), 1);
    }

    /// 空壳簇：成员被全部排除后，persons 行必须清掉、计数归零、相册不再展示。
    #[test]
    fn excluding_last_member_prunes_empty_person() {
        let conn = setup();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        upsert_face(&conn, &sample_face("f1", "p1")).unwrap();
        upsert_face(&conn, &sample_face("f2", "p1")).unwrap();
        create_person(&conn, "person-1", None, &[1.0, 0.0], Some("p1")).unwrap();
        assign_face_to_person(&conn, "f1", "person-1", Some(0.9), "auto").unwrap();
        assign_face_to_person(&conn, "f2", "person-1", Some(0.9), "auto").unwrap();
        assert_eq!(count_persons(&conn).unwrap(), 1);

        set_face_excluded(&conn, "f1", true).unwrap();
        assert_eq!(count_persons(&conn).unwrap(), 1, "还剩一张脸，簇不该消失");

        set_face_excluded(&conn, "f2", true).unwrap();
        assert_eq!(
            count_persons(&conn).unwrap(),
            0,
            "最后一张脸被排除后，空壳簇应被清掉"
        );
        assert!(load_face_album(&conn, "v1").unwrap().persons.is_empty());
    }

    /// 历史库里已存在的空壳簇（归属早被删光）不能算进计数、也不能展示。
    #[test]
    fn stale_empty_person_is_not_counted_nor_listed() {
        let conn = setup();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        upsert_face(&conn, &sample_face("f1", "p1")).unwrap();
        // 直接造一条没有任何 face_person 的 persons 行（模拟旧版本残留）
        create_person(&conn, "ghost", None, &[1.0, 0.0], None).unwrap();
        assert_eq!(count_persons(&conn).unwrap(), 0);
        assert!(load_face_album(&conn, "v1").unwrap().persons.is_empty());
        assert_eq!(prune_empty_persons(&conn).unwrap(), 1);
        assert!(load_persons(&conn).unwrap().is_empty());
    }

    /// 移出 / 改归属同样会搬空源簇，也要顺手清掉空壳。
    #[test]
    fn unassign_and_reassign_prune_source_person() {
        let conn = setup();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        upsert_face(&conn, &sample_face("f1", "p1")).unwrap();
        create_person(&conn, "src", None, &[1.0, 0.0], None).unwrap();
        create_person(&conn, "dst", None, &[0.0, 1.0], None).unwrap();
        assign_face_to_person(&conn, "f1", "src", Some(0.9), "auto").unwrap();

        reassign_face(&conn, "f1", "dst", Some(1.0)).unwrap();
        assert_eq!(count_persons(&conn).unwrap(), 1, "源簇搬空后应只剩目标簇");
        assert_eq!(load_persons(&conn).unwrap()[0].person_id, "dst");

        unassign_face(&conn, "f1").unwrap();
        assert_eq!(count_persons(&conn).unwrap(), 0);
        assert_eq!(count_unassigned_faces(&conn, "v1").unwrap(), 1);
    }
}
