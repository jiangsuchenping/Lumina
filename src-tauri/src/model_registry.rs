//! 模型注册表：元数据、SHA256 校验、运行时资源定位。
//!
//! 红线（项目 .ai/skills/lumina-arch/SKILL.md）：
//! - 模型/权重加载前必须校验 SHA256，不符则拒绝加载。
//! - 来源必须可追溯（仓库 URL + 官方哈希），禁止来源不明的权重。
//! - 模型文件视为「可抛弃衍生品」，不提交 git，缺失时可从 URL 重新下载并校验。

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// CN-CLIP ViT-B/16 ONNX 模型版本标识（写入 embeddings.model_version）。
/// v2：图像预处理改为短边缩放 + 中心裁剪（v1 为 resize_exact 压扁失真），
/// 升版本即自动全量重建向量（索引可抛弃原则）。
pub const CLIP_MODEL_VERSION: &str = "cn-clip-vit-b16-onnx-v2-preproc2";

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

// ===== 阶段 3：OCR（PP-OCRv5 mobile）=====

/// OCR 引擎版本标识（写入 ocr_docs.engine_version）。
/// 换模型/换字典时此值变更，旧记录需重跑 OCR。
pub const OCR_ENGINE_VERSION: &str = "ppocrv5-mobile-onnx-v1";

/// OCR 模型来源仓库（ModelScope: RapidAI/RapidOCR v3.9.0）。
pub const OCR_MODEL_REPO: &str = "RapidAI/RapidOCR@modelscope:v3.9.0/onnx/PP-OCRv5";

/// 文本检测模型（DBNet）：4,819,576 字节。
pub const OCR_DET_SHA256: &str =
    "4d97c44a20d30a81aad087d6a396b08f786c4635742afc391f6621f5c6ae78ae";
pub const OCR_DET_SIZE: u64 = 4_819_576;

/// 文本识别模型（CRNN/SVTR）：16,631,306 字节。
pub const OCR_REC_SHA256: &str =
    "5825fc7ebf84ae7a412be049820b4d86d77620f204a041697b0494669b1742c5";
pub const OCR_REC_SIZE: u64 = 16_631_306;

/// OCR 字典（PP-OCRv5，18383 个字符）：74,012 字节。
pub const OCR_DICT_SHA256: &str =
    "d1979e9f794c464c0d2e0b70a7fe14dd978e9dc644c0e71f14158cdf8342af1b";
pub const OCR_DICT_SIZE: u64 = 74_012;

/// onnxruntime.dll（1.24.4 CPU 版，Microsoft 官方 wheel 提取）：16,119,840 字节。
/// 版本要求：rapidocr-core 锁定 ort 2.0.0-rc.15 + api-24，运行时须支持 ORT API v24，
/// 因此 1.19.0 不满足，必须用 1.24.x。
pub const ORT_DLL_SHA256: &str =
    "ef720fc44a4ea48626bfe1ebd29642de20222d7f104a509ea305d9f3cb3b7850";
pub const ORT_DLL_SIZE: u64 = 16_119_840;

/// onnxruntime_providers_shared.dll（1.24.4）：22,040 字节。
pub const ORT_PROVIDERS_SHA256: &str =
    "f123ce89224771bfeaf60a21cec31672985b731c312541da82bafaf38933f02c";
pub const ORT_PROVIDERS_SIZE: u64 = 22_040;

// ===== 阶段 4：人脸检测与识别（YuNet + SFace）=====

/// 人脸引擎版本标识（写入 faces.model_version）。
/// 换模型或换对齐模板时此值变更，旧特征需重跑。
pub const FACE_ENGINE_VERSION: &str = "yunet-sface-onnx-v1";

/// 人脸模型来源仓库（opencv_zoo，Apache-2.0，权重可商用）。
///
/// 关键选型理由：InsightFace（SCRFD/ArcFace）的预训练权重带**非商业**限制，
/// 与本项目「宽松许可证代码可直接使用」的红线冲突，故排除；
/// opencv_zoo 的 YuNet + SFace 全链路为 Apache-2.0。
pub const FACE_MODEL_REPO: &str = "opencv/opencv_zoo@main/models";

/// YuNet 人脸检测模型：232,589 字节。
///
/// 哈希双来源交叉验证：HuggingFace 官方镜像 `opencv/opencv_zoo` 的 LFS oid
/// 与 GitHub 仓库 `opencv/opencv_zoo` 的 LFS 指针逐字节一致。
pub const FACE_DET_SHA256: &str =
    "8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4";
pub const FACE_DET_SIZE: u64 = 232_589;

/// SFace 人脸识别模型（MobileFaceNet + SFace loss）：38,696,353 字节。
///
/// 哈希双来源交叉验证同上（两个上游镜像 LFS oid 一致）。
pub const FACE_REC_SHA256: &str =
    "0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79";
pub const FACE_REC_SIZE: u64 = 38_696_353;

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

/// OCR 文本检测模型（DBNet）。
pub fn ocr_det_expected() -> ExpectedFile {
    ExpectedFile {
        name: "ch_PP-OCRv5_det_mobile.onnx",
        sha256: OCR_DET_SHA256,
        size: OCR_DET_SIZE,
    }
}

/// OCR 文本识别模型（CRNN/SVTR）。
pub fn ocr_rec_expected() -> ExpectedFile {
    ExpectedFile {
        name: "ch_PP-OCRv5_rec_mobile.onnx",
        sha256: OCR_REC_SHA256,
        size: OCR_REC_SIZE,
    }
}

/// OCR 字典（PP-OCRv5）。
pub fn ocr_dict_expected() -> ExpectedFile {
    ExpectedFile {
        name: "ppocrv5_dict.txt",
        sha256: OCR_DICT_SHA256,
        size: OCR_DICT_SIZE,
    }
}

/// onnxruntime.dll（1.24.4 CPU）。rapidocr-core 要求 ORT API v24。
pub fn ort_dll_expected() -> ExpectedFile {
    ExpectedFile {
        name: "onnxruntime.dll",
        sha256: ORT_DLL_SHA256,
        size: ORT_DLL_SIZE,
    }
}

/// onnxruntime_providers_shared.dll（1.24.4）。
pub fn ort_providers_expected() -> ExpectedFile {
    ExpectedFile {
        name: "onnxruntime_providers_shared.dll",
        sha256: ORT_PROVIDERS_SHA256,
        size: ORT_PROVIDERS_SIZE,
    }
}

/// YuNet 人脸检测模型。
pub fn face_det_expected() -> ExpectedFile {
    ExpectedFile {
        name: "face_detection_yunet_2023mar.onnx",
        sha256: FACE_DET_SHA256,
        size: FACE_DET_SIZE,
    }
}

/// SFace 人脸识别模型。
pub fn face_rec_expected() -> ExpectedFile {
    ExpectedFile {
        name: "face_recognition_sface_2021dec.onnx",
        sha256: FACE_REC_SHA256,
        size: FACE_REC_SIZE,
    }
}

/// 计算文件 SHA256（流式，避免整文件入内存）。
pub fn file_sha256(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)
        .map_err(|e| format!("无法打开 {} 进行校验: {}", path.display(), e))?;
    let mut hasher = Sha256::new();
    // 缓冲区必须放堆上：1MB 的栈数组在 debug 构建下会撑爆线程栈
    // （Windows 默认栈 1MB，实测触发 STATUS_STACK_OVERFLOW）。
    let mut buf = vec![0u8; 64 * 1024];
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

/// 定位 OCR 模型目录：优先 LUMINA_OCR_MODELS_DIR，否则用 data_dir/models/ppocr-v5。
/// 与 CLIP 模型目录分开，便于独立下载与版本管理。
pub fn ocr_models_dir(data_dir: &Path) -> PathBuf {
    if let Ok(dir) = std::env::var("LUMINA_OCR_MODELS_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    data_dir.join("models").join("ppocr-v5")
}

/// 定位人脸模型目录：优先 LUMINA_FACE_MODELS_DIR，否则用 data_dir/models/face。
/// 与 CLIP/OCR 模型目录分开，便于独立下载与版本管理。
pub fn face_models_dir(data_dir: &Path) -> PathBuf {
    if let Ok(dir) = std::env::var("LUMINA_FACE_MODELS_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    data_dir.join("models").join("face")
}

/// 定位 onnxruntime.dll：优先显式环境变量，其次模型目录下的 onnxruntime.dll。
///
/// 注意：进程内 ort 的动态库加载是全局单例（ort::load_dynamic::G_ORT_LIB），
/// 因此 CLIP 与 OCR 必须共用**同一份** DLL，版本也必须一致
/// （rapidocr-core 要求 ORT API v24 → onnxruntime 1.24.x）。
pub fn onnxruntime_dll(data_dir: &Path) -> PathBuf {
    if let Ok(p) = std::env::var("LUMINA_ORT_DLL") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    // 优先用 OCR 目录下的（1.24.x），回退到 CLIP 目录。
    let ocr = ocr_models_dir(data_dir).join("onnxruntime.dll");
    if ocr.is_file() {
        return ocr;
    }
    models_dir(data_dir).join("onnxruntime.dll")
}

/// 进程级共享的 ort Environment（纯 CPU）。
///
/// **为什么必须是进程级单例**：ort 的动态库加载是全局单例
/// （`ort::load_dynamic::G_ORT_LIB`），且 `EnvironmentBuilder::build()`
/// 在同一进程内**只允许成功一次** —— 第二次会报
/// `only one environment is allowed per process`。
/// CLIP / OCR / 人脸三个引擎必须共用同一个 Environment 与同一份 onnxruntime.dll。
///
/// 本函数做**幂等初始化**：首次调用构建并缓存，后续调用直接克隆复用
/// （`Environment` 内部是 `Arc`，克隆是廉价且安全的）。
/// DLL 缺失的报错**不缓存** —— 便于用户补齐模型后重试（且不同 data_dir 的
/// DLL 定位结果可能不同）。
pub fn build_ort_environment(data_dir: &Path) -> Result<ort::environment::Environment, String> {
    static ORT_ENV: OnceLock<Result<ort::environment::Environment, String>> = OnceLock::new();

    let dll = onnxruntime_dll(data_dir);
    if !dll.is_file() {
        return Err(format!(
            "ONNX Runtime 动态库缺失: {}（onnxruntime 1.24.4 CPU 版，请运行 scripts/download-models.sh）",
            dll.display()
        ));
    }
    let built = ORT_ENV.get_or_init(|| {
        // 纯 CPU：显式空 EP 列表，不启用任何加速后端。
        ort::init_from(&dll)
            .map_err(|e| format!("加载 onnxruntime.dll 失败: {}", e))?
            .with_execution_providers([])
            .build()
            .map_err(|e| format!("创建 ONNX 环境失败: {}", e))
    });
    match built {
        Ok(env) => Ok(env.clone()),
        Err(e) => Err(e.clone()),
    }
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
