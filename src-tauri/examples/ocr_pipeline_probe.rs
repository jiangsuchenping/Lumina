//! 阶段 3 应用层验证：用真实运行时数据库跑完整 OCR 索引 + 检索。
//!
//! 复用应用自身的 db/scanner/ocr/ocr_store 模块，验证与 Tauri 命令完全相同的路径。
//! 用法：cargo run --example ocr_pipeline_probe -- <照片目录>

use lumina_lib::db;
use lumina_lib::model_registry;
use lumina_lib::ocr::OcrEngine;
use lumina_lib::ocr_store;
use lumina_lib::scanner;
use lumina_lib::thumbnail::RustThumbnailer;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let photo_dir = PathBuf::from(
        args.get(1)
            .cloned()
            .unwrap_or_else(|| r"C:\Git\Lumina\.work\ocr-photos".to_string()),
    );
    if !photo_dir.is_dir() {
        eprintln!("[probe] 照片目录不存在: {}", photo_dir.display());
        std::process::exit(2);
    }

    let ocr_dir = std::env::var("LUMINA_OCR_MODELS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"C:\Git\Lumina\models\ppocr-v5"));
    let data_dir = ocr_dir.parent().unwrap().parent().unwrap().to_path_buf();

    // 临时运行时库（与 app_data_dir 同构）
    let tmp = std::env::temp_dir().join(format!("lumina-probe-{}", ulid::Ulid::new()));
    let thumb_dir = tmp.join("thumbs");
    std::fs::create_dir_all(&thumb_dir)?;

    eprintln!("[probe] 照片目录: {}", photo_dir.display());
    let conn = rusqlite::Connection::open(tmp.join("lumina.db"))?;
    db::run_migrations(&conn)?;

    // 1. 扫描
    let (added, skipped, errors) = scanner::scan_root_with_excludes(
        &conn, &photo_dir, &thumb_dir, &RustThumbnailer, &[], None,
    );
    eprintln!("[probe] 扫描完成: added={} skipped={} errors={}", added, skipped, errors);

    // 2. OCR
    let env = model_registry::build_ort_environment(&data_dir)?;
    let mut ocr = OcrEngine::load(&data_dir, &env)?;
    let mut rows: Vec<(String, String)> = {
        let mut stmt = conn.prepare("SELECT p.id, f.path FROM photos p JOIN files f ON f.id = p.primary_file_id")?;
        let v = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .filter_map(|r| r.ok())
            .collect();
        v
    };
    let mut with_text = 0;
    for (photo_id, path) in &rows {
        let result = ocr.recognize(std::path::Path::new(path))?;
        if !result.full_text.trim().is_empty() {
            with_text += 1;
        }
        ocr_store::write_ocr_doc(&conn, photo_id, &result, model_registry::OCR_ENGINE_VERSION)?;
        eprintln!("[probe] OCR {} → {:?}", path, result.full_text);
    }
    eprintln!("[probe] OCR 完成: {}/{} 张含文字", with_text, rows.len());

    // 3. 全文检索
    eprintln!("[probe] ---- 检索验证 ----");
    for q in ["照片管理", "语义搜索", "文字识别", "本地", "2026-0530", "Invoice", "Lumina"] {
        let hits = ocr_store::search_text_in_image(&conn, q, 10)?;
        eprintln!(
            "  查询 {:?} → {} 条",
            q,
            hits.len()
        );
        for h in &hits {
            eprintln!("      {} | {}", h.photo_id, h.snippet);
        }
    }

    // 4. 统计
    let count = ocr_store::count_ocr_docs(&conn, model_registry::OCR_ENGINE_VERSION)?;
    eprintln!("[probe] ocr_docs 记录数: {}", count);
    let fts: i64 = conn.query_row("SELECT COUNT(*) FROM ocr_fts", [], |r| r.get(0))?;
    eprintln!("[probe] ocr_fts 索引行数: {}", fts);

    drop(conn);
    std::fs::remove_dir_all(&tmp).ok();
    Ok(())
}
