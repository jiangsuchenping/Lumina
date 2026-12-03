//! 感知哈希（pHash）：识别「几乎相同」的照片（同一张图的不同尺寸/压缩/亮度/轻微编辑）。
//!
//! 与 `hash.rs` 的 SHA-256 分工：
//! - `content_hash`（SHA-256）：**字节完全相同** → 同一身份，复用 photo_id；
//! - `phash`（本模块）：**看起来相同** → 仅用于「相似照片」分组，不改身份、不合并记录。
//!
//! 算法：灰度 → 等比缩放 32×32 → DCT-II → 左上 8×8 低频系数 → 以中位数二值化 → 64 bit。
//! 对缩放、JPEG 压缩、亮度变化鲁棒；汉明距离 ≤ 阈值即视为几乎相同（默认 8/64）。
//! 结果存 `image_hashes(photo_id, 'phash_v1', 8-byte BLOB)` —— 该表在 0001 迁移已建，
//! 此前全库无读写（v2.0 预留），本功能首次真正使用。
//!
//! 日志约定（2026-12-03）：批量生成时逐张 `log_debug!`，汇总 `log_info!`。

use image::imageops::FilterType;
use image::{GenericImageView, ImageReader};
use std::path::Path;

/// DCT 输入边长（2 的幂，低频分辨率足够区分照片）
const SIZE: usize = 32;
/// 哈希位数：8×8 = 64 bit
const BITS: usize = 8;

/// 计算文件的 64bit pHash（按魔数猜测格式，不用扩展名——项目既有约定）。
pub fn phash(path: &Path) -> Result<[u8; BITS], String> {
    let img = ImageReader::open(path)
        .map_err(|e| format!("打开图片失败 {}: {}", path.display(), e))?
        .with_guessed_format()
        .map_err(|e| format!("猜测格式失败 {}: {}", path.display(), e))?
        .decode()
        .map_err(|e| format!("解码图片失败 {}: {}", path.display(), e))?;
    Ok(phash_dynamic(&img))
}

/// 对内存图片计算 pHash（测试与重算路径复用）。
pub fn phash_dynamic(img: &image::DynamicImage) -> [u8; BITS] {
    let (w, h) = img.dimensions();
    // 等比缩放后居中裁到 SIZE×SIZE，避免宽高比变化把低频系数带偏
    let scaled = if w == 0 || h == 0 {
        image::DynamicImage::new_luma8(SIZE as u32, SIZE as u32)
    } else {
        let side = w.min(h);
        let x = (w - side) / 2;
        let y = (h - side) / 2;
        img.crop_imm(x, y, side, side).resize_exact(
            SIZE as u32,
            SIZE as u32,
            FilterType::Lanczos3,
        )
    };
    let gray = scaled.to_luma8();

    // 预计算 cos 表：cos((2x+1)·u·π / 2N)
    let mut cos_t = [[0f64; SIZE]; BITS];
    for u in 0..BITS {
        for x in 0..SIZE {
            cos_t[u][x] = ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI
                / (2.0 * SIZE as f64))
                .cos();
        }
    }

    // 取左上 8×8 低频系数（归一化因子对阈值比较无影响，保留以贴近标准定义）
    let mut coef = [0f64; BITS * BITS];
    let scale = 1.0 / (SIZE * SIZE) as f64;
    for v in 0..BITS {
        for u in 0..BITS {
            let mut sum = 0f64;
            for y in 0..SIZE {
                for x in 0..SIZE {
                    let px = gray.get_pixel(x as u32, y as u32).0[0] as f64 - 128.0;
                    sum += px * cos_t[u][x] * cos_t[v][y];
                }
            }
            let cu = if u == 0 { 1.0 / 2f64.sqrt() } else { 1.0 };
            let cv = if v == 0 { 1.0 / 2f64.sqrt() } else { 1.0 };
            coef[v * BITS + u] = 4.0 * scale * cu * cv * sum;
        }
    }

    let mut sorted = coef;
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = sorted[BITS * BITS / 2];
    let mut out = [0u8; BITS];
    for (i, &val) in coef.iter().enumerate() {
        if val > median {
            out[i / 8] |= 1 << (i % 8);
        }
    }
    out
}

/// 汉明距离（0=完全相同，64=完全不同的位模式）。
pub fn hamming(a: &[u8; BITS], b: &[u8; BITS]) -> u8 {
    (0..BITS).map(|i| (a[i] ^ b[i]).count_ones() as u8).sum()
}

/// BLOB（8 字节）→ 数组；长度不符返回 None（数据损坏时跳过而非 panic）。
pub fn from_blob(blob: &[u8]) -> Option<[u8; BITS]> {
    if blob.len() != BITS {
        return None;
    }
    let mut out = [0u8; BITS];
    out.copy_from_slice(blob);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, Rgba};

    fn sample_image(seed: u32, size: u32) -> DynamicImage {
        let mut buf = image::RgbaImage::new(size, size);
        for y in 0..size {
            for x in 0..size {
                // 平滑渐变 + 低频块，pHash 能稳定捕获结构
                let v = ((x * 3 + y * 5 + seed * 17) % 200) as u8;
                buf.put_pixel(x, y, Rgba([v, v.saturating_add(20), v.saturating_sub(10), 255]));
            }
        }
        DynamicImage::ImageRgba8(buf)
    }

    fn jpeg_bytes(img: &DynamicImage, quality: u8) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality);
        encoder.encode_image(img).unwrap();
        buf
    }

    #[test]
    fn hamming_distance_basics() {
        let a = [0u8; BITS];
        let mut b = a;
        b[0] = 0b1010_0101;
        assert_eq!(hamming(&a, &a), 0);
        assert_eq!(hamming(&a, &b), 4);
        assert_eq!(hamming(&[0xff; BITS], &[0x00; BITS]), 64);
    }

    #[test]
    fn phash_survives_resize_brightness_and_jpeg() {
        let base = sample_image(7, 240);
        let h0 = phash_dynamic(&base);

        // 缩小到 60% + 提亮 + 重新编码 JPEG（质量 55）
        let small = base.resize_exact(144, 144, FilterType::Lanczos3);
        let bright = DynamicImage::ImageRgba8(image::imageops::brighten(&small.to_rgba8(), 30));
        let bytes = jpeg_bytes(&bright, 55);
        let decoded = image::load_from_memory(&bytes).unwrap();
        let h1 = phash_dynamic(&decoded);

        assert!(
            hamming(&h0, &h1) <= 12,
            "同一张图的缩放/亮度/JPEG 变体应判为几乎相同，实际距离={}",
            hamming(&h0, &h1)
        );
    }

    #[test]
    fn phash_separates_different_images() {
        let a = phash_dynamic(&sample_image(1, 200));
        let b = phash_dynamic(&sample_image(91, 200));
        assert!(
            hamming(&a, &b) > 12,
            "不同结构图片应明显区分，实际距离={}",
            hamming(&a, &b)
        );
    }

    #[test]
    fn blob_roundtrip_and_corrupt_rejected() {
        let h = phash_dynamic(&sample_image(3, 64));
        assert_eq!(from_blob(&h), Some(h));
        assert_eq!(from_blob(&h[..7]), None);
    }
}
