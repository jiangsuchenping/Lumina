//! 阶段 4 端到端集成测试：真实 YuNet + SFace 模型 → 人脸检测 → 特征提取 → 同异人区分。
//!
//! 默认跳过（模型约 37MB，需先运行 scripts/download-models.sh；
//! 测试素材需先运行 scripts/download-face-fixtures.sh）。
//! 设置 `LUMINA_E2E=1` 且模型与素材就绪时才执行。
//! 这是"交付必实测"红线的兑现：不拿 build/单测冒充人脸识别可用。
//!
//! 素材说明（真实照片，非合成人脸）：
//! - `obama_a..e.jpg`：同一人 5 张不同来源/分辨率 → 同一人应高度相似
//! - `biden_a/b.jpg`、`kit_a/b.jpeg`、`rose_a/b.jpg`：其他人各 2 张 → 与 Obama 应明显不同
//! - `two_people.jpg`：一张图内 2 张脸 → 验证多脸检测
//! - `lena.jpg`、`messi5.jpg`：OpenCV 官方测试素材

use lumina_lib::face::{self, FaceEngine};
use lumina_lib::model_registry;
use std::path::PathBuf;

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

fn fixture(name: &str) -> PathBuf {
    fixtures_dir().join(name)
}

fn models_ready() -> bool {
    face_models_dir()
        .join("face_detection_yunet_2023mar.onnx")
        .is_file()
        && face_models_dir()
            .join("face_recognition_sface_2021dec.onnx")
            .is_file()
}

fn fixtures_ready() -> bool {
    fixture("obama_a.jpg").is_file()
        && fixture("obama_b.jpg").is_file()
        && fixture("biden_a.jpg").is_file()
        && fixture("two_people.jpg").is_file()
}

fn e2e_enabled() -> bool {
    std::env::var("LUMINA_E2E").as_deref() == Ok("1") && models_ready() && fixtures_ready()
}

/// 打开图片（不存在则 panic，说明素材未下载）。
fn open_fixture(name: &str) -> image::DynamicImage {
    let p = fixture(name);
    assert!(p.is_file(), "缺少测试素材 {}，请运行 scripts/download-face-fixtures.sh", p.display());
    image::open(&p).unwrap_or_else(|e| panic!("打开 {} 失败: {}", p.display(), e))
}

/// 对一张照片取**最大脸**的特征向量。
fn biggest_face_vector(engine: &mut FaceEngine, img: &image::DynamicImage) -> Vec<f32> {
    let dets = engine.detect_image(img).expect("检测失败");
    assert!(!dets.is_empty(), "应至少检出 1 张脸");
    let best = dets
        .iter()
        .max_by(|a, b| a.score.partial_cmp(&b.score).unwrap())
        .expect("应存在检测框");
    engine.embed(img, &best.landmarks).expect("特征提取失败")
}

#[test]
fn e2e_face_detects_real_faces() {
    if !e2e_enabled() {
        eprintln!("[跳过] 设置 LUMINA_E2E=1 且人脸模型与素材就绪后执行");
        return;
    }

    let dir = data_dir();
    let env = model_registry::build_ort_environment(&dir).expect("构建 ONNX 环境失败");
    let mut engine = FaceEngine::load(&dir, &env).expect("加载人脸模型失败");

    // 6 张单人肖像，每张都应恰好检出 1 张脸，且置信度达标
    for name in [
        "obama_a.jpg",
        "obama_b.jpg",
        "biden_a.jpg",
        "kit_a.jpeg",
        "rose_a.jpg",
        "lena.jpg",
    ] {
        let img = open_fixture(name);
        let dets = engine.detect_image(&img).expect("检测失败");
        assert_eq!(
            dets.len(),
            1,
            "{} 应恰好检出 1 张脸，实际 {}",
            name,
            dets.len()
        );
        let d = &dets[0];
        assert!(
            d.score >= face::DET_CONF_THRESHOLD,
            "{} 置信度过低: {:.4}",
            name,
            d.score
        );
        assert!(
            d.w > 0.0 && d.h > 0.0,
            "{} 边界框无效: {}x{}",
            name,
            d.w,
            d.h
        );
        // 人脸框应大致呈竖长方形（正脸肖像）
        let ratio = d.h / d.w.max(1.0);
        assert!(
            (0.8..2.0).contains(&ratio),
            "{} 人脸框高宽比异常: {:.2}",
            name,
            ratio
        );
        // 关键点应落在框内
        for (i, lm) in d.landmarks.iter().enumerate() {
            assert!(
                lm[0] >= d.x - 5.0
                    && lm[0] <= d.x + d.w + 5.0
                    && lm[1] >= d.y - 5.0
                    && lm[1] <= d.y + d.h + 5.0,
                "{} 第 {} 个关键点越界: {:?}",
                name,
                i,
                lm
            );
        }
    }
}

#[test]
fn e2e_face_detects_multiple_faces_in_one_photo() {
    if !e2e_enabled() {
        eprintln!("[跳过] 设置 LUMINA_E2E=1 且人脸模型与素材就绪后执行");
        return;
    }

    let dir = data_dir();
    let env = model_registry::build_ort_environment(&dir).expect("构建 ONNX 环境失败");
    let mut engine = FaceEngine::load(&dir, &env).expect("加载人脸模型失败");

    let img = open_fixture("two_people.jpg");
    let dets = engine.detect_image(&img).expect("检测失败");
    assert!(
        dets.len() >= 2,
        "两人合影应检出至少 2 张脸，实际 {}",
        dets.len()
    );
    // 两个框不应重叠（NMS 后）
    for i in 0..dets.len() {
        for j in (i + 1)..dets.len() {
            let a = &dets[i];
            let b = &dets[j];
            let ix = (a.x.max(b.x)).min(a.x + a.w).min(b.x + b.w) - (a.x.max(b.x));
            let iy = (a.y.max(b.y)).min(a.y + a.h).min(b.y + b.h) - (a.y.max(b.y));
            let inter = (ix.max(0.0) * iy.max(0.0)).max(0.0);
            let area_a = a.w * a.h;
            let area_b = b.w * b.h;
            let iou = inter / (area_a + area_b - inter).max(1.0);
            assert!(iou < 0.3, "NMS 后两个框 IoU 过高: {:.3}", iou);
        }
    }
}

#[test]
fn e2e_face_embedding_separates_same_and_different_people() {
    if !e2e_enabled() {
        eprintln!("[跳过] 设置 LUMINA_E2E=1 且人脸模型与素材就绪后执行");
        return;
    }

    let dir = data_dir();
    let env = model_registry::build_ort_environment(&dir).expect("构建 ONNX 环境失败");
    let mut engine = FaceEngine::load(&dir, &env).expect("加载人脸模型失败");

    // 1) 同一人：Obama 的 5 张不同来源照片应彼此高度相似
    let mut obama_vecs = Vec::new();
    for name in [
        "obama_a.jpg",
        "obama_b.jpg",
        "obama_c.jpg",
        "obama_d.jpg",
        "obama_e.jpg",
    ] {
        let img = open_fixture(name);
        obama_vecs.push(biggest_face_vector(&mut engine, &img));
    }
    for v in &obama_vecs {
        assert_eq!(v.len(), face::FACE_EMBED_DIM, "特征维度应为 128");
    }
    let mut same_scores = Vec::new();
    for i in 0..obama_vecs.len() {
        for j in (i + 1)..obama_vecs.len() {
            let s = face::cosine_similarity(&obama_vecs[i], &obama_vecs[j]);
            same_scores.push(s);
            assert!(
                s > face::FACE_COSINE_THRESHOLD,
                "同一人 ({},{}) 余弦相似度过低: {:.4}（阈值 {:.4}）",
                i,
                j,
                s,
                face::FACE_COSINE_THRESHOLD
            );
        }
    }

    // 2) 异人：其他人与 Obama 应明显低于阈值
    let others = ["biden_a.jpg", "biden_b.jpg", "kit_a.jpeg", "kit_b.jpeg", "rose_a.jpg", "rose_b.jpg", "lena.jpg", "messi5.jpg"];
    let mut diff_scores = Vec::new();
    for name in others {
        let img = open_fixture(name);
        let v = biggest_face_vector(&mut engine, &img);
        for ov in &obama_vecs {
            let s = face::cosine_similarity(ov, &v);
            diff_scores.push(s);
            assert!(
                s < face::FACE_COSINE_THRESHOLD,
                "异人 {} 与 Obama 余弦相似度过高: {:.4}（阈值 {:.4}）",
                name,
                s,
                face::FACE_COSINE_THRESHOLD
            );
        }
    }

    // 3) 区分度报告：同人均值应显著高于异人均值
    let avg = |v: &Vec<f32>| v.iter().sum::<f32>() / v.len() as f32;
    let same_avg = avg(&same_scores);
    let diff_avg = avg(&diff_scores);
    eprintln!(
        "[人脸 E2E] 同人余弦：最低 {:.4} 平均 {:.4} | 异人余弦：最高 {:.4} 平均 {:.4}",
        same_scores.iter().cloned().fold(f32::MAX, f32::min),
        same_avg,
        diff_scores.iter().cloned().fold(f32::MIN, f32::max),
        diff_avg
    );
    assert!(
        same_avg - diff_avg > 0.3,
        "同人与异人的区分度不足: 同人均值 {:.4}，异人均值 {:.4}",
        same_avg,
        diff_avg
    );
}

#[test]
fn e2e_face_embedding_is_deterministic() {
    if !e2e_enabled() {
        eprintln!("[跳过] 设置 LUMINA_E2E=1 且人脸模型与素材就绪后执行");
        return;
    }

    let dir = data_dir();
    let env = model_registry::build_ort_environment(&dir).expect("构建 ONNX 环境失败");
    let mut engine = FaceEngine::load(&dir, &env).expect("加载人脸模型失败");

    let img = open_fixture("obama_a.jpg");
    let v1 = biggest_face_vector(&mut engine, &img);
    let v2 = biggest_face_vector(&mut engine, &img);
    let s = face::cosine_similarity(&v1, &v2);
    assert!(s > 0.9999, "同图两次推理应完全一致，实际 {:.6}", s);
}

#[test]
fn e2e_face_model_hashes_match_registry() {
    // 模型哈希校验不依赖 LUMINA_E2E：只要模型在盘上就必须校验通过
    if !models_ready() {
        eprintln!("[跳过] 人脸模型未就绪");
        return;
    }
    let dir = face_models_dir();
    let det = model_registry::face_det_expected();
    let rec = model_registry::face_rec_expected();
    for (expected, file) in [
        (det, "face_detection_yunet_2023mar.onnx"),
        (rec, "face_recognition_sface_2021dec.onnx"),
    ] {
        let p = dir.join(file);
        let actual = lumina_lib::hash::file_sha256(&p).expect("计算 SHA256 失败");
        assert_eq!(
            actual, expected.sha256,
            "{} 的 SHA256 与登记值不符",
            file
        );
        let size = std::fs::metadata(&p).unwrap().len();
        assert_eq!(size, expected.size, "{} 的字节数与登记值不符", file);
    }
}
