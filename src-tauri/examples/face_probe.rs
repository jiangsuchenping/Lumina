//! 人脸诊断程序（非正式测试）：对指定图片跑真实 YuNet 检测 + SFace 特征提取。
//!
//! 用法：
//!   cargo run --example face_probe -- <图片路径...>
//!   cargo run --example face_probe -- --compare <图A> <图B>   # 比较两人相似度
//!
//! 依赖 LUMINA_FACE_MODELS_DIR 指向人脸模型目录。

use lumina_lib::face::FaceEngine;
use lumina_lib::face_quality;
use lumina_lib::model_registry;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: cargo run --example face_probe -- <image...>");
        std::process::exit(1);
    }

    let face_dir = std::env::var("LUMINA_FACE_MODELS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("../models/face"));
    let data_dir = face_dir.parent().unwrap().parent().unwrap().to_path_buf();

    eprintln!("[probe] face_dir = {}", face_dir.display());
    eprintln!("[probe] dll = {}", model_registry::onnxruntime_dll(&data_dir).display());

    let env = model_registry::build_ort_environment(&data_dir)?;
    let mut engine = FaceEngine::load(&data_dir, &env)?;

    // 收集每个文件的特征，供相似度比较
    let mut features: Vec<(String, Vec<f32>)> = Vec::new();

    for arg in &args {
        if arg == "--compare" {
            continue;
        }
        let path = PathBuf::from(arg);
        let img = image::open(&path)?;
        let dets = engine.detect_image(&img)?;
        eprintln!(
            "\n[probe] {} ({}x{}) -> {} 张脸",
            path.display(),
            img.width(),
            img.height(),
            dets.len()
        );
        for (i, d) in dets.iter().enumerate() {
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
                "  [{}] score={:.4} bbox=({:.1},{:.1},{:.1}x{:.1}) side={:.0} quality={:.3} blur={:.3} noise={:.3} rejected={} {}",
                i, d.score, d.x, d.y, d.w, d.h, side,
                q.quality, q.blur_score, q.noise_score, q.rejected, q.reason
            );
            eprintln!(
                "      landmarks: {:?}",
                d.landmarks
                    .iter()
                    .map(|p| (p[0].round(), p[1].round()))
                    .collect::<Vec<_>>()
            );
            let feat = engine.embed(&img, &d.landmarks)?;
            eprintln!(
                "      feature[:6] = {:?}  norm={:.4}",
                &feat[..6.min(feat.len())],
                feat.iter().map(|x| x * x).sum::<f32>().sqrt()
            );
            // 导出对齐图供人工检查
            if let Ok(out_dir) = std::env::var("LUMINA_FACE_DUMP_DIR") {
                let aligned = lumina_lib::face::align_for_dump(&img, &d.landmarks);
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "img".to_string());
                let out = std::path::PathBuf::from(&out_dir).join(format!("{}_{}_aligned.png", stem, i));
                if std::fs::create_dir_all(&out_dir).is_ok() {
                    aligned.save(&out).ok();
                    eprintln!("      aligned -> {}", out.display());
                }
            }
            // 诊断：特征各维的分布
            let mut dims: Vec<(usize, f32)> = feat.iter().enumerate().map(|(i, v)| (i, *v)).collect();
            dims.sort_by(|a, b| a.1.abs().partial_cmp(&b.1.abs()).unwrap_or(std::cmp::Ordering::Equal));
            eprintln!("      最小的 12 维: {:?}", &dims[..12.min(dims.len())]);
            eprintln!("      最大的 6 维: {:?}", &dims[dims.len().saturating_sub(6)..]);
            let near_const = feat.iter().filter(|v| v.abs() < 0.01).count();
            eprintln!("      |v|<0.01 的维数: {}/{}", near_const, feat.len());
            features.push((path.display().to_string(), feat));
        }
    }

    // 相似度矩阵
    if features.len() > 1 {
        eprintln!("\n[probe] 两两余弦相似度:");
        for i in 0..features.len() {
            for j in (i + 1)..features.len() {
                let s = lumina_lib::face::cosine_similarity(&features[i].1, &features[j].1);
                // 分段余弦：前 32 维 vs 后 96 维
                let head: f32 = features[i].1[..32].iter().zip(features[j].1[..32].iter()).map(|(a,b)| a*b).sum();
                let tail: f32 = features[i].1[32..].iter().zip(features[j].1[32..].iter()).map(|(a,b)| a*b).sum();
                let headn: f32 = features[i].1[..32].iter().map(|x| x*x).sum::<f32>().sqrt()
                    * features[j].1[..32].iter().map(|x| x*x).sum::<f32>().sqrt();
                let tailn: f32 = features[i].1[32..].iter().map(|x| x*x).sum::<f32>().sqrt()
                    * features[j].1[32..].iter().map(|x| x*x).sum::<f32>().sqrt();
                eprintln!("      [debug] head32_cos={:.4} tail96_cos={:.4}", head/headn, tail/tailn);
                eprintln!(
                    "  {:>28} vs {:<28} = {:.4}  {}",
                    short(&features[i].0),
                    short(&features[j].0),
                    s,
                    if s >= lumina_lib::face::FACE_COSINE_THRESHOLD { "同一人" } else { "不同人" }
                );
            }
        }
    }
    Ok(())
}

fn short(s: &str) -> String {
    let base = s.rsplit(['\\', '/']).next().unwrap_or(s);
    base.chars().take(24).collect()
}
