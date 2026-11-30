//! SFace 特征提取预处理扫描（诊断用，非正式测试）。
//!
//! 目的：验证 SFace 的输入值域（[0,1] / [0,255] / [-1,1]）与通道顺序，
//! 以及对齐模板顺序对「同一人 / 不同人」相似度的影响。
//!
//! 用法：cargo run --example onnx_sface_scan -- <图A> <图B> ...

use ort::session::Session;
use ort::value::TensorRef;

const S: usize = 112;
const DET_S: usize = 640;

const DST: [[f32; 2]; 5] = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
];
const DST_MEAN: [f64; 2] = [56.0262, 71.9008];

fn similarity_matrix(src: &[[f32; 2]; 5]) -> [[f64; 3]; 2] {
    let src_mean = [
        src.iter().map(|p| p[0] as f64).sum::<f64>() / 5.0,
        src.iter().map(|p| p[1] as f64).sum::<f64>() / 5.0,
    ];
    let mut sd = [[0f64; 2]; 5];
    let mut dd = [[0f64; 2]; 5];
    for i in 0..5 {
        sd[i] = [src[i][0] as f64 - src_mean[0], src[i][1] as f64 - src_mean[1]];
        dd[i] = [
            DST[i][0] as f64 - DST_MEAN[0],
            DST[i][1] as f64 - DST_MEAN[1],
        ];
    }
    let mut a = [[0f64; 2]; 2];
    for i in 0..5 {
        a[0][0] += dd[i][0] * sd[i][0];
        a[0][1] += dd[i][0] * sd[i][1];
        a[1][0] += dd[i][1] * sd[i][0];
        a[1][1] += dd[i][1] * sd[i][1];
    }
    for row in a.iter_mut() {
        row[0] /= 5.0;
        row[1] /= 5.0;
    }
    let det = a[0][0] * a[1][1] - a[0][1] * a[1][0];
    let d = if det < 0.0 { -1.0 } else { 1.0 };

    // 2x2 SVD（numpy 验证过的闭式解）
    let ata = [
        [
            a[0][0] * a[0][0] + a[1][0] * a[1][0],
            a[0][0] * a[0][1] + a[1][0] * a[1][1],
        ],
        [
            a[0][1] * a[0][0] + a[1][1] * a[1][0],
            a[0][1] * a[0][1] + a[1][1] * a[1][1],
        ],
    ];
    let tr = ata[0][0] + ata[1][1];
    let deta = ata[0][0] * ata[1][1] - ata[0][1] * ata[1][0];
    let disc = (tr * tr / 4.0 - deta).max(0.0).sqrt();
    let l1 = tr / 2.0 + disc;
    let l2 = (tr / 2.0 - disc).max(0.0);
    let eig = |lam: f64| -> [f64; 2] {
        let mut v = [ata[0][1], lam - ata[0][0]];
        if v[0].abs() < 1e-12 && v[1].abs() < 1e-12 {
            v = [lam - ata[1][1], ata[0][1]];
        }
        let n = (v[0] * v[0] + v[1] * v[1]).sqrt();
        if n < 1e-12 {
            [1.0, 0.0]
        } else {
            [v[0] / n, v[1] / n]
        }
    };
    let v1 = eig(l1);
    let v2 = eig(l2);
    let mut v = [[v1[0], v2[0]], [v1[1], v2[1]]];
    if v[0][0] * v[1][1] - v[0][1] * v[1][0] < 0.0 {
        v[0][1] = -v[0][1];
        v[1][1] = -v[1][1];
    }
    let s = [l1.max(0.0).sqrt(), l2.max(0.0).sqrt()];
    let mut u = [[0f64; 2]; 2];
    for i in 0..2 {
        for j in 0..2 {
            let av = a[i][0] * v[0][j] + a[i][1] * v[1][j];
            u[i][j] = if s[j] > 1e-12 { av / s[j] } else { 0.0 };
        }
    }
    let mut t = [[0f64; 2]; 2];
    for i in 0..2 {
        for j in 0..2 {
            let mut sum = 0.0;
            for k in 0..2 {
                let dk = if k == 1 { d } else { 1.0 };
                sum += u[i][k] * dk * v[k][j];
            }
            t[i][j] = sum;
        }
    }
    let mut var1 = 0.0;
    let mut var2 = 0.0;
    for i in 0..5 {
        var1 += sd[i][0] * sd[i][0];
        var2 += sd[i][1] * sd[i][1];
    }
    var1 /= 5.0;
    var2 /= 5.0;
    let scale = 1.0 / (var1 + var2) * (s[0] * 1.0 + s[1] * d);
    let ts0 = t[0][0] * src_mean[0] + t[0][1] * src_mean[1];
    let ts1 = t[1][0] * src_mean[0] + t[1][1] * src_mean[1];
    [
        [
            t[0][0] * scale,
            t[0][1] * scale,
            DST_MEAN[0] - scale * ts0,
        ],
        [
            t[1][0] * scale,
            t[1][1] * scale,
            DST_MEAN[1] - scale * ts1,
        ],
    ]
}

fn warp(img: &image::RgbImage, m: &[[f64; 3]; 2]) -> image::RgbImage {
    let (w, h) = (img.width() as f64, img.height() as f64);
    let mut out = image::RgbImage::new(S as u32, S as u32);
    let inv_det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    for oy in 0..S {
        for ox in 0..S {
            let dx = ox as f64 + 0.5;
            let dy = oy as f64 + 0.5;
            let (sx, sy) = if inv_det.abs() < 1e-12 {
                (0.0, 0.0)
            } else {
                (
                    (m[1][1] * (dx - m[0][2]) - m[0][1] * (dy - m[1][2])) / inv_det - 0.5,
                    (-m[1][0] * (dx - m[0][2]) + m[0][0] * (dy - m[1][2])) / inv_det - 0.5,
                )
            };
            let x = sx.clamp(0.0, w - 1.0);
            let y = sy.clamp(0.0, h - 1.0);
            let x0 = x.floor() as u32;
            let y0 = y.floor() as u32;
            let x1 = (x0 + 1).min(img.width() - 1);
            let y1 = (y0 + 1).min(img.height() - 1);
            let ddx = (x - x0 as f64) as f32;
            let ddy = (y - y0 as f64) as f32;
            let mut px = [0u8; 3];
            for c in 0..3 {
                let p00 = img.get_pixel(x0, y0).0[c] as f32;
                let p10 = img.get_pixel(x1, y0).0[c] as f32;
                let p01 = img.get_pixel(x0, y1).0[c] as f32;
                let p11 = img.get_pixel(x1, y1).0[c] as f32;
                let top = p00 * (1.0 - ddx) + p10 * ddx;
                let bot = p01 * (1.0 - ddx) + p11 * ddx;
                px[c] = (top * (1.0 - ddy) + bot * ddy).round().clamp(0.0, 255.0) as u8;
            }
            out.put_pixel(ox as u32, oy as u32, image::Rgb(px));
        }
    }
    out
}

/// 检测，返回最可信的一张脸的五点（原图坐标）。
fn detect(
    det: &mut Session,
    img: &image::RgbImage,
) -> Result<[[f32; 2]; 5], Box<dyn std::error::Error>> {
    let scale = (DET_S as f32 / img.width() as f32).min(DET_S as f32 / img.height() as f32);
    let nw = ((img.width() as f32 * scale).round() as usize).min(DET_S);
    let nh = ((img.height() as f32 * scale).round() as usize).min(DET_S);
    let resized = image::imageops::resize(
        img,
        nw as u32,
        nh as u32,
        image::imageops::FilterType::Triangle,
    );
    let mut blob = ndarray::Array4::<f32>::zeros((1, 3, DET_S, DET_S));
    for y in 0..nh {
        for x in 0..nw {
            let p = resized.get_pixel(x as u32, y as u32);
            for c in 0..3 {
                blob[[0, c, y, x]] = p[c] as f32;
            }
        }
    }
    let tensor = TensorRef::from_array_view(&blob)?;
    let outs = det.run(ort::inputs!["input" => tensor])?;
    let get = |n: &str| -> Vec<f32> {
        let (_, v) = match outs.iter().find(|(name, _)| name.as_ref() as &str == n) {
            Some(x) => x,
            None => return Vec::new(),
        };
        match v.try_extract_tensor::<f32>() {
            Ok((_, d)) => d.to_vec(),
            Err(_) => Vec::new(),
        }
    };
    let mut best = (0f32, 0usize, 0usize);
    for stride in [8usize, 16, 32] {
        let cls = get(&format!("cls_{}", stride));
        let obj = get(&format!("obj_{}", stride));
        let kps = get(&format!("kps_{}", stride));
        let cols = DET_S / stride;
        for i in 0..cols * cols {
            if i >= cls.len() || i >= obj.len() || i * 10 + 9 >= kps.len() {
                continue;
            }
            let s = (cls[i].clamp(0.0, 1.0) * obj[i].clamp(0.0, 1.0)).sqrt();
            if s > best.0 {
                best = (s, i, stride);
            }
        }
    }
    let (s, idx, stride) = best;
    if s < 0.3 {
        return Err("未检出人脸".into());
    }
    let kps = get(&format!("kps_{}", stride));
    let cols = DET_S / stride;
    let r = idx / cols;
    let c = idx % cols;
    let mut lms = [[0f32; 2]; 5];
    for n in 0..5 {
        lms[n] = [
            (kps[idx * 10 + n * 2] + c as f32) * stride as f32 / scale,
            (kps[idx * 10 + n * 2 + 1] + r as f32) * stride as f32 / scale,
        ];
    }
    Ok(lms)
}

fn embed(
    rec: &mut Session,
    aligned: &image::RgbImage,
    scale_mode: u8,
) -> Result<Vec<f32>, Box<dyn std::error::Error>> {
    embed_bgr(rec, aligned, scale_mode, false)
}

fn embed_bgr(
    rec: &mut Session,
    aligned: &image::RgbImage,
    scale_mode: u8,
    bgr: bool,
) -> Result<Vec<f32>, Box<dyn std::error::Error>> {
    let mut blob = ndarray::Array4::<f32>::zeros((1, 3, S, S));
    for y in 0..S {
        for x in 0..S {
            let p = aligned.get_pixel(x as u32, y as u32);
            for c in 0..3 {
                let ch = if bgr { 2 - c } else { c };
                let v = p[ch] as f32;
                blob[[0, c, y, x]] = match scale_mode {
                    0 => v / 255.0,
                    1 => v,
                    _ => (v / 255.0 - 0.5) / 0.5,
                };
            }
        }
    }
    let tensor = TensorRef::from_array_view(&blob)?;
    let outs = rec.run(ort::inputs!["data" => tensor])?;
    let (_, v) = outs.iter().next().ok_or("无输出")?;
    let (_, d) = v.try_extract_tensor::<f32>()?;
    let mut f: Vec<f32> = d.to_vec();
    let n: f32 = f.iter().map(|x| x * x).sum::<f32>().sqrt();
    for x in &mut f {
        *x /= n;
    }
    Ok(f)
}

fn cos(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let env = lumina_lib::model_registry::build_ort_environment(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap(),
    )?;
    let mut det = Session::builder(&env)?.commit_from_file("../models/face/face_detection_yunet_2023mar.onnx")?;
    let mut rec = Session::builder(&env)?.commit_from_file("../models/face/face_recognition_sface_2021dec.onnx")?;

    // 预检：每张图检出的人脸关键点
    let mut lms_list = Vec::new();
    for p in &args {
        let img = image::open(p)?.to_rgb8();
        let lms = detect(&mut det, &img)?;
        println!("[scan] {} -> landmarks {:?}", p, lms.iter().map(|l| (l[0].round(), l[1].round())).collect::<Vec<_>>());
        lms_list.push(lms);
    }

    // 扫描：值域 x 通道序 x 关键点顺序
    for mode in 0..3u8 {
      for bgr in [false, true] {
        for order in 0..2u8 {
            let mut feats = Vec::new();
            for (i, p) in args.iter().enumerate() {
                let img = image::open(p)?.to_rgb8();
                let mut lms = lms_list[i];
                if order == 1 {
                    lms.swap(0, 1);
                    lms.swap(3, 4);
                }
                let _ = order;
                let m = similarity_matrix(&lms);
                let aligned = warp(&img, &m);
                feats.push(embed_bgr(&mut rec, &aligned, mode, bgr)?);
            }
            let mut sims = Vec::new();
            for i in 0..feats.len() {
                for j in (i + 1)..feats.len() {
                    sims.push(cos(&feats[i], &feats[j]));
                }
            }
            println!(
                "  mode={} ({}) bgr={} order={} -> sims {:?}",
                mode,
                match mode { 0 => "[0,1]", 1 => "[0,255]", _ => "[-1,1]" },
                bgr,
                order,
                sims.iter().map(|s| (s * 1000.0).round() / 1000.0).collect::<Vec<_>>()
            );
        }
      }
    }
    Ok(())
}
