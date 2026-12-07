//! 测试补强层（A 组零风险项）：契约快照 / 属性测试 / 迁移链幂等 / 并发压测。
//!
//! 全部跑在内存库或临时文件库，不碰真实索引库、不加载模型、不联网。
//! 与 `tests/*_e2e.rs` 互不干扰；`cargo test --lib` 不覆盖本文件，
//! 由 `scripts/test-all.sh` 的 `cargo test --tests` 统一执行。
//!
//! 契约快照的期望键名来自前端 TS interface（独立真值来源），
//! `tests/contract.test.mjs` 会交叉校验本文件的 CONTRACT_SNAPSHOTS 与前端源码，
//! 任一端漂移都会失败。

use lumina_lib::db;
use lumina_lib::jobs::{self, JobKind};
use lumina_lib::watcher::{WatchActionResult, WatchFailure, WatchStatus};
use serde::Serialize;
use serde_json::Value;

// CONTRACT_SNAPSHOT_BEGIN
// 格式：("TypeName", &["前端 interface 的键名，字母序"])
// 真值来源：src/App.vue / src/components/{IndexHealth,JobFailures,StartupError}.vue
pub const CONTRACT_SNAPSHOTS: &[(&str, &[&str])] = &[
    ("RunnerState", &["kind", "paused", "running"]),
    ("JobStats", &["cancelled", "done", "failed", "kind", "pending", "running", "total"]),
    ("FailureCounts", &["embed", "face", "faceBackfill", "ocr", "total"]),
    ("FailureRow", &[
        "attempts", "errorHint", "errorKind", "errorMsg", "fileName", "filePath",
        "finishedAt", "jobId", "kind", "photoId",
    ]),
    ("YearBucket", &["count", "offset", "year"]),
    ("YearOffset", &["exists", "offset"]),
    ("WatchStatus", &["active", "autostart", "degraded", "lastError", "lastEventAt", "rootCount"]),
    ("WatchActionResult", &["failed", "ok", "roots"]),
    ("IndexReport", &[
        "embeddings", "faces", "files", "filesMissing", "jobs", "lastScanAt",
        "modelDirOk", "ocr", "photos", "storage", "thumbs",
    ]),
    ("StorageUsage", &["elapsedMs", "thumbBytes", "thumbFiles"]),
    ("VerifyThumbs", &["checked", "hasMore", "missing", "total"]),
    ("StartupStatus", &["canRebuild", "dataDir", "message", "otherPid", "state"]),
    ("PhotoPage", &["exhausted", "items", "total"]),
    ("SearchHit", &["photoId", "score"]),
    ("TextSearchHit", &["photoId", "score", "snippet", "text"]),
    ("DuplicateGroup", &["contentHash", "count", "files", "name", "paths", "photoId"]),
    ("DedupeApplyInput", &[
        "confirm", "groupKey", "keepFileId", "keepPhotoId", "kind",
        "removeFileIds", "removePhotoIds",
    ]),
    ("DedupeUndoInput", &["actionId", "confirm"]),
    ("DedupeTarget", &["targetId", "targetKind"]),
    ("DedupeAction", &[
        "createdAt", "groupKey", "id", "keepId", "keepKind", "kind", "targets", "undoneAt",
    ]),
    ("DedupeApplyResult", &["actionId", "removed"]),
    ("DedupeUndoResult", &["restored"]),
    ("FilterInput", &[
        "cameraMake", "cameraModel", "colorBucket", "lensModel", "limit", "minRating", "offset",
        "tagIds", "takenFrom", "takenTo", "year",
    ]),
    ("FilterOptions", &["cameras", "colorBuckets", "lenses", "tags", "years"]),
    ("BackfillResult", &["computed", "failed", "skipped"]),
    ("TagInfo", &["color", "id", "kind", "name", "photoCount"]),
    ("TagChange", &["changed"]),
    ("DeleteTagResult", &["removedRelations"]),
    ("ColorBackfillResult", &["cancelled", "failed", "processed", "remaining", "skipped"]),
    ("ColorReport", &["byBucket", "remaining", "total", "withColor"]),
    // P1-5 人脸补漏（CONTRACT v2.1：类型带 Face 前缀，避开 image-hash BackfillResult）
    ("FaceBackfillResult", &["candidateFaces", "enqueuedJobs"]),
    ("FaceBackfillStatus", &["candidateFaces", "lastRunAt", "pendingJobs", "runningJobs"]),
    ("CancelFaceBackfillResult", &["cancelled"]),
    // P1-8 XMP sidecar（CONTRACT §2：三返回类型，键名字母序）
    ("XmpStatus", &["enabled", "lastSyncedAt", "sidecarCount"]),
    ("XmpWriteResult", &["failed", "skipped", "written"]),
    ("XmpImportResult", &["failed", "ratingsImported", "skipped", "tagsImported"]),
    // P2-1 规则归档（CONTRACT §2：六类型，键名字母序）
    ("ArchiveAction", &["createdAt", "failed", "id", "moved", "ruleId", "ruleName", "skipped", "undoneAt"]),
    ("ArchiveExecResult", &["failed", "moved", "skipped"]),
    ("ArchivePreview", &["items", "targetRoot", "total"]),
    ("ArchivePreviewItem", &["dstPath", "fileId", "fileName", "photoId", "srcPath", "takenAt"]),
    ("ArchiveRule", &["byMonth", "createdAt", "id", "minRating", "name", "tagIds", "takenFrom", "takenTo", "targetRoot", "updatedAt"]),
    ("ArchiveUndoResult", &["failed", "restored", "skipped"]),
    // 注：model_status / ocr_status / face_status 命令返回的是手工 json!，
    // 前端 interface 是其子集（且带 loaded/error/paths 等附加键），
    // 结构体本身带 snake_case 路径字段，不直接序列化给前端，故不进快照。
];
// CONTRACT_SNAPSHOT_END

fn assert_keys<T: Serialize>(name: &str, value: &T) {
    let expected = CONTRACT_SNAPSHOTS
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("契约快照缺少类型 {} 的期望键名", name))
        .1;
    let v = serde_json::to_value(value).expect("序列化失败");
    let mut actual: Vec<String> = v
        .as_object()
        .unwrap_or_else(|| panic!("{} 未序列化为 JSON 对象", name))
        .keys()
        .cloned()
        .collect();
    actual.sort();
    let expected: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
    assert_eq!(
        actual, expected,
        "{} 的 JSON 键名漂移：actual={:?} expected={:?}（期望值来自前端 TS interface）",
        name, actual, expected
    );
}

fn keys_of(v: &Value) -> Vec<String> {
    let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
    k.sort();
    k
}

// ============ 1. 契约快照：Rust 结构体 → JSON 键名 ============

#[test]
fn contract_snapshot_queue_and_failures() {
    use lumina_lib::commands::{RunnerState, BackfillResult, DuplicateGroup};
    use lumina_lib::jobs::{FailureCounts, FailureRow, JobStats};

    assert_keys("RunnerState", &RunnerState {
        kind: "embed".into(), running: true, paused: false,
    });
    assert_keys("JobStats", &JobStats {
        kind: "ocr".into(), pending: 1, running: 2, done: 3, failed: 4,
        cancelled: 5, total: 15,
    });
    assert_keys("FailureCounts", &FailureCounts {
        embed: 1, ocr: 2, face: 3, face_backfill: 4, total: 10,
    });
    assert_keys("FailureRow", &FailureRow {
        job_id: "j1".into(), kind: "embed".into(), photo_id: Some("p1".into()),
        file_name: "a.jpg".into(), file_path: "C:/a.jpg".into(),
        error_kind: "decode".into(), error_hint: "图片损坏".into(),
        error_msg: "raw".into(), attempts: 3, finished_at: "2026-01-01T00:00:00Z".into(),
    });
    assert_keys("DuplicateGroup", &DuplicateGroup {
        content_hash: "h".into(), photo_id: "p".into(), name: "n".into(),
        paths: vec!["a".into()],
        files: vec![lumina_lib::commands::DuplicateFile {
            file_id: "f1".into(), path: "a".into(),
        }],
        count: 1,
    });
    assert_keys("BackfillResult", &BackfillResult {
        computed: 1, skipped: 2, failed: 0,
    });
}

/// P1-6：去重决策与撤销闭环的输入/输出类型键名快照。
#[test]
fn contract_snapshot_dedupe_types() {
    use lumina_lib::dedupe::{
        DedupeAction, DedupeApplyInput, DedupeApplyResult, DedupeTarget, DedupeUndoInput,
        DedupeUndoResult,
    };

    assert_keys("DedupeApplyInput", &DedupeApplyInput {
        group_key: "exact:h".into(),
        kind: "exact".into(),
        keep_file_id: Some("f1".into()),
        remove_file_ids: vec!["f2".into()],
        keep_photo_id: None,
        remove_photo_ids: vec![],
        confirm: true,
    });
    assert_keys("DedupeUndoInput", &DedupeUndoInput {
        action_id: "a1".into(),
        confirm: true,
    });
    assert_keys("DedupeTarget", &DedupeTarget {
        target_kind: "file".into(),
        target_id: "f1".into(),
    });
    assert_keys("DedupeAction", &DedupeAction {
        id: "a1".into(),
        group_key: "exact:h".into(),
        kind: "exact".into(),
        keep_kind: "file".into(),
        keep_id: "f1".into(),
        targets: vec![DedupeTarget {
            target_kind: "file".into(),
            target_id: "f2".into(),
        }],
        created_at: "2026-12-04T00:00:00Z".into(),
        undone_at: None,
    });
    assert_keys("DedupeApplyResult", &DedupeApplyResult {
        action_id: "a1".into(),
        removed: 2,
    });
    assert_keys("DedupeUndoResult", &DedupeUndoResult { restored: 2 });
}

/// P1-4 多维筛选的入参与选项类型键名快照（J7 契约）。
#[test]
fn contract_snapshot_filter_types() {
    use lumina_lib::filter::{FilterInput, FilterOptions};

    assert_keys("FilterInput", &FilterInput {
        year: Some(2025),
        camera_make: Some("Sony".into()),
        camera_model: None,
        lens_model: None,
        color_bucket: Some("blue".into()),
        tag_ids: vec!["t1".into()],
        taken_from: Some("2025-01-01".into()),
        taken_to: None,
        min_rating: Some(3),
        limit: 200,
        offset: 0,
    });
    assert_keys("FilterOptions", &FilterOptions {
        years: vec![],
        cameras: vec![],
        lenses: vec![],
        color_buckets: vec![],
        tags: vec![],
    });
}

#[test]
fn contract_snapshot_index_report_and_watch() {
    use lumina_lib::index_report::{
        EmbeddingGroup, FaceStats, IndexReport, JobStatsLite, OcrStats, StorageStats,
        StorageUsage, ThumbStats, VerifyThumbs,
    };

    assert_keys("IndexReport", &IndexReport {
        photos: 1, files: 2, files_missing: 0,
        thumbs: ThumbStats { records: 1 },
        embeddings: vec![EmbeddingGroup {
            version: "v2".into(), count: 1, active: true,
        }],
        ocr: OcrStats { docs: 1, active_docs: 1, engine: "e".into() },
        faces: FaceStats { total: 1, excluded: 0, persons: 1, engine: "e".into() },
        jobs: JobStatsLite { pending: 0, running: 0, failed: 0 },
        storage: StorageStats { db_bytes: 1, wal_bytes: 0 },
        last_scan_at: None,
        model_dir_ok: true,
    });
    assert_keys("StorageUsage", &StorageUsage {
        thumb_bytes: 1, thumb_files: 2, elapsed_ms: 3,
    });
    assert_keys("VerifyThumbs", &VerifyThumbs {
        checked: 1, missing: vec!["p".into()], has_more: false, total: 2,
    });
    assert_keys("WatchStatus", &WatchStatus {
        active: true, root_count: 1, degraded: vec![], last_event_at: None,
        last_error: None, autostart: true,
    });
    assert_keys("WatchActionResult", &WatchActionResult {
        ok: true, roots: 1,
        failed: vec![WatchFailure { path: "p".into(), reason: "r".into() }],
    });
}

#[test]
fn contract_snapshot_startup_search_and_model_status() {
    use lumina_lib::ocr_store::TextSearchHit;
    use lumina_lib::scanner::{PhotoPage, YearBucket, YearOffset};
    use lumina_lib::startup::StartupStatus;
    use lumina_lib::vector_store::SearchHit;

    assert_keys("StartupStatus", &StartupStatus {
        state: "ok".into(), message: None, data_dir: "D".into(),
        can_rebuild: false, other_pid: None,
    });
    assert_keys("YearBucket", &YearBucket { year: 2026, count: 1, offset: 0 });
    assert_keys("YearOffset", &YearOffset { offset: 0, exists: true });
    assert_keys("PhotoPage", &PhotoPage {
        items: vec![serde_json::json!({})], total: 1, exhausted: true,
    });
    assert_keys("SearchHit", &SearchHit { photo_id: "p".into(), score: 0.5 });
    assert_keys("TextSearchHit", &TextSearchHit {
        photo_id: "p".into(), text: "t".into(), snippet: "s".into(), score: 1.0,
    });
}

/// P1-2 标签 CRUD 的三个返回结构（H7）。
#[test]
fn contract_snapshot_tags() {
    use lumina_lib::tags::{DeleteTagResult, TagChange, TagInfo};

    assert_keys("TagInfo", &TagInfo {
        id: "t".into(),
        name: "n".into(),
        kind: "manual".into(),
        color: None,
        photo_count: 3,
    });
    assert_keys("TagChange", &TagChange { changed: 1 });
    assert_keys("DeleteTagResult", &DeleteTagResult { removed_relations: 5 });
}

/// P1-3 主色回填的两个返回结构（I6 契约）。
#[test]
fn contract_snapshot_color_backfill() {
    use lumina_lib::dominant_color::{ColorBackfillResult, ColorReport};

    assert_keys("ColorBackfillResult", &ColorBackfillResult {
        processed: 1,
        skipped: 2,
        failed: 3,
        cancelled: false,
        remaining: 4,
    });
    let mut by_bucket = std::collections::BTreeMap::new();
    by_bucket.insert("red".to_string(), 1);
    assert_keys("ColorReport", &ColorReport {
        total: 10,
        with_color: 8,
        remaining: 2,
        by_bucket,
    });
}

/// P1-5 人脸补漏三命令返回类型的键名快照（K6 / CONTRACT v2.1）。
#[test]
fn contract_snapshot_face_backfill_types() {
    use lumina_lib::commands::{CancelFaceBackfillResult, FaceBackfillResult, FaceBackfillStatus};

    assert_keys("FaceBackfillResult", &FaceBackfillResult {
        enqueued_jobs: 3,
        candidate_faces: 12,
    });
    assert_keys("FaceBackfillStatus", &FaceBackfillStatus {
        pending_jobs: 1,
        running_jobs: 0,
        candidate_faces: 12,
        last_run_at: None,
    });
    assert_keys("CancelFaceBackfillResult", &CancelFaceBackfillResult { cancelled: true });
}

/// P1-8 XMP sidecar 三返回类型的键名快照（CONTRACT §2 / N9）。
#[test]
fn contract_snapshot_xmp_types() {
    use lumina_lib::xmp::{XmpImportResult, XmpStatus, XmpWriteResult};

    assert_keys("XmpStatus", &XmpStatus {
        enabled: false,
        sidecar_count: 3,
        last_synced_at: Some("2026-12-04T00:00:00Z".into()),
    });
    assert_keys("XmpWriteResult", &XmpWriteResult {
        written: 2,
        skipped: 1,
        failed: 0,
    });
    assert_keys("XmpImportResult", &XmpImportResult {
        tags_imported: 2,
        ratings_imported: 1,
        skipped: 0,
        failed: 0,
    });
}

/// P2-1 规则归档六类型的键名快照（CONTRACT §2 / O10）。
#[test]
fn contract_snapshot_archive_types() {
    use lumina_lib::archive::{
        ArchiveAction, ArchiveExecResult, ArchivePreview, ArchivePreviewItem, ArchiveRule,
        ArchiveUndoResult,
    };

    assert_keys("ArchiveRule", &ArchiveRule {
        id: "r1".into(),
        name: "旧照".into(),
        taken_from: Some("2023-01-01".into()),
        taken_to: None,
        min_rating: 3,
        tag_ids: vec![],
        target_root: "C:/out".into(),
        by_month: true,
        created_at: "t".into(),
        updated_at: "t".into(),
    });
    assert_keys("ArchivePreviewItem", &ArchivePreviewItem {
        file_id: "f1".into(),
        photo_id: "p1".into(),
        file_name: "a.png".into(),
        src_path: "C:/src/a.png".into(),
        dst_path: "C:/out/2024-05/a.png".into(),
        taken_at: Some("2024-05-17T00:00:00Z".into()),
    });
    assert_keys("ArchivePreview", &ArchivePreview {
        items: vec![],
        total: 3,
        target_root: "C:/out".into(),
    });
    assert_keys("ArchiveExecResult", &ArchiveExecResult {
        moved: 3,
        skipped: 1,
        failed: 0,
    });
    assert_keys("ArchiveUndoResult", &ArchiveUndoResult {
        restored: 3,
        skipped: 0,
        failed: 0,
    });
    assert_keys("ArchiveAction", &ArchiveAction {
        id: "a1".into(),
        rule_id: Some("r1".into()),
        rule_name: "旧照".into(),
        created_at: "t".into(),
        undone_at: None,
        moved: 3,
        skipped: 1,
        failed: 0,
    });
}

#[test]
fn contract_snapshot_list_photos_item_keys() {
    // Photo 是命令内 serde_json::json! 手写的，前端 interface Photo 有 8 个键。
    // 用内存库 + 一条 photos 行驱动真实 list_photos，断言实际返回的键名。
    // P1-12 起多一个 rating（COALESCE 归一，未评分也是 0 而非 null）。
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    db::run_migrations(&conn).unwrap();
    conn.execute(
        "INSERT INTO photos (id, content_hash, display_name, taken_at, width, height, created_at, updated_at) \
         VALUES ('p1','h1','n1','2026-01-01T00:00:00+00:00',100,200,'t','t')",
        [],
    ).unwrap();
    let rows = lumina_lib::scanner::list_photos(&conn, 10, 0);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        keys_of(&rows[0]),
        vec!["filePath", "height", "id", "name", "rating", "takenAt", "thumbPath", "width"],
        "Photo 键名必须与前端 interface Photo 逐字一致"
    );
    assert_eq!(rows[0]["rating"].as_i64(), Some(0), "未评分照片的 rating 必须是 0，不能是 null");
}

// ============ 2. 属性测试：固定种子 PRNG + 边界值 ============

/// 固定种子 LCG（xorshift 风格），无需引入 proptest 依赖。
struct Lcg(u64);
impl Lcg {
    fn new(seed: u64) -> Self { Self(seed) }
    fn next(&mut self) -> u64 {
        // Numerical Recipes 常量，确定性、可复现
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0
    }
    fn below(&mut self, n: usize) -> usize { (self.next() % n as u64) as usize }
}

#[test]
fn property_bigram_terms_never_emit_unsafe_tokens() {
    use lumina_lib::ocr_store::{bigram_terms, build_match_query};

    let cjk = ['中', '文', '图', '片', '管', '理', '湖', '海', '日', '落'];
    let ascii = ['a', 'B', '3', 'x', 'Z', '9'];
    let noise = ['!', '"', '(', ')', 'O', 'R', ' ', '\t', '，', '。', '-', '_'];
    let mut rng = Lcg::new(0x4C_55_4D_49_4E_41);

    for _ in 0..2000 {
        let len = rng.below(40);
        let s: String = (0..len)
            .map(|_| match rng.below(10) {
                0..=5 => cjk[rng.below(cjk.len())],
                6..=7 => ascii[rng.below(ascii.len())],
                _ => noise[rng.below(noise.len())],
            })
            .collect();

        let terms = bigram_terms(&s);
        for t in &terms {
            assert!(!t.is_empty(), "词元不得为空: input={:?}", s);
            assert!(!t.contains(' '), "词元不得含空白: {:?}", t);
            // CJK 词元长度 1 或 2；ASCII 词元全小写
            if t.chars().all(|c| c.is_ascii()) {
                assert_eq!(*t, t.to_lowercase(), "ASCII 词元必须小写: {:?}", t);
                assert!(t.chars().all(|c| c.is_ascii_alphanumeric()), "ASCII 词元含非法字符: {:?}", t);
            } else {
                let n = t.chars().count();
                assert!(n == 1 || n == 2, "CJK 词元长度应为 1 或 2: {:?}", t);
            }
        }
        if let Some(q) = build_match_query(&s) {
            // 每个词元都被双引号包裹，OR/AND 只作为分隔符出现，无裸注入
            assert!(q.contains('"'), "MATCH 查询的词元必须加引号: {:?}", q);
            assert!(!q.contains("OR \"") && !q.contains("NEAR \""), "查询含裸布尔注入: {:?}", q);
        }
    }
}

#[test]
fn property_phash_hamming_is_metric_and_blob_roundtrips() {
    use lumina_lib::perceptual_hash::{from_blob, hamming};

    let mut rng = Lcg::new(0x50_48_41_53_48);
    for _ in 0..3000 {
        let mut a = [0u8; 8];
        let mut b = [0u8; 8];
        let mut c = [0u8; 8];
        for i in 0..8 {
            a[i] = rng.next() as u8;
            b[i] = rng.next() as u8;
            c[i] = rng.next() as u8;
        }
        let d_ab = hamming(&a, &b);
        assert!(d_ab <= 64, "汉明距离越界: {}", d_ab);
        assert_eq!(hamming(&a, &a), 0, "自反性失败");
        assert_eq!(hamming(&a, &b), hamming(&b, &a), "对称性失败");
        assert!(
            hamming(&a, &c) as u16 <= d_ab as u16 + hamming(&b, &c) as u16,
            "三角不等式失败"
        );
        let blob = Vec::from(a);
        assert_eq!(from_blob(&blob), Some(a), "8 字节 BLOB 往返失败");
        assert_eq!(from_blob(&blob[..rng.below(7)]), None, "非 8 字节应拒绝");
    }
}

#[test]
fn property_cosine_similarity_symmetric_and_bounded() {
    use lumina_lib::face::cosine_similarity;

    let mut rng = Lcg::new(0x43_4F_53_49_4E_45);
    for _ in 0..2000 {
        let n = 1 + rng.below(16);
        let a: Vec<f32> = (0..n).map(|_| (rng.below(2000) as f32 - 1000.0) / 1000.0).collect();
        let b: Vec<f32> = (0..n).map(|_| (rng.below(2000) as f32 - 1000.0) / 1000.0).collect();
        let ab = cosine_similarity(&a, &b);
        assert!((ab - cosine_similarity(&b, &a)).abs() < 1e-5, "点积对称性失败");
        assert!(ab.is_finite(), "点积出现 NaN/Inf");
        assert!(cosine_similarity(&a, &a) >= -1e-5, "向量自身点积不应为负");
        // 不等长时按最短长度计算，不得 panic
        let shorter = &a[..n - 1];
        let _ = cosine_similarity(shorter, &b);
    }
}

// ============ 3. 迁移链幂等：空库 → 当前版本，重复执行 ============

#[test]
fn migration_chain_is_idempotent_and_preserves_data() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();

    // 第一次：空库跑全链
    db::run_migrations(&conn).unwrap();
    let v: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
    assert_eq!(v, db::SCHEMA_VERSION, "空库迁移后 user_version 应为当前版本");

    // 造一行数据，验证重复迁移不破坏它
    conn.execute(
        "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES ('keep','hk','t','t')",
        [],
    ).unwrap();

    // 第二次：重复执行必须幂等（ALTER TABLE ADD COLUMN 曾在此踩坑）
    db::run_migrations(&conn).unwrap();
    let v2: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
    assert_eq!(v2, db::SCHEMA_VERSION, "重复迁移后 user_version 不应变化");

    // 完整性检查
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(integrity, "ok", "迁移后数据库完整性损坏");

    // 数据与关键结构仍在
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1, "重复迁移丢失了数据");
    for table in ["scan_roots", "photos", "files", "thumbnails", "embeddings",
                  "faces", "persons", "face_person", "image_hashes", "ocr_docs", "jobs",
                  "color_backfill_state", "color_backfill_items"] {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            rusqlite::params![table], |r| r.get(0),
        ).unwrap();
        assert!(exists, "关键表 {} 不存在", table);
    }
    // 0003 的 ADD COLUMN 与 0004 的唯一索引都要在
    let has_col: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('faces') WHERE name='quality_rejected')",
        [], |r| r.get(0),
    ).unwrap();
    assert!(has_col, "0003 的 faces.quality_rejected 列缺失");
    let has_idx: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='index' AND name='idx_jobs_active')",
        [], |r| r.get(0),
    ).unwrap();
    assert!(has_idx, "0004 的 idx_jobs_active 唯一索引缺失");
    // 0007 的 photos 三列与回填状态初始行都要在
    for col in ["dominant_color", "color_bucket", "color_version"] {
        let has: bool = conn.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM pragma_table_info('photos') WHERE name='{col}')"),
            [], |r| r.get(0),
        ).unwrap();
        assert!(has, "0007 的 photos.{col} 列缺失");
    }
    let state_rows: i64 = conn.query_row("SELECT COUNT(*) FROM color_backfill_state", [], |r| r.get(0)).unwrap();
    assert_eq!(state_rows, 1, "0007 应插入 color_backfill_state 初始行");
}

// ============ 4. 并发压测：多线程原子 claim ============

#[test]
fn concurrency_many_threads_claim_without_duplicate_or_loss() {
    use std::sync::{Arc, Mutex as StdMutex};
    use rusqlite::Connection;

    let dir = std::env::temp_dir().join(format!("lumina-hardening-claim-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.db");

    const N: usize = 40;
    // 主连接必须活到所有子线程结束：WAL 模式下最后一个连接关闭会 checkpoint
    // 并删除 -shm/-wal，此时多线程同时打开会竞态出 "readonly database"。
    let setup = Connection::open(&path).unwrap();
    setup.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=10000;").unwrap();
    db::run_migrations(&setup).unwrap();
    for i in 0..N {
        setup.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES (?1,?2,'t','t')",
            rusqlite::params![format!("p{}", i), format!("h{}", i)],
        ).unwrap();
    }
    assert_eq!(jobs::enqueue_missing(&setup, JobKind::Embed).unwrap(), N);

    let claimed: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(Vec::new()));
    let path_arc = Arc::new(path.clone());
    let mut handles = Vec::new();
    for _ in 0..8 {
        let p = path_arc.clone();
        let out = claimed.clone();
        handles.push(std::thread::spawn(move || {
            let conn = Connection::open(&*p).unwrap();
            conn.execute_batch("PRAGMA busy_timeout=10000;").unwrap();
            loop {
                match jobs::claim_next(&conn, JobKind::Embed).unwrap() {
                    Some(row) => out.lock().unwrap().push(row.id),
                    None => break,
                }
            }
        }));
    }
    for h in handles { h.join().unwrap(); }

    let ids = claimed.lock().unwrap().clone();
    assert_eq!(ids.len(), N, "claimed 总数应为 {}，实际 {}", N, ids.len());
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), N, "出现重复 claim：{} 条中只有 {} 个不同 id", ids.len(), unique.len());

    let running: i64 = setup.query_row(
        "SELECT COUNT(*) FROM jobs WHERE status='running'", [], |r| r.get(0),
    ).unwrap();
    assert_eq!(running, N as i64, "claimed 后应有 {} 条 running", N);

    drop(setup);
    let _ = std::fs::remove_dir_all(&dir);
}
