//! OCR 诊断程序（非正式测试）：对指定图片跑一次真实 OCR，打印明细。
//! 用法：cargo run --example ocr_probe -- <图片路径>
//! 依赖 LUMINA_OCR_MODELS_DIR 指向 OCR 模型目录。

use lumina_lib::model_registry;
use lumina_lib::ocr::OcrEngine;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let img_path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: cargo run --example ocr_probe -- <image>")?;

    let ocr_dir = std::env::var("LUMINA_OCR_MODELS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("../models/ppocr-v5"));
    // data_dir 需为 ocr_dir 的上两级（models/ 的父），用于定位 onnxruntime.dll
    let data_dir = ocr_dir.parent().unwrap().parent().unwrap().to_path_buf();

    eprintln!("[probe] ocr_dir = {}", ocr_dir.display());
    eprintln!("[probe] data_dir = {}", data_dir.display());
    eprintln!("[probe] dll = {}", model_registry::onnxruntime_dll(&data_dir).display());

    let env = model_registry::build_ort_environment(&data_dir)?;
    let mut engine = OcrEngine::load(&data_dir, &env)?;
    let result = engine.recognize(&img_path)?;

    eprintln!("[probe] 识别到 {} 行，平均置信度 {:.4}", result.lines.len(), result.mean_score);
    for (i, line) in result.lines.iter().enumerate() {
        eprintln!(
            "  [{}] score={:.4} bbox={:?} text={:?}",
            i, line.score, line.bbox, line.text
        );
    }
    eprintln!("[probe] full_text = {:?}", result.full_text);
    Ok(())
}
