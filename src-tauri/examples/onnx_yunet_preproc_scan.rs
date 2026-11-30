//! YuNet 预处理组合扫描（诊断用，非正式测试）。
//!
//! 目的：YuNet 检测到 0 张脸，且各 stride 的 obj 分支全为 0，说明预处理不对。
//! 本程序遍历多种预处理组合，对每种组合报告最高 obj 分数与最佳候选框，
//! 找出正确的那一种。
//!
//! 用法：cargo run --example onnx_yunet_preproc_scan -- <image>

use ort::session::Session;
use ort::value::TensorRef;

/// 预处理变体。
#[derive(Clone, Copy, Debug)]
enum Variant {
    /// RGB，值域 [0,1]
    RgbUnit,
    /// BGR，值域 [0,1]
    BgrUnit,
    /// RGB，值域 [-1,1]（(v/255-0.5)/0.5）
    RgbSigned,
    /// BGR，值域 [-1,1]
    BgrSigned,
    /// RGB，值域 [0,255]
    RgbRaw,
    /// BGR，值域 [0,255]
    BgrRaw,
    /// RGB，均值方差归一化（ImageNet）
    RgbMeanStd,
}

impl Variant {
    fn name(&self) -> &'static str {
        match self {
            Variant::RgbUnit => "RGB [0,1]",
            Variant::BgrUnit => "BGR [0,1]",
            Variant::RgbSigned => "RGB [-1,1]",
            Variant::BgrSigned => "BGR [-1,1]",
            Variant::RgbRaw => "RGB [0,255]",
            Variant::BgrRaw => "BGR [0,255]",
            Variant::RgbMeanStd => "RGB mean/std",
        }
    }
    fn all() -> &'static [Variant] {
        &[
            Variant::RgbUnit,
            Variant::BgrUnit,
            Variant::RgbSigned,
            Variant::BgrSigned,
            Variant::RgbRaw,
            Variant::BgrRaw,
            Variant::RgbMeanStd,
        ]
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: onnx_yunet_preproc_scan <image>")?;
    let model = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "../models/face/face_detection_yunet_2023mar.onnx".to_string());

    let env = lumina_lib::model_registry::build_ort_environment(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap(),
    )?;
    let mut session = Session::builder(&env)?.commit_from_file(&model)?;

    let src = image::open(&path)?.to_rgb8();
    const S: usize = 640;

    for stretch in [false, true] {
        let (nw, nh) = if stretch {
            (S, S)
        } else {
            let scale = (S as f32 / src.width() as f32).min(S as f32 / src.height() as f32);
            (
                ((src.width() as f32 * scale).round() as usize).min(S),
                ((src.height() as f32 * scale).round() as usize).min(S),
            )
        };
        let resized = image::imageops::resize(
            &src,
            nw as u32,
            nh as u32,
            image::imageops::FilterType::Triangle,
        );

        for variant in Variant::all() {
            let mut blob = ndarray::Array4::<f32>::zeros((1, 3, S, S));
            for y in 0..nh {
                for x in 0..nw {
                    let px = resized.get_pixel(x as u32, y as u32);
                    for c in 0..3 {
                        // src 是 RGB；BGR 变体交换通道
                        let ch = match variant {
                            Variant::BgrUnit
                            | Variant::BgrSigned
                            | Variant::BgrRaw => 2 - c,
                            _ => c,
                        };
                        let v = px[ch] as f32;
                        let out = match variant {
                            Variant::RgbUnit | Variant::BgrUnit => v / 255.0,
                            Variant::RgbSigned | Variant::BgrSigned => (v / 255.0 - 0.5) / 0.5,
                            Variant::RgbRaw | Variant::BgrRaw => v,
                            Variant::RgbMeanStd => {
                                let mean = [0.485, 0.456, 0.406][c];
                                let std = [0.229, 0.224, 0.225][c];
                                (v / 255.0 - mean) / std
                            }
                        };
                        blob[[0, c, y, x]] = out;
                    }
                }
            }

            let tensor = TensorRef::from_array_view(&blob)?;
            let outputs = match session.run(ort::inputs!["input" => tensor]) {
                Ok(o) => o,
                Err(e) => {
                    println!("  {:<14} stretch={} -> RUN ERROR: {}", variant.name(), stretch, e);
                    continue;
                }
            };

            let mut best_score = 0f32;
            let mut best_detail = String::new();
            for stride in [8usize, 16, 32] {
                let get = |n: &str| -> Vec<f32> {
                    let (_, v) = match outputs.iter().find(|(name, _)| name.as_ref() as &str == n) {
                        Some(x) => x,
                        None => return Vec::new(),
                    };
                    match v.try_extract_tensor::<f32>() {
                        Ok((_, d)) => d.to_vec(),
                        Err(_) => Vec::new(),
                    }
                };
                let cls = get(&format!("cls_{}", stride));
                let obj = get(&format!("obj_{}", stride));
                let bbox = get(&format!("bbox_{}", stride));
                let cols = S / stride;
                let count = cols * cols;
                for i in 0..count.min(cls.len()).min(obj.len()) {
                    let c = cls[i].clamp(0.0, 1.0);
                    let o = obj[i].clamp(0.0, 1.0);
                    let s = (c * o).sqrt();
                    if s > best_score {
                        best_score = s;
                        let r = i / cols;
                        let cc = i % cols;
                        let w = bbox.get(i * 4 + 2).copied().unwrap_or(0.0).exp() * stride as f32;
                        let h = bbox.get(i * 4 + 3).copied().unwrap_or(0.0).exp() * stride as f32;
                        best_detail = format!(
                            "stride={} cls={:.3} obj={:.3} grid=({},{}) box={:.0}x{:.0}",
                            stride, c, o, r, cc, w, h
                        );
                    }
                }
            }
            println!(
                "  {:<14} stretch={:<5} best_score={:.4}  {}",
                variant.name(),
                stretch,
                best_score,
                best_detail
            );
        }
    }
    Ok(())
}