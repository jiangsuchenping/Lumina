//! 照片星级 core（P1-10，验收 Q1–Q5）。
//!
//! 复用 `photos.rating`（迁移 0001 已存在，`INTEGER DEFAULT 0`），无 schema 变更。
//! 分层与 `tags.rs` 一致：本文件只做数据访问与范围校验，命令层在 `commands.rs` 薄封装。
//!
//! 为什么只改 `rating` 一列：该值是纯元数据，不涉及内容/路径变化。写 `updated_at`
//! 会让「最近更新」类查询产生噪声，因此**刻意不写**（DESIGN §2.1）。

use rusqlite::{params, Connection};
use serde::Serialize;

/// 星级上限（0 表示未评分）。
pub const MAX_RATING: i64 = 5;

/// 写入结果（CONTRACT §2 `RatingResult`）。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RatingResult {
    pub photo_id: String,
    pub rating: i64,
}

/// 读星级：无行 → `"照片不存在"`；NULL → 0。
pub fn get_rating(conn: &Connection, photo_id: &str) -> Result<i64, String> {
    conn.query_row(
        "SELECT COALESCE(rating, 0) FROM photos WHERE id=?1",
        params![photo_id],
        |r| r.get(0),
    )
    .map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => "照片不存在".to_string(),
        other => other.to_string(),
    })
}

/// 写星级：范围校验 → UPDATE，用 `rows_affected` 判存在性。
///
/// 不先 SELECT：两次查询之间有删除窗口（TOCTOU），且 `rows_affected == 0`
/// 本身就是「目标不存在」的准确答案。
pub fn set_rating(conn: &Connection, photo_id: &str, rating: i64) -> Result<i64, String> {
    if !(0..=MAX_RATING).contains(&rating) {
        return Err("星级只能是 0 到 5".into());
    }
    let changed = conn
        .execute(
            "UPDATE photos SET rating=?2 WHERE id=?1",
            params![photo_id, rating],
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("照片不存在".into());
    }
    Ok(rating)
}

// ===== 单测（内存库，不碰真实库）=====

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::{resolve, ArchiveRule};

    /// 最小 schema：`rating` / `dedupe_removed` / `taken_at` + 归档需要的 files 表。
    fn test_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE photos (
                 id TEXT PRIMARY KEY,
                 content_hash TEXT,
                 display_name TEXT,
                 taken_at TEXT,
                 rating INTEGER DEFAULT 0,
                 dedupe_removed INTEGER NOT NULL DEFAULT 0,
                 updated_at TEXT NOT NULL DEFAULT '');
             CREATE TABLE files (
                 id TEXT PRIMARY KEY,
                 photo_id TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
                 path TEXT NOT NULL,
                 role TEXT,
                 dedupe_removed INTEGER NOT NULL DEFAULT 0,
                 is_missing INTEGER NOT NULL DEFAULT 0);",
        )
        .unwrap();
        conn
    }

    fn add_photo(conn: &Connection, id: &str, name: &str, taken: &str) -> String {
        conn.execute(
            "INSERT INTO photos (id, display_name, taken_at) VALUES (?1, ?2, ?3)",
            params![id, name, taken],
        )
        .unwrap();
        format!("{}-file", id)
    }

    fn add_file(conn: &Connection, file_id: &str, photo_id: &str, path: &str) {
        conn.execute(
            "INSERT INTO files (id, photo_id, path, role) VALUES (?1, ?2, ?3, 'primary')",
            params![file_id, photo_id, path],
        )
        .unwrap();
    }

    fn snapshot(conn: &Connection, id: &str) -> (Option<String>, Option<String>, i64) {
        conn.query_row(
            "SELECT display_name, taken_at, rating FROM photos WHERE id=?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    }

    // Q1：0..=5 往返 + 不影响其他照片与其他列
    #[test]
    fn rating_roundtrip_all_values() {
        let conn = test_conn();
        add_photo(&conn, "p1", "海边.jpg", "2024-05-01T10:00:00Z");
        add_photo(&conn, "p2", "山.jpg", "2023-01-02T08:00:00Z");
        set_rating(&conn, "p2", 2).unwrap();

        for v in 0..=MAX_RATING {
            assert_eq!(set_rating(&conn, "p1", v).unwrap(), v);
            assert_eq!(get_rating(&conn, "p1").unwrap(), v, "写 {v} 应读回 {v}");
            // 只改一列：另一张不变、本张的名称与拍摄时间不变
            assert_eq!(get_rating(&conn, "p2").unwrap(), 2);
            let (name, taken, rating) = snapshot(&conn, "p1");
            assert_eq!(name.as_deref(), Some("海边.jpg"));
            assert_eq!(taken.as_deref(), Some("2024-05-01T10:00:00Z"));
            assert_eq!(rating, v);
        }
    }

    // Q2：越界拒绝且零副作用；缺行报错
    #[test]
    fn rating_rejects_out_of_range_and_missing() {
        let conn = test_conn();
        add_photo(&conn, "p1", "a.jpg", "2024-05-01T10:00:00Z");
        set_rating(&conn, "p1", 3).unwrap();

        for bad in [-1, 6, 99] {
            let err = set_rating(&conn, "p1", bad).unwrap_err();
            assert!(err.contains("星级只能是 0 到 5"), "实际错误：{err}");
            assert_eq!(get_rating(&conn, "p1").unwrap(), 3, "越界不得改动原值");
        }

        assert_eq!(get_rating(&conn, "nope").unwrap_err(), "照片不存在");
        assert_eq!(
            set_rating(&conn, "nope", 1).unwrap_err(),
            "照片不存在",
            "UPDATE 影响 0 行即视为不存在"
        );
    }

    // Q5：评分喂给归档规则的星级下限
    #[test]
    fn rating_feeds_archive_min_rating() {
        let conn = test_conn();
        let dir = std::env::temp_dir().join(format!("lumina-rating-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();

        add_photo(&conn, "p1", "好照片.jpg", "2024-05-01T10:00:00Z");
        add_file(&conn, "f1", "p1", &dir.join("好照片.jpg").to_string_lossy());

        let rule = ArchiveRule {
            id: "r1".into(),
            name: "三星以上".into(),
            taken_from: None,
            taken_to: None,
            min_rating: 3,
            tag_ids: vec![],
            target_root: dir.to_string_lossy().to_string(),
            by_month: false,
            created_at: String::new(),
            updated_at: String::new(),
        };

        // 未评分 → 规则不命中
        assert_eq!(resolve(&conn, &rule).unwrap().len(), 0);

        // 3 星 → 命中
        set_rating(&conn, "p1", 3).unwrap();
        assert_eq!(resolve(&conn, &rule).unwrap().len(), 1);

        // 降到 2 星 → 不再命中
        set_rating(&conn, "p1", 2).unwrap();
        assert_eq!(resolve(&conn, &rule).unwrap().len(), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
