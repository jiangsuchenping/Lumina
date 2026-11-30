//! 端到端集成测试：真实 CN-CLIP 模型 → 图像/文本向量 → 语义命中。
//!
//! 默认跳过（模型约 755MB，需先运行 scripts/download-models.sh）。
//! 设置 LUMINA_E2E=1 且模型就绪时才执行。
//! 这是"交付必实测"红线的兑现：不拿 build/单测冒充语义检索可用。

use lumina_lib::clip::ClipModel;
use lumina_lib::model_registry;
use lumina_lib::vector_store::{self, BruteForceStore, VecRecord, VectorStore};
use std::path::PathBuf;

fn data_dir() -> PathBuf {
    if let Ok(p) = std::env::var("LUMINA_MODELS_DIR") {
        return PathBuf::from(p).parent().unwrap().to_path_buf();
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test-data-dir")
}

fn e2e_enabled() -> bool {
    if std::env::var("LUMINA_E2E").as_deref() != Ok("1") {
        return false;
    }
    model_registry::check_status(&data_dir()).ready
}

#[test]
fn e2e_clip_image_text_semantic_search() {
    if !e2e_enabled() {
        eprintln!("[跳过] 设置 LUMINA_E2E=1 且模型就绪后执行");
        return;
    }

    let dir = data_dir();
    // 复用应用级共享的 ort 环境（与 OCR 共用同一份 onnxruntime.dll）
    let env = model_registry::build_ort_environment(&dir).expect("构建 ONNX 环境失败");
    let mut model = ClipModel::load(&dir, &env).expect("加载模型失败（哈希/运行时）");

    // 造测试图：红、蓝、绿纯色（image crate 编码为 PNG）
    let tmp = std::env::temp_dir().join(format!("lumina-e2e-{}", ulid::Ulid::new()));
    std::fs::create_dir_all(&tmp).unwrap();
    let colors: [(&str, [u8; 3]); 3] = [
        ("red", [220, 30, 30]),
        ("blue", [30, 60, 220]),
        ("green", [30, 200, 60]),
    ];
    let mut records = Vec::new();
    for (name, rgb) in colors {
        let path = tmp.join(format!("{}.png", name));
        let img = image::RgbImage::from_pixel(224, 224, image::Rgb(rgb));
        img.save(&path).unwrap();
        let vec = model.encode_image(&path).expect("图像编码失败");
        assert_eq!(vec.len(), 512, "向量维度应为 512");
        // L2 归一化校验
        let norm: f32 = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 0.01, "向量应 L2 归一化，实际 norm={}", norm);
        records.push(VecRecord { photo_id: name.to_string(), vector: vec });
    }

    let mut store = BruteForceStore::default();
    store.build(&records).unwrap();

    // 中文查询："红色" 应命中 red 图（Top-1）
    let text_vec = model.encode_text("一张红色的图片").expect("文本编码失败");
    assert_eq!(text_vec.len(), 512);
    let hits = store.search(&text_vec, 3).unwrap();
    eprintln!("[语义检索] 查询「一张红色的图片」Top-3: {:?}", hits);
    assert_eq!(hits[0].photo_id, "red", "中文'红色'查询应命中红色图");

    // 蓝色查询
    let text_vec = model.encode_text("蓝色的图片").expect("文本编码失败");
    let hits = store.search(&text_vec, 3).unwrap();
    eprintln!("[语义检索] 查询「蓝色的图片」Top-3: {:?}", hits);
    assert_eq!(hits[0].photo_id, "blue", "中文'蓝色'查询应命中蓝色图");

    std::fs::remove_dir_all(&tmp).unwrap();
}

#[test]
fn e2e_model_hash_verified_before_load() {
    if !e2e_enabled() {
        return;
    }
    let dir = data_dir();
    let path = model_registry::models_dir(&dir).join("cn_clip_vision.onnx");
    // 校验通过（真实文件）
    model_registry::verify_file(&path, &model_registry::vision_expected())
        .expect("视觉模型哈希应校验通过");
    // 错误哈希必须被拒绝（红线验证）
    let bad = model_registry::ExpectedFile {
        name: "cn_clip_vision.onnx",
        sha256: "0000000000000000000000000000000000000000000000000000000000000000",
        size: model_registry::VISION_SIZE,
    };
    assert!(model_registry::verify_file(&path, &bad).is_err(), "错误哈希必须被拒绝");
}
