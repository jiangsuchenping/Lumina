//! 模型注册表：元数据、SHA256 校验、运行时资源定位。
//!
//! 红线（项目 .ai/skills/lumina-arch/SKILL.md）：
//! - 模型/权重加载前必须校验 SHA256，不符则拒绝加载。
//! - 来源必须可追溯（仓库 URL + 官方哈希），禁止来源不明的权重。
//! - 模型文件视为「可抛弃衍生品」，不提交 git，缺失时可从 URL 重新下载并校验。

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// CN-CLIP ViT-B/16 ONNX 模型版本标识（写入 embeddings.model_version）。
pub const CLIP_MODEL_VERSION: &str = "cn-clip-vit-b16-onnx-v1";

/// 模型来源仓库（用于可追溯性）。
pub const MODEL_REPO: &str = "felixdu/chinese-clip-vit-base-patch16-onnx";

/// 视觉模型：来自 HuggingFace tree API 的 LFS oid（权威 SHA256）。
pub const VISION_SHA256: &str = "980020bf226e528a202de26c6a6186df125b74c612b09cfcd797a082e046b628";
pub const VISION_SIZE: u64 = 345_839_119;

/// 文本模型：来自 HuggingFace tree API 的 LFS oid（权威 SHA256）。
pub const TEXT_SHA256: &str = "5ddc2d8971b09acda8063048003d18cca9b587f089a1c0a4df7d35624bd0fcea";
pub const TEXT_SIZE: u64 = 409_585_120;

/// vocab.txt 来自基座模型 OFA-Sys/chinese-clip-vit-base-patch16，
/// 109540 字节。它是纯文本资源（非二进制权重），仍做哈希校验以防损坏。
pub const VOCAB_SHA256: &str = "45bbac6b341c319adc98a532532882e91a9cefc0329aa57bac9ae761c27b291c";
pub const VOCAB_SIZE: u64 = 109_540;

///  Expected file metadata for verification.
#[derive(Debug, Clone)]
pub struct ExpectedFile {
    pub name: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

pub fn vision_expected() -> ExpectedFile {
    ExpectedFile { name: "cn_clip_vision.onnx", sha256: VISION_SHA256, size: VISION_SIZE }
}

pub fn text_expected() -> ExpectedFile {
    ExpectedFile { name: "cn_clip_text.onnx", sha256: TEXT_SHA256, size: TEXT_SIZE }
}

/// 计算文件 SHA256（流式，避免整文件入内存）。
pub fn file_sha256(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)
        .map_err(|e| format!("无法打开 {} 进行校验: {}", path.display(), e))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 1024 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("读取失败: {}", e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// 校验单个文件：存在性 + 大小 + SHA256。不符返回明确错误。
pub fn verify_file(path: &Path, expected: &ExpectedFile) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("模型文件缺失: {}（请从 {} 下载）", path.display(), MODEL_REPO));
    }
    let size = std::fs::metadata(path)
        .map_err(|e| format!("无法读取 {} 元数据: {}", path.display(), e))?
        .len();
    if size != expected.size {
        return Err(format!(
            "模型文件大小不符: {} 实际 {} 字节，期望 {} 字节",
            path.display(), size, expected.size
        ));
    }
    let actual = file_sha256(path)?;
    if !actual.eq_ignore_ascii_case(expected.sha256) {
        return Err(format!(
            "模型文件 SHA256 不符（拒绝加载）: {}\n  实际: {}\n  期望: {}",
            path.display(), actual, expected.sha256
        ));
    }
    Ok(())
}

/// 模型目录状态（供前端显示"模型是否就绪"）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ModelStatus {
    pub version: String,
    pub vision_ready: bool,
    pub text_ready: bool,
    pub vocab_ready: bool,
    pub dll_ready: bool,
    pub ready: bool,
    pub vision_path: String,
    pub text_path: String,
    pub vocab_path: String,
    pub dll_path: String,
    pub message: String,
}

/// 定位模型根目录：优先应用指定的 LUMINA_MODELS_DIR，否则用 data_dir/models/cn-clip-b16。
pub fn models_dir(data_dir: &Path) -> PathBuf {
    if let Ok(dir) = std::env::var("LUMINA_MODELS_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    data_dir.join("models").join("cn-clip-b16")
}

/// 定位 onnxruntime.dll：优先显式环境变量，其次模型目录下的 onnxruntime.dll。
pub fn onnxruntime_dll(data_dir: &Path) -> PathBuf {
    if let Ok(p) = std::env::var("LUMINA_ORT_DLL") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    models_dir(data_dir).join("onnxruntime.dll")
}

/// 汇总模型状态（不校验哈希，只查文件存在，用于快速显示；真正加载前再做完整校验）。
pub fn check_status(data_dir: &Path) -> ModelStatus {
    let mdir = models_dir(data_dir);
    let vision = mdir.join("cn_clip_vision.onnx");
    let text = mdir.join("cn_clip_text.onnx");
    let vocab = mdir.join("vocab.txt");
    let dll = onnxruntime_dll(data_dir);

    let v = vision.is_file();
    let t = text.is_file();
    let vb = vocab.is_file();
    let d = dll.is_file();
    let ready = v && t && vb && d;

    let message = if ready {
        "模型与运行时就绪".to_string()
    } else {
        let mut missing = Vec::new();
        if !v { missing.push("cn_clip_vision.onnx"); }
        if !t { missing.push("cn_clip_text.onnx"); }
        if !vb { missing.push("vocab.txt"); }
        if !d { missing.push("onnxruntime.dll"); }
        format!("缺少: {}", missing.join(", "))
    };

    ModelStatus {
        version: CLIP_MODEL_VERSION.to_string(),
        vision_ready: v,
        text_ready: t,
        vocab_ready: vb,
        dll_ready: d,
        ready,
        vision_path: vision.to_string_lossy().to_string(),
        text_path: text.to_string_lossy().to_string(),
        vocab_path: vocab.to_string_lossy().to_string(),
        dll_path: dll.to_string_lossy().to_string(),
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_of_known_content() {
        // "abc" 的标准 SHA256
        let mut h = Sha256::new();
        h.update(b"abc");
        assert_eq!(
            hex::encode(h.finalize()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn verify_file_rejects_missing() {
        let e = ExpectedFile { name: "x", sha256: "00", size: 1 };
        let err = verify_file(Path::new("/nonexistent/model.onnx"), &e).unwrap_err();
        assert!(err.contains("缺失"), "错误信息应说明缺失: {}", err);
    }

    #[test]
    fn verify_file_rejects_wrong_hash() {
        let dir = std::env::temp_dir().join(format!("lumina-verify-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("model.bin");
        std::fs::write(&f, b"abc").unwrap();
        let e = ExpectedFile {
            name: "model.bin",
            sha256: "0000000000000000000000000000000000000000000000000000000000000000",
            size: 3,
        };
        let err = verify_file(&f, &e).unwrap_err();
        assert!(err.contains("SHA256 不符"), "错误应说明哈希不符: {}", err);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn verify_file_accepts_correct_hash() {
        let dir = std::env::temp_dir().join(format!("lumina-verify-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("model.bin");
        std::fs::write(&f, b"abc").unwrap();
        let e = ExpectedFile {
            name: "model.bin",
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            size: 3,
        };
        assert!(verify_file(&f, &e).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
