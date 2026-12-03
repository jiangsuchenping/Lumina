//! P0-5 索引诊断与手动重建：只读聚合模块。
//!
//! 红线（CONTRACT §5）：本模块**只读不写**，不调 `wal_checkpoint`，不开事务——
//! 打开诊断面板不得改变 `lumina.db` 的 mtime（E5）。所有会改数据的动作
//! （rebuild_index / regenerate_thumbs）在 `commands.rs`，不进这里。
//!
//! 拆分（DESIGN §0.2）：`index_report` 只含纯 SQL 聚合 + 两个文件 metadata()（<200ms 预算）；
//! 遍历缩略图目录的 `thumbBytes` 放独立命令 `storage_usage`（按需触发，<2s）。

use crate::model_registry;
use crate::thumbnail::Thumbnailer;
use rusqlite::Connection;
use std::path::Path;
use std::time::Instant;

/// 索引诊断报告（契约 §2.1）。只读、不含目录遍历（除两个文件体积）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexReport {
    pub photos: i64,
    pub files: i64,
    /// is_missing=1 的文件数
    pub files_missing: i64,
    pub thumbs: ThumbStats,
    /// 按 model_version 分组的向量；active = version == CLIP_MODEL_VERSION
    pub embeddings: Vec<EmbeddingGroup>,
    pub ocr: OcrStats,
    pub faces: FaceStats,
    pub jobs: JobStatsLite,
    /// 只放 db/wal 两个文件体积（不含缩略图，那个走 storage_usage）
    pub storage: StorageStats,
    pub last_scan_at: Option<String>,
    /// 语义模型目录是否存在且含视觉模型（.onnx）
    pub model_dir_ok: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThumbStats {
    /// medium 尺寸缩略图记录数（DB 有记录）
    pub records: i64,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingGroup {
    pub version: String,
    pub count: i64,
    /// 是否当前激活版本（== model_registry::CLIP_MODEL_VERSION）
    pub active: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrStats {
    /// 全部 OCR 文档数
    pub docs: i64,
    /// 当前引擎版本的文档数
    pub active_docs: i64,
    pub engine: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FaceStats {
    pub total: i64,
    pub excluded: i64,
    /// 只统计有成员的簇（WHERE EXISTS，不含空壳）——与 P0-1 空壳修复口径一致
    pub persons: i64,
    pub engine: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStatsLite {
    pub pending: i64,
    pub running: i64,
    pub failed: i64,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageStats {
    pub db_bytes: u64,
    pub wal_bytes: u64,
}

/// 缩略图目录占用（独立命令 storage_usage 返回，DESIGN §0.2）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageUsage {
    pub thumb_bytes: u64,
    pub thumb_files: u64,
    /// 计算耗时（毫秒）——目录遍历慢，让用户知道为什么慢
    pub elapsed_ms: u64,
}

fn count_one(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0)
}

/// 构建只读诊断报告（11 条聚合 SQL + 两个文件 metadata()，DESIGN §3.1）。
pub fn build_index_report(conn: &Connection, data_dir: &Path) -> Result<IndexReport, String> {
    let photos = count_one(conn, "SELECT COUNT(*) FROM photos");
    let files = count_one(conn, "SELECT COUNT(*) FROM files");
    let files_missing = count_one(conn, "SELECT COUNT(*) FROM files WHERE is_missing = 1");
    let thumbs_records = count_one(conn, "SELECT COUNT(*) FROM thumbnails WHERE size = 'medium'");

    // 向量按版本分组
    let embeddings = {
        let mut stmt = conn
            .prepare("SELECT model_version, COUNT(*) FROM embeddings GROUP BY model_version ORDER BY model_version")
            .map_err(|e| format!("读取向量分组失败: {}", e))?;
        let active = model_registry::CLIP_MODEL_VERSION.to_string();
        let rows = stmt
            .query_map([], |r| {
                Ok(EmbeddingGroup {
                    version: r.get::<_, String>(0)?,
                    count: r.get::<_, i64>(1)?,
                    active: false,
                })
            })
            .map_err(|e| format!("读取向量分组失败: {}", e))?;
        let mut vec: Vec<EmbeddingGroup> = rows
            .filter_map(|r| r.ok())
            .map(|mut g| {
                if g.version == active {
                    g.active = true;
                }
                g
            })
            .collect();
        // 契约 §6：当前版本无数据时，active 组可能为空（数组里不会有 active:true 项），
        // 这是合法状态，不补占位。
        vec.shrink_to_fit();
        vec
    };

    // OCR
    let ocr_docs = count_one(conn, "SELECT COUNT(*) FROM ocr_docs");
    let ocr_active_docs = {
        let v = model_registry::OCR_ENGINE_VERSION.to_string();
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM ocr_docs WHERE engine_version = ?1",
                rusqlite::params![v],
                |r| r.get(0),
            )
            .unwrap_or(0);
        n
    };
    let ocr = OcrStats {
        docs: ocr_docs,
        active_docs: ocr_active_docs,
        engine: model_registry::OCR_ENGINE_VERSION.to_string(),
    };

    // 人脸（persons 只算有成员的）
    let face_total = count_one(conn, "SELECT COUNT(*) FROM faces");
    let face_excluded = count_one(conn, "SELECT COUNT(*) FROM faces WHERE is_excluded = 1");
    let face_persons = count_one(
        conn,
        "SELECT COUNT(*) FROM persons p WHERE EXISTS (SELECT 1 FROM face_person fp WHERE fp.person_id = p.id)",
    );
    let faces = FaceStats {
        total: face_total,
        excluded: face_excluded,
        persons: face_persons,
        engine: model_registry::FACE_ENGINE_VERSION.to_string(),
    };

    // 任务（P0-1 未落地时 jobs 表可能不存在 → 全 0，不报错）
    let mut jobs = JobStatsLite { pending: 0, running: 0, failed: 0 };
    {
        let stmt = conn
            .prepare("SELECT status, COUNT(*) FROM jobs WHERE status IN ('pending','running','failed') GROUP BY status");
        if let Ok(mut s) = stmt {
            if let Ok(rows) = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
                for row in rows.flatten() {
                    match row.0.as_str() {
                        "pending" => jobs.pending = row.1,
                        "running" => jobs.running = row.1,
                        "failed" => jobs.failed = row.1,
                        _ => {}
                    }
                }
            }
        }
    }

    // 存储体积（两个文件 metadata，不遍历目录）
    let db_path = data_dir.join("lumina.db");
    let db_bytes = std::fs::metadata(&db_path).map(|m| m.len()).unwrap_or(0);
    let wal_bytes = std::fs::metadata(db_path.with_file_name("lumina.db-wal"))
        .map(|m| m.len())
        .unwrap_or(0);
    let storage = StorageStats { db_bytes, wal_bytes };

    // 最近扫描
    let last_scan_at: Option<String> = conn
        .query_row("SELECT MAX(last_scan_at) FROM scan_roots", [], |r| r.get(0))
        .ok();

    // 模型目录是否可用（语义搜索依赖视觉模型）
    let model_dir = model_registry::models_dir(data_dir);
    let vision = model_registry::vision_expected();
    let model_dir_ok = model_dir.join(&vision.name).is_file();

    Ok(IndexReport {
        photos,
        files,
        files_missing,
        thumbs: ThumbStats { records: thumbs_records },
        embeddings,
        ocr,
        faces,
        jobs,
        storage,
        last_scan_at,
        model_dir_ok,
    })
}

/// 缩略图检查结果（P0-5 T3.1 / E2，DESIGN §3.2）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyThumbs {
    /// 本批检查的缩略图记录数
    pub checked: i64,
    /// 缺失（`Path::exists()` 为 false）的 photo_id 列表
    pub missing: Vec<String>,
    /// 是否还有未检查的剩余（offset + limit < 总数）
    pub has_more: bool,
    /// medium 缩略图记录总数（面板显示「已检查 X/total」）
    pub total: i64,
}

/// 分页检查 medium 缩略图文件是否仍在磁盘上（只读，不调 wal_checkpoint）。
///
/// DESIGN §3.2：`SELECT photo_id, path FROM thumbnails WHERE size='medium'
/// ORDER BY photo_id LIMIT ?1 OFFSET ?2`，逐条 `Path::exists()`，收集不存在的。
/// 不并行（本地 SSD 上 `exists()` ~0.1ms，200 次 ~20ms，并行反引入线程开销）。
pub fn verify_thumbnails(conn: &Connection, limit: i64, offset: i64) -> Result<VerifyThumbs, String> {
    let lim = limit.clamp(1, 1000) as i64;
    let off = offset.max(0);
    let total: i64 = conn
        .query_row("SELECT COUNT(*) FROM thumbnails WHERE size='medium'", [], |r| r.get(0))
        .map_err(|e| format!("统计缩略图总数失败: {}", e))?;

    let mut stmt = conn
        .prepare(
            "SELECT photo_id, path FROM thumbnails WHERE size='medium' \
             ORDER BY photo_id LIMIT ?1 OFFSET ?2",
        )
        .map_err(|e| format!("检查缩略图失败: {}", e))?;
    let rows = stmt
        .query_map(rusqlite::params![lim, off], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|e| format!("检查缩略图失败: {}", e))?;

    let mut missing = Vec::new();
    let mut checked = 0i64;
    for row in rows.flatten() {
        checked += 1;
        if !std::path::Path::new(&row.1).exists() {
            missing.push(row.0);
        }
    }
    let has_more = off + checked < total;
    Ok(VerifyThumbs {
        checked,
        missing,
        has_more,
        total,
    })
}

/// 补生成单张 medium 缩略图（P0-5 T3.2 核心，DESIGN §3.4）。
///
/// 抽成纯函数以便单测（`commands.rs` 的 `regenerate_thumbs` 只是对一批 photo_id 循环调它）。
/// 只补缩略图，**不重新入库**（不重算 hash / EXIF）。
/// 取 `files` 中 `role='primary' 且 is_missing=0` 的原图路径，生成 400 缩略图到
/// `thumb_dir/{id}.jpg`，**成功才**写 `thumbnails` 记录（避免 DB 谎报有图）。
pub fn regenerate_one(conn: &Connection, thumb_dir: &Path, photo_id: &str) -> Result<(), String> {
    let path: Option<String> = conn
        .query_row(
            "SELECT f.path FROM files f \
             WHERE f.photo_id = ?1 AND f.role = 'primary' AND f.is_missing = 0 \
             LIMIT 1",
            rusqlite::params![photo_id],
            |r| r.get(0),
        )
        .ok();
    let path = match path {
        Some(p) => p,
        None => return Err(format!("原图缺失（primary/missing）: {}", photo_id)),
    };
    let src = std::path::Path::new(&path);
    if !src.exists() {
        return Err(format!("原图不存在: {}", path));
    }
    let engine = crate::thumbnail::RustThumbnailer;
    let thumb_path = thumb_dir.join(format!("{}.jpg", photo_id));
    engine.generate(src, &thumb_path, 400).map_err(|e| e.to_string())?;
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "INSERT OR REPLACE INTO thumbnails (photo_id, size, path, generated_at) \
         VALUES (?1, 'medium', ?2, ?3)",
        rusqlite::params![photo_id, thumb_path.to_string_lossy().to_string(), now],
    )
    .map_err(|e| format!("写缩略图记录失败: {}", e))?;
    Ok(())
}

/// 统计缩略图目录占用（独立命令 `storage_usage`，DESIGN §0.2）。
/// 遍历 `thumb_dir` 累加每个文件体积，返回 `{ thumbBytes, thumbFiles, elapsedMs }`。
/// 目录不可读返回 Err（面板显示"无法计算"占位，不影响 index_report 其它数据）。
pub fn storage_usage(thumb_dir: &Path) -> Result<StorageUsage, String> {
    let start = Instant::now();
    let mut thumb_bytes = 0u64;
    let mut thumb_files = 0u64;
    let rd = std::fs::read_dir(thumb_dir)
        .map_err(|e| format!("无法统计缩略图占用: {}", e))?;
    for entry in rd.flatten() {
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                thumb_bytes += meta.len();
                thumb_files += 1;
            }
        }
    }
    Ok(StorageUsage {
        thumb_bytes,
        thumb_files,
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::model_registry;

    /// 造一张照片 + 可选的 files / thumbnails / embeddings / ocr_docs / faces 记录
    fn insert_photo(conn: &Connection, id: &str, taken_at: &str) {
        conn.execute(
            "INSERT INTO photos (id, content_hash, taken_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, '2024-01-01T00:00:00+00:00', '2024-01-01T00:00:00+00:00')",
            rusqlite::params![id, format!("h-{}", id), taken_at],
        )
        .unwrap();
    }

    /// T1.3：造数（3 照片 / 2 向量含两版本 / 2 OCR 文档 / 3 人脸含 1 排除 / 1 空壳 person），
    /// 逐字段断言 build_index_report 与直接查库一致。
    #[test]
    fn report_aggregates_match_direct_queries() {
        let dir = std::env::temp_dir().join(format!("lumina-report-test-{}", ulid::Ulid::new()));
        let _ = std::fs::create_dir_all(&dir);
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();

        // 3 张照片
        for i in 1..=3 {
            insert_photo(&conn, &format!("p{}", i), "2021-06-01T12:00:00+00:00");
        }
        // 2 向量：1 个当前版本 + 1 个旧版本
        let now = "2024-01-01T00:00:00+00:00";
        conn.execute(
            "INSERT INTO embeddings (photo_id, model_version, dim, vector, normalized, created_at)
             VALUES ('p1', ?1, 128, x'01', 1, ?2)",
            rusqlite::params![model_registry::CLIP_MODEL_VERSION, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO embeddings (photo_id, model_version, dim, vector, normalized, created_at)
             VALUES ('p1', 'cn-clip-vit-b16-onnx-v1', 128, x'01', 1, ?1)",
            rusqlite::params![now],
        )
        .unwrap();
        // 2 OCR 文档：1 个当前引擎 + 1 个旧引擎
        conn.execute(
            "INSERT INTO ocr_docs (photo_id, text, engine_version, created_at)
             VALUES ('p2', 'hello', ?1, ?2)",
            rusqlite::params![model_registry::OCR_ENGINE_VERSION, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO ocr_docs (photo_id, text, engine_version, created_at)
             VALUES ('p3', 'world', 'ppocrv5-mobile-onnx-legacy', ?1)",
            rusqlite::params![now],
        )
        .unwrap();
        // 3 张人脸，其中 1 张排除；归属到 person 'per1'（有成员）
        for i in 1..=3 {
            let excluded: i64 = if i == 3 { 1 } else { 0 };
            conn.execute(
                "INSERT INTO faces (id, photo_id, bbox_x, bbox_y, bbox_w, bbox_h, model_version, vector, is_excluded, created_at)
                 VALUES (?1, 'p1', 0.0, 0.0, 10.0, 10.0, ?2, x'01', ?3, ?4)",
                rusqlite::params![format!("f{}", i), model_registry::FACE_ENGINE_VERSION, excluded, now],
            )
            .unwrap();
        }
        // 1 个有成员的 person + 1 个空壳 person（无任何 face_person 归属）
        conn.execute(
            "INSERT INTO persons (id, created_at, updated_at) VALUES ('per1', ?1, ?1)",
            rusqlite::params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO persons (id, created_at, updated_at) VALUES ('per-empty', ?1, ?1)",
            rusqlite::params![now],
        )
        .unwrap();
        // face_person 归属：3 张脸都归 per1（per-empty 无归属 → 空壳）
        for i in 1..=3 {
            conn.execute(
                "INSERT INTO face_person (face_id, person_id, source, assigned_at)
                 VALUES (?1, 'per1', 'seed', ?2)",
                rusqlite::params![format!("f{}", i), now],
            )
            .unwrap();
        }
        // 3 条 jobs：1 pending / 1 running / 1 failed
        conn.execute(
            "INSERT INTO jobs (id, kind, status, created_at) VALUES ('j1','embed','pending',?1)",
            rusqlite::params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO jobs (id, kind, status, created_at) VALUES ('j2','ocr','running',?1)",
            rusqlite::params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO jobs (id, kind, status, created_at) VALUES ('j3','face','failed',?1)",
            rusqlite::params![now],
        )
        .unwrap();

        let report = build_index_report(&conn, &dir).unwrap();

        // photos
        assert_eq!(report.photos, 3, "photos 应为 3");
        // files / files_missing（没造 files）
        assert_eq!(report.files, 0);
        assert_eq!(report.files_missing, 0);
        // thumbs records
        assert_eq!(report.thumbs.records, 0);
        // embeddings：2 组，当前版本 count=1 active=true，旧版本 count=1 active=false
        assert_eq!(report.embeddings.len(), 2, "两个版本应各一组");
        let active_group = report
            .embeddings
            .iter()
            .find(|g| g.version == model_registry::CLIP_MODEL_VERSION)
            .expect("当前版本组应在");
        assert!(active_group.active, "当前版本 active=true");
        assert_eq!(active_group.count, 1);
        let old_group = report
            .embeddings
            .iter()
            .find(|g| g.version == "cn-clip-vit-b16-onnx-v1")
            .expect("旧版本组应在");
        assert!(!old_group.active, "旧版本 active=false");
        // ocr：docs=2，active_docs=1（当前引擎 1 条），engine 正确
        assert_eq!(report.ocr.docs, 2, "OCR 总数 2");
        assert_eq!(report.ocr.active_docs, 1, "当前引擎 1 条");
        assert_eq!(report.ocr.engine, model_registry::OCR_ENGINE_VERSION);
        // faces：total=3，excluded=1，persons=1（只算有成员的 per1，per-empty 空壳不算）
        assert_eq!(report.faces.total, 3, "人脸总数 3");
        assert_eq!(report.faces.excluded, 1, "排除 1 张");
        assert_eq!(report.faces.persons, 1, "只统计有成员的簇（空壳不算）");
        assert_eq!(report.faces.engine, model_registry::FACE_ENGINE_VERSION);
        // jobs：pending=1, running=1, failed=1
        assert_eq!(report.jobs.pending, 1);
        assert_eq!(report.jobs.running, 1);
        assert_eq!(report.jobs.failed, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T1.4：空壳 person（无 face_person 归属）不计入 faces.persons。
    /// 单独造一个只有 persons 行、没有任何归属的库，断言 persons=0。
    #[test]
    fn report_excludes_empty_person_clusters() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        let now = "2024-01-01T00:00:00+00:00";
        // 3 个空壳 person，无任何 face_person 归属
        for p in ["ghost1", "ghost2", "ghost3"] {
            conn.execute(
                "INSERT INTO persons (id, created_at, updated_at) VALUES (?1, ?2, ?2)",
                rusqlite::params![p, now],
            )
            .unwrap();
        }
        let report = build_index_report(&conn, &std::env::temp_dir()).unwrap();
        assert_eq!(report.faces.persons, 0, "无成员的空壳簇不应计入 persons");
        assert_eq!(report.faces.total, 0, "没有 faces 行时 total=0");
    }

    /// T6.1（TESTPLAN `report_handles_empty_db`，E1）：空库（仅迁移，无任何数据）
    /// 时 `build_index_report` 全 0、`embeddings=[]`、`last_scan_at=None`，不 panic。
    /// 面板首开/迁移刚跑完时就是这种状态。
    #[test]
    fn report_handles_empty_db() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        // 用全新空目录做 data_dir：无 lumina.db → storage 文件 metadata 走 unwrap_or(0)，
        // db_bytes 断言确定性（不依赖共享 temp 里有没有残留文件）。
        // 注意 model_dir_ok 会被 LUMINA_MODELS_DIR 环境变量覆盖，不能硬编码 false；
        // 改为断言它忠实反映 models_dir 解析出的路径下 vision 模型是否存在。
        let dir = std::env::temp_dir().join(format!("lumina-empty-test-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let report = build_index_report(&conn, &dir).unwrap();

        assert_eq!(report.photos, 0);
        assert_eq!(report.files, 0);
        assert_eq!(report.files_missing, 0);
        assert_eq!(report.thumbs.records, 0);
        assert!(report.embeddings.is_empty(), "空库 embeddings 应为空数组");
        assert_eq!(report.ocr.docs, 0);
        assert_eq!(report.ocr.active_docs, 0);
        assert_eq!(report.faces.total, 0);
        assert_eq!(report.faces.persons, 0);
        assert_eq!(report.jobs.pending, 0);
        assert_eq!(report.jobs.running, 0);
        assert_eq!(report.jobs.failed, 0);
        assert_eq!(report.storage.db_bytes, 0, "空 data_dir 下无 lumina.db → 0");
        assert!(report.last_scan_at.is_none(), "无 scan_roots 时 last_scan_at=None");
        // model_dir_ok 随环境变量 LUMINA_MODELS_DIR 变化：自动化 E2E 会设它指向真实模型，
        // 此断言必须与被测函数同一语义（reports 反映 models_dir 下 vision 是否就绪），
        // 才能在「裸机无 env」和「E2E 带 env」两种环境下都稳定通过。
        let expect_ok = model_registry::models_dir(&dir)
            .join(model_registry::vision_expected().name)
            .is_file();
        assert_eq!(report.model_dir_ok, expect_ok, "model_dir_ok 应反映 vision 模型是否就绪");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// T1.2：storage_usage 遍历目录累加体积（造 2 个不同大小的文件）。
    #[test]
    fn storage_usage_sums_thumb_dir() {
        let dir = std::env::temp_dir().join(format!("lumina-thumb-test-{}", ulid::Ulid::new()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("a.jpg"), vec![0u8; 100]).unwrap();
        std::fs::write(dir.join("b.jpg"), vec![0u8; 500]).unwrap();
        std::fs::write(dir.join("notes.txt"), "not a thumb".as_bytes()).unwrap(); // 11 字节，也算文件
        let u = storage_usage(&dir).unwrap();
        assert_eq!(u.thumb_files, 3, "统计所有普通文件");
        assert_eq!(u.thumb_bytes, 611, "100 + 500 + 11 = 611");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 造一张照片 + primary files 行（指向真实可解码原图）+ 一条 medium 缩略图记录。
    /// `thumb_path` 是 DB 里记的缩略图路径；调用方决定是否真在磁盘建该文件。
    fn seed_photo_with_thumb(
        conn: &Connection,
        id: &str,
        thumb_dir: &std::path::Path,
        src_image_dir: &std::path::Path,
    ) {
        insert_photo(conn, id, "2021-06-01T12:00:00+00:00");
        // 真实可解码原图（primary）
        let src = src_image_dir.join(format!("{}.png", id));
        image::DynamicImage::new_rgb8(800, 600).save(&src).unwrap();
        let now = "2024-01-01T00:00:00Z";
        conn.execute(
            "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type, role)
             VALUES (?1, ?2, ?3, 100, ?4, 'image/png', 'primary')",
            rusqlite::params![format!("file-{}", id), id, src.to_string_lossy().to_string(), now],
        )
        .unwrap();
        // medium 缩略图记录（DB 有，但磁盘文件由调用方决定是否存在）
        let thumb = thumb_dir.join(format!("{}.jpg", id));
        conn.execute(
            "INSERT INTO thumbnails (photo_id, size, path, generated_at) VALUES (?1, 'medium', ?2, ?3)",
            rusqlite::params![id, thumb.to_string_lossy().to_string(), now],
        )
        .unwrap();
    }

    /// T3.3：3 张缩略图记录但磁盘只留 1 个文件 → `verify_thumbnails` 返回 2 缺失；
    /// 对缺失的逐张 `regenerate_one` 后缺失归零（原图都在 primary，可补生成）。
    #[test]
    fn verify_then_regenerate_thumbs() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        let base = std::env::temp_dir().join(format!("lumina-verify-thumb-{}", ulid::Ulid::new()));
        let thumb_dir = base.join("thumbs");
        let src_dir = base.join("srcs");
        std::fs::create_dir_all(&thumb_dir).unwrap();
        std::fs::create_dir_all(&src_dir).unwrap();

        for id in ["p1", "p2", "p3"] {
            seed_photo_with_thumb(&conn, id, &thumb_dir, &src_dir);
        }
        // 磁盘上只留 p1 的缩略图，p2/p3 缺失
        std::fs::write(thumb_dir.join("p1.jpg"), vec![0u8; 10]).unwrap();

        // 初次检查：total=3，缺 2（p2、p3），有序 → p2,p3
        let v = verify_thumbnails(&conn, 200, 0).unwrap();
        assert_eq!(v.total, 3, "medium 记录共 3 条");
        assert_eq!(v.checked, 3);
        assert_eq!(v.missing, vec!["p2", "p3"], "按 photo_id 排序缺 p2/p3");
        assert!(!v.has_more, "一次查完 3 条");

        // 补生成 2 张缺失的
        assert!(regenerate_one(&conn, &thumb_dir, "p2").is_ok());
        assert!(regenerate_one(&conn, &thumb_dir, "p3").is_ok());
        assert!(thumb_dir.join("p2.jpg").exists(), "补生成 p2 文件");
        assert!(thumb_dir.join("p3.jpg").exists(), "补生成 p3 文件");

        // 再查：缺失归零
        let v2 = verify_thumbnails(&conn, 200, 0).unwrap();
        assert!(v2.missing.is_empty(), "补生成后无缺失: {:?}", v2.missing);
        assert_eq!(v2.total, 3);

        // 分页语义：limit=2 时 has_more=true，第二批能取到剩下的
        let pg1 = verify_thumbnails(&conn, 2, 0).unwrap();
        assert!(pg1.has_more, "limit=2 还有剩余");
        assert_eq!(pg1.checked, 2);
        let pg2 = verify_thumbnails(&conn, 2, 2).unwrap();
        assert!(!pg2.has_more, "第二批查完");
        assert_eq!(pg2.checked, 1);

        let _ = std::fs::remove_dir_all(&base);
    }
}
