//! 端到端集成测试：真实 PP-OCRv5 ONNX 模型 → 图片文字识别 → 中文命中。
//!
//! 默认跳过（模型约 21MB + ONNX Runtime 16MB，需先运行 scripts/download-models.sh）。
//! 设置 LUMINA_E2E=1 且模型就绪时才执行。
//! 这是"交付必实测"红线的兑现：不拿 build/单测冒充 OCR 可用。
//!
//! 测试素材 `tests/fixtures/ocr_chinese.png` 是用微软雅黑渲染的中文文本图
//! （内容固定，仓库内可复现），断言识别结果与图中文字一致。

use lumina_lib::model_registry;
use lumina_lib::ocr::OcrEngine;
use std::path::PathBuf;

fn ocr_dir() -> PathBuf {
    if let Ok(p) = std::env::var("LUMINA_OCR_MODELS_DIR") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("models")
        .join("ppocr-v5")
}

/// data_dir：ort 环境定位 DLL 的锚点。OCR 目录的父目录即 models/。
fn data_dir() -> PathBuf {
    ocr_dir().parent().unwrap().parent().unwrap().to_path_buf()
}

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("ocr_chinese.png")
}

fn e2e_enabled() -> bool {
    if std::env::var("LUMINA_E2E").as_deref() != Ok("1") {
        return false;
    }
    model_registry::ocr_models_dir(&data_dir())
        .join("ch_PP-OCRv5_det_mobile.onnx")
        .is_file()
}

#[test]
fn e2e_ocr_recognizes_chinese_text() {
    if !e2e_enabled() {
        eprintln!("[跳过] 设置 LUMINA_E2E=1 且 OCR 模型就绪后执行");
        return;
    }

    let dir = data_dir();
    let env = model_registry::build_ort_environment(&dir).expect("构建 ONNX 环境失败");
    let mut engine = OcrEngine::load(&dir, &env).expect("加载 OCR 模型失败（哈希/运行时）");

    let result = engine.recognize(&fixture()).expect("OCR 识别失败");
    eprintln!("[OCR] 识别结果: {:#?}", result);

    assert!(!result.lines.is_empty(), "应至少识别出一行文字");
    assert_eq!(result.lines.len(), 3, "图中 3 行文字，应识别出 3 行");

    let text = result.full_text.replace(' ', "");
    // 三行内容逐行断言（中文识别必须准确，不能只断言"有输出"）
    assert!(text.contains("Lumina本地照片管理"), "第 1 行应识别为「Lumina 本地照片管理」，实际: {:?}", result.full_text);
    assert!(text.contains("语义搜索与文字识别"), "第 2 行应识别为「语义搜索与文字识别」，实际: {:?}", result.full_text);
    assert!(text.contains("InvoiceNo2026-0530"), "第 3 行应识别为「Invoice No 2026-0530」，实际: {:?}", result.full_text);

    assert!(
        result.mean_score > 0.9,
        "平均置信度应 > 0.9，实际 {}",
        result.mean_score
    );

    // 文本框坐标应落在图片范围内（900x300）
    for line in &result.lines {
        for [x, y] in &line.bbox {
            assert!(*x >= 0.0 && *x <= 900.0, "x 越界: {}", x);
            assert!(*y >= 0.0 && *y <= 300.0, "y 越界: {}", y);
        }
    }
}

#[test]
fn e2e_ocr_model_hash_verified_before_load() {
    if !e2e_enabled() {
        return;
    }
    let dir = data_dir();
    let mdir = model_registry::ocr_models_dir(&dir);
    // 正确哈希（真实文件）应通过
    model_registry::verify_file(
        &mdir.join("ch_PP-OCRv5_det_mobile.onnx"),
        &model_registry::ocr_det_expected(),
    )
    .expect("检测模型哈希应校验通过");
    model_registry::verify_file(
        &mdir.join("ch_PP-OCRv5_rec_mobile.onnx"),
        &model_registry::ocr_rec_expected(),
    )
    .expect("识别模型哈希应校验通过");
    model_registry::verify_file(
        &mdir.join("ppocrv5_dict.txt"),
        &model_registry::ocr_dict_expected(),
    )
    .expect("字典哈希应校验通过");

    // 错误哈希必须被拒绝（红线验证）
    let bad = model_registry::ExpectedFile {
        name: "ch_PP-OCRv5_det_mobile.onnx",
        sha256: "0000000000000000000000000000000000000000000000000000000000000000",
        size: model_registry::OCR_DET_SIZE,
    };
    assert!(
        model_registry::verify_file(&mdir.join("ch_PP-OCRv5_det_mobile.onnx"), &bad).is_err(),
        "错误哈希必须被拒绝"
    );
}
