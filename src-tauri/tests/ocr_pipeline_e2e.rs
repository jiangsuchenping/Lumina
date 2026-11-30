//! 阶段 3 端到端集成测试（完整链路）：
//! 真实照片 → 扫描入库 → OCR 识别 → ocr_docs 写入 → FTS5 全文检索命中。
//!
//! 与 `ocr_e2e.rs` 的区别：那个只测 OCR 引擎本身（图片→文字），
//! 这个测**完整产品链路**（扫描→建索引→检索），是阶段 3 的最终验收证据。
//!
//! 默认跳过。设置 LUMINA_E2E=1 且 OCR 模型就绪时才执行。

use lumina_lib::db;
use lumina_lib::model_registry;
use lumina_lib::ocr::OcrEngine;
use lumina_lib::ocr_store;
use lumina_lib::scanner;
use lumina_lib::thumbnail::RustThumbnailer;
use rusqlite::Connection;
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
    std::env::var("LUMINA_E2E").as_deref() == Ok("1")
        && model_registry::ocr_models_dir(&data_dir())
            .join("ch_PP-OCRv5_det_mobile.onnx")
            .is_file()
}

#[test]
fn e2e_scan_ocr_search_full_pipeline() {
    if !e2e_enabled() {
        eprintln!("[跳过] 设置 LUMINA_E2E=1 且 OCR 模型就绪后执行");
        return;
    }

    // 1. 准备临时「照片目录」：把中文测试图复制进去当真实照片
    let tmp = std::env::temp_dir().join(format!("lumina-ocr-pipeline-{}", ulid::Ulid::new()));
    let photo_dir = tmp.join("photos");
    let thumb_dir = tmp.join("thumbs");
    std::fs::create_dir_all(&photo_dir).unwrap();
    std::fs::create_dir_all(&thumb_dir).unwrap();
    let photo_path = photo_dir.join("invoice.png");
    std::fs::copy(fixture(), &photo_path).unwrap();

    // 2. 扫描入库（复用阶段 1 的 scanner）
    let conn = Connection::open(tmp.join("lumina.db")).unwrap();
    db::run_migrations(&conn).unwrap();
    let engine = RustThumbnailer;
    let (added, _skipped, errors) =
        scanner::scan_root_with_excludes(&conn, &photo_dir, &thumb_dir, &engine, &[], None);
    assert_eq!(added, 1, "应索引 1 张照片，实际 {}", added);
    assert_eq!(errors, 0, "扫描不应有错误");

    // 3. OCR 识别
    let dir = data_dir();
    let env = model_registry::build_ort_environment(&dir).expect("构建 ONNX 环境失败");
    let mut ocr = OcrEngine::load(&dir, &env).expect("加载 OCR 模型失败");
    let result = ocr.recognize(&photo_path).expect("OCR 识别失败");
    assert!(!result.lines.is_empty(), "应识别出文字");

    // 4. 写入 ocr_docs + ocr_fts
    let photo_id: String = conn
        .query_row("SELECT id FROM photos LIMIT 1", [], |r| r.get(0))
        .unwrap();
    ocr_store::write_ocr_doc(
        &conn,
        &photo_id,
        &result,
        model_registry::OCR_ENGINE_VERSION,
    )
    .expect("写入 OCR 记录失败");

    // 5. 全文检索命中（阶段 3 的核心价值）
    // 查询词必须是图中实际出现的文字（fixture 内容：
    // "Lumina 本地照片管理" / "语义搜索与文字识别" / "Invoice No 2026-0530"）
    for q in ["照片管理", "语义搜索", "文字识别", "2026-0530", "Invoice", "本地"] {
        let hits = ocr_store::search_text_in_image(&conn, q, 10).unwrap();
        assert_eq!(hits.len(), 1, "查询 {:?} 应命中 1 条，实际 {}", q, hits.len());
        assert_eq!(hits[0].photo_id, photo_id);
        assert!(
            hits[0].snippet.contains("<b>"),
            "查询 {:?} 的高亮应包含 <b>: {}",
            q,
            hits[0].snippet
        );
    }

    // 6. 不存在的词不应命中
    assert_eq!(ocr_store::search_text_in_image(&conn, "不存在的词", 10).unwrap().len(), 0);

    // 7. OCR 记录数统计正确
    assert_eq!(
        ocr_store::count_ocr_docs(&conn, model_registry::OCR_ENGINE_VERSION).unwrap(),
        1
    );

    // 关闭数据库连接后再删临时目录（Windows 下文件被占用会删不掉）
    drop(conn);
    std::fs::remove_dir_all(&tmp).unwrap();
}
