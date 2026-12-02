//! OCR 引擎：PP-OCRv5 mobile（DBNet 检测 + CRNN 识别），复用阶段 2 的 ONNX Runtime。
//!
//! 设计要点：
//! - 底层用 `rapidocr-core`（Apache-2.0），它把 ort 精确锁定在 `=2.0.0-rc.15`，
//!   与本项目阶段 2 的 ort 依赖同一版本，**不会产生双版本共存**。
//! - 加载前强制 SHA256 校验（model_registry），不符拒绝加载 —— 项目红线。
//! - 复用同一个 ort Environment：CLIP 与 OCR 共用一份 onnxruntime.dll，
//!   避免进程内加载两版 DLL（ort 的动态库加载是全局单例）。
//! - 默认纯 CPU：ExecutionProvider::Cpu，不启用任何加速 EP。
//! - 方向分类（cls）默认关闭：照片里的文字多为正向，省一次推理；
//!   需要时可开启，但本项目 MVP 保持 det+rec 最小链路。

use crate::model_registry::{self, ModelStatus};
use rapidocr_core::config::{DetConfig, LimitType, PipelineConfig, RapidOcrConfig, RecConfig};
use rapidocr_core::runtime::OcrRuntime;
use rapidocr_core::RapidOcr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// 单行 OCR 结果（供前端展示与入库）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct OcrLineResult {
    /// 识别出的文本。
    pub text: String,
    /// 识别置信度（0..1）。
    pub score: f32,
    /// 文本框四角坐标（原图像素坐标）：[左上, 右上, 右下, 左下]。
    pub bbox: [[f32; 2]; 4],
}

/// 一张图的 OCR 完整结果。
#[derive(Debug, Clone, serde::Serialize)]
pub struct OcrImageResult {
    /// 所有文本行（按阅读顺序）。
    pub lines: Vec<OcrLineResult>,
    /// 拼接后的整图文本（入库用，换行分隔）。
    pub full_text: String,
    /// 平均置信度（无文本行时为 0）。
    pub mean_score: f32,
}

/// OCR 引擎（懒加载后复用）。
pub struct OcrEngine {
    ocr: RapidOcr,
}

/// 线程安全的共享句柄（推理需 &mut，用 Mutex 保护）。
pub type SharedOcrEngine = Arc<std::sync::Mutex<Option<OcrEngine>>>;

/// PP-OCRv5 mobile 检测参数（对齐 RapidOCR 3.x 默认值）：
/// - limit_side_len=736：长边缩放上限，控制检测耗时与精度平衡
/// - thresh=0.3：DB 概率图二值化阈值
/// - box_thresh=0.5：候选框平均分阈值
/// - unclip_ratio=1.6：框外扩比例（避免框贴着文字）
const DET_LIMIT_SIDE_LEN: u32 = 736;
const DET_THRESH: f32 = 0.3;
const DET_BOX_THRESH: f32 = 0.5;
const DET_UNCLIP_RATIO: f32 = 1.6;
const DET_MIN_SIZE: u32 = 3;
const DET_MAX_CANDIDATES: usize = 1000;

/// 检测输入归一化（PP-OCR 标准：mean=0.485/0.456/0.406, std=0.229/0.224/0.225，RGB 顺序）。
const DET_MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const DET_STD: [f32; 3] = [0.229, 0.224, 0.225];

/// 识别输入形状：[channels, height, width]，PP-OCRv5 rec 标准 48 高。
const REC_IMAGE_SHAPE: [usize; 3] = [3, 48, 320];
/// 单批最多识别多少个文本框。
const REC_BATCH_SIZE: usize = 6;

impl OcrEngine {
    /// 加载并校验模型。任一文件哈希不符即返回错误（红线）。
    ///
    /// `env` 是阶段 2 已构建的 ort Environment —— 复用可确保进程内只有一份
    /// onnxruntime.dll 被加载（ort 的 G_ORT_LIB 是全局 OnceLock）。
    pub fn load(data_dir: &Path, env: &ort::environment::Environment) -> Result<Self, String> {
        let dir = model_registry::ocr_models_dir(data_dir);

        // —— 红线：加载前校验所有文件的 SHA256 ——
        model_registry::verify_file(&dir.join("ch_PP-OCRv5_det_mobile.onnx"), &model_registry::ocr_det_expected())?;
        model_registry::verify_file(&dir.join("ch_PP-OCRv5_rec_mobile.onnx"), &model_registry::ocr_rec_expected())?;
        model_registry::verify_file(&dir.join("ppocrv5_dict.txt"), &model_registry::ocr_dict_expected())?;

        let det_cfg = DetConfig::new(
            dir.join("ch_PP-OCRv5_det_mobile.onnx"),
            DET_LIMIT_SIDE_LEN,
            LimitType::Max,
            DET_MEAN,
            DET_STD,
            DET_THRESH,
            DET_BOX_THRESH,
            DET_MAX_CANDIDATES,
            DET_UNCLIP_RATIO,
            DET_MIN_SIZE,
        );
        let rec_cfg = RecConfig::new(
            dir.join("ch_PP-OCRv5_rec_mobile.onnx"),
            dir.join("ppocrv5_dict.txt"),
            REC_IMAGE_SHAPE,
            REC_BATCH_SIZE,
        );

        // 关闭方向分类：照片文字多为正向，省一次推理；PipelineConfig::without_cls。
        let cfg = RapidOcrConfig::new(Some(det_cfg), None, Some(rec_cfg))
            .with_pipeline(PipelineConfig::without_cls());

        // 复用应用已加载的 ort 环境，不重复加载 DLL。
        let runtime = OcrRuntime::from_environment(env.clone());
        let ocr = RapidOcr::new_with_runtime(cfg, &runtime)
            .map_err(|e| format!("创建 OCR 引擎失败: {}", e))?;

        Ok(Self { ocr })
    }

    /// 对一张图片做 OCR。
    pub fn recognize(&mut self, path: &Path) -> Result<OcrImageResult, String> {
        // 不用 `run_path`：它按扩展名选解码器，库里存在 .jpeg 实为 PNG /
        // .png 实为 JPEG 的文件，会永远解码失败。自己按魔数解码后传 RgbImage。
        let img = crate::thumbnail::load_image_guess(path)?;
        let rgb = img.to_rgb8();
        let output = self
            .ocr
            .run_image(&rgb)
            .map_err(|e| format!("OCR 识别失败 {}: {}", path.display(), e))?;

        let mut lines = Vec::with_capacity(output.lines.len());
        let mut texts: Vec<String> = Vec::with_capacity(output.lines.len());
        let mut score_sum = 0.0f32;

        for line in &output.lines {
            let text = line.text.trim().to_string();
            if text.is_empty() {
                continue;
            }
            score_sum += line.score;
            texts.push(text.clone());
            lines.push(OcrLineResult {
                text,
                score: line.score,
                bbox: line.bbox.points,
            });
        }

        let mean_score = if lines.is_empty() { 0.0 } else { score_sum / lines.len() as f32 };
        Ok(OcrImageResult {
            full_text: texts.join("\n"),
            lines,
            mean_score,
        })
    }
}

/// OCR 模型就绪状态（供前端显示）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct OcrStatus {
    pub version: String,
    pub det_ready: bool,
    pub rec_ready: bool,
    pub dict_ready: bool,
    pub ready: bool,
    pub det_path: String,
    pub rec_path: String,
    pub dict_path: String,
    pub message: String,
}

/// 快速查询 OCR 模型状态（不校验哈希，只查文件存在；真正加载前再做完整校验）。
pub fn status(data_dir: &Path) -> OcrStatus {
    status_in_dir(&model_registry::ocr_models_dir(data_dir))
}

/// 查询指定目录下的 OCR 模型状态。
///
/// 与 [`status`] 分开是为了让单测能在不受 `LUMINA_OCR_MODELS_DIR` 环境变量影响下
/// 验证「目录为空时报告缺失」这一分支。
fn status_in_dir(dir: &Path) -> OcrStatus {
    let det = dir.join("ch_PP-OCRv5_det_mobile.onnx");
    let rec = dir.join("ch_PP-OCRv5_rec_mobile.onnx");
    let dict = dir.join("ppocrv5_dict.txt");

    let d = det.is_file();
    let r = rec.is_file();
    let dc = dict.is_file();
    let ready = d && r && dc;

    let message = if ready {
        "OCR 模型就绪".to_string()
    } else {
        let mut missing = Vec::new();
        if !d { missing.push("ch_PP-OCRv5_det_mobile.onnx"); }
        if !r { missing.push("ch_PP-OCRv5_rec_mobile.onnx"); }
        if !dc { missing.push("ppocrv5_dict.txt"); }
        format!("缺少: {}", missing.join(", "))
    };

    OcrStatus {
        version: model_registry::OCR_ENGINE_VERSION.to_string(),
        det_ready: d,
        rec_ready: r,
        dict_ready: dc,
        ready,
        det_path: det.to_string_lossy().to_string(),
        rec_path: rec.to_string_lossy().to_string(),
        dict_path: dict.to_string_lossy().to_string(),
        message,
    }
}

/// 与 CLIP 共用的模型状态聚合（前端一次拉取）。
pub fn combined_status(data_dir: &Path) -> serde_json::Value {
    let clip: ModelStatus = model_registry::check_status(data_dir);
    let ocr = status(data_dir);
    serde_json::json!({
        "clip": {
            "version": clip.version,
            "ready": clip.ready,
            "message": clip.message,
        },
        "ocr": {
            "version": ocr.version,
            "ready": ocr.ready,
            "message": ocr.message,
        },
    })
}

/// OCR 模型目录定位：优先 LUMINA_OCR_MODELS_DIR，否则 data_dir/models/ppocr-v5。
pub fn ocr_models_dir(data_dir: &Path) -> PathBuf {
    model_registry::ocr_models_dir(data_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn det_params_align_with_rapidocr_defaults() {
        // 与 RapidOCR 3.x 默认值一致，防止手滑改坏识别率
        assert_eq!(DET_THRESH, 0.3);
        assert_eq!(DET_BOX_THRESH, 0.5);
        assert_eq!(DET_UNCLIP_RATIO, 1.6);
        assert_eq!(DET_LIMIT_SIDE_LEN, 736);
        assert_eq!(REC_IMAGE_SHAPE, [3, 48, 320]);
    }

    #[test]
    fn status_reports_missing_models() {
        let dir = std::env::temp_dir().join(format!("lumina-ocr-status-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        // 直接测指定目录，不受 LUMINA_OCR_MODELS_DIR 环境变量影响
        let s = status_in_dir(&dir);
        assert!(!s.ready, "空目录不应报就绪");
        assert!(s.message.contains("缺少"), "应说明缺什么: {}", s.message);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
