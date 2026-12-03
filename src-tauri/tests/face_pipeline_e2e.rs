//! 阶段 4 端到端集成测试（完整产品链路）：
//! 真实照片 → 扫描入库 → 人脸检测 → 特征提取 → FIQA 质量评估 → 入库
//! → 增量 DBSCAN 聚类 → 人工修正（改名 / 锁定 / 改归属）→ 重整聚类。
//!
//! 与 `face_e2e.rs` 的区别：那个只测人脸引擎本身（检测 + 特征），
//! 这个测**完整产品链路**，是阶段 4 的最终验收证据。
//!
//! 关键验收断言（对应 STATUS.md 阶段 4 验收标准）：
//! 1. 真实人脸照片库能聚出**正确的人**（同一人同簇，不同人不同簇）；
//! 2. 人工修正后重整聚类**不破坏锁定簇**；
//! 3. 人工改归属（source='user'）不被自动重整覆盖。
//!
//! 默认跳过。设置 `LUMINA_E2E=1` 且模型与素材就绪时才执行。

use lumina_lib::db;
use lumina_lib::face::FaceEngine;
use lumina_lib::face_cluster::{self, BackfillOutcome, ClusterRound};
use lumina_lib::face_quality;
use lumina_lib::face_store;
use lumina_lib::jobs::{self, JobKind};
use lumina_lib::model_registry;
use lumina_lib::scanner;
use lumina_lib::thumbnail::RustThumbnailer;
use rusqlite::Connection;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

fn face_models_dir() -> PathBuf {
    if let Ok(p) = std::env::var("LUMINA_FACE_MODELS_DIR") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("models")
        .join("face")
}

fn data_dir() -> PathBuf {
    face_models_dir()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn fixtures_dir() -> PathBuf {
    if let Ok(p) = std::env::var("LUMINA_FACE_FIXTURES_DIR") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("faces")
}

fn e2e_enabled() -> bool {
    std::env::var("LUMINA_E2E").as_deref() == Ok("1")
        && face_models_dir()
            .join("face_detection_yunet_2023mar.onnx")
            .is_file()
        && face_models_dir()
            .join("face_recognition_sface_2021dec.onnx")
            .is_file()
        && fixtures_dir().join("obama_a.jpg").is_file()
}

/// 测试用工作区：临时目录 + 数据库。
struct Workspace {
    root: PathBuf,
    photo_dir: PathBuf,
    thumb_dir: PathBuf,
}

impl Workspace {
    fn new(tag: &str) -> Workspace {
        let root = std::env::temp_dir().join(format!("lumina-face-pipeline-{}-{}", tag, ulid::Ulid::new()));
        let photo_dir = root.join("photos");
        let thumb_dir = root.join("thumbs");
        std::fs::create_dir_all(&photo_dir).unwrap();
        std::fs::create_dir_all(&thumb_dir).unwrap();
        Workspace {
            root,
            photo_dir,
            thumb_dir,
        }
    }

    /// 把 fixtures 中的图片复制进「照片目录」。
    fn copy_in(&self, name: &str) -> PathBuf {
        let src = fixtures_dir().join(name);
        assert!(
            src.is_file(),
            "缺少测试素材 {}，请运行 scripts/download-face-fixtures.sh",
            src.display()
        );
        let dst = self.photo_dir.join(name);
        std::fs::copy(&src, &dst).unwrap();
        dst
    }

    /// 生成一张「同一人、不同文件」的变体照片（缩放 95%）。
    ///
    /// 不能直接复制原图：scanner 按 content_hash 去重，内容相同的文件
    /// 不会被重复索引（这是正确的产品行为）。缩放后字节不同 → 哈希不同 →
    /// 能被正常扫描入库，且人脸特征与原图几乎一致。
    fn make_variant(&self, src_name: &str, new_name: &str) -> PathBuf {
        let src = self.photo_dir.join(src_name);
        let img = image::open(&src).unwrap();
        let w = (img.width() as f32 * 0.95) as u32;
        let h = (img.height() as f32 * 0.95) as u32;
        let small = img.resize_exact(w, h, image::imageops::FilterType::Triangle);
        let dst = self.photo_dir.join(new_name);
        small.save(&dst).unwrap();
        dst
    }

    fn open_db(&self) -> Connection {
        let conn = Connection::open(self.root.join("lumina.db")).unwrap();
        db::run_migrations(&conn).unwrap();
        conn
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// 扫描入库。
fn scan(ws: &Workspace, conn: &Connection) -> usize {
    let (added, _skipped, errors) = scanner::scan_root_with_excludes(
        conn,
        &ws.photo_dir,
        &ws.thumb_dir,
        &RustThumbnailer,
        &[],
        None,
    );
    assert_eq!(errors, 0, "扫描不应有错误");
    added
}

/// 对库中所有尚未识别的人脸做检测 + 特征提取 + FIQA + 入库。
///
/// 返回 (photo_id -> face_id) 映射，方便后续断言。
fn detect_and_store(engine: &mut FaceEngine, conn: &Connection) -> HashMap<String, String> {
    let mut stmt = conn
        .prepare("SELECT p.id, f.path FROM photos p JOIN files f ON f.id = p.primary_file_id")
        .unwrap();
    let rows: Vec<(String, String)> = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .unwrap()
        .filter_map(|r| r.ok())
        .collect();
    drop(stmt);

    let mut map = HashMap::new();
    for (photo_id, path) in rows {
        let img = image::open(&path).unwrap();
        let dets = engine.detect_image(&img).expect("检测失败");
        for d in dets {
            let vector = engine.embed(&img, &d.landmarks).expect("特征提取失败");
            let side = d.w.min(d.h);
            let (gray, gw, gh) = face_quality::crop_gray(
                &img,
                (
                    d.x.max(0.0) as u32,
                    d.y.max(0.0) as u32,
                    d.w as u32,
                    d.h as u32,
                ),
            );
            let q = face_quality::evaluate(&gray, gw, gh, side);
            eprintln!(
                "[quality] {} quality={:.3} blur={:.3} noise={:.3} rejected={} ({})",
                photo_id,
                q.quality,
                q.blur_score,
                q.noise_score,
                q.rejected,
                q.reason
            );
            let face_id = ulid::Ulid::new().to_string();
            face_store::upsert_face(
                conn,
                &face_store::FaceRecord {
                    face_id: face_id.clone(),
                    photo_id: photo_id.clone(),
                    bbox_x: d.x,
                    bbox_y: d.y,
                    bbox_w: d.w,
                    bbox_h: d.h,
                    quality: Some(q.quality),
                    blur_score: Some(q.blur_score),
                    noise_score: Some(q.noise_score),
                    quality_rejected: q.rejected,
                    model_version: model_registry::FACE_ENGINE_VERSION.to_string(),
                    vector,
                    is_excluded: false,
                    assigned_round: 0,
                },
            )
            .expect("写入人脸记录失败");
            map.insert(photo_id.clone(), face_id);
        }
    }
    map
}

/// 取某个文件在 photos 表里的 id。
fn photo_id_of(conn: &Connection, file_name: &str) -> String {
    let id: String = conn
        .query_row(
            "SELECT p.id FROM photos p JOIN files f ON f.id = p.primary_file_id \
             WHERE f.path LIKE ?1",
            [format!("%{}", file_name)],
            |r| r.get(0),
        )
        .unwrap_or_else(|e| panic!("查找照片 {} 失败: {}", file_name, e));
    id
}

/// 取某个人物簇的成员 face_id 集合。
fn members_of(conn: &Connection, person_id: &str) -> Vec<String> {
    let mut stmt = conn
        .prepare("SELECT face_id FROM face_person WHERE person_id=?1")
        .unwrap();
    let v: Vec<String> = stmt
        .query_map([person_id], |r| r.get::<_, String>(0))
        .unwrap()
        .filter_map(|r| r.ok())
        .collect();
    v
}

/// 对单张新照片做真实检测 + 特征提取 + 入库，返回 face_id。
fn detect_one_photo(
    engine: &mut FaceEngine,
    conn: &Connection,
    photo_id: &str,
    path: &Path,
) -> String {
    let img = image::open(path).unwrap();
    let dets = engine.detect_image(&img).expect("检测失败");
    assert!(!dets.is_empty(), "新照片 {} 应检出人脸", path.display());
    let best = dets
        .iter()
        .max_by(|a, b| a.score.partial_cmp(&b.score).unwrap())
        .unwrap();
    let vector = engine.embed(&img, &best.landmarks).expect("特征提取失败");
    let side = best.w.min(best.h);
    let (gray, gw, gh) = face_quality::crop_gray(
        &img,
        (
            best.x.max(0.0) as u32,
            best.y.max(0.0) as u32,
            best.w as u32,
            best.h as u32,
        ),
    );
    let q = face_quality::evaluate(&gray, gw, gh, side);
    let face_id = ulid::Ulid::new().to_string();
    face_store::upsert_face(
        conn,
        &face_store::FaceRecord {
            face_id: face_id.clone(),
            photo_id: photo_id.to_string(),
            bbox_x: best.x,
            bbox_y: best.y,
            bbox_w: best.w,
            bbox_h: best.h,
            quality: Some(q.quality),
            blur_score: Some(q.blur_score),
            noise_score: Some(q.noise_score),
            quality_rejected: q.rejected,
            model_version: model_registry::FACE_ENGINE_VERSION.to_string(),
            vector,
            is_excluded: false,
            assigned_round: 0,
        },
    )
    .expect("写入人脸记录失败");
    face_id
}

#[test]
fn e2e_face_pipeline_clusters_correct_people() {
    if !e2e_enabled() {
        eprintln!("[跳过] 设置 LUMINA_E2E=1 且人脸模型与素材就绪后执行");
        return;
    }

    let ws = Workspace::new("cluster");
    // 同一人 5 张 + 其他人各 2 张 + 2 张单人异类 + 1 张合影
    for n in [
        "obama_a.jpg",
        "obama_b.jpg",
        "obama_c.jpg",
        "obama_d.jpg",
        "obama_e.jpg",
        "biden_a.jpg",
        "biden_b.jpg",
        "kit_a.jpeg",
        "kit_b.jpeg",
        "rose_a.jpg",
        "rose_b.jpg",
        "lena.jpg",
        "messi5.jpg",
    ] {
        ws.copy_in(n);
    }

    let conn = ws.open_db();
    assert_eq!(scan(&ws, &conn), 13, "应索引 13 张照片");

    let dir = data_dir();
    let env = model_registry::build_ort_environment(&dir).expect("构建 ONNX 环境失败");
    let mut engine = FaceEngine::load(&dir, &env).expect("加载人脸模型失败");

    let face_map = detect_and_store(&mut engine, &conn);
    eprintln!("[pipeline] 检出人脸 {} 张（13 张照片）", face_map.len());
    assert!(
        face_map.len() >= 13,
        "13 张照片至少应各检出 1 张脸，实际 {}",
        face_map.len()
    );

    // Dense 轮（min_faces=3）：Obama 的 5 张应聚成 1 簇
    let stats = face_cluster::run_round(&conn, ClusterRound::Dense).expect("聚类失败");
    eprintln!(
        "[pipeline] Dense 轮：新建 {} 簇 / {} 成员，未分配 {}",
        stats.new_persons, stats.new_members, stats.unassigned
    );
    assert!(stats.new_persons >= 1, "应至少聚出 1 个人物簇");

    let persons = face_store::list_persons_with_members(&conn, model_registry::FACE_ENGINE_VERSION)
        .unwrap();
    assert_eq!(persons.len(), 1, "只有 Obama 达到 3 张的成簇门槛，应恰好 1 个簇");
    let obama_cluster = &persons[0];
    assert_eq!(obama_cluster.face_count, 5, "Obama 簇应含 5 张脸");

    // 簇内成员应正好是 Obama 的 5 张照片
    let mut cluster_photo_ids: Vec<String> = obama_cluster
        .members
        .iter()
        .map(|m| m.photo_id.clone())
        .collect();
    cluster_photo_ids.sort();
    let mut expected: Vec<String> = ["obama_a.jpg", "obama_b.jpg", "obama_c.jpg", "obama_d.jpg", "obama_e.jpg"]
        .iter()
        .map(|n| photo_id_of(&conn, n))
        .collect();
    expected.sort();
    assert_eq!(
        cluster_photo_ids, expected,
        "簇内应是 Obama 的 5 张照片，不能混入他人"
    );

    // 其余人的脸应留在待确认区（未分配）
    let album =
        face_store::load_face_album(&conn, model_registry::FACE_ENGINE_VERSION).unwrap();
    let unassigned_photo_ids: Vec<String> = album
        .unassigned
        .iter()
        .map(|m| m.photo_id.clone())
        .collect();
    for n in ["biden_a.jpg", "kit_a.jpeg", "rose_a.jpg", "lena.jpg"] {
        let pid = photo_id_of(&conn, n);
        assert!(
            unassigned_photo_ids.contains(&pid),
            "{} 不足 3 张，应留在待确认区",
            n
        );
    }
}

#[test]
fn e2e_face_pipeline_locked_cluster_survives_recluster() {
    if !e2e_enabled() {
        eprintln!("[跳过] 设置 LUMINA_E2E=1 且人脸模型与素材就绪后执行");
        return;
    }

    let ws = Workspace::new("lock");
    for n in [
        "obama_a.jpg",
        "obama_b.jpg",
        "obama_c.jpg",
        "obama_d.jpg",
        "obama_e.jpg",
    ] {
        ws.copy_in(n);
    }
    let conn = ws.open_db();
    assert_eq!(scan(&ws, &conn), 5);

    let dir = data_dir();
    let env = model_registry::build_ort_environment(&dir).expect("构建 ONNX 环境失败");
    let mut engine = FaceEngine::load(&dir, &env).expect("加载人脸模型失败");
    detect_and_store(&mut engine, &conn);

    // 第一轮：聚出 Obama 簇
    face_cluster::run_round(&conn, ClusterRound::Dense).expect("聚类失败");
    let persons = face_store::list_persons_with_members(&conn, model_registry::FACE_ENGINE_VERSION)
        .unwrap();
    assert_eq!(persons.len(), 1);
    let person_id = persons[0].person_id.clone();
    let members_before = members_of(&conn, &person_id);
    assert_eq!(members_before.len(), 5);

    // 关键对照实验（先不锁定）：新增一张同人的照片 → 应被挂接到已有簇
    let variant1 = ws.make_variant("obama_a.jpg", "obama_copy1.jpg");
    scan(&ws, &conn); // 扫描幂等：只补录新增文件
    let photo_copy1 = photo_id_of(&conn, "obama_copy1.jpg");
    let new_face_id = detect_one_photo(&mut engine, &conn, &photo_copy1, &variant1);

    // 未锁定 → 重整时应挂接到已有簇
    let stats = face_cluster::run_round(&conn, ClusterRound::Dense).expect("聚类失败");
    eprintln!("[lock] 未锁定时重整：挂接 {} 张", stats.attached);
    assert!(
        stats.attached >= 1,
        "未锁定的簇应接收新成员（挂接 {} 张）",
        stats.attached
    );
    assert!(
        members_of(&conn, &person_id).contains(&new_face_id),
        "未锁定簇应挂接新的人脸"
    );

    // 现在锁定该簇
    face_store::set_person_locked(&conn, &person_id, true).unwrap();
    let members_locked = members_of(&conn, &person_id);
    assert_eq!(members_locked.len(), 6, "锁定前成员应为 6 张");

    // 再造一张同人的新照片 → 锁定后不应被挂接
    let variant2 = ws.make_variant("obama_b.jpg", "obama_copy2.jpg");
    scan(&ws, &conn);
    let photo_copy2 = photo_id_of(&conn, "obama_copy2.jpg");
    let new_face2_id = detect_one_photo(&mut engine, &conn, &photo_copy2, &variant2);

    // 重整聚类
    let stats2 = face_cluster::run_round(&conn, ClusterRound::Dense).expect("聚类失败");
    eprintln!(
        "[lock] 锁定后重整：新建 {} 簇 / {} 成员，挂接 {}",
        stats2.new_persons, stats2.new_members, stats2.attached
    );

    // 锁定簇的成员关系必须冻结（不多不少）
    let members_after = members_of(&conn, &person_id);
    assert_eq!(
        members_after.len(),
        members_locked.len(),
        "锁定簇的成员数不应变化：锁定前 {}，重整后 {}",
        members_locked.len(),
        members_after.len()
    );
    assert!(
        !members_after.contains(&new_face2_id),
        "锁定簇不应接收新成员"
    );
    assert!(
        members_after.contains(&new_face_id),
        "锁定簇原有成员不应被移除"
    );
}

#[test]
fn e2e_face_pipeline_manual_correction_survives_recluster() {
    if !e2e_enabled() {
        eprintln!("[跳过] 设置 LUMINA_E2E=1 且人脸模型与素材就绪后执行");
        return;
    }

    let ws = Workspace::new("manual");
    for n in [
        "obama_a.jpg",
        "obama_b.jpg",
        "obama_c.jpg",
        "obama_d.jpg",
        "obama_e.jpg",
        "biden_a.jpg",
        "biden_b.jpg",
    ] {
        ws.copy_in(n);
    }
    let conn = ws.open_db();
    assert_eq!(scan(&ws, &conn), 7);

    let dir = data_dir();
    let env = model_registry::build_ort_environment(&dir).expect("构建 ONNX 环境失败");
    let mut engine = FaceEngine::load(&dir, &env).expect("加载人脸模型失败");
    detect_and_store(&mut engine, &conn);

    // 聚类：Obama 5 张成簇；Biden 2 张不足门槛
    face_cluster::run_round(&conn, ClusterRound::Dense).expect("聚类失败");
    let persons = face_store::list_persons_with_members(&conn, model_registry::FACE_ENGINE_VERSION)
        .unwrap();
    assert_eq!(persons.len(), 1, "仅 Obama 达到成簇门槛");
    let person_id = persons[0].person_id.clone();

    // 人工改名
    face_store::set_person_name(&conn, &person_id, Some("奥巴马")).unwrap();
    let persons = face_store::list_persons_with_members(&conn, model_registry::FACE_ENGINE_VERSION)
        .unwrap();
    assert_eq!(persons[0].display_name.as_deref(), Some("奥巴马"));

    // 人工改归属：把 Biden 的一张脸划入 Obama 簇（source='user'）
    let biden_photo = photo_id_of(&conn, "biden_a.jpg");
    let biden_face_id: String = conn
        .query_row(
            "SELECT id FROM faces WHERE photo_id=?1",
            [&biden_photo],
            |r| r.get(0),
        )
        .unwrap();
    face_store::reassign_face(&conn, &biden_face_id, &person_id, Some(1.0)).unwrap();

    // 人工排除另一张 Biden（模拟误检排除）
    let biden_photo2 = photo_id_of(&conn, "biden_b.jpg");
    let biden_face2_id: String = conn
        .query_row(
            "SELECT id FROM faces WHERE photo_id=?1",
            [&biden_photo2],
            |r| r.get(0),
        )
        .unwrap();
    face_store::set_face_excluded(&conn, &biden_face2_id, true).unwrap();

    // 重整聚类：人工修正必须被保留
    let stats = face_cluster::run_round(&conn, ClusterRound::Dense).expect("重整聚类失败");
    eprintln!(
        "[manual] 重整：挂接 {}，新建 {} 簇，保留人工归属 {}",
        stats.attached, stats.new_persons, stats.user_assigned_preserved
    );
    assert_eq!(
        stats.user_assigned_preserved, 1,
        "人工归属应在重整中被保留"
    );

    // 人工归属仍指向该簇
    let src: String = conn
        .query_row(
            "SELECT source FROM face_person WHERE face_id=?1 AND person_id=?2",
            [&biden_face_id, &person_id],
            |r| r.get(0),
        )
        .expect("人工归属记录应存在");
    assert_eq!(src, "user", "人工归属的来源标记应保持 user");

    // 被排除的脸不应重新进入聚类
    let excluded_flag: i64 = conn
        .query_row(
            "SELECT is_excluded FROM faces WHERE id=?1",
            [&biden_face2_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(excluded_flag, 1, "被排除的脸应保持排除状态");

    // 名称在重整后仍然保留
    let persons = face_store::list_persons_with_members(&conn, model_registry::FACE_ENGINE_VERSION)
        .unwrap();
    let named = persons
        .iter()
        .find(|p| p.person_id == person_id)
        .expect("人物簇应仍然存在");
    assert_eq!(named.display_name.as_deref(), Some("奥巴马"), "名称应保留");
    assert!(
        named.face_count >= 6,
        "人工划入的 1 张 + 自动的 5 张应同簇，实际 {}",
        named.face_count
    );
}

/// 未归属的脸数（E2E-12 的「未分配数」口径）。
fn unassigned_count(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM faces f
         WHERE NOT EXISTS (SELECT 1 FROM face_person fp WHERE fp.face_id = f.id)",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

/// 被多于一条归属引用的脸数（E2E-12 的「无重复归属」口径）。
fn duplicate_assignment_count(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM (
             SELECT face_id FROM face_person GROUP BY face_id HAVING COUNT(*) > 1)",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

/// E2E-12（P1-5）：真实链路——未分配孤儿脸经补漏挂接：
/// 未分配数下降、孤儿脸挂进既有簇（auto）、全库无重复归属、他人孤儿脸不被误挂。
///
/// 默认跳过。设置 `LUMINA_E2E=1` 且模型与素材就绪时才执行。
#[test]
fn e2e_face_backfill_attaches_orphans() {
    if !e2e_enabled() {
        eprintln!("[跳过] 设置 LUMINA_E2E=1 且人脸模型与素材就绪后执行");
        return;
    }

    let ws = Workspace::new("backfill");
    for n in [
        "obama_a.jpg",
        "obama_b.jpg",
        "obama_c.jpg",
        "obama_d.jpg",
        "obama_e.jpg",
        "biden_a.jpg",
        "biden_b.jpg",
    ] {
        ws.copy_in(n);
    }
    let conn = ws.open_db();
    assert_eq!(scan(&ws, &conn), 7);

    let dir = data_dir();
    let env = model_registry::build_ort_environment(&dir).expect("构建 ONNX 环境失败");
    let mut engine = FaceEngine::load(&dir, &env).expect("加载人脸模型失败");
    detect_and_store(&mut engine, &conn);

    // Dense 轮聚出 Obama 簇；Biden 2 张不足门槛 → 留在待确认（其相似度已证明 < 阈值）
    face_cluster::run_round(&conn, ClusterRound::Dense).expect("聚类失败");
    let persons = face_store::list_persons_with_members(&conn, model_registry::FACE_ENGINE_VERSION)
        .unwrap();
    assert_eq!(persons.len(), 1, "应恰好聚出 Obama 一个簇");
    let person_id = persons[0].person_id.clone();

    // 新增同人照片：检测入库后**不跑聚类** → 其脸是孤儿（补漏的典型输入）
    let variant = ws.make_variant("obama_a.jpg", "obama_orphan.jpg");
    scan(&ws, &conn);
    let orphan_photo = photo_id_of(&conn, "obama_orphan.jpg");
    let orphan_face = detect_one_photo(&mut engine, &conn, &orphan_photo, &variant);

    let before = unassigned_count(&conn);
    assert!(before >= 1, "应存在孤儿脸");

    // 手动入队 → claim → 补漏 → settle（与 run_face_backfill → run_loop 同一条链路）
    let enqueued = jobs::enqueue_backfill(&conn, 100).expect("入队失败");
    assert!(enqueued >= 1, "含孤儿脸的照片应入队，实际 {enqueued}");
    let mut processed = 0usize;
    while let Some(job) = jobs::claim_next(&conn, JobKind::FaceBackfill).expect("claim 失败") {
        let payload = jobs::parse_backfill_payload(
            job.payload_json.as_deref().unwrap_or("{}"),
        )
        .expect("负载解析失败");
        let photo_id = job.photo_id.clone().expect("补漏任务必须有 photo_id");
        let outcome =
            face_cluster::backfill_photo_core(&conn, &photo_id, &payload, &AtomicBool::new(false))
                .expect("补漏执行失败");
        match outcome {
            BackfillOutcome::Completed { processed: n } => {
                eprintln!("[backfill] photo={} 本次处理 {} 脸", photo_id, n);
                jobs::settle(&conn, &job.id, Ok(())).expect("结算失败");
            }
            BackfillOutcome::Interrupted { cursor } => {
                panic!("未取消不应中断，cursor={cursor}");
            }
        }
        processed += 1;
    }
    assert!(processed >= 1, "至少处理 1 个补漏任务");

    // 未分配数下降
    let after = unassigned_count(&conn);
    assert!(
        after < before,
        "补漏后未分配数应下降：{} → {}",
        before,
        after
    );

    // 孤儿脸挂进 Obama 簇，来源 auto
    let (attached_person, source): (String, String) = conn
        .query_row(
            "SELECT person_id, source FROM face_person WHERE face_id = ?1",
            [&orphan_face],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("孤儿脸应被挂接");
    assert_eq!(attached_person, person_id, "孤儿脸应挂进既有 Obama 簇");
    assert_eq!(source, "auto", "补漏来源应为 auto");

    // 全库无重复归属
    assert_eq!(
        duplicate_assignment_count(&conn),
        0,
        "任何脸都不能有多条归属"
    );

    // 他人孤儿脸（Biden）不被误挂——聚类轮已证明其与 Obama 簇相似度低于阈值
    let biden_photo = photo_id_of(&conn, "biden_a.jpg");
    let biden_face: String = conn
        .query_row(
            "SELECT id FROM faces WHERE photo_id = ?1",
            [&biden_photo],
            |r| r.get(0),
        )
        .unwrap();
    let biden_links: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM face_person WHERE face_id = ?1",
            [&biden_face],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(biden_links, 0, "他人孤儿脸不应被误挂到 Obama 簇");
}
