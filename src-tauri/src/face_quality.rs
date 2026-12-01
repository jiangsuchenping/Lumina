//! FIQA 人脸质量预筛：清晰度（拉普拉斯方差）+ 噪声（Immerkær 估计）+ 过小检测。
//!
//! 设计依据（借鉴 digiKam 的 FIQA **思路**，不拷贝其 GPL-2.0 代码）：
//! - digiKam 8.6+ 用频域/卷积方法评估人脸图像质量，把低质量图片排除出训练集。
//! - 本项目自研实现，指标均为通用信号处理方法，阈值经合成图实证标定。
//!
//! 指标与标定依据（数值来自 numpy 原型对合成图族的实测，见 STATUS.md）：
//! - **清晰度** `blur_score`：拉普拉斯响应方差（经典对焦度度量）。
//!   实测：清晰棋盘图 ≈ 14222，高斯模糊半径 2 以后 ≈ 0.24（差 5 个数量级）。
//!   归一化：`ln(1 + lv/10) / ln(1 + 500/10)`，K=500 为「完全清晰」参考值。
//! - **噪声** `noise_score`：3x3 中值滤波残差的中位数（对纹理鲁棒）。
//!   实测：干净平场 ≈ 0，高频纹理图（无噪）≈ 1.0，噪声幅度 40 时 ≈ 16。
//!   归一化：`medresid / (medresid + 4)`。
//!   （曾用 Immerkær 估计量，但实测它把纹理误判为噪声：纹理图 sigma=14.9，
//!   故改用中值残差，纹理图仅 1.0。）
//! - **过小**：人脸框短边 < 28 像素。YuNet 能检测 10x10 以上的脸，
//!   但太小的脸嵌入特征不可靠，会污染聚类。
//!
//! 门槛标定（2026-09 实测，微信截图库 72 张脸）：
//! 曾用 40px，结果 **62.5%（45/72）的脸被误杀**（该库截图人脸多为 20~39px），
//! 剩余 27 张散落在 23 张照片里（平均 1.2 张/照片），三轮聚类 **0 个簇**。
//! 降到 28px 后参与聚类的脸升至 51 张，成功聚出 7 张脸的簇。
//! 28px 是「特征可用性」与「召回率」的平衡点：再低则 SFace 特征噪声过大。
//!
//! 输出写入 `faces` 表的 quality / blur_score / noise_score 三个字段。

/// 人脸最小短边（像素）。低于此值不进入聚类。
pub const MIN_FACE_SIDE: f32 = 28.0;

/// 清晰度参考值：拉普拉斯方差达到此值视为「完全清晰」（归一化分母）。
const BLUR_REFERENCE: f64 = 500.0;

/// 清晰度归一化的软化系数（对数压缩的小值保护）。
const BLUR_SOFTEN: f64 = 10.0;

/// 噪声归一化参考值（medresid + K 的 K）。
const NOISE_REFERENCE: f64 = 4.0;

/// 模糊分数下限：低于此值判为模糊，不入聚类。
pub const BLUR_SCORE_MIN: f32 = 0.25;

/// 噪声分数上限：高于此值判为噪声过重，不入聚类。
///
/// 标定依据：真实人脸对齐图（Obama/Biden 官方肖像裁剪）的噪声基线为
/// medresid = 1~3（归一化 0.20~0.43）。人脸天然有丰富纹理（皮肤、皱纹、发丝），
/// 基线并不低，因此阈值必须**高于**该基线，否则清晰人脸会被误杀。
/// 取 0.55（对应 medresid ≈ 4.9，约为基线上限的 1.6 倍）留出安全余量。
///
/// ⚠️ 该阈值基于少量公开肖像标定，**需在真实照片库上重新校准**
/// （见 STATUS.md「阶段 4 待校准项」）。
pub const NOISE_SCORE_MAX: f32 = 0.55;

/// 单张人脸的质量评估结果。
#[derive(Debug, Clone, serde::Serialize)]
pub struct FaceQuality {
    /// 综合质量分（0~1）。
    pub quality: f32,
    /// 清晰度分（0~1），越大越清晰。
    pub blur_score: f32,
    /// 噪声分（0~1），越大越吵。
    pub noise_score: f32,
    /// 是否因质量过低被剔除。
    pub rejected: bool,
    /// 剔除原因（未剔除时为空）。
    pub reason: String,
}

/// 对灰度人脸区域做质量评估。
///
/// `gray` 为人脸区域的灰度像素（行优先，长度 = width * height）。
/// `side` 为人脸框短边像素数。
pub fn evaluate(gray: &[u8], width: usize, height: usize, side: f32) -> FaceQuality {
    if gray.is_empty() || width == 0 || height == 0 {
        return FaceQuality {
            quality: 0.0,
            blur_score: 0.0,
            noise_score: 0.0,
            rejected: true,
            reason: "人脸区域为空".to_string(),
        };
    }

    // —— 过小检测 ——
    if side < MIN_FACE_SIDE {
        return FaceQuality {
            quality: 0.0,
            blur_score: 0.0,
            noise_score: 0.0,
            rejected: true,
            reason: format!("人脸过小（{}px < {}px）", side as i32, MIN_FACE_SIDE as i32),
        };
    }

    let blur_score = blur_score(gray, width, height);
    let noise_score = noise_score(gray, width, height);

    // 综合质量：清晰度占 65%，反噪占 35%。
    let quality = (blur_score * 0.65 + (1.0 - noise_score) * 0.35).clamp(0.0, 1.0);

    let mut reason = String::new();
    if blur_score < BLUR_SCORE_MIN {
        reason = format!("人脸模糊（清晰度 {:.3} < {:.3}）", blur_score, BLUR_SCORE_MIN);
    } else if noise_score > NOISE_SCORE_MAX {
        reason = format!("噪声过重（噪声分 {:.3} > {:.3}）", noise_score, NOISE_SCORE_MAX);
    }

    FaceQuality {
        quality,
        blur_score,
        noise_score,
        rejected: !reason.is_empty(),
        reason,
    }
}

/// 清晰度分数（0~1，越大越清晰）：拉普拉斯响应方差的归一化。
///
/// 拉普拉斯核 [[0,1,0],[1,-4,1],[0,1,0]] 是经典的边缘/细节增强算子，
/// 其响应方差即「对焦度」：图像越模糊，高频细节被抑制，方差越小。
pub fn blur_score(gray: &[u8], width: usize, height: usize) -> f32 {
    let lv = laplacian_variance(gray, width, height);
    if lv <= 0.0 {
        return 0.0;
    }
    // 对数压缩后归一化到 0~1
    let score = (1.0 + lv / BLUR_SOFTEN).ln() / (1.0 + BLUR_REFERENCE / BLUR_SOFTEN).ln();
    score.clamp(0.0, 1.0) as f32
}

/// 拉普拉斯响应方差。
fn laplacian_variance(gray: &[u8], width: usize, height: usize) -> f64 {
    if width < 3 || height < 3 || gray.len() < width * height {
        return 0.0;
    }
    let mut sum = 0f64;
    let mut sum_sq = 0f64;
    let mut count = 0f64;
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let i = y * width + x;
            let lap = gray[i] as f64 * 4.0
                - gray[i - 1] as f64
                - gray[i + 1] as f64
                - gray[i - width] as f64
                - gray[i + width] as f64;
            sum += lap;
            sum_sq += lap * lap;
            count += 1.0;
        }
    }
    if count == 0.0 {
        return 0.0;
    }
    let mean = sum / count;
    sum_sq / count - mean * mean
}

/// 噪声分数（0~1，越大越吵）：中值滤波残差的中位数。
///
/// 原理：先做 3x3 中值滤波，再取 |原图 - 中值图| 的**中位数**。
/// - 噪声（空间不相关）会被中值滤波削弱但残差仍在，且**遍布整个区域**，
///   因此中位数高。
/// - 纹理/边缘（空间相关）是规则结构，中值滤波能保留它，
///   残差只集中在少数边缘像素上，**中位数低**。
///
/// 这比 Immerkær 估计量更适合人脸场景：人脸天然有大量纹理与边缘，
/// Immerkær 会把纹理误判为噪声（实测纹理图 sigma=14.9，而中值残差仅 1.0）。
///
/// 实测标定（numpy 原型，128x128）：
/// - 干净平场 medresid = 0，噪声幅度 2/5/10/20/40 → medresid = 1/2/4/8/16（线性）
/// - 高频纹理图（无噪）medresid = 1.0
///
/// 归一化：`medresid / (medresid + 4)`，K=4 对应 medresid=4（约相当于噪声幅度 10）。
pub fn noise_score(gray: &[u8], width: usize, height: usize) -> f32 {
    let med = median_residual(gray, width, height);
    (med / (med + NOISE_REFERENCE)).clamp(0.0, 1.0) as f32
}

/// 3x3 中值滤波残差的中位数。
fn median_residual(gray: &[u8], width: usize, height: usize) -> f64 {
    if width < 3 || height < 3 || gray.len() < width * height {
        return 0.0;
    }
    let mut residuals: Vec<f64> = Vec::with_capacity((width - 2) * (height - 2));
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            // 3x3 邻域
            let mut n = [0u8; 9];
            let mut k = 0;
            for dy in 0..3 {
                for dx in 0..3 {
                    n[k] = gray[(y - 1 + dy) * width + (x - 1 + dx)];
                    k += 1;
                }
            }
            n.sort_unstable();
            let median = n[4];
            residuals.push((gray[y * width + x] as f64 - median as f64).abs());
        }
    }
    if residuals.is_empty() {
        return 0.0;
    }
    residuals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    residuals[residuals.len() / 2]
}

/// 从 RGB 图中裁剪人脸区域并转灰度。
///
/// `bbox` 为 (x, y, w, h)，越界会被裁剪到图像范围内。
pub fn crop_gray(img: &image::DynamicImage, bbox: (u32, u32, u32, u32)) -> (Vec<u8>, usize, usize) {
    let rgb = img.to_rgb8();
    let (iw, ih) = (rgb.width(), rgb.height());
    let (bx, by, bw, bh) = bbox;
    let x0 = bx.min(iw);
    let y0 = by.min(ih);
    let x1 = (bx + bw).min(iw);
    let y1 = (by + bh).min(ih);
    if x1 <= x0 || y1 <= y0 {
        return (Vec::new(), 0, 0);
    }
    let w = (x1 - x0) as usize;
    let h = (y1 - y0) as usize;
    let mut gray = Vec::with_capacity(w * h);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = rgb.get_pixel(x, y).0;
            // ITU-R BT.601 亮度
            gray.push(((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8);
        }
    }
    (gray, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 清晰图：高对比棋盘 + 渐变，高频丰富。
    fn sharp_image(w: usize, h: usize) -> Vec<u8> {
        let mut v = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let checker = if (x / 3 + y / 3) % 2 == 0 { 200 } else { 40 };
                let grad = ((x * 255) / w) as u8;
                v.push((((checker as u32 + grad as u32) / 2) as u8).min(255));
            }
        }
        v
    }

    /// 模糊图：纯线性渐变，无任何细节。
    fn blurred_image(w: usize, h: usize) -> Vec<u8> {
        let mut v = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                v.push((((x + y) * 255) / (w + h)) as u8);
            }
        }
        v
    }

    /// 平场图：低频方块，几乎无高频。
    fn flat_image(w: usize, h: usize) -> Vec<u8> {
        let mut v = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                v.push(if (x / 16 + y / 16) % 2 == 0 { 180 } else { 60 });
            }
        }
        v
    }

    /// 加确定性噪声（不依赖 rand crate）。
    fn add_noise(src: &[u8], amp: i32) -> Vec<u8> {
        let mut seed = 12345u64;
        let mut out = Vec::with_capacity(src.len());
        for &v in src {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let r = ((seed >> 33) as i64 % (2 * amp as i64 + 1)) as i32 - amp;
            out.push((v as i32 + r).clamp(0, 255) as u8);
        }
        out
    }

    #[test]
    fn sharp_image_scores_higher_than_blurred() {
        let sharp = sharp_image(128, 128);
        let blur = blurred_image(128, 128);
        let s = blur_score(&sharp, 128, 128);
        let b = blur_score(&blur, 128, 128);
        assert!(s > b, "清晰图清晰度应更高: sharp={} blurred={}", s, b);
        assert!((0.0..=1.0).contains(&s));
        assert!((0.0..=1.0).contains(&b));
        assert!(s > 0.5, "清晰图清晰度应过半: {}", s);
        assert!(b < 0.1, "模糊图清晰度应极低: {}", b);
    }

    #[test]
    fn laplacian_variance_matches_expected_order() {
        // 实测标定：清晰图 lv 约 1.4e4，模糊图接近 0
        let sharp = sharp_image(128, 128);
        let blur = blurred_image(128, 128);
        let ls = laplacian_variance(&sharp, 128, 128);
        let lb = laplacian_variance(&blur, 128, 128);
        assert!(ls > 1000.0, "清晰图拉普拉斯方差应很大: {}", ls);
        assert!(lb < 10.0, "模糊图拉普拉斯方差应接近 0: {}", lb);
    }

    #[test]
    fn noise_score_increases_with_noise_amplitude() {
        let base = flat_image(128, 128);
        let mut prev = -1.0f32;
        for amp in [0, 5, 20, 40] {
            let g = add_noise(&base, amp);
            let n = noise_score(&g, 128, 128);
            assert!(n > prev, "噪声分应随幅度单调上升: amp={} n={}", amp, n);
            prev = n;
        }
    }

    #[test]
    fn clean_flat_image_has_low_noise_score() {
        let base = flat_image(128, 128);
        let n = noise_score(&base, 128, 128);
        assert!(n < 0.2, "干净平场噪声分应低: {}", n);
    }

    #[test]
    fn too_small_face_is_rejected() {
        let img = sharp_image(32, 32);
        let q = evaluate(&img, 32, 32, 20.0);
        assert!(q.rejected);
        assert!(q.reason.contains("过小"), "理由应说明过小: {}", q.reason);
    }

    #[test]
    fn blurred_large_face_is_rejected() {
        let img = blurred_image(128, 128);
        let q = evaluate(&img, 128, 128, 100.0);
        assert!(q.rejected, "模糊大脸应被剔除: {:?}", q);
        assert!(q.reason.contains("模糊"), "理由应说明模糊: {}", q.reason);
    }

    #[test]
    fn sharp_large_face_passes() {
        let img = sharp_image(128, 128);
        let q = evaluate(&img, 128, 128, 100.0);
        assert!(!q.rejected, "清晰大脸应通过: {:?}", q);
        assert!(q.quality > 0.0);
        assert!(q.blur_score > BLUR_SCORE_MIN);
    }

    #[test]
    fn empty_region_is_rejected() {
        let q = evaluate(&[], 0, 0, 100.0);
        assert!(q.rejected);
    }

    #[test]
    fn crop_gray_extracts_region() {
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            100,
            80,
            image::Rgb([10, 20, 30]),
        ));
        let (gray, w, h) = crop_gray(&img, (10, 10, 20, 30));
        assert_eq!(w, 20);
        assert_eq!(h, 30);
        assert_eq!(gray.len(), 600);
        // BT.601: 10*0.299 + 20*0.587 + 30*0.114 = 18.15 -> 18
        assert_eq!(gray[0], 18, "灰度换算应符合 BT.601");
    }

    #[test]
    fn crop_gray_clamps_out_of_bounds() {
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            50,
            50,
            image::Rgb([0, 0, 0]),
        ));
        let (gray, w, h) = crop_gray(&img, (40, 40, 100, 100));
        assert_eq!(w, 10);
        assert_eq!(h, 10);
        assert_eq!(gray.len(), 100);
    }
}
