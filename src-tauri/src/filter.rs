//! P1-4 多维筛选查询与面板（后端 core）。
//!
//! - `filter_photos_core`：year / cameraMake / cameraModel / lensModel / colorBucket /
//!   tagIds（内部 OR）/ takenFrom / takenTo 任意 AND 组合；复用 P0-4 的 `PhotoPage`
//!   与稳定排序 `taken_at DESC, id DESC`，以及 P1-6 统一可见性 SQL。
//! - `filter_options_core`：年份 / 相机组合 / 镜头 / 色桶 / 标签 五条聚合。
//!
//! 动态 SQL 只拼固定列名与占位符，所有值一律参数绑定（SPEC §6）。
//! 日期按 `substr(taken_at,1,10)` 字符串比较，包含两端、不做时区转换（SPEC §2.5）；
//! 相机/镜头字段在 `metadata` 表，必须显式 JOIN（SPEC §1）。

use chrono::NaiveDate;
use rusqlite::types::Value;
use rusqlite::{params_from_iter, Connection};
use serde::{Deserialize, Serialize};

use crate::dominant_color::BUCKETS;
use crate::scanner::PhotoPage;

// ---------------------------------------------------------------------------
// 契约类型（CONTRACT §2）
// ---------------------------------------------------------------------------

/// 筛选入参。空对象 = 无筛选，语义必须与 `list_photos_page` 完全一致（J5）。
/// Serialize 仅供契约快照（hardening.rs）核对键名，命令入参仍是 Deserialize。
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterInput {
    pub year: Option<i32>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub color_bucket: Option<String>,
    /// 空数组 = 不过滤标签（J5）。`default`：前端无标签条件时不输出该键
    /// （真机 TC-R6 修复，见 `filter_input_json_without_tag_ids_deserializes`）。
    #[serde(default)]
    pub tag_ids: Vec<String>,
    pub taken_from: Option<String>, // YYYY-MM-DD
    pub taken_to: Option<String>,   // YYYY-MM-DD
    /// P1-11：星级下限（1..=5，语义 `p.rating >= N`）；缺省或 0 = 不限。
    pub min_rating: Option<i64>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterOptions {
    pub years: Vec<YearCount>,
    pub cameras: Vec<CameraOption>,
    pub lenses: Vec<ValueCount>,
    pub color_buckets: Vec<ValueCount>,
    pub tags: Vec<TagOption>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct YearCount {
    pub year: i32,
    pub count: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraOption {
    pub make: Option<String>,
    pub model: Option<String>,
    pub count: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValueCount {
    pub value: String,
    pub count: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagOption {
    pub value: String,
    pub label: String,
    pub count: i64,
}

// ---------------------------------------------------------------------------
// normalize（DESIGN §4）
// ---------------------------------------------------------------------------

/// 空串/纯空白归一化为 `None`（相机/镜头空字符串等价于没拍到）。
fn clean(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// 严格 `YYYY-MM-DD`：先卡长度与连字符位置（挡 `2025-1-1`），再校验真实日历日期。
/// P2-1 归档规则校验复用（文案由调用方按各自 CONTRACT 给出）。
pub(crate) fn validate_date(s: &str) -> bool {
    if s.len() != 10 || s.as_bytes()[4] != b'-' || s.as_bytes()[7] != b'-' {
        return false;
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}

fn validate_date_pair(from: &Option<String>, to: &Option<String>) -> Result<(), String> {
    for s in [from, to].into_iter().flatten() {
        if !validate_date(s) {
            return Err("日期格式应为 YYYY-MM-DD".into());
        }
    }
    if let (Some(f), Some(t)) = (from, to) {
        if f > t {
            return Err("开始日期不能晚于结束日期".into());
        }
    }
    Ok(())
}

/// 校验并归一化入参（错误文案按 CONTRACT §3 冻结）。
fn normalize(mut input: FilterInput) -> Result<FilterInput, String> {
    input.camera_make = clean(input.camera_make);
    input.camera_model = clean(input.camera_model);
    input.lens_model = clean(input.lens_model);
    input.color_bucket = clean(input.color_bucket);
    input.tag_ids.sort();
    input.tag_ids.dedup();
    if input.tag_ids.len() > 500 {
        return Err("最多 500 个标签".into());
    }
    if let Some(y) = input.year {
        if !(1900..=2100).contains(&y) {
            return Err("年份超出范围".into());
        }
    }
    if let Some(c) = &input.color_bucket {
        if !BUCKETS.contains(&c.as_str()) {
            return Err("颜色值无效".into());
        }
    }
    validate_date_pair(&input.taken_from, &input.taken_to)?;
    // P1-11：0 与缺省同义（都不限），归一掉让 SQL 分支与结果都更简单
    input.min_rating = match input.min_rating {
        Some(0) | None => None,
        Some(r) if (1..=5).contains(&r) => Some(r),
        Some(_) => return Err("星级下限只能是 1 到 5".into()),
    };
    input.limit = input.limit.clamp(1, 500);
    input.offset = input.offset.max(0);
    Ok(input)
}

// ---------------------------------------------------------------------------
// 查询
// ---------------------------------------------------------------------------

/// 多维筛选（J1–J5、J7a/J7b）。total 与 items 用同一 WHERE，在同一把锁内完成。
pub fn filter_photos_core(conn: &Connection, input: FilterInput) -> Result<PhotoPage, String> {
    let input = normalize(input)?;
    let visible = crate::dedupe::photo_visible_where("p");
    let file_path = crate::dedupe::visible_file_path_select("p");

    let mut wheres: Vec<String> = vec![visible];
    let mut vals: Vec<Value> = Vec::new();

    if let Some(y) = input.year {
        wheres.push("substr(p.taken_at,1,4) = ?".into());
        vals.push(Value::Text(y.to_string()));
    }
    if let Some(v) = &input.camera_make {
        wheres.push("m.camera_make = ?".into());
        vals.push(Value::Text(v.clone()));
    }
    if let Some(v) = &input.camera_model {
        wheres.push("m.camera_model = ?".into());
        vals.push(Value::Text(v.clone()));
    }
    if let Some(v) = &input.lens_model {
        wheres.push("m.lens_model = ?".into());
        vals.push(Value::Text(v.clone()));
    }
    if let Some(v) = &input.color_bucket {
        wheres.push("p.color_bucket = ?".into());
        vals.push(Value::Text(v.clone()));
    }
    if let Some(v) = &input.taken_from {
        wheres.push("substr(p.taken_at,1,10) >= ?".into());
        vals.push(Value::Text(v.clone()));
    }
    if let Some(v) = &input.taken_to {
        wheres.push("substr(p.taken_at,1,10) <= ?".into());
        vals.push(Value::Text(v.clone()));
    }
    if !input.tag_ids.is_empty() {
        let ph = vec!["?"; input.tag_ids.len()].join(",");
        wheres.push(format!(
            "EXISTS (SELECT 1 FROM photo_tags pt \
             WHERE pt.photo_id = p.id AND pt.tag_id IN ({ph}))"
        ));
        for t in &input.tag_ids {
            vals.push(Value::Text(t.clone()));
        }
    }
    // P1-11：星级下限（normalize 已把 0 归一为 None，这里只可能是 1..=5）
    if let Some(r) = input.min_rating {
        wheres.push("p.rating >= ?".into());
        vals.push(Value::Integer(r));
    }

    let where_sql = wheres.join(" AND ");
    // LEFT JOIN metadata：1:1（photo_id 是主键），相机条件出现时等价 INNER JOIN。
    let from_sql = "FROM photos p LEFT JOIN metadata m ON m.photo_id = p.id";

    let total: i64 = conn
        .query_row(
            &format!("SELECT COUNT(*) {from_sql} WHERE {where_sql}"),
            params_from_iter(vals.iter()),
            |r| r.get(0),
        )
        .map_err(|e| format!("筛选失败: {e}"))?;

    let exhausted = input.offset >= total;
    let items = if exhausted {
        Vec::new()
    } else {
        // 列与 list_photos_page 逐字一致，前端网格拿到同构 items（J5）。
        let sql = format!(
            "SELECT p.id, p.display_name, p.taken_at, p.width, p.height, \
             (SELECT path FROM thumbnails WHERE photo_id=p.id AND size='medium') AS thumb_path, \
             {file_path} AS file_path, \
             COALESCE(p.rating, 0) AS rating \
             {from_sql} WHERE {where_sql} \
             ORDER BY p.taken_at DESC, p.id DESC LIMIT ? OFFSET ?"
        );
        let mut page_vals = vals.clone();
        page_vals.push(Value::Integer(input.limit));
        page_vals.push(Value::Integer(input.offset));
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| format!("筛选失败: {e}"))?;
        let rows = stmt
            .query_map(params_from_iter(page_vals.iter()), |r| {
                Ok(serde_json::json!({
                    "id": r.get::<_, String>(0)?,
                    "name": r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    "takenAt": r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    "width": r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    "height": r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                    "thumbPath": r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                    "filePath": r.get::<_, Option<String>>(6)?.unwrap_or_default(),
                    // P1-12：与 list_photos_page 同构（J5），SQL 已 COALESCE
                    "rating": r.get::<_, i64>(7)?,
                }))
            })
            .map_err(|e| format!("筛选失败: {e}"))?;
        rows.filter_map(|r| r.ok()).collect::<Vec<_>>()
    };

    Ok(PhotoPage {
        items,
        total,
        exhausted,
    })
}

/// 筛选面板下拉选项（J6）：5 条聚合 SQL，全部带 P1-6 可见性。
pub fn filter_options_core(conn: &Connection) -> Result<FilterOptions, String> {
    let visible = crate::dedupe::photo_visible_where("p");

    // 1) 年份
    let mut years = Vec::new();
    let sql = format!(
        "SELECT CAST(substr(p.taken_at,1,4) AS INTEGER) AS y, COUNT(*) AS n \
         FROM photos p WHERE {visible} AND p.taken_at IS NOT NULL \
         GROUP BY y ORDER BY n DESC, y DESC"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("筛选失败: {e}"))?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, i32>(0)?, r.get::<_, i64>(1)?)))
        .map_err(|e| format!("筛选失败: {e}"))?;
    for row in rows {
        let (year, count) = row.map_err(|e| format!("筛选失败: {e}"))?;
        years.push(YearCount { year, count });
    }

    // 2) 相机组合（make/model 来自 metadata）
    let mut cameras = Vec::new();
    let sql = format!(
        "SELECT m.camera_make, m.camera_model, COUNT(*) AS n \
         FROM photos p JOIN metadata m ON m.photo_id = p.id \
         WHERE {visible} AND (m.camera_make IS NOT NULL OR m.camera_model IS NOT NULL) \
         GROUP BY m.camera_make, m.camera_model \
         ORDER BY n DESC, m.camera_make, m.camera_model"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("筛选失败: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })
        .map_err(|e| format!("筛选失败: {e}"))?;
    for row in rows {
        let (make, model, count) = row.map_err(|e| format!("筛选失败: {e}"))?;
        cameras.push(CameraOption {
            make,
            model,
            count,
        });
    }

    // 3) 镜头
    let mut lenses = Vec::new();
    let sql = format!(
        "SELECT m.lens_model AS v, COUNT(*) AS n \
         FROM photos p JOIN metadata m ON m.photo_id = p.id \
         WHERE {visible} AND m.lens_model IS NOT NULL AND m.lens_model <> '' \
         GROUP BY m.lens_model ORDER BY n DESC, m.lens_model"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("筛选失败: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })
        .map_err(|e| format!("筛选失败: {e}"))?;
    for row in rows {
        let (value, count) = row.map_err(|e| format!("筛选失败: {e}"))?;
        lenses.push(ValueCount { value, count });
    }

    // 4) 色桶
    let mut color_buckets = Vec::new();
    let sql = format!(
        "SELECT p.color_bucket AS v, COUNT(*) AS n \
         FROM photos p WHERE {visible} AND p.color_bucket IS NOT NULL \
         GROUP BY p.color_bucket ORDER BY n DESC, p.color_bucket"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("筛选失败: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })
        .map_err(|e| format!("筛选失败: {e}"))?;
    for row in rows {
        let (value, count) = row.map_err(|e| format!("筛选失败: {e}"))?;
        color_buckets.push(ValueCount { value, count });
    }

    // 5) 标签计数
    let mut tags = Vec::new();
    let sql = format!(
        "SELECT t.id, t.name, COUNT(pt.photo_id) AS n \
         FROM tags t \
         JOIN photo_tags pt ON pt.tag_id = t.id \
         JOIN photos p ON p.id = pt.photo_id \
         WHERE {visible} \
         GROUP BY t.id \
         ORDER BY n DESC, t.name COLLATE NOCASE, t.id"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("筛选失败: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })
        .map_err(|e| format!("筛选失败: {e}"))?;
    for row in rows {
        let (value, label, count) = row.map_err(|e| format!("筛选失败: {e}"))?;
        tags.push(TagOption {
            value,
            label,
            count,
        });
    }

    Ok(FilterOptions {
        years,
        cameras,
        lenses,
        color_buckets,
        tags,
    })
}

// ---------------------------------------------------------------------------
// 测试（TESTPLAN §2：TC-J1 ~ J7b）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use rusqlite::params;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        seed(&conn);
        conn
    }

    /// 30 张照片（TESTPLAN §3）：
    /// - 15 张 2024（p00~p14）/ 15 张 2025（p15~p29），taken_at 唯一；
    /// - 相机只写 metadata：前 15 Sony、后 15 Canon；偶数 A7 / 奇数 5D；
    /// - 色桶 i%3 → red/blue/green 各 10；
    /// - 镜头 i%4==0 → "FE 50mm"（8 张）；
    /// - 标签：tA=i<12（12）、tB=i<6（6）、tC=15<=i<25（10）；
    /// - p29 照片级 `dedupe_removed=1` → 可见 29 张。
    fn seed(conn: &Connection) {
        for i in 0..30 {
            let id = format!("p{i:02}");
            let year = if i < 15 { 2024 } else { 2025 };
            let taken = format!("{year}-{:02}-{:02}T08:30:00", (i % 12) + 1, (i % 28) + 1);
            let bucket = ["red", "blue", "green"][i % 3];
            conn.execute(
                "INSERT INTO photos (id, content_hash, taken_at, created_at, updated_at, color_bucket) \
                 VALUES (?1, ?1, ?2, 't', 't', ?3)",
                params![id, taken, bucket],
            )
            .unwrap();
            let make = if i < 15 { "Sony" } else { "Canon" };
            let model = if i % 2 == 0 { "A7" } else { "5D" };
            let lens = if i % 4 == 0 { Some("FE 50mm") } else { None };
            conn.execute(
                "INSERT INTO metadata (photo_id, camera_make, camera_model, lens_model) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![id, make, model, lens],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO tags (id, name) VALUES \
             ('tA','tagA'), ('tB','tagB'), ('tC','tagC')",
            [],
        )
        .unwrap();
        for i in 0..12 {
            conn.execute(
                "INSERT INTO photo_tags (photo_id, tag_id) VALUES (?1, 'tA')",
                [format!("p{i:02}")],
            )
            .unwrap();
        }
        for i in 0..6 {
            conn.execute(
                "INSERT INTO photo_tags (photo_id, tag_id) VALUES (?1, 'tB')",
                [format!("p{i:02}")],
            )
            .unwrap();
        }
        for i in 15..25 {
            conn.execute(
                "INSERT INTO photo_tags (photo_id, tag_id) VALUES (?1, 'tC')",
                [format!("p{i:02}")],
            )
            .unwrap();
        }
        // 去重隐藏：照片级标记（P1-6），所有筛选/选项必须看不见它
        conn.execute("UPDATE photos SET dedupe_removed = 1 WHERE id = 'p29'", [])
            .unwrap();
    }

    fn input(f: impl FnOnce(&mut FilterInput)) -> FilterInput {
        // 默认 limit=500：normalize 会把 0 夹到 1（DESIGN §4），
        // 测试若要「看全量」必须显式给足 limit。
        let mut i = FilterInput {
            limit: 500,
            ..Default::default()
        };
        f(&mut i);
        i
    }

    fn ids(page: &PhotoPage) -> Vec<String> {
        page.items
            .iter()
            .map(|v| v["id"].as_str().unwrap().to_string())
            .collect()
    }

    /// P1-11 造数：p00..p05 依次 0..=5 星；其余照片保持 0（未评分）。
    /// p29 在 `seed` 里已 `dedupe_removed=1`，不可见。
    fn seed_ratings(conn: &Connection) {
        for (i, r) in [0i64, 1, 2, 3, 4, 5].iter().enumerate() {
            conn.execute(
                "UPDATE photos SET rating=?1 WHERE id=?2",
                params![r, format!("p{i:02}")],
            )
            .unwrap();
        }
    }

    fn sorted(mut v: Vec<String>) -> Vec<String> {
        v.sort();
        v
    }

    /// R1：星级下限只保留 >= N 的照片。
    #[test]
    fn filter_min_rating_threshold() {
        let conn = setup();
        seed_ratings(&conn);

        let p = filter_photos_core(&conn, input(|i| i.min_rating = Some(3))).unwrap();
        assert_eq!(p.total, 3, "3/4/5 星各 1 张");
        assert_eq!(sorted(ids(&p)), vec!["p03", "p04", "p05"]);

        let p = filter_photos_core(&conn, input(|i| i.min_rating = Some(5))).unwrap();
        assert_eq!(sorted(ids(&p)), vec!["p05"]);

        let p = filter_photos_core(&conn, input(|i| i.min_rating = Some(1))).unwrap();
        assert_eq!(p.total, 5, "1..=5 星共 5 张，0 星（p00 及其余）被排除");
        assert!(!ids(&p).contains(&"p00".to_string()));
    }

    /// R2：缺省与 0 都不限，结果与改动前基线逐行一致。
    #[test]
    fn filter_min_rating_absent_matches_baseline() {
        let conn = setup();
        seed_ratings(&conn);

        let base = filter_photos_core(&conn, input(|_| {})).unwrap();
        let none = filter_photos_core(&conn, input(|i| i.min_rating = None)).unwrap();
        let zero = filter_photos_core(&conn, input(|i| i.min_rating = Some(0))).unwrap();

        assert_eq!(base.total, 29, "30 张里 p29 被去重隐藏");
        assert_eq!(none.total, base.total);
        assert_eq!(zero.total, base.total, "0 归一为不限");
        assert_eq!(ids(&none), ids(&base));
        assert_eq!(ids(&zero), ids(&base));
    }

    /// 真机 TC-R6（2026-12-07）：前端 `buildFilterInput` 无标签条件时**不输出** `tagIds`
    /// （filterLogic.ts L122-123 条件输出），而 `tag_ids: Vec<String>` 若无 `serde(default)`
    /// 会在 IPC 反序列化时报 `missing field tagIds` → `ensurePages` 静默 catch →
    /// 筛选一激活网格卡死骨架。J5 语义「空对象 = 无筛选」要求入参字段全可缺省。
    #[test]
    fn filter_input_json_without_tag_ids_deserializes() {
        let v: FilterInput =
            serde_json::from_str(r#"{"limit":200,"offset":0,"minRating":3}"#).unwrap();
        assert!(v.tag_ids.is_empty(), "缺 tagIds 应宽容为不限");
        assert_eq!(v.min_rating, Some(3));
        assert!(v.year.is_none());

        // 空对象 = 无筛选（J5）
        let v: FilterInput = serde_json::from_str(r#"{"limit":10,"offset":0}"#).unwrap();
        assert!(v.tag_ids.is_empty());
    }

    /// R3：越界拒绝且无副作用；无匹配时返回空页而非错误。
    #[test]
    fn filter_min_rating_rejects_out_of_range() {
        let conn = setup();
        seed_ratings(&conn);

        for bad in [-1i64, 6, 99] {
            // PhotoPage 未实现 Debug，用 .err() 取错误而不是 unwrap_err()
            let err = filter_photos_core(&conn, input(|i| i.min_rating = Some(bad)))
                .err()
                .expect("越界应报错");
            assert_eq!(err, "星级下限只能是 1 到 5", "bad={bad}");
        }

        // 拒绝路径没有留下副作用：合法查询照常
        let p = filter_photos_core(&conn, input(|i| i.min_rating = Some(4))).unwrap();
        assert_eq!(p.total, 2);

        // 无匹配 → 空页（不是错误）
        let p = filter_photos_core(
            &conn,
            input(|i| {
                i.year = Some(2025);
                i.min_rating = Some(1);
            }),
        )
        .unwrap();
        assert_eq!(p.total, 0);
        assert!(p.items.is_empty());
        assert!(p.exhausted);
    }

    /// R4：与年份条件 AND 组合（不是 OR）。
    #[test]
    fn filter_min_rating_combines_with_other_conditions() {
        let conn = setup();
        seed_ratings(&conn);

        // 2024（p00..p14）+ >=4 星 → p04、p05
        let p = filter_photos_core(
            &conn,
            input(|i| {
                i.year = Some(2024);
                i.min_rating = Some(4);
            }),
        )
        .unwrap();
        assert_eq!(sorted(ids(&p)), vec!["p04", "p05"]);

        // 2025 + >=1 星 → 空（2025 的照片都是 0 星）
        let p = filter_photos_core(
            &conn,
            input(|i| {
                i.year = Some(2025);
                i.min_rating = Some(2);
            }),
        )
        .unwrap();
        assert_eq!(p.total, 0);
    }

    /// J1：单维 year 正确（2024→15、2025→14，p29 隐藏）。
    #[test]
    fn filter_by_single_dimension() {
        let conn = setup();
        let p = filter_photos_core(&conn, input(|i| i.year = Some(2024))).unwrap();
        assert_eq!(p.total, 15);
        assert_eq!(p.items.len(), 15);
        let p = filter_photos_core(&conn, input(|i| i.year = Some(2025))).unwrap();
        assert_eq!(p.total, 14, "p29 已去重隐藏，2025 只剩 14 张");
        assert!(ids(&p)
            .iter()
            .all(|id| id.as_str() >= "p15" && id.as_str() <= "p28"));
        // 零结果是空页不是错误（SPEC §5.4）
        let p = filter_photos_core(&conn, input(|i| i.year = Some(1901))).unwrap();
        assert_eq!(p.total, 0);
        assert!(p.items.is_empty());
        assert!(p.exhausted, "offset 0 >= total 0");
    }

    /// J2：年 + 相机 + 色桶 AND，相机列来自 metadata（photos 无相机列）。
    #[test]
    fn filter_combines_dimensions_with_and() {
        let conn = setup();
        let p = filter_photos_core(
            &conn,
            input(|i| {
                i.year = Some(2025);
                i.camera_make = Some("Canon".into());
                i.color_bucket = Some("blue".into());
            }),
        )
        .unwrap();
        // 2025 可见 p15..p28，i%3==1 → 16/19/22/25/28；
        // taken_at 由 month=(i%12)+1、day=(i%28)+1 决定，按其倒序：
        // p22(11-23) > p19(08-20) > p16(05-17) > p28(05-01) > p25(02-26)
        assert_eq!(p.total, 5);
        assert_eq!(
            ids(&p),
            vec!["p22", "p19", "p16", "p28", "p25"],
            "按 taken_at DESC, id DESC 排序"
        );
        // 单独相机维度：Canon = 14（15 张里 p29 隐藏）
        let p = filter_photos_core(
            &conn,
            input(|i| i.camera_make = Some("Canon".into())),
        )
        .unwrap();
        assert_eq!(p.total, 14);
        // 空字符串相机归一化为「不过滤」（DESIGN §3.1）
        let p = filter_photos_core(
            &conn,
            input(|i| i.camera_make = Some("   ".into())),
        )
        .unwrap();
        assert_eq!(p.total, 29, "空白相机条件等价于无条件");
    }

    /// J3：tagIds 内部 OR，且 normalize 去重后结果不变。
    #[test]
    fn filter_tag_ids_use_or_no_duplicates() {
        let conn = setup();
        let p = filter_photos_core(
            &conn,
            input(|i| i.tag_ids = vec!["tA".into(), "tB".into()]),
        )
        .unwrap();
        assert_eq!(p.total, 12, "tA(i<12) ∪ tB(i<6) = 12");
        let got = ids(&p);
        let mut uniq = got.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(uniq.len(), got.len(), "结果不得重复");

        // 重复 tagId 被 normalize 去重 → 同样 12 张
        let p2 = filter_photos_core(
            &conn,
            input(|i| i.tag_ids = vec!["tA".into(), "tA".into(), "tB".into()]),
        )
        .unwrap();
        assert_eq!(p2.total, 12);
        assert_eq!(ids(&p2), got, "去重不改变顺序");

        // 单标签 + 标签 AND（与其他维度）
        let p3 = filter_photos_core(
            &conn,
            input(|i| {
                i.tag_ids = vec!["tC".into()];
                i.year = Some(2025);
            }),
        )
        .unwrap();
        assert_eq!(p3.total, 10, "tC 全在 2025");
    }

    /// J4a：每页 7 翻页，29 张可见照片不重不漏。
    #[test]
    fn filter_pagination_is_stable() {
        let conn = setup();
        let mut all = Vec::new();
        for offset in (0..29).step_by(7) {
            let p = filter_photos_core(
                &conn,
                input(|i| {
                    i.limit = 7;
                    i.offset = offset;
                }),
            )
            .unwrap();
            assert_eq!(p.total, 29);
            assert_eq!(p.exhausted, offset >= 29, "exhausted 只在 offset 越过总数时为真");
            all.extend(ids(&p));
        }
        assert_eq!(all.len(), 29, "30 张减 1 张去重隐藏");
        let mut uniq = all.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(uniq.len(), 29, "翻页不重不漏");
    }

    /// J4b：同一 taken_at 的多张照片，筛选分页序列与 list_photos_page 完全一致
    /// （同序同 tie-breaker，5/5 全覆盖）。
    #[test]
    fn filter_pagination_matches_list_photos_page_on_ties() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        for i in 0..5 {
            conn.execute(
                "INSERT INTO photos (id, content_hash, taken_at, created_at, updated_at) \
                 VALUES (?1, ?1, '2023-05-05T10:00:00', 't', 't')",
                [format!("tie{i}")],
            )
            .unwrap();
        }
        let mut filter_ids = Vec::new();
        let mut list_ids = Vec::new();
        for offset in (0..5).step_by(2) {
            let f = filter_photos_core(
                &conn,
                input(|i| {
                    i.limit = 2;
                    i.offset = offset;
                }),
            )
            .unwrap();
            filter_ids.extend(ids(&f));
            let l = crate::scanner::list_photos_page(&conn, 2, offset).unwrap();
            list_ids.extend(ids(&l));
        }
        assert_eq!(filter_ids.len(), 5, "5/5 全覆盖");
        assert_eq!(filter_ids, list_ids, "与 list_photos_page 序列一致");
    }

    /// J5：空条件与 list_photos_page 的 total / 顺序完全一致，且遵守去重可见性。
    #[test]
    fn empty_filter_equals_list_photos_page() {
        let conn = setup();
        let f = filter_photos_core(&conn, input(|_| {})).unwrap();
        let l = crate::scanner::list_photos_page(&conn, 500, 0).unwrap();
        assert_eq!(f.total, 29, "空筛选遵守 P1-6 可见性");
        assert_eq!(f.total, l.total);
        assert_eq!(ids(&f), ids(&l), "顺序逐张一致");
        assert!(!ids(&f).contains(&"p29".to_string()), "隐藏照片不得出现");

        // exhausted 语义与 list_photos_page 一致
        let f = filter_photos_core(
            &conn,
            input(|i| {
                i.limit = 500;
                i.offset = 100;
            }),
        )
        .unwrap();
        assert!(f.exhausted);
        assert!(f.items.is_empty());
        assert_eq!(f.total, 29);
    }

    /// J6：filter_options 五条聚合计数正确（p29 隐藏后逐项核对）。
    #[test]
    fn filter_options_aggregates_metadata() {
        let conn = setup();
        let opt = filter_options_core(&conn).unwrap();

        // 年份：count DESC, year DESC
        assert_eq!(
            opt.years.iter().map(|y| (y.year, y.count)).collect::<Vec<_>>(),
            vec![(2024, 15), (2025, 14)]
        );

        // 相机组合（来自 metadata）：(Sony,A7)=8 (Sony,5D)=7 (Canon,A7)=7 (Canon,5D)=7
        let mut cam = std::collections::BTreeMap::new();
        for c in &opt.cameras {
            cam.insert((c.make.clone(), c.model.clone()), c.count);
        }
        assert_eq!(cam.len(), 4, "4 种 make/model 组合");
        let s = |v: &str| Some(v.to_string());
        assert_eq!(cam.get(&(s("Sony"), s("A7"))), Some(&8));
        assert_eq!(cam.get(&(s("Sony"), s("5D"))), Some(&7));
        assert_eq!(cam.get(&(s("Canon"), s("A7"))), Some(&7));
        assert_eq!(cam.get(&(s("Canon"), s("5D"))), Some(&7));

        // 镜头
        assert_eq!(opt.lenses.len(), 1);
        assert_eq!(opt.lenses[0].value, "FE 50mm");
        assert_eq!(opt.lenses[0].count, 8);

        // 色桶：red 10 / blue 10 / green 9（p29 是 green）
        let buckets = opt
            .color_buckets
            .iter()
            .map(|v| (v.value.as_str(), v.count))
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(buckets.get("red"), Some(&10));
        assert_eq!(buckets.get("blue"), Some(&10));
        assert_eq!(buckets.get("green"), Some(&9), "p29 隐藏后 green 少 1");

        // 标签：count DESC → tA 12 / tC 10 / tB 6
        assert_eq!(
            opt.tags.iter().map(|t| (t.value.as_str(), t.count)).collect::<Vec<_>>(),
            vec![("tA", 12), ("tC", 10), ("tB", 6)]
        );
        assert_eq!(opt.tags[0].label, "tagA");
    }

    /// J7a：takenFrom=takenTo=当天，00:00 与 23:59 两张都返回（子串包含两端）。
    #[test]
    fn filter_date_same_day_includes_both_ends() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        for (id, t) in [
            ("d1", "2023-03-03T00:00:00"),
            ("d2", "2023-03-03T23:59:59"),
            ("d3", "2023-03-04T00:00:00"),
        ] {
            conn.execute(
                "INSERT INTO photos (id, content_hash, taken_at, created_at, updated_at) \
                 VALUES (?1, ?1, ?2, 't', 't')",
                params![id, t],
            )
            .unwrap();
        }
        let p = filter_photos_core(
            &conn,
            input(|i| {
                i.taken_from = Some("2023-03-03".into());
                i.taken_to = Some("2023-03-03".into());
            }),
        )
        .unwrap();
        assert_eq!(p.total, 2, "当天两端都应命中");
        let mut got = ids(&p);
        got.sort();
        assert_eq!(got, vec!["d1", "d2"]);

        // 只给下界
        let p = filter_photos_core(
            &conn,
            input(|i| i.taken_from = Some("2023-03-03".into())),
        )
        .unwrap();
        assert_eq!(p.total, 3);
        // 只给上界
        let p =
            filter_photos_core(&conn, input(|i| i.taken_to = Some("2023-03-03".into())))
                .unwrap();
        assert_eq!(p.total, 2);
    }

    /// J7b：非法日期 / from>to / 年份 / 色桶 / 标签数全部按契约拒绝。
    #[test]
    fn filter_normalize_rejects_invalid_input() {
        let conn = setup();
        let cases: Vec<(FilterInput, &str)> = vec![
            (
                input(|i| i.taken_from = Some("2023/03/03".into())),
                "日期格式应为 YYYY-MM-DD",
            ),
            (
                input(|i| i.taken_from = Some("2023-2-3".into())),
                "日期格式应为 YYYY-MM-DD",
            ),
            (
                input(|i| i.taken_from = Some("2023-02-30".into())),
                "日期格式应为 YYYY-MM-DD",
            ),
            (
                input(|i| {
                    i.taken_from = Some("2023-03-04".into());
                    i.taken_to = Some("2023-03-03".into());
                }),
                "开始日期不能晚于结束日期",
            ),
            (input(|i| i.year = Some(1800)), "年份超出范围"),
            (
                input(|i| i.color_bucket = Some("pink".into())),
                "颜色值无效",
            ),
            (
                input(|i| i.tag_ids = (0..501).map(|n| format!("t{n}")).collect()),
                "最多 500 个标签",
            ),
        ];
        for (inp, want) in cases {
            let got = match filter_photos_core(&conn, inp) {
                Err(e) => e,
                Ok(_) => panic!("预期被拒绝但成功返回"),
            };
            assert_eq!(got, want, "错误文案必须与 CONTRACT §3 一致");
        }
        // 拒绝路径零副作用：总数仍是 29
        let p = filter_photos_core(&conn, input(|_| {})).unwrap();
        assert_eq!(p.total, 29);

        // limit/offset 归一化：0→1、负→0（不报错）
        let p = filter_photos_core(
            &conn,
            input(|i| {
                i.limit = 0;
                i.offset = -5;
            }),
        )
        .unwrap();
        assert_eq!(p.items.len(), 1, "limit clamp 到 1");
        assert_eq!(p.total, 29);
    }
}
