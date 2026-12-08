//! 去重决策与撤销闭环（P1-6）后端核心。
//!
//! 两种操作粒度（SPEC §1）：
//! - **exact**（字节完全相同）：操作对象是 `files.id`，保留一个文件、隐藏其余副本；
//!   只有全部副本都被隐藏时，照片才从视图消失。
//! - **similar**（pHash 近似）：操作对象是 `photos.id`，整张照片从视图隐藏。
//!
//! 红线（AGENTS.md / SPEC §6）：
//! - 只改 `files` / `photos` 的 `dedupe_removed` 衍生标记，**绝不移动、重命名、删除原图**；
//! - apply 与 undo 均强制 `confirm=true` 硬门槛，未确认零副作用；
//! - 撤销不重建向量、OCR、人脸或标签 —— 那些数据行从未被动过。
//!
//! 错误文案见 CONTRACT §3，已冻结，禁止改写。

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// 成员校验失败：目标不存在、不属于该组、或组键与库内数据不符。
const ERR_NOT_MEMBER: &str = "有目标不属于该分组";
/// 参数问题：kind 与字段混用、空列表、组键前缀不符、阈值越界。
const ERR_PARAM: &str = "去重参数与类型不匹配";

// ---------------------------------------------------------------------------
// 类型（CONTRACT §2）
// ---------------------------------------------------------------------------

// Serialize 仅用于 hardening.rs 契约快照（键名与前端 TS 双向校验）；
// 命令入参仍按 Deserialize 反序列化，wire format 不变。
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeApplyInput {
    pub group_key: String,
    /// `exact` | `similar`
    pub kind: String,
    pub keep_file_id: Option<String>,
    pub remove_file_ids: Vec<String>,
    pub keep_photo_id: Option<String>,
    pub remove_photo_ids: Vec<String>,
    pub confirm: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeUndoInput {
    pub action_id: String,
    pub confirm: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeTarget {
    /// `file` | `photo`
    pub target_kind: String,
    pub target_id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeAction {
    pub id: String,
    pub group_key: String,
    pub kind: String,
    pub keep_kind: String,
    pub keep_id: String,
    pub targets: Vec<DedupeTarget>,
    pub created_at: String,
    pub undone_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeApplyResult {
    pub action_id: String,
    pub removed: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeUndoResult {
    pub restored: i64,
}

// ---------------------------------------------------------------------------
// 分组键（SPEC §2.6：稳定可复现）
// ---------------------------------------------------------------------------

pub fn exact_group_key(hash: &str) -> String {
    format!("exact:{}", hash)
}

pub fn similar_group_key(threshold: u8, representative: &str) -> String {
    format!("similar:v1:{}:{}", threshold, representative)
}

// ---------------------------------------------------------------------------
// 校验（DESIGN §3.1）
// ---------------------------------------------------------------------------

/// 校验通过后的执行计划：action_id 预生成，标记写入按 target_kind 分表。
struct ApplyPlan {
    action_id: String,
    group_key: String,
    kind: String,
    keep_kind: String,
    keep_id: String,
    targets: Vec<DedupeTarget>,
}

fn validate_membership(conn: &Connection, input: &DedupeApplyInput) -> Result<ApplyPlan, String> {
    match input.kind.as_str() {
        "exact" => validate_exact(conn, input),
        "similar" => validate_similar(conn, input),
        _ => Err(ERR_PARAM.into()),
    }
}

/// exact：keep/remove 必须同属一个 photo，且该照片 content_hash 与组键一致。
fn validate_exact(conn: &Connection, input: &DedupeApplyInput) -> Result<ApplyPlan, String> {
    if input.keep_photo_id.is_some() || !input.remove_photo_ids.is_empty() {
        return Err(ERR_PARAM.into());
    }
    let keep = input
        .keep_file_id
        .as_deref()
        .ok_or_else(|| ERR_PARAM.to_string())?;
    if input.remove_file_ids.is_empty() {
        return Err(ERR_PARAM.into());
    }
    let hash = input
        .group_key
        .strip_prefix("exact:")
        .ok_or_else(|| ERR_PARAM.to_string())?;
    if input.remove_file_ids.iter().any(|id| id == keep) {
        return Err("保留的文件不能同时移除".into());
    }
    let targets = dedup_targets(&input.remove_file_ids, "file");

    let photo_of = |fid: &str| -> Result<String, String> {
        conn.query_row("SELECT photo_id FROM files WHERE id=?1", [fid], |r| {
            r.get::<_, String>(0)
        })
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| ERR_NOT_MEMBER.to_string())
    };
    let keep_photo = photo_of(keep)?;
    for t in &targets {
        if photo_of(&t.target_id)? != keep_photo {
            return Err(ERR_NOT_MEMBER.into());
        }
    }
    let stored: Option<String> = conn
        .query_row("SELECT content_hash FROM photos WHERE id=?1", [&keep_photo], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    if stored.as_deref() != Some(hash) {
        return Err(ERR_NOT_MEMBER.into());
    }

    Ok(ApplyPlan {
        action_id: ulid::Ulid::new().to_string(),
        group_key: input.group_key.clone(),
        kind: "exact".into(),
        keep_kind: "file".into(),
        keep_id: keep.to_string(),
        targets,
    })
}

/// similar：阈值从组键解析（1..=24）；保留项与移除项都必须是代表照片
/// 或与其 pHash 汉明距离 ≤ 阈值（DESIGN §3.1 的「重新运行候选校验」）。
fn validate_similar(conn: &Connection, input: &DedupeApplyInput) -> Result<ApplyPlan, String> {
    if input.keep_file_id.is_some() || !input.remove_file_ids.is_empty() {
        return Err(ERR_PARAM.into());
    }
    let keep = input
        .keep_photo_id
        .as_deref()
        .ok_or_else(|| ERR_PARAM.to_string())?;
    if input.remove_photo_ids.is_empty() {
        return Err(ERR_PARAM.into());
    }
    let rest = input
        .group_key
        .strip_prefix("similar:v1:")
        .ok_or_else(|| ERR_PARAM.to_string())?;
    let (thr_s, rep) = rest.split_once(':').ok_or_else(|| ERR_PARAM.to_string())?;
    let thr: u8 = thr_s.parse().map_err(|_| ERR_PARAM.to_string())?;
    if !(1..=24).contains(&thr) {
        return Err(ERR_PARAM.into());
    }
    if input.remove_photo_ids.iter().any(|id| id == keep) {
        return Err("保留的照片不能同时移除".into());
    }
    let targets = dedup_targets(&input.remove_photo_ids, "photo");

    let rep_hash = load_phash(conn, rep)?.ok_or_else(|| ERR_NOT_MEMBER.to_string())?;
    for pid in std::iter::once(keep).chain(targets.iter().map(|t| t.target_id.as_str())) {
        if pid == rep {
            continue;
        }
        let ph = load_phash(conn, pid)?.ok_or_else(|| ERR_NOT_MEMBER.to_string())?;
        if crate::perceptual_hash::hamming(&rep_hash, &ph) > thr {
            return Err(ERR_NOT_MEMBER.into());
        }
    }

    Ok(ApplyPlan {
        action_id: ulid::Ulid::new().to_string(),
        group_key: input.group_key.clone(),
        kind: "similar".into(),
        keep_kind: "photo".into(),
        keep_id: keep.to_string(),
        targets,
    })
}

/// 读某照片的 phash_v1；照片不存在或无哈希都返回 None（调用方归为不属于该组）。
fn load_phash(conn: &Connection, photo_id: &str) -> Result<Option<[u8; 8]>, String> {
    let blob: Option<Vec<u8>> = conn
        .query_row(
            "SELECT hash FROM image_hashes WHERE photo_id=?1 AND algorithm='phash_v1'",
            [photo_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(blob.and_then(|b| crate::perceptual_hash::from_blob(&b)))
}

/// 目标去重（保持首次出现顺序）。
fn dedup_targets(ids: &[String], kind: &str) -> Vec<DedupeTarget> {
    let mut seen: HashSet<&str> = HashSet::new();
    ids.iter()
        .filter(|id| seen.insert(id.as_str()))
        .map(|id| DedupeTarget {
            target_kind: kind.into(),
            target_id: id.clone(),
        })
        .collect()
}

/// 活跃重叠检查（DESIGN §5）：任一目标已被未撤销 action 引用即整批拒绝。
fn ensure_no_active_overlap(conn: &Connection, targets: &[DedupeTarget]) -> Result<(), String> {
    for t in targets {
        let hit: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM dedupe_action_targets t \
                 JOIN dedupe_actions a ON a.id=t.action_id \
                 WHERE a.undone_at IS NULL AND t.target_kind=?1 AND t.target_id=?2 LIMIT 1",
                params![t.target_kind, t.target_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if hit.is_some() {
            return Err("所选目标已在另一条未撤销操作中".into());
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 统一可见性 SQL（SPEC §5.3 / DESIGN §3.4）—— 所有照片视图必须复用
// ---------------------------------------------------------------------------

/// 照片可见性条件（photo 表别名由调用方传入，默认场景是 `p`）。
///
/// 规则：照片级未隐藏，且（无文件记录 或 至少还有一个未隐藏的文件副本）。
/// 子查询内固定用 `vf` 别名，避免与调用方外层的 `f` 冲突。
pub fn photo_visible_where(photo_alias: &str) -> String {
    // 可见 = 未被整张去重移除，且至少有一个「既未去重移除、也未标缺失」的文件副本。
    // is_missing 过滤（2026-12-08）：用户删掉原图后该副本被标 is_missing=1，
    // SPEC §99 要求「变灰/消失」——此前只过滤 dedupe_removed，导致删掉的照片仍显示在网格、
    // 点定位又报「文件不存在」。多副本照片只要还有一份存在仍可见。
    format!(
        "{a}.dedupe_removed = 0 AND (\
           NOT EXISTS (SELECT 1 FROM files vf WHERE vf.photo_id = {a}.id) \
           OR EXISTS (SELECT 1 FROM files vf WHERE vf.photo_id = {a}.id \
                      AND vf.dedupe_removed = 0 AND vf.is_missing = 0))",
        a = photo_alias
    )
}

/// 主文件路径标量子查询：只在未隐藏文件里选，优先 `role='primary'`，
/// 再回退到 id 最小的可见文件（保证 exact 隐藏主副本后路径自动切换）。
pub fn visible_file_path_select(photo_alias: &str) -> String {
    // 只从「未去重移除且未标缺失」的副本里选主路径；is_missing=1 的副本路径已失效
    // （文件被删），选它会让「定位文件」报「文件不存在」。优先 role='primary'，再回退 id 最小。
    format!(
        "(SELECT vf.path FROM files vf \
          WHERE vf.photo_id = {a}.id AND vf.dedupe_removed = 0 AND vf.is_missing = 0 \
          ORDER BY CASE WHEN vf.role = 'primary' THEN 0 ELSE 1 END, vf.id \
          LIMIT 1)",
        a = photo_alias
    )
}

/// 全部可见照片 id 集合（语义搜索 / 人物相册等在 Rust 层过滤的视图用）。
pub fn visible_photo_ids(conn: &Connection) -> Result<HashSet<String>, String> {
    let sql = format!(
        "SELECT p.id FROM photos p WHERE {}",
        photo_visible_where("p")
    );
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let mut out = HashSet::new();
    for row in rows {
        out.insert(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// apply / undo / history（DESIGN §3.2–§3.3、§4）
// ---------------------------------------------------------------------------

/// 事务包装：f 内任一错误 → tx 丢弃回滚，统一包「操作失败，已回滚」文案。
fn with_tx<T>(
    conn: &Connection,
    f: impl FnOnce(&rusqlite::Transaction) -> Result<T, String>,
) -> Result<T, String> {
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("操作失败，已回滚: {}", e))?;
    match f(&tx) {
        Ok(v) => {
            tx.commit()
                .map_err(|e| format!("操作失败，已回滚: {}", e))?;
            Ok(v)
        }
        Err(e) => Err(format!("操作失败，已回滚: {}", e)),
    }
}

pub fn apply_core(conn: &Connection, input: &DedupeApplyInput) -> Result<DedupeApplyResult, String> {
    if !input.confirm {
        return Err("移除照片需二次确认".into());
    }
    let plan = validate_membership(conn, input)?;
    ensure_no_active_overlap(conn, &plan.targets)?;

    with_tx(conn, |tx| {
        for t in &plan.targets {
            match t.target_kind.as_str() {
                "file" => tx
                    .execute("UPDATE files SET dedupe_removed=1 WHERE id=?1", [&t.target_id])
                    .map_err(|e| e.to_string())?,
                "photo" => tx
                    .execute("UPDATE photos SET dedupe_removed=1 WHERE id=?1", [&t.target_id])
                    .map_err(|e| e.to_string())?,
                _ => return Err("未知目标类型".into()),
            };
        }
        insert_action_and_targets(tx, &plan)?;
        Ok(())
    })?;

    crate::log_info!(
        "[dedupe] apply action={} kind={} targets={}",
        plan.action_id,
        plan.kind,
        plan.targets.len()
    );
    Ok(DedupeApplyResult {
        action_id: plan.action_id,
        removed: plan.targets.len() as i64,
    })
}

pub fn undo_core(conn: &Connection, input: &DedupeUndoInput) -> Result<DedupeUndoResult, String> {
    if !input.confirm {
        return Err("撤销移除需二次确认".into());
    }
    let row: Option<Option<String>> = conn
        .query_row(
            "SELECT undone_at FROM dedupe_actions WHERE id=?1",
            [&input.action_id],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some(undone_at) = row else {
        return Err("操作记录不存在".into());
    };
    if undone_at.is_some() {
        return Err("该操作已撤销".into());
    }
    let targets = load_targets(conn, &input.action_id)?;
    let action_id = input.action_id.clone();

    let restored = with_tx(conn, |tx| {
        let mut restored = 0i64;
        for t in &targets {
            // 仍被其他未撤销 action 引用的目标跳过恢复（DESIGN §3.3 二次引用检查）
            let referenced: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM dedupe_action_targets t \
                     JOIN dedupe_actions a ON a.id=t.action_id \
                     WHERE a.undone_at IS NULL AND a.id<>?1 \
                       AND t.target_kind=?2 AND t.target_id=?3 LIMIT 1",
                    params![action_id, t.target_kind, t.target_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if referenced.is_some() {
                continue;
            }
            let n = match t.target_kind.as_str() {
                "file" => tx.execute("UPDATE files SET dedupe_removed=0 WHERE id=?1", [&t.target_id]),
                "photo" => tx.execute("UPDATE photos SET dedupe_removed=0 WHERE id=?1", [&t.target_id]),
                _ => Ok(0),
            }
            .map_err(|e| e.to_string())?;
            restored += n as i64;
        }
        tx.execute(
            "UPDATE dedupe_actions SET undone_at=?1 WHERE id=?2 AND undone_at IS NULL",
            params![chrono::Utc::now().to_rfc3339(), action_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(restored)
    })?;

    crate::log_info!("[dedupe] undo action={} restored={}", input.action_id, restored);
    Ok(DedupeUndoResult { restored })
}

pub fn history_core(conn: &Connection) -> Result<Vec<DedupeAction>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT a.id, a.group_key, a.kind, a.keep_kind, a.keep_id, a.created_at, a.undone_at, \
                    t.target_kind, t.target_id \
             FROM dedupe_actions a \
             LEFT JOIN dedupe_action_targets t ON t.action_id=a.id \
             ORDER BY a.created_at DESC, t.target_kind, t.target_id",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    // 按 action 分组（created_at 纳秒级相同也不会把两个 action 的目标串在一起）
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, DedupeAction> = HashMap::new();
    for row in rows {
        let (id, group_key, kind, keep_kind, keep_id, created_at, undone_at, tk, tid) =
            row.map_err(|e| e.to_string())?;
        let entry = map.entry(id.clone()).or_insert_with(|| {
            order.push(id.clone());
            DedupeAction {
                id: id.clone(),
                group_key,
                kind,
                keep_kind,
                keep_id,
                targets: Vec::new(),
                created_at,
                undone_at,
            }
        });
        if let (Some(tk), Some(tid)) = (tk, tid) {
            entry.targets.push(DedupeTarget {
                target_kind: tk,
                target_id: tid,
            });
        }
    }
    Ok(order
        .into_iter()
        .filter_map(|id| map.remove(&id))
        .collect())
}

fn insert_action_and_targets(tx: &rusqlite::Transaction, plan: &ApplyPlan) -> Result<(), String> {
    tx.execute(
        "INSERT INTO dedupe_actions (id, group_key, kind, keep_kind, keep_id, created_at, undone_at) \
         VALUES (?1,?2,?3,?4,?5,?6,NULL)",
        params![
            plan.action_id,
            plan.group_key,
            plan.kind,
            plan.keep_kind,
            plan.keep_id,
            chrono::Utc::now().to_rfc3339(),
        ],
    )
    .map_err(|e| e.to_string())?;
    for t in &plan.targets {
        tx.execute(
            "INSERT INTO dedupe_action_targets (action_id, target_kind, target_id) VALUES (?1,?2,?3)",
            params![plan.action_id, t.target_kind, t.target_id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn load_targets(conn: &Connection, action_id: &str) -> Result<Vec<DedupeTarget>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT target_kind, target_id FROM dedupe_action_targets \
             WHERE action_id=?1 ORDER BY target_kind, target_id",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([action_id], |r| {
            Ok(DedupeTarget {
                target_kind: r.get(0)?,
                target_id: r.get(1)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 测试（L1 / L5 + 校验分支；L2–L4、L7 见阶段 3）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    const HASH: &str = "hashABC123";

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        conn
    }

    fn seed_exact(conn: &Connection) {
        conn.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES ('p1',?1,'t','t')",
            [HASH],
        )
        .unwrap();
        for (fid, path) in [("f1", "/a.png"), ("f2", "/b.png"), ("f3", "/c.png")] {
            conn.execute(
                "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type) \
                 VALUES (?1,'p1',?2,1,'t','png')",
                params![fid, path],
            )
            .unwrap();
        }
    }

    fn file_mark(conn: &Connection, id: &str) -> i64 {
        conn.query_row("SELECT dedupe_removed FROM files WHERE id=?1", [id], |r| r.get(0))
            .unwrap()
    }

    fn photo_mark(conn: &Connection, id: &str) -> i64 {
        conn.query_row("SELECT dedupe_removed FROM photos WHERE id=?1", [id], |r| r.get(0))
            .unwrap()
    }

    fn action_count(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM dedupe_actions", [], |r| r.get(0))
            .unwrap()
    }

    fn exact_input(confirm: bool) -> DedupeApplyInput {
        DedupeApplyInput {
            group_key: exact_group_key(HASH),
            kind: "exact".into(),
            keep_file_id: Some("f1".into()),
            remove_file_ids: vec!["f2".into(), "f3".into()],
            keep_photo_id: None,
            remove_photo_ids: vec![],
            confirm,
        }
    }

    /// TC-L1a：apply 未确认 → 固定文案，标记与 action 表零变化。
    #[test]
    fn dedupe_apply_requires_confirm() {
        let conn = setup();
        seed_exact(&conn);
        let err = apply_core(&conn, &exact_input(false)).unwrap_err();
        assert_eq!(err, "移除照片需二次确认");
        assert_eq!(file_mark(&conn, "f1"), 0);
        assert_eq!(file_mark(&conn, "f2"), 0);
        assert_eq!(file_mark(&conn, "f3"), 0);
        assert_eq!(action_count(&conn), 0, "未确认不得写 action 表");
    }

    /// TC-L1b：undo 未确认 → 固定文案，标记与 undone_at 零变化。
    #[test]
    fn dedupe_undo_requires_confirm() {
        let conn = setup();
        seed_exact(&conn);
        let res = apply_core(&conn, &exact_input(true)).unwrap();
        assert_eq!(file_mark(&conn, "f2"), 1);

        let err = undo_core(
            &conn,
            &DedupeUndoInput {
                action_id: res.action_id.clone(),
                confirm: false,
            },
        )
        .unwrap_err();
        assert_eq!(err, "撤销移除需二次确认");
        assert_eq!(file_mark(&conn, "f2"), 1, "未确认不得改标记");
        let undone: Option<String> = conn
            .query_row(
                "SELECT undone_at FROM dedupe_actions WHERE id=?1",
                [&res.action_id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(undone.is_none(), "未确认不得写 undone_at");
    }

    /// L5（TC-L5a/b）：活跃目标重叠拒绝、已撤销 action 再次 undo 拒绝。
    #[test]
    fn dedupe_rejects_overlap_and_double_undo() {
        let conn = setup();
        seed_exact(&conn);
        let first = apply_core(&conn, &exact_input(true)).unwrap();
        assert_eq!(first.removed, 2);

        // 同一批目标再次 apply → 活跃重叠拒绝
        let err = apply_core(&conn, &exact_input(true)).unwrap_err();
        assert_eq!(err, "所选目标已在另一条未撤销操作中");
        assert_eq!(action_count(&conn), 1, "拒绝不得追加 action");

        // undo 成功后再次 undo → 已撤销拒绝
        let undone = undo_core(
            &conn,
            &DedupeUndoInput {
                action_id: first.action_id.clone(),
                confirm: true,
            },
        )
        .unwrap();
        assert_eq!(undone.restored, 2);
        assert_eq!(file_mark(&conn, "f2"), 0);
        assert_eq!(file_mark(&conn, "f3"), 0);

        let err = undo_core(
            &conn,
            &DedupeUndoInput {
                action_id: first.action_id.clone(),
                confirm: true,
            },
        )
        .unwrap_err();
        assert_eq!(err, "该操作已撤销");
    }

    /// apply → undo 完整往返 + history 返回规范化目标列表。
    #[test]
    fn dedupe_apply_undo_roundtrip_and_history() {
        let conn = setup();
        seed_exact(&conn);
        let res = apply_core(&conn, &exact_input(true)).unwrap();
        assert_eq!(file_mark(&conn, "f1"), 0, "保留项不得标记");
        assert_eq!(file_mark(&conn, "f2"), 1);
        assert_eq!(file_mark(&conn, "f3"), 1);

        let history = history_core(&conn).unwrap();
        assert_eq!(history.len(), 1);
        let act = &history[0];
        assert_eq!(act.id, res.action_id);
        assert_eq!(act.kind, "exact");
        assert_eq!(act.keep_kind, "file");
        assert_eq!(act.keep_id, "f1");
        assert_eq!(act.group_key, exact_group_key(HASH));
        assert!(act.undone_at.is_none());
        let mut got: Vec<(&str, &str)> = act
            .targets
            .iter()
            .map(|t| (t.target_kind.as_str(), t.target_id.as_str()))
            .collect();
        got.sort();
        assert_eq!(got, vec![("file", "f2"), ("file", "f3")]);

        undo_core(
            &conn,
            &DedupeUndoInput {
                action_id: res.action_id,
                confirm: true,
            },
        )
        .unwrap();
        let history = history_core(&conn).unwrap();
        assert!(history[0].undone_at.is_some());
        assert_eq!(file_mark(&conn, "f2"), 0);
        assert_eq!(file_mark(&conn, "f3"), 0);
    }

    /// T2.1 校验分支：参数混用 / 保留项混入 / 成员不符。
    #[test]
    fn dedupe_rejects_param_and_membership_errors() {
        let conn = setup();
        seed_exact(&conn);

        // kind=exact 却传照片字段 → 参数与类型不匹配
        let mut input = exact_input(true);
        input.keep_photo_id = Some("p1".into());
        assert_eq!(
            apply_core(&conn, &input).unwrap_err(),
            "去重参数与类型不匹配"
        );

        // 组键前缀与 kind 不符
        let mut input = exact_input(true);
        input.group_key = "similar:v1:8:p1".into();
        assert_eq!(
            apply_core(&conn, &input).unwrap_err(),
            "去重参数与类型不匹配"
        );

        // 保留项混入移除列表
        let mut input = exact_input(true);
        input.remove_file_ids = vec!["f1".into(), "f2".into()];
        assert_eq!(
            apply_core(&conn, &input).unwrap_err(),
            "保留的文件不能同时移除"
        );

        // 空移除列表
        let mut input = exact_input(true);
        input.remove_file_ids = vec![];
        assert_eq!(
            apply_core(&conn, &input).unwrap_err(),
            "去重参数与类型不匹配"
        );

        // 目标文件不存在
        let mut input = exact_input(true);
        input.remove_file_ids = vec!["fX".into()];
        assert_eq!(
            apply_core(&conn, &input).unwrap_err(),
            "有目标不属于该分组"
        );

        // 文件属于另一张照片
        conn.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES ('p2','other','t','t')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type) \
             VALUES ('f9','p2','/z.png',1,'t','png')",
            [],
        )
        .unwrap();
        let mut input = exact_input(true);
        input.remove_file_ids = vec!["f9".into()];
        assert_eq!(
            apply_core(&conn, &input).unwrap_err(),
            "有目标不属于该分组"
        );

        // 组键 hash 与照片实际 content_hash 不符
        let mut input = exact_input(true);
        input.group_key = exact_group_key("wrongHash");
        input.remove_file_ids = vec!["f2".into()];
        assert_eq!(
            apply_core(&conn, &input).unwrap_err(),
            "有目标不属于该分组"
        );

        assert_eq!(action_count(&conn), 0, "所有拒绝路径必须零副作用");
    }

    /// similar 粒度：按照片标记，undo 完整恢复；非成员照片被拒。
    #[test]
    fn dedupe_similar_apply_undo_roundtrip() {
        let conn = setup();
        for (pid, hash) in [("rp", [0xAAu8; 8]), ("m1", [0xAAu8; 8]), ("far", [0x00u8; 8])] {
            conn.execute(
                "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES (?1,?1,'t','t')",
                [pid],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO image_hashes (photo_id, algorithm, hash, created_at) \
                 VALUES (?1,'phash_v1',?2,'t')",
                params![pid, hash.to_vec()],
            )
            .unwrap();
        }
        let input = DedupeApplyInput {
            group_key: similar_group_key(8, "rp"),
            kind: "similar".into(),
            keep_file_id: None,
            remove_file_ids: vec![],
            keep_photo_id: Some("m1".into()),
            remove_photo_ids: vec!["rp".into()],
            confirm: true,
        };
        let res = apply_core(&conn, &input).unwrap();
        assert_eq!(photo_mark(&conn, "rp"), 1);
        assert_eq!(photo_mark(&conn, "m1"), 0, "保留照片不得标记");

        undo_core(
            &conn,
            &DedupeUndoInput {
                action_id: res.action_id,
                confirm: true,
            },
        )
        .unwrap();
        assert_eq!(photo_mark(&conn, "rp"), 0);

        // 汉明距离超阈值（64 > 8）→ 不属于该组
        let mut input = input;
        input.remove_photo_ids = vec!["far".into()];
        assert_eq!(
            apply_core(&conn, &input).unwrap_err(),
            "有目标不属于该分组"
        );
        // 阈值越界（组键解析 1..=24）
        let mut input = input;
        input.remove_photo_ids = vec!["m1".into()];
        input.group_key = similar_group_key(30, "rp");
        assert_eq!(
            apply_core(&conn, &input).unwrap_err(),
            "去重参数与类型不匹配"
        );
        assert_eq!(action_count(&conn), 1, "拒绝路径零副作用");
    }

    // -----------------------------------------------------------------------
    // L2 / L3 / L4 / L6：真实扫描造数 + 四视图可见性（TESTPLAN §3）
    // -----------------------------------------------------------------------

    use crate::thumbnail::RustThumbnailer;
    use image::DynamicImage;
    use std::path::PathBuf;

    /// 生成一张 50×50 纯色 PNG 的字节序列（与 scanner 测试同法）。
    fn plain_png_bytes() -> Vec<u8> {
        let mut buf = Vec::new();
        DynamicImage::new_rgb8(50, 50)
            .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
            .unwrap();
        buf
    }

    /// 真实扫描 n 个字节完全相同的 PNG → 1 photo + n files。
    /// 返回 (临时目录, photo_id, [(file_id, path)] 按 id 升序)。
    fn scan_identical_fixture(
        conn: &Connection,
        names: &[&str],
    ) -> (PathBuf, String, Vec<(String, String)>) {
        let dir = std::env::temp_dir().join(format!("lumina-dedupe-{}", ulid::Ulid::new()));
        let img_dir = dir.join("photos");
        std::fs::create_dir_all(&img_dir).unwrap();
        let bytes = plain_png_bytes();
        for n in names {
            std::fs::write(img_dir.join(n), &bytes).unwrap();
        }
        let engine = RustThumbnailer;
        crate::scanner::scan_root(conn, &img_dir, &dir.join("thumbs"), &engine, None);

        let photo_id: String = conn
            .query_row("SELECT id FROM photos", [], |r| r.get(0))
            .unwrap();
        let files = load_file_pairs(conn, &photo_id);
        assert_eq!(files.len(), names.len(), "字节相同的文件应归属同一 photo");
        (dir, photo_id, files)
    }

    /// 造一对内容仅差 1 像素的 PNG 并扫描 → 2 photos（不同 content_hash）。
    /// 返回 (临时目录, photo_id_a, photo_id_b)。
    fn scan_similar_pair(conn: &Connection) -> (PathBuf, String, String) {
        let dir = std::env::temp_dir().join(format!("lumina-sim-{}", ulid::Ulid::new()));
        let img_dir = dir.join("photos");
        std::fs::create_dir_all(&img_dir).unwrap();

        let mut a = image::RgbImage::new(64, 64);
        for (x, y, p) in a.enumerate_pixels_mut() {
            *p = image::Rgb([((x * 4) % 256) as u8, ((y * 4) % 256) as u8, 128u8]);
        }
        let mut b = a.clone();
        b.put_pixel(0, 0, image::Rgb([255u8, 0, 0]));
        DynamicImage::ImageRgb8(a).save(img_dir.join("sim-a.png")).unwrap();
        DynamicImage::ImageRgb8(b).save(img_dir.join("sim-b.png")).unwrap();

        let engine = RustThumbnailer;
        crate::scanner::scan_root(conn, &img_dir, &dir.join("thumbs"), &engine, None);

        let pa = photo_id_by_file_suffix(conn, "sim-a.png");
        let pb = photo_id_by_file_suffix(conn, "sim-b.png");
        (dir, pa, pb)
    }

    fn load_file_pairs(conn: &Connection, photo_id: &str) -> Vec<(String, String)> {
        let mut stmt = conn
            .prepare("SELECT id, path FROM files WHERE photo_id=?1 ORDER BY id")
            .unwrap();
        let rows = stmt
            .query_map([photo_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        rows.filter_map(|r| r.ok()).collect()
    }

    fn photo_id_by_file_suffix(conn: &Connection, suffix: &str) -> String {
        conn.query_row(
            "SELECT photo_id FROM files WHERE path LIKE ?1",
            [format!("%{}", suffix)],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// L2：exact 隐藏 2/3 副本后照片仍可见，主路径切到保留文件，原图 SHA256 不变。
    #[test]
    fn dedupe_exact_partial_keep_photo_visible() {
        let conn = setup();
        let (dir, photo_id, files) =
            scan_identical_fixture(&conn, &["dup-a.png", "dup-b.png", "dup-c.png"]);

        // 原图 SHA256（apply 前）
        let before: Vec<String> = files
            .iter()
            .map(|(_, p)| crate::hash::file_sha256(std::path::Path::new(p)).unwrap())
            .collect();

        // 保留 id 最小的文件，隐藏其余两个
        let keep = files[0].clone();
        let remove: Vec<String> = files[1..].iter().map(|(id, _)| id.clone()).collect();
        let res = apply_core(
            &conn,
            &DedupeApplyInput {
                group_key: exact_group_key(
                    &conn.query_row("SELECT content_hash FROM photos WHERE id=?1", [&photo_id], |r| {
                        r.get::<_, String>(0)
                    }).unwrap(),
                ),
                kind: "exact".into(),
                keep_file_id: Some(keep.0.clone()),
                remove_file_ids: remove.clone(),
                keep_photo_id: None,
                remove_photo_ids: vec![],
                confirm: true,
            },
        )
        .unwrap();
        assert_eq!(res.removed, 2);

        // 视图：照片仍可见，主路径 = 保留文件
        let list = crate::scanner::list_photos(&conn, 10, 0);
        assert_eq!(list.len(), 1, "部分隐藏后照片仍应可见");
        assert_eq!(list[0]["id"].as_str().unwrap(), photo_id);
        assert_eq!(
            list[0]["filePath"].as_str().unwrap(),
            keep.1,
            "主路径必须切到保留文件"
        );
        let page = crate::scanner::list_photos_page(&conn, 10, 0).unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.items[0]["filePath"].as_str().unwrap(), keep.1);
        let st = crate::scanner::stats(&conn);
        assert_eq!(st["photos"], 1);
        assert_eq!(st["files"], 1, "隐藏的副本不计入文件数");

        // 红线：原图字节完全不变
        for (i, (_, p)) in files.iter().enumerate() {
            let after = crate::hash::file_sha256(std::path::Path::new(p)).unwrap();
            assert_eq!(after, before[i], "apply 不得改动原图: {}", p);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// L3：隐藏全部文件副本 → 所有视图无该照片；undo 两次后全部恢复。
    #[test]
    fn dedupe_exact_all_files_hides_photo() {
        let conn = setup();
        let (dir, photo_id, files) =
            scan_identical_fixture(&conn, &["all-a.png", "all-b.png", "all-c.png"]);
        let hash: String = conn
            .query_row("SELECT content_hash FROM photos WHERE id=?1", [&photo_id], |r| {
                r.get(0)
            })
            .unwrap();

        // 第一次：保留 f0，隐藏 f1/f2
        let first = apply_core(
            &conn,
            &DedupeApplyInput {
                group_key: exact_group_key(&hash),
                kind: "exact".into(),
                keep_file_id: Some(files[0].0.clone()),
                remove_file_ids: vec![files[1].0.clone(), files[2].0.clone()],
                keep_photo_id: None,
                remove_photo_ids: vec![],
                confirm: true,
            },
        )
        .unwrap();
        // 第二次：f0 是第一次的 keep（不是 target，不重叠）→ 隐藏 f0，f1/f2 已隐藏
        let second = apply_core(
            &conn,
            &DedupeApplyInput {
                group_key: exact_group_key(&hash),
                kind: "exact".into(),
                keep_file_id: Some(files[1].0.clone()),
                remove_file_ids: vec![files[0].0.clone()],
                keep_photo_id: None,
                remove_photo_ids: vec![],
                confirm: true,
            },
        )
        .unwrap();

        // 所有视图无该照片
        assert!(crate::scanner::list_photos(&conn, 10, 0).is_empty(), "list_photos 应为空");
        let page = crate::scanner::list_photos_page(&conn, 10, 0).unwrap();
        assert_eq!(page.total, 0, "分页 total 应为 0");
        assert!(page.items.is_empty());
        assert!(
            crate::scanner::list_years(&conn).unwrap().is_empty(),
            "年份视图应为空"
        );
        let st = crate::scanner::stats(&conn);
        assert_eq!(st["photos"], 0, "统计照片数应为 0");
        assert_eq!(st["files"], 0, "统计文件数应为 0");

        // undo 两次（先撤销后做的、再撤销先做的）→ 3 个文件标记全部恢复
        undo_core(
            &conn,
            &DedupeUndoInput { action_id: second.action_id, confirm: true },
        )
        .unwrap();
        undo_core(
            &conn,
            &DedupeUndoInput { action_id: first.action_id, confirm: true },
        )
        .unwrap();
        for (id, _) in &files {
            assert_eq!(file_mark(&conn, id), 0, "undo 后文件标记应恢复: {}", id);
        }
        assert_eq!(crate::scanner::list_photos(&conn, 10, 0).len(), 1, "视图应恢复");
        assert_eq!(crate::scanner::list_photos_page(&conn, 10, 0).unwrap().total, 1);
        assert_eq!(crate::scanner::stats(&conn)["photos"], 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// L4：similar 按照片隐藏，附属数据（标签/人脸归属/向量）行数不变，undo 完整恢复。
    #[test]
    fn dedupe_similar_undo_restores_everything() {
        let conn = setup();
        let (dir, pa, pb) = scan_similar_pair(&conn);

        // 真实 pHash 结果：两图距离必须 ≤ 8（TESTPLAN 造数要求）
        let phash_of = |pid: &str| -> Vec<u8> {
            conn.query_row(
                "SELECT hash FROM image_hashes WHERE photo_id=?1 AND algorithm='phash_v1'",
                [pid],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .unwrap()
        };
        let ha = crate::perceptual_hash::from_blob(&phash_of(&pa)).unwrap();
        let hb = crate::perceptual_hash::from_blob(&phash_of(&pb)).unwrap();
        let dist = crate::perceptual_hash::hamming(&ha, &hb);
        assert!(dist <= 8, "造数应为相似对，实际 pHash 距离 = {}", dist);

        // 给将被隐藏的照片 B 附加：标签、人脸归属、向量
        conn.execute(
            "INSERT INTO tags (id, name, kind) VALUES ('t-l4','旅行','user')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO photo_tags (photo_id, tag_id, source) VALUES (?1,'t-l4','user')",
            [&pb],
        )
        .unwrap();
        crate::face_store::upsert_face(&conn, &crate::face_store::FaceRecord {
            face_id: "f-l4".into(),
            photo_id: pb.clone(),
            bbox_x: 0.1, bbox_y: 0.1, bbox_w: 0.3, bbox_h: 0.3,
            quality: Some(0.9), blur_score: None, noise_score: None,
            quality_rejected: false,
            model_version: "v1".into(),
            vector: vec![0.1, 0.2, 0.3],
            is_excluded: false,
            assigned_round: 1,
        })
        .unwrap();
        crate::face_store::create_person(&conn, "per-l4", None, &[1.0, 0.0], None).unwrap();
        crate::face_store::assign_face_to_person(&conn, "f-l4", "per-l4", Some(0.9), "auto")
            .unwrap();
        crate::vector_store::upsert_embedding(&conn, &pb, "test-model", &[0.1, 0.2, 0.3]).unwrap();

        let count_rows = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        let tags_before = count_rows("SELECT COUNT(*) FROM photo_tags");
        let faces_before = count_rows("SELECT COUNT(*) FROM faces");
        let assigns_before = count_rows("SELECT COUNT(*) FROM face_person");
        let embs_before = count_rows("SELECT COUNT(*) FROM embeddings");

        // similar apply：保留 A、隐藏 B（照片级）
        let res = apply_core(
            &conn,
            &DedupeApplyInput {
                group_key: similar_group_key(8, &pa),
                kind: "similar".into(),
                keep_file_id: None,
                remove_file_ids: vec![],
                keep_photo_id: Some(pa.clone()),
                remove_photo_ids: vec![pb.clone()],
                confirm: true,
            },
        )
        .unwrap();
        assert_eq!(res.removed, 1);

        // 照片 B 从视图消失，A 仍在
        let ids: Vec<String> = crate::scanner::list_photos(&conn, 10, 0)
            .iter()
            .map(|v| v["id"].as_str().unwrap().to_string())
            .collect();
        assert!(ids.contains(&pa), "保留照片 A 应可见");
        assert!(!ids.contains(&pb), "照片 B 应被隐藏");

        // 附属数据一行不增不减（隐藏只动 photos.dedupe_removed）
        assert_eq!(count_rows("SELECT COUNT(*) FROM photo_tags"), tags_before, "标签行不变");
        assert_eq!(count_rows("SELECT COUNT(*) FROM faces"), faces_before, "人脸行不变");
        assert_eq!(
            count_rows("SELECT COUNT(*) FROM face_person"), assigns_before, "归属行不变"
        );
        assert_eq!(count_rows("SELECT COUNT(*) FROM embeddings"), embs_before, "向量行不变");
        for (fid, _) in load_file_pairs(&conn, &pb) {
            assert_eq!(file_mark(&conn, &fid), 0, "similar 不动文件级标记");
        }

        // undo → 完整恢复
        undo_core(
            &conn,
            &DedupeUndoInput { action_id: res.action_id, confirm: true },
        )
        .unwrap();
        let ids: Vec<String> = crate::scanner::list_photos(&conn, 10, 0)
            .iter()
            .map(|v| v["id"].as_str().unwrap().to_string())
            .collect();
        assert!(ids.contains(&pb), "undo 后照片 B 应恢复可见");
        assert_eq!(count_rows("SELECT COUNT(*) FROM photo_tags"), tags_before);
        assert_eq!(count_rows("SELECT COUNT(*) FROM faces"), faces_before);
        assert_eq!(count_rows("SELECT COUNT(*) FROM face_person"), assigns_before);
        assert_eq!(count_rows("SELECT COUNT(*) FROM embeddings"), embs_before);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// L6：exact 部分隐藏 + similar 隐藏后，分页/年份/统计/OCR/语义/人物六视图
    /// 全部遵守可见性规则；undo 后全部恢复（TC-L6a + TC-L6b）。
    #[test]
    fn dedupe_removed_hidden_from_all_views() {
        let conn = setup();

        // ① exact：X = 3 个相同文件，保留 1 隐藏 2（X 仍可见）
        let (dir_x, x_id, x_files) =
            scan_identical_fixture(&conn, &["lx-1.png", "lx-2.png", "lx-3.png"]);
        let x_hash: String = conn
            .query_row("SELECT content_hash FROM photos WHERE id=?1", [&x_id], |r| r.get(0))
            .unwrap();
        // ② similar 对：A、B（隐藏 B）
        let (dir_ab, a_id, b_id) = scan_similar_pair(&conn);
        // ③ 正常可见照片 C
        let dir_c = std::env::temp_dir().join(format!("lumina-l6c-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(dir_c.join("photos")).unwrap();
        DynamicImage::new_rgb8(77, 33)
            .save(dir_c.join("photos").join("plain-c.png"))
            .unwrap();
        let engine = RustThumbnailer;
        crate::scanner::scan_root(&conn, &dir_c.join("photos"), &dir_c.join("thumbs"), &engine, None);
        let c_id = photo_id_by_file_suffix(&conn, "plain-c.png");

        let x_action = apply_core(
            &conn,
            &DedupeApplyInput {
                group_key: exact_group_key(&x_hash),
                kind: "exact".into(),
                keep_file_id: Some(x_files[0].0.clone()),
                remove_file_ids: vec![x_files[1].0.clone(), x_files[2].0.clone()],
                keep_photo_id: None,
                remove_photo_ids: vec![],
                confirm: true,
            },
        )
        .unwrap();
        let sim_action = apply_core(
            &conn,
            &DedupeApplyInput {
                group_key: similar_group_key(8, &a_id),
                kind: "similar".into(),
                keep_file_id: None,
                remove_file_ids: vec![],
                keep_photo_id: Some(a_id.clone()),
                remove_photo_ids: vec![b_id.clone()],
                confirm: true,
            },
        )
        .unwrap();

        // OCR 三张各写一条独特关键词（B 被隐藏）
        let ocr_of = |text: &str| crate::ocr::OcrImageResult {
            lines: vec![crate::ocr::OcrLineResult {
                text: text.into(),
                score: 0.9,
                bbox: [[0.0; 2]; 4],
            }],
            full_text: text.into(),
            mean_score: 0.9,
        };
        crate::ocr_store::write_ocr_doc(&conn, &x_id, &ocr_of("季度预算评审"), "t").unwrap();
        crate::ocr_store::write_ocr_doc(&conn, &b_id, &ocr_of("绝密技术方案"), "t").unwrap();
        crate::ocr_store::write_ocr_doc(&conn, &c_id, &ocr_of("山川风光摄影"), "t").unwrap();

        // 语义候选：四张各写一条向量
        for pid in [&x_id, &a_id, &b_id, &c_id] {
            crate::vector_store::upsert_embedding(&conn, pid, "test-model", &[0.5, 0.5, 0.5])
                .unwrap();
        }

        // 人物：B、C 各一张脸同属一个簇
        for (fid, pid) in [("f-l6-b", &b_id), ("f-l6-c", &c_id)] {
            crate::face_store::upsert_face(&conn, &crate::face_store::FaceRecord {
                face_id: fid.into(),
                photo_id: pid.clone(),
                bbox_x: 0.1, bbox_y: 0.1, bbox_w: 0.3, bbox_h: 0.3,
                quality: Some(0.9), blur_score: None, noise_score: None,
                quality_rejected: false,
                model_version: "v1".into(),
                vector: vec![0.1, 0.2, 0.3],
                is_excluded: false,
                assigned_round: 1,
            })
            .unwrap();
        }
        crate::face_store::create_person(&conn, "per-l6", None, &[1.0, 0.0], None).unwrap();
        crate::face_store::assign_face_to_person(&conn, "f-l6-b", "per-l6", Some(0.9), "auto")
            .unwrap();
        crate::face_store::assign_face_to_person(&conn, "f-l6-c", "per-l6", Some(0.9), "auto")
            .unwrap();

        // ===== TC-L6a：隐藏生效后六视图 =====
        // 1) 分页：可见 = X、A、C
        let page = crate::scanner::list_photos_page(&conn, 10, 0).unwrap();
        assert_eq!(page.total, 3, "分页 total 应排除隐藏的 B");
        // 2) 年份
        let year_sum: i64 = crate::scanner::list_years(&conn)
            .unwrap()
            .iter()
            .map(|b| b.count)
            .sum();
        assert_eq!(year_sum, 3, "年份视图应排除隐藏的 B");
        // 3) 统计：photos=3；files = X 保留 1 + A 1 + C 1（B 的文件随照片隐藏不计）
        let st = crate::scanner::stats(&conn);
        assert_eq!(st["photos"], 3, "统计照片数应排除隐藏的 B");
        assert_eq!(st["files"], 3, "统计文件数应排除隐藏照片的文件");
        // 4) OCR：B 的关键词 0 命中，可见照片正常命中
        let hits = crate::ocr_store::search_text_in_image(&conn, "绝密", 10).unwrap();
        assert!(hits.is_empty(), "隐藏照片的 OCR 不应命中");
        assert_eq!(crate::ocr_store::search_text_in_image(&conn, "风光", 10).unwrap().len(), 1);
        assert_eq!(crate::ocr_store::search_text_in_image(&conn, "预算", 10).unwrap().len(), 1);
        // 5) 语义：可见性过滤后候选不含 B（search_text 内的同款过滤）
        let visible = visible_photo_ids(&conn).unwrap();
        let records = crate::vector_store::load_embeddings(&conn, "test-model").unwrap();
        let cand: Vec<&str> = records
            .iter()
            .filter(|r| visible.contains(&r.photo_id))
            .map(|r| r.photo_id.as_str())
            .collect();
        assert!(cand.contains(&a_id.as_str()));
        assert!(!cand.contains(&b_id.as_str()), "语义候选应排除隐藏的 B");
        assert_eq!(cand.len(), 3, "语义候选 = X、A、C");
        // 6) 人物：成员只剩可见的 C
        let album = crate::face_store::load_face_album(&conn, "v1").unwrap();
        let persons: Vec<_> = album.persons.iter().filter(|p| p.person_id == "per-l6").collect();
        assert_eq!(persons.len(), 1, "簇仍应存在（还有可见成员）");
        assert_eq!(
            persons[0].member_photo_ids,
            vec![c_id.clone()],
            "人物成员应排除隐藏的 B"
        );

        // ===== TC-L6b：undo 后重复全部检查 =====
        undo_core(&conn, &DedupeUndoInput { action_id: sim_action.action_id, confirm: true }).unwrap();
        undo_core(&conn, &DedupeUndoInput { action_id: x_action.action_id, confirm: true }).unwrap();

        let page = crate::scanner::list_photos_page(&conn, 10, 0).unwrap();
        assert_eq!(page.total, 4, "undo 后分页应恢复 4 张");
        let year_sum: i64 = crate::scanner::list_years(&conn)
            .unwrap()
            .iter()
            .map(|b| b.count)
            .sum();
        assert_eq!(year_sum, 4, "undo 后年份视图应恢复");
        let st = crate::scanner::stats(&conn);
        assert_eq!(st["photos"], 4, "undo 后统计照片数应恢复");
        assert_eq!(st["files"], 6, "undo 后统计文件数应恢复（X 3 + A 1 + B 1 + C 1）");
        assert_eq!(crate::ocr_store::search_text_in_image(&conn, "绝密", 10).unwrap().len(), 1);
        let visible = visible_photo_ids(&conn).unwrap();
        assert!(visible.contains(&b_id), "undo 后语义候选应含 B");
        let album = crate::face_store::load_face_album(&conn, "v1").unwrap();
        let persons: Vec<_> = album.persons.iter().filter(|p| p.person_id == "per-l6").collect();
        assert_eq!(persons[0].member_photo_ids.len(), 2, "undo 后人物成员应恢复");

        let _ = std::fs::remove_dir_all(&dir_x);
        let _ = std::fs::remove_dir_all(&dir_ab);
        let _ = std::fs::remove_dir_all(&dir_c);
    }

    /// 2026-12-08：删除原图（is_missing=1）后，照片应从所有视图消失（SPEC §99「变灰/消失」）。
    /// 此前 photo_visible_where 只过滤 dedupe_removed，删掉的照片仍显示、定位又报「文件不存在」。
    #[test]
    fn missing_files_hidden_from_all_views() {
        let conn = setup();
        // p1 单副本、p2 双副本（用于验证「还有一份存在仍可见」）
        conn.execute(
            "INSERT INTO photos (id, content_hash, taken_at, created_at, updated_at) VALUES ('p1','h1','2020-05-01T00:00:00Z','t','t')",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO photos (id, content_hash, taken_at, created_at, updated_at) VALUES ('p2','h2','2021-06-01T00:00:00Z','t','t')",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type) VALUES ('f1','p1','/a.png',1,'t','png')",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type) VALUES ('f2a','p2','/b1.png',1,'t','png')",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type) VALUES ('f2b','p2','/b2.png',1,'t','png')",
            [],
        ).unwrap();

        // 初始：两张都可见
        let page = crate::scanner::list_photos_page(&conn, 10, 0).unwrap();
        assert_eq!(page.total, 2, "初始两张都可见");

        // p1 的唯一副本被删（标缺失）→ 整张应从列表消失
        conn.execute("UPDATE files SET is_missing=1 WHERE id='f1'", []).unwrap();
        let page = crate::scanner::list_photos_page(&conn, 10, 0).unwrap();
        assert_eq!(page.total, 1, "p1 唯一副本缺失后应从列表消失");
        assert!(visible_photo_ids(&conn).unwrap().get("p1").is_none(), "p1 不应在可见集合");
        // 路径选择应返回 NULL（没有可用的存在副本）
        let fp: Option<String> = conn.query_row(
            &format!("SELECT {} FROM photos p WHERE p.id='p1'", visible_file_path_select("p")),
            [], |r| r.get(0),
        ).unwrap();
        assert!(fp.is_none(), "p1 全部副本缺失时路径应为 NULL（不再指向已删文件）");

        // p2 删掉一个副本，另一个仍在 → 仍可见，且路径指向仍存在的那个
        conn.execute("UPDATE files SET is_missing=1 WHERE id='f2a'", []).unwrap();
        let page = crate::scanner::list_photos_page(&conn, 10, 0).unwrap();
        assert_eq!(page.total, 1, "p2 仍有一个副本存在，仍可见");
        let fp2: String = conn.query_row(
            &format!("SELECT {} FROM photos p WHERE p.id='p2'", visible_file_path_select("p")),
            [], |r| r.get(0),
        ).unwrap();
        assert_eq!(fp2, "/b2.png", "路径应跳过缺失副本，指向仍存在的 /b2.png");

        // 年份视图、统计也应排除缺失照片
        let year_sum: i64 = crate::scanner::list_years(&conn).unwrap().iter().map(|b| b.count).sum();
        assert_eq!(year_sum, 1, "年份视图应只剩 p2");
    }
}
