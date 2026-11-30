//! SFace 特征自洽性检查（诊断用，非正式测试）。
//! 1) 同一张对齐图推理两次 -> 相似度应恒为 1.0
//! 2) 同一张原图但对齐参数微扰 -> 相似度应很高
//! 3) 不同人 -> 相似度应显著低

use lumina_lib::face::FaceEngine;
use lumina_lib::model_registry;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let face_dir = std::env::var("LUMINA_FACE_MODELS_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("../models/face"));
    let data_dir = face_dir.parent().unwrap().parent().unwrap().to_path_buf();
    let env = model_registry::build_ort_environment(&data_dir)?;
    let mut engine = FaceEngine::load(&data_dir, &env)?;

    // 用固定对齐图（不依赖检测）
    let a = image::open("../.work/stage4-probe/py_aligned_obama_0.png")?.to_rgb8();
    let b = image::open("../.work/stage4-probe/py_aligned_biden_0.png")?.to_rgb8();

    // 直接对 112x112 图做特征（不再对齐）
    let fa = engine.embed_aligned(&a)?;
    let fa2 = engine.embed_aligned(&a)?;
    let fb = engine.embed_aligned(&b)?;

    println!("同一图两次推理 cos = {:.6}", lumina_lib::face::cosine_similarity(&fa, &fa2));
    println!("不同人 cos       = {:.6}", lumina_lib::face::cosine_similarity(&fa, &fb));
    println!("fa[:8] = {:?}", &fa[..8]);
    println!("fb[:8] = {:?}", &fb[..8]);
    Ok(())
}
