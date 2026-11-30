//! YuNet 原始输出探针（诊断用，非正式测试）。
//! 打印各 stride 的 cls/obj 分数分布与最高分位置，判断是阈值问题还是解码问题。

use ort::session::Session;
use ort::value::TensorRef;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: onnx_yunet_probe <image>")?;
    let default_model = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("models")
        .join("face")
        .join("face_detection_yunet_2023mar.onnx");
    let model = std::env::args().nth(2).unwrap_or_else(|| {
        default_model.to_string_lossy().to_string()
    });

    let env = lumina_lib::model_registry::build_ort_environment(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap(),
    )?;
    let mut session = Session::builder(&env)?.commit_from_file(&model)?;

    let img = image::open(&path)?.to_rgb8();
    const S: usize = 640;
    let scale = (S as f32 / img.width() as f32).min(S as f32 / img.height() as f32);
    let nw = ((img.width() as f32 * scale).round() as usize).min(S);
    let nh = ((img.height() as f32 * scale).round() as usize).min(S);
    let resized = image::imageops::resize(&img, nw as u32, nh as u32, image::imageops::FilterType::Triangle);

    let mut blob = ndarray::Array4::<f32>::zeros((1, 3, S, S));
    for y in 0..nh {
        for x in 0..nw {
            let px = resized.get_pixel(x as u32, y as u32);
            for c in 0..3 {
                blob[[0, c, y, x]] = px[c] as f32 / 255.0;
            }
        }
    }
    let tensor = TensorRef::from_array_view(&blob)?;
    let outputs = session.run(ort::inputs!["input" => tensor])?;

    for stride in [8usize, 16, 32] {
        let cls_name = format!("cls_{}", stride);
        let obj_name = format!("obj_{}", stride);
        let bbox_name = format!("bbox_{}", stride);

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
        let cls = get(&cls_name);
        let obj = get(&obj_name);
        let bbox = get(&bbox_name);
        let cols = S / stride;
        let count = cols * cols;

        let mut best: Vec<(f32, usize)> = (0..count.min(cls.len()))
            .map(|i| {
                let c = cls[i].clamp(0.0, 1.0);
                let o = obj.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                ((c * o).sqrt(), i)
            })
            .collect();
        best.sort_by(|a, b| b.0.total_cmp(&a.0));

        println!("--- stride {} (cols={}, count={}) cls_len={} obj_len={} bbox_len={}",
            stride, cols, count, cls.len(), obj.len(), bbox.len());
        for (s, i) in best.iter().take(5) {
            let r = i / cols;
            let c = i % cols;
            let cls_raw = cls[*i];
            let obj_raw = obj.get(*i).copied().unwrap_or(0.0);
            let bx = bbox.get(i * 4).copied();
            let by = bbox.get(i * 4 + 1).copied();
            let bw = bbox.get(i * 4 + 2).copied();
            let bh = bbox.get(i * 4 + 3).copied();
            println!("   score={:.4} idx={} (r={},c={}) cls_raw={:.4} obj_raw={:.4} bbox=({:?},{:?},{:?},{:?})",
                s, i, r, c, cls_raw, obj_raw, bx, by, bw, bh);
            if let (Some(bx), Some(by), Some(bw), Some(bh)) = (bx, by, bw, bh) {
                let cx = (c as f32 + bx) * stride as f32;
                let cy = (r as f32 + by) * stride as f32;
                println!("      -> center=({:.1},{:.1}) w={:.1} h={:.1}", cx, cy, bw.exp() * stride as f32, bh.exp() * stride as f32);
            }
        }
    }
    Ok(())
}
