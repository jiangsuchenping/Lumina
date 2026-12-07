//! P1-14：P0-4 的 2 万条量级自动化（TESTPLAN §3.1 造数）。
//!
//! 真机 TC-D1/D4 要造 2 万条再开 CDP，但「分页无重无漏」与「年份 offset 累加守恒」
//! 是纯数据库判定，没必要靠数 DOM。这里用内存库跑同一份造数 SQL，
//! 帧率（D2）、画面（D5）、全链路（D6）仍留真机。

use std::collections::HashSet;
use std::time::Instant;

use lumina_lib::{db, scanner};

const SEED_SQL: &str = r#"
WITH RECURSIVE seq(n) AS (
  SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n < 20000
)
INSERT INTO photos (id, content_hash, display_name, width, height, taken_at, created_at, updated_at)
SELECT printf('vf-%05d', n), printf('vhash-%05d', n), printf('photo-%05d.jpg', n),
       4000, 3000,
       printf('%04d-%02d-%02dT%02d:00:00+00:00',
              2005 + (n % 20), 1 + (n % 12), 1 + (n % 28), n % 24),
       '2024-01-01T00:00:00+00:00', '2024-01-01T00:00:00+00:00'
FROM seq;
"#;

fn seed(conn: &rusqlite::Connection) {
    db::run_migrations(conn).unwrap();
    conn.execute(SEED_SQL, []).unwrap();
    let total: i64 = conn.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap();
    assert_eq!(total, 20000, "造数应为 2 万条");
}

/// D1/D4 量级：40 页 × 500 条无重无漏，且耗时有宽松上界。
#[test]
fn twenty_thousand_pagination_no_duplicate_or_loss() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    seed(&conn);

    let t0 = Instant::now();
    let mut ids = Vec::with_capacity(20000);
    for page in 0..40 {
        let result = scanner::list_photos_page(&conn, 500, page * 500).unwrap();
        assert_eq!(result.total, 20000, "total 应始终为 20000");
        assert_eq!(result.items.len(), 500, "第 {page} 页应有 500 条");
        assert!(!result.exhausted || page == 39, "只有最后一页可 exhausted");
        for item in result.items {
            ids.push(item["id"].as_str().unwrap().to_string());
        }
    }
    let elapsed = t0.elapsed();

    let unique: HashSet<String> = ids.iter().cloned().collect();
    assert_eq!(ids.len(), 20000);
    assert_eq!(unique.len(), 20000, "40 页出现重复 id");
    for i in 1..=20000 {
        assert!(unique.contains(&format!("vf-{i:05}")), "遗漏照片 vf-{i:05}");
    }
    assert!(elapsed.as_secs() < 5, "2 万条分页耗时 {:?} 超过 5s", elapsed);
    eprintln!("[P1-14-PAGE] pages=40 items=20000 unique=20000 elapsed={:?}", elapsed);
}

/// D4 量级：20 个年份桶 offset+count 守恒，且与 photo_offset_for_year 逐年一致。
#[test]
fn twenty_thousand_years_offsets_sum() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    seed(&conn);

    let years = scanner::list_years(&conn).unwrap();
    assert_eq!(years.len(), 20, "2005–2024 应有 20 个年份桶");
    let mut sum = 0i64;
    for bucket in &years {
        sum += bucket.count;
        assert_eq!(
            bucket.offset + bucket.count,
            sum,
            "年份 {} 的 offset+count 必须等于已累计总数",
            bucket.year
        );
        let offset = scanner::photo_offset_for_year(&conn, bucket.year as i64).unwrap();
        assert_eq!(offset.offset, bucket.offset, "年份 {} 的 offset 不一致", bucket.year);
        assert!(offset.exists, "年份 {} 应存在", bucket.year);
        eprintln!(
            "[P1-14-YEAR] year={} count={} offset={}",
            bucket.year, bucket.count, bucket.offset
        );
    }
    assert_eq!(sum, 20000, "20 个年份 count 累加必须为 20000");
}
