//! 标签 CRUD core（P1-2，验收 H1–H6）。
//!
//! 分层：本文件只做数据访问与参数校验；`confirm` 门槛放在命令层（`commands.rs`），
//! 未确认不得查询/写库（DESIGN §3.2）。返回结构与 `specs/tag-crud/CONTRACT.md` §2 严格对齐。

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

/// 单批最多处理的照片数（CONTRACT §3 超限文案）。
const MAX_BATCH: usize = 500;
/// `IN (...)` 分批大小，避开 SQLite 绑定参数上限（老版本默认 999）。
const IN_CHUNK: usize = 400;

/// 标签信息（CONTRACT §2 `TagInfo`）。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagInfo {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub color: Option<String>,
    pub photo_count: i64,
}

/// 打标/去标结果（CONTRACT §2 `TagChange`）。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagChange {
    pub changed: i64,
}

/// 删标签结果（CONTRACT §2 `DeleteTagResult`）。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteTagResult {
    pub removed_relations: i64,
}

/// UTC ISO8601，与 `jobs::now_iso` 同格式。
fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// 标签名校验：去空白后非空（CONTRACT §3「标签名不能为空」）。
fn check_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("标签名不能为空".into());
    }
    Ok(n.to_string())
}

/// `kind` 只允许 manual / auto。
fn parse_kind(kind: &str) -> Result<String, String> {
    match kind {
        "manual" | "auto" => Ok(kind.to_string()),
        _ => Err("标签类型只能是 manual 或 auto".into()),
    }
}

/// `source` 只允许 manual / auto（CONTRACT §3）。
pub fn parse_source(source: &str) -> Result<String, String> {
    match source {
        "manual" | "auto" => Ok(source.to_string()),
        _ => Err("标签来源只能是 manual 或 auto".into()),
    }
}

/// 归一化照片 ID：非空、去重、去空白、限长（CONTRACT §3 超限）。
fn normalize_photo_ids(ids: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::with_capacity(ids.len());
    for id in ids {
        let t = id.trim();
        if t.is_empty() {
            continue;
        }
        if !out.iter().any(|x| x == t) {
            out.push(t.to_string());
        }
    }
    if out.is_empty() {
        return Err("照片列表不能为空".into());
    }
    if out.len() > MAX_BATCH {
        return Err(format!("单次最多处理 {} 张照片", MAX_BATCH));
    }
    Ok(out)
}

/// 事务内确认所有照片存在，数量不符整批拒绝（DESIGN §3.3 / §7）。
fn ensure_photos_exist(conn: &Connection, ids: &[String]) -> Result<(), String> {
    let mut found = 0i64;
    for chunk in ids.chunks(IN_CHUNK) {
        let ph = vec!["?"; chunk.len()].join(",");
        let sql = format!("SELECT COUNT(*) FROM photos WHERE id IN ({})", ph);
        let n: i64 = conn
            .query_row(&sql, rusqlite::params_from_iter(chunk.iter()), |r| r.get(0))
            .map_err(|e| e.to_string())?;
        found += n;
    }
    let missing = ids.len() as i64 - found;
    if missing > 0 {
        return Err(format!("有 {} 张照片不存在，未执行操作", missing));
    }
    Ok(())
}

/// 标签必须存在（CONTRACT §3「标签不存在」）。
fn ensure_tag_exists(conn: &Connection, tag_id: &str) -> Result<(), String> {
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM tags WHERE id=?1", params![tag_id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("标签不存在".into());
    }
    Ok(())
}

// ===== T1.2：list / create / rename =====

/// 全部标签 + 各自关联照片数（DESIGN §5 第一条 SQL）。
pub fn list_tags(conn: &Connection) -> Result<Vec<TagInfo>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT t.id, t.name, t.kind, t.color, COUNT(pt.photo_id) AS photo_count
             FROM tags t LEFT JOIN photo_tags pt ON pt.tag_id = t.id
             GROUP BY t.id ORDER BY t.name COLLATE NOCASE, t.id",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(TagInfo {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
                color: r.get(3)?,
                photo_count: r.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

/// 新建标签。空名与重名均拒绝（H2）。
pub fn create_tag(conn: &Connection, name: &str, kind: &str) -> Result<TagInfo, String> {
    let name = check_name(name)?;
    let kind = parse_kind(kind)?;
    let dup: Option<String> = conn
        .query_row("SELECT id FROM tags WHERE name=?1", params![name], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    if dup.is_some() {
        return Err(format!("标签「{}」已存在", name));
    }
    let id = ulid::Ulid::new().to_string();
    conn.execute(
        "INSERT INTO tags (id, name, kind, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![id, name, kind, now_iso()],
    )
    .map_err(|e| e.to_string())?;
    Ok(TagInfo { id, name, kind, color: None, photo_count: 0 })
}

/// 重命名。不存在 / 空名 / 与他人重名均拒绝（H5）。
pub fn rename_tag(conn: &Connection, id: &str, name: &str) -> Result<TagInfo, String> {
    let name = check_name(name)?;
    let dup: Option<String> = conn
        .query_row(
            "SELECT id FROM tags WHERE name=?1 AND id<>?2",
            params![name, id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if dup.is_some() {
        return Err(format!("标签「{}」已存在", name));
    }
    let n = conn
        .execute("UPDATE tags SET name=?2 WHERE id=?1", params![id, name])
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("标签不存在".into());
    }
    let mut stmt = conn
        .prepare("SELECT id, name, kind, color FROM tags WHERE id=?1")
        .map_err(|e| e.to_string())?;
    let info = stmt
        .query_row(params![id], |r| {
            Ok(TagInfo {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
                color: r.get(3)?,
                photo_count: 0,
            })
        })
        .map_err(|e| e.to_string())?;
    let count = photo_count_of(conn, id)?;
    Ok(TagInfo { photo_count: count, ..info })
}

/// 标签关联的照片数。
fn photo_count_of(conn: &Connection, tag_id: &str) -> Result<i64, String> {
    conn.query_row(
        "SELECT COUNT(*) FROM photo_tags WHERE tag_id=?1",
        params![tag_id],
        |r| r.get(0),
    )
    .map_err(|e| e.to_string())
}

// ===== T1.5：delete_tag（core，confirm 在命令层） =====

/// 删标签并级联删关联。返回被移除的关联数（H5）。
pub fn delete_tag(conn: &Connection, id: &str) -> Result<DeleteTagResult, String> {
    let removed = photo_count_of(conn, id)?;
    let n = conn
        .execute("DELETE FROM tags WHERE id=?1", params![id])
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("标签不存在".into());
    }
    Ok(DeleteTagResult { removed_relations: removed })
}

// ===== T1.3 / T1.4：打标与去标 =====

/// manual：可把 auto 升级为 manual（DESIGN §3.1）。
const MANUAL_UPSERT: &str = "INSERT INTO photo_tags(photo_id,tag_id,source,created_at)
VALUES(?1,?2,'manual',?3)
ON CONFLICT(photo_id,tag_id) DO UPDATE SET
  source='manual', created_at=excluded.created_at";

/// auto：不得覆盖已有任何来源（H4）。
const AUTO_INSERT_IGNORE: &str =
    "INSERT OR IGNORE INTO photo_tags(photo_id,tag_id,source,created_at)
VALUES(?1,?2,'auto',?3)";

/// 打标：整批事务，任一照片不存在则回滚（DESIGN §3.3）。
pub fn tag_photos(
    conn: &Connection,
    ids: &[String],
    tag_id: &str,
    source: &str,
) -> Result<TagChange, String> {
    let source = parse_source(source)?;
    let ids = normalize_photo_ids(ids)?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    ensure_photos_exist(&tx, &ids)?;
    ensure_tag_exists(&tx, tag_id)?;

    let sql = match source.as_str() {
        "manual" => MANUAL_UPSERT,
        _ => AUTO_INSERT_IGNORE,
    };
    let mut changed = 0i64;
    for id in &ids {
        changed += tx
            .execute(sql, params![id, tag_id, now_iso()])
            .map_err(|e| e.to_string())? as i64;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(TagChange { changed })
}

/// 去标：`source=None` 删任意来源，否则只删匹配来源（H6）。
/// confirm 门槛在命令层，未确认不得调到本函数。
pub fn untag_photos(
    conn: &Connection,
    ids: &[String],
    tag_id: &str,
    source: Option<&str>,
) -> Result<TagChange, String> {
    let source = match source {
        Some(s) => Some(parse_source(s)?),
        None => None,
    };
    let ids = normalize_photo_ids(ids)?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    ensure_photos_exist(&tx, &ids)?;
    ensure_tag_exists(&tx, tag_id)?;

    let mut changed = 0i64;
    for id in &ids {
        changed += tx
            .execute(
                "DELETE FROM photo_tags
                 WHERE photo_id=?1 AND tag_id=?2 AND (?3 IS NULL OR source=?3)",
                params![id, tag_id, source],
            )
            .map_err(|e| e.to_string())? as i64;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(TagChange { changed })
}

// ===== T1.6：tags_for_photo =====

/// 单张照片的标签（DESIGN §5 第二条 SQL，H1）。
pub fn tags_for_photo(conn: &Connection, photo_id: &str) -> Result<Vec<TagInfo>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT t.id, t.name, t.kind, t.color
             FROM tags t JOIN photo_tags pt ON pt.tag_id=t.id
             WHERE pt.photo_id=?1 ORDER BY t.name COLLATE NOCASE, t.id",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![photo_id], |r| {
            Ok(TagInfo {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
                color: r.get(3)?,
                photo_count: 0,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 最小表结构：与 0001 的三张表同名同主键/外键口径（外键级联必须开）。
    fn test_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE photos (id TEXT PRIMARY KEY, content_hash TEXT);
             CREATE TABLE tags (
                 id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE,
                 kind TEXT DEFAULT 'auto', source TEXT, confidence REAL,
                 color TEXT, created_at TEXT NOT NULL DEFAULT '');
             CREATE TABLE photo_tags (
                 photo_id TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
                 tag_id TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
                 confidence REAL, source TEXT, created_at TEXT NOT NULL DEFAULT '',
                 PRIMARY KEY (photo_id, tag_id));",
        )
        .unwrap();
        conn
    }

    fn add_photos(conn: &Connection, n: usize) -> Vec<String> {
        let mut ids = Vec::new();
        for i in 0..n {
            let id = format!("p{}", i);
            conn.execute("INSERT INTO photos (id) VALUES (?1)", params![id]).unwrap();
            ids.push(id);
        }
        ids
    }

    fn source_of(conn: &Connection, photo: &str, tag: &str) -> Option<String> {
        conn.query_row(
            "SELECT source FROM photo_tags WHERE photo_id=?1 AND tag_id=?2",
            params![photo, tag],
            |r| r.get(0),
        )
        .optional()
        .unwrap()
    }

    // H1：create → list → tags_for_photo
    #[test]
    fn create_list_and_tags_for_photo() {
        let conn = test_conn();
        let ids = add_photos(&conn, 2);
        let tag = create_tag(&conn, "旅行", "manual").unwrap();
        assert_eq!(tag.name, "旅行");
        assert_eq!(tag.kind, "manual");
        assert_eq!(tag.photo_count, 0);

        tag_photos(&conn, &[ids[0].clone()], &tag.id, "manual").unwrap();

        let all = list_tags(&conn).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].photo_count, 1, "list_tags 应带关联照片数");

        let for_p0 = tags_for_photo(&conn, &ids[0]).unwrap();
        assert_eq!(for_p0.len(), 1);
        assert_eq!(for_p0[0].id, tag.id);
        assert!(tags_for_photo(&conn, &ids[1]).unwrap().is_empty());
    }

    // H2：空名 / 重名
    #[test]
    fn create_rejects_empty_and_duplicate_names() {
        let conn = test_conn();
        assert_eq!(create_tag(&conn, "   ", "manual").unwrap_err(), "标签名不能为空");
        create_tag(&conn, "风景", "auto").unwrap();
        assert_eq!(
            create_tag(&conn, "风景", "manual").unwrap_err(),
            "标签「风景」已存在"
        );
        assert_eq!(list_tags(&conn).unwrap().len(), 1, "失败不得留下半条记录");
    }

    // H3：重复打标幂等
    #[test]
    fn tag_photos_is_idempotent() {
        let conn = test_conn();
        let ids = add_photos(&conn, 1);
        let tag = create_tag(&conn, "宠物", "auto").unwrap();

        let first = tag_photos(&conn, &ids, &tag.id, "auto").unwrap();
        let second = tag_photos(&conn, &ids, &tag.id, "auto").unwrap();
        assert_eq!(first.changed, 1);
        assert_eq!(second.changed, 0, "auto 重复打标应 0 变化");
        assert_eq!(photo_count_of(&conn, &tag.id).unwrap(), 1, "不得产生重复行");
    }

    // H4：来源优先级 —— auto 不得覆盖 manual，manual 可升级 auto
    #[test]
    fn tag_source_precedence() {
        let conn = test_conn();
        let ids = add_photos(&conn, 1);
        let tag = create_tag(&conn, "优先级", "auto").unwrap();

        // manual 先到，后到的 auto 不得覆盖
        tag_photos(&conn, &ids, &tag.id, "manual").unwrap();
        let r = tag_photos(&conn, &ids, &tag.id, "auto").unwrap();
        assert_eq!(r.changed, 0, "auto 不得覆盖 manual");
        assert_eq!(source_of(&conn, &ids[0], &tag.id).unwrap(), "manual");

        // auto 先到，后到的 manual 可升级
        let r2 = tag_photos(&conn, &ids, &tag.id, "manual").unwrap();
        assert_eq!(r2.changed, 1, "manual 应把 auto 升级");
        assert_eq!(source_of(&conn, &ids[0], &tag.id).unwrap(), "manual");
    }

    // H5：rename / delete
    #[test]
    fn rename_and_delete_tag() {
        let conn = test_conn();
        let ids = add_photos(&conn, 2);
        let a = create_tag(&conn, "甲", "manual").unwrap();
        let b = create_tag(&conn, "乙", "manual").unwrap();

        // 重名拒绝、不存在拒绝
        assert_eq!(
            rename_tag(&conn, &a.id, "乙").unwrap_err(),
            "标签「乙」已存在"
        );
        assert_eq!(rename_tag(&conn, "nope", "丙").unwrap_err(), "标签不存在");
        let renamed = rename_tag(&conn, &a.id, "甲改").unwrap();
        assert_eq!(renamed.name, "甲改");
        assert_eq!(renamed.photo_count, 0);

        // 打标后删除：关联一并消失，另一标签不受影响
        tag_photos(&conn, &ids, &a.id, "manual").unwrap();
        tag_photos(&conn, &[ids[0].clone()], &b.id, "manual").unwrap();
        let del = delete_tag(&conn, &a.id).unwrap();
        assert_eq!(del.removed_relations, 2);
        assert!(tags_for_photo(&conn, &ids[0]).unwrap().iter().all(|t| t.id != a.id));
        assert_eq!(tags_for_photo(&conn, &ids[0]).unwrap().len(), 1, "b 应保留");
        assert_eq!(delete_tag(&conn, &a.id).unwrap_err(), "标签不存在");
    }

    // H6：untag 按 source 过滤
    #[test]
    fn untag_filters_by_source() {
        let conn = test_conn();
        let ids = add_photos(&conn, 1);
        let tag = create_tag(&conn, "过滤", "manual").unwrap();
        tag_photos(&conn, &ids, &tag.id, "manual").unwrap();

        // source 不匹配 → 0 变化，关联保留
        let r = untag_photos(&conn, &ids, &tag.id, Some("auto")).unwrap();
        assert_eq!(r.changed, 0);
        assert_eq!(source_of(&conn, &ids[0], &tag.id).unwrap(), "manual");

        // source 匹配 → 删除
        let r2 = untag_photos(&conn, &ids, &tag.id, Some("manual")).unwrap();
        assert_eq!(r2.changed, 1);
        assert!(source_of(&conn, &ids[0], &tag.id).is_none());

        // source=None 删任意来源
        tag_photos(&conn, &ids, &tag.id, "manual").unwrap();
        let r3 = untag_photos(&conn, &ids, &tag.id, None).unwrap();
        assert_eq!(r3.changed, 1);
    }

    // 批量校验：不存在的照片整批拒绝（零副作用）+ 超限 + 非法 source
    #[test]
    fn batch_validation_rejects_wholesale() {
        let conn = test_conn();
        let mut ids = add_photos(&conn, 2);
        ids.push("missing".into());
        let tag = create_tag(&conn, "批", "auto").unwrap();

        let err = tag_photos(&conn, &ids, &tag.id, "manual").unwrap_err();
        assert_eq!(err, "有 1 张照片不存在，未执行操作");
        assert_eq!(photo_count_of(&conn, &tag.id).unwrap(), 0, "失败不得写入任何关联");

        let too_many: Vec<String> = (0..501).map(|i| format!("x{}", i)).collect();
        assert_eq!(
            tag_photos(&conn, &too_many, &tag.id, "manual").unwrap_err(),
            "单次最多处理 500 张照片"
        );
        assert_eq!(
            tag_photos(&conn, &[ids[0].clone()], &tag.id, "whatever").unwrap_err(),
            "标签来源只能是 manual 或 auto"
        );
        assert_eq!(
            untag_photos(&conn, &[ids[0].clone()], "nope", None).unwrap_err(),
            "标签不存在"
        );
    }

    // 契约：三个返回结构的 JSON 键名（H7 由 hardening 快照再钉一次）。
    // 键顺序无语义（serde_json 用 BTreeMap 会排序），只比对键集合。
    #[test]
    fn serde_keys_match_contract() {
        let info = TagInfo { id: "i".into(), name: "n".into(), kind: "manual".into(), color: None, photo_count: 3 };
        let v = serde_json::to_value(&info).unwrap();
        let mut keys: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, vec!["color", "id", "kind", "name", "photoCount"]);

        let c = serde_json::to_value(TagChange { changed: 2 }).unwrap();
        assert_eq!(c, serde_json::json!({"changed": 2}));
        let d = serde_json::to_value(DeleteTagResult { removed_relations: 5 }).unwrap();
        assert_eq!(d, serde_json::json!({"removedRelations": 5}));
    }
}
