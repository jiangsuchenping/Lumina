//! P1-20：P0-5 真机用例 TC-E6（10 万条 index_report 计时）的聚合部分自动化。
//!
//! 真机步骤是在 10 万条造数库上用 CDP 计时 `invoke("index_report")` 5 次取中位数，
//! 期望 < 200ms。真正耗时来源是 `build_index_report` 的 SQLite 聚合查询；
//! 本测试在内存库造 10 万 photos + embeddings，直接测聚合 5 次取中位数。
//! 真机只剩「加上 Tauri IPC 后总耗时是否仍达标」的轻量复核。
//!
//! 不碰用户真实库（内存库），不改生产代码。

use std::path::PathBuf;
use std::time::Instant;

use lumina_lib::index_report::build_index_report;
use lumina_lib::model_registry::CLIP_MODEL_VERSION;

#[test]
fn tc_e6_index_report_100k_median_under_200ms() {
    let data_dir = std::env::temp_dir().join(format!("lumina-e6-{}", ulid::Ulid::new()));
    std::fs::create_dir_all(&data_dir).unwrap();
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    lumina_lib::db::run_migrations(&conn).unwrap();

    // 造 10 万 photos（P0-5 TESTPLAN §3.2 的造数 SQL）
    let t_seed = Instant::now();
    conn.execute_batch(&format!(
        "WITH RECURSIVE seq(n) AS (
           SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n < 100000
         )
         INSERT INTO photos (id, content_hash, display_name, taken_at, created_at, updated_at)
         SELECT printf('ir-%06d', n), printf('hash-%06d', n), printf('p%06d.jpg', n),
                '2024-01-01T00:00:00+00:00', '2024-01-01T00:00:00+00:00', '2024-01-01T00:00:00+00:00'
         FROM seq;
         INSERT INTO embeddings (photo_id, model_version, dim, vector, normalized, created_at)
         SELECT id, '{CLIP_MODEL_VERSION}', 512, randomblob(2048), 1, '2024-01-01T00:00:00+00:00'
         FROM photos WHERE id LIKE 'ir-%';"
    ))
    .unwrap();
    eprintln!("[TC-E6] 造数 10 万条耗时 {}ms", t_seed.elapsed().as_millis());

    // 预热一次（不计入 5 次），避免首次 prepare/缓存冷启动污染中位数
    build_index_report(&conn, &data_dir).unwrap();

    let mut times: Vec<u128> = Vec::new();
    let mut last = None;
    for _ in 0..5 {
        let t0 = Instant::now();
        last = Some(build_index_report(&conn, &data_dir).unwrap());
        times.push(t0.elapsed().as_millis());
    }
    times.sort_unstable();
    let median = times[2];
    let report = last.unwrap();

    // 防假达标：查询必须真的数到 10 万，而不是空库/被优化掉
    assert_eq!(report.photos, 100000, "E6 photos 数不对，计时无意义");
    let active = report.embeddings.iter().find(|g| g.active).expect("E6 应有 active 版本组");
    assert_eq!(active.count, 100000, "E6 当前版本向量数不对");
    assert_eq!(active.version, CLIP_MODEL_VERSION);

    eprintln!(
        "[TC-E6] times={:?} median={}ms photos={} emb={} version={}",
        times, median, report.photos, active.count, active.version
    );
    assert!(
        median < 200,
        "E6 10 万条 index_report 中位数 {}ms 应 < 200ms（5 次原始值 {:?}）",
        median, times
    );

    // 清理临时目录（内存库随 conn drop 释放）
    let _ = std::fs::remove_dir_all(PathBuf::from(&data_dir));
}
