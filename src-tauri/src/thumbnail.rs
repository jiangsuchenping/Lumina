//! 缩略图生成：trait 抽象 + image crate（纯 Rust）MVP 实现。
//! ADR-008 定 libvips 为主引擎，但本机无 libvips 且其为 LGPL 动态链接；
//! 阶段 1 用纯 Rust 实现跑通闭环，后续可替换实现而不动调用方。
//! 关键点：先缩放再编码，避免生成全尺寸中间图（shrink-on-load 的纯 Rust 近似）。

use image::imageops::FilterType;
use std::io::BufReader;
use std::path::Path;

/// 缩略图引擎抽象。未来 libvips 实现只需实现此 trait。
pub trait Thumbnailer: Send + Sync {
    /// 生成边长不超过 max_size 的缩略图（保持宽高比），写入 dst。
    fn generate(&self, src: &Path, dst: &Path, max_size: u32) -> Result<(u32, u32), String>;
}

/// 纯 Rust 实现（image crate，MIT/Apache-2.0）
pub struct RustThumbnailer;

impl Thumbnailer for RustThumbnailer {
    fn generate(&self, src: &Path, dst: &Path, max_size: u32) -> Result<(u32, u32), String> {
        // 按内容魔数探测格式，不信任扩展名（实测存在 .jpeg 实为 PNG / .png 实为 JPEG
        // 的文件；image::open 按扩展名选解码器会直接解码失败）。
        let file = std::fs::File::open(src).map_err(|e| format!("打开失败 {}: {}", src.display(), e))?;
        let img = image::ImageReader::new(BufReader::new(file))
            .with_guessed_format()
            .map_err(|e| format!("读取失败 {}: {}", src.display(), e))?
            .decode()
            .map_err(|e| format!("解码失败 {}: {}", src.display(), e))?;
        let (w, h) = scaled_dims(img.width(), img.height(), max_size);
        let thumb = img.resize_exact(w, h, FilterType::Triangle);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建缩略图目录失败: {}", e))?;
        }
        thumb
            .save(dst)
            .map_err(|e| format!("保存缩略图失败 {}: {}", dst.display(), e))?;
        Ok((w, h))
    }
}

/// 保持宽高比计算目标尺寸（整数，最小 1）
fn scaled_dims(w: u32, h: u32, max_size: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (1, 1);
    }
    if w <= max_size && h <= max_size {
        return (w.max(1), h.max(1));
    }
    let scale = max_size as f64 / w.max(h) as f64;
    (
        ((w as f64) * scale).round().max(1.0) as u32,
        ((h as f64) * scale).round().max(1.0) as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::DynamicImage;

    #[test]
    fn scale_keeps_aspect_ratio() {
        assert_eq!(scaled_dims(4000, 3000, 400), (400, 300));
        assert_eq!(scaled_dims(100, 100, 400), (100, 100));
        assert_eq!(scaled_dims(3000, 4000, 400), (300, 400));
        let (w, h) = scaled_dims(1, 10000, 400);
        assert!(w >= 1 && h <= 400);
    }

    #[test]
    fn decodes_by_content_not_extension() {
        // 回归：扩展名与真实格式互换的文件（.jpg 实为 PNG）也要能解码
        let dir = std::env::temp_dir().join(format!("lumina-thumb-test-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("actually_png.jpg");
        let dst = dir.join("thumb.jpg");
        DynamicImage::new_rgb8(800, 600).save(&src).unwrap();

        let engine = RustThumbnailer;
        let (w, h) = engine.generate(&src, &dst, 200).unwrap();
        assert_eq!((w, h), (200, 150));
        assert!(dst.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn generates_real_thumbnail() {
        let dir = std::env::temp_dir().join(format!("lumina-thumb-test-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.png");
        let dst = dir.join("thumb.png");
        DynamicImage::new_rgb8(800, 600).save(&src).unwrap();

        let engine = RustThumbnailer;
        let (w, h) = engine.generate(&src, &dst, 200).unwrap();
        assert_eq!((w, h), (200, 150));
        assert!(dst.exists());

        let img = image::open(&dst).unwrap();
        assert_eq!((img.width(), img.height()), (200, 150));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
