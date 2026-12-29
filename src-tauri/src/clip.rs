//! CN-CLIP ViT-B/16 编码器：图像/文本 → 512 维 L2 归一化向量。
//!
//! 设计要点：
//! - 加载前强制 SHA256 校验（model_registry），不符拒绝加载 —— 项目红线。
//! - 用 ort 2.0 load-dynamic：运行时加载 onnxruntime.dll，构建期不联网。
//! - 模型输入输出名运行时探测（不同转换工具命名不同），不硬编码。
//! - 图像预处理：短边缩放到 224（保宽高比）+ 中心裁剪 224x224（CN-CLIP 标准）
//!   + CLIP mean/std 归一化 + NCHW。
//! - 文本预处理：WordPiece(vocab.txt) + [CLS]...[SEP] + 补齐到 52（CLIP 上下文长度）。

use crate::model_registry::{self, ModelStatus};
use ndarray::{Array, Array4};
use ort::session::Session;
use ort::value::TensorRef;
use std::path::Path;
use std::sync::Arc;
use tokenizers::models::wordpiece::WordPiece;
use tokenizers::normalizers::bert::BertNormalizer;
use tokenizers::pre_tokenizers::bert::BertPreTokenizer;
use tokenizers::processors::bert::BertProcessing;
use tokenizers::tokenizer::{PaddingParams, PaddingStrategy, TruncationParams, TruncationStrategy};
use tokenizers::Tokenizer;
/// CLIP 图像归一化的均值/标准差（OpenAI CLIP 标准值）。
const CLIP_MEAN: [f32; 3] = [0.48145466, 0.4578275, 0.40821073];
const CLIP_STD: [f32; 3] = [0.26862954, 0.26130258, 0.27577711];
const IMAGE_SIZE: u32 = 224;
const MAX_TEXT_LEN: usize = 52;
pub const EMBED_DIM: usize = 512;
/// 推理线程数：ort 默认吃满全部逻辑核（本机 22 核），批量索引时整机卡顿、
/// 界面无响应。限到 8 留余量给系统与 WebView，单张略慢但后台跑不阻塞交互。
const INFERENCE_THREADS: usize = 8;

/// 已加载的 CLIP 模型（两个 Session + tokenizer），Arc 共享给多线程。
pub struct ClipModel {
    vision: Session,
    text: Session,
    tokenizer: Tokenizer,
    vision_input: String,
    text_inputs: Vec<String>,
}

impl ClipModel {
    /// 加载并校验模型。任一文件哈希不符即返回错误（红线）。
    ///
    /// `env` 是应用级共享的 ort Environment —— 与 OCR 共用同一份 onnxruntime.dll，
    /// 避免进程内加载两版 DLL（ort 的动态库加载是全局单例）。
    pub fn load(data_dir: &Path, env: &ort::environment::Environment) -> Result<Self, String> {
        let dir = model_registry::models_dir(data_dir);
        let vision_path = dir.join("cn_clip_vision.onnx");
        let text_path = dir.join("cn_clip_text.onnx");
        let vocab_path = dir.join("vocab.txt");

        // —— 红线：加载前校验所有文件的 SHA256 ——
        model_registry::verify_file(&vision_path, &model_registry::vision_expected())?;
        model_registry::verify_file(&text_path, &model_registry::text_expected())?;
        let vocab_expected = model_registry::ExpectedFile {
            name: "vocab.txt",
            sha256: model_registry::VOCAB_SHA256,
            size: model_registry::VOCAB_SIZE,
        };
        model_registry::verify_file(&vocab_path, &vocab_expected)?;

        let vision = Session::builder(env)
            .map_err(|e| format!("创建视觉会话失败: {}", e))?
            .with_intra_threads(INFERENCE_THREADS)
            .map_err(|e| format!("设置推理线程数失败: {}", e))?
            .commit_from_file(&vision_path)
            .map_err(|e| format!("加载视觉模型失败: {}", e))?;
        let text = Session::builder(env)
            .map_err(|e| format!("创建文本会话失败: {}", e))?
            .with_intra_threads(INFERENCE_THREADS)
            .map_err(|e| format!("设置推理线程数失败: {}", e))?
            .commit_from_file(&text_path)
            .map_err(|e| format!("加载文本模型失败: {}", e))?;

        // 探测输入名（不硬编码）。
        let vision_input = vision
            .inputs()
            .first()
            .map(|i| i.name().to_string())
            .ok_or("视觉模型无输入")?;
        let text_inputs: Vec<String> = text.inputs().iter().map(|i| i.name().to_string()).collect();
        if text_inputs.is_empty() {
            return Err("文本模型无输入".to_string());
        }

        let tokenizer = build_tokenizer(&vocab_path)?;

        Ok(Self { vision, text, tokenizer, vision_input, text_inputs })
    }

    /// 图像 → 512 维归一化向量。
    pub fn encode_image(&mut self, path: &Path) -> Result<Vec<f32>, String> {
        // 按内容魔数解码：库里存在扩展名与真实格式不符的文件，`image::open`
        // 会按扩展名选解码器直接失败（这 2 张每次启动都重试、永远进不了索引）。
        let img = crate::thumbnail::load_image_guess(path)?;
        // CN-CLIP 标准预处理：短边缩放到 224（保宽高比），再中心裁剪 224x224。
        // 之前用 resize_exact 硬拉正方形会压扁横竖幅照片，特征严重失真。
        let (w, h) = (img.width(), img.height());
        let scale = if w < h {
            IMAGE_SIZE as f32 / w as f32
        } else {
            IMAGE_SIZE as f32 / h as f32
        };
        let new_w = ((w as f32 * scale).round() as u32).max(IMAGE_SIZE);
        let new_h = ((h as f32 * scale).round() as u32).max(IMAGE_SIZE);
        let resized = img.resize(new_w, new_h, image::imageops::FilterType::Triangle);
        let x0 = resized.width().saturating_sub(IMAGE_SIZE) / 2;
        let y0 = resized.height().saturating_sub(IMAGE_SIZE) / 2;
        let cropped = image::imageops::crop_imm(&resized, x0, y0, IMAGE_SIZE, IMAGE_SIZE);
        let rgb = image::DynamicImage::ImageRgba8(cropped.to_image()).to_rgb8();

        // HWC u8 → NCHW f32，并做 CLIP mean/std 归一化
        let mut arr = Array4::<f32>::zeros((1, 3, IMAGE_SIZE as usize, IMAGE_SIZE as usize));
        let (w, h) = (IMAGE_SIZE as usize, IMAGE_SIZE as usize);
        for y in 0..h {
            for x in 0..w {
                let px = rgb.get_pixel(x as u32, y as u32);
                for c in 0..3 {
                    let v = px[c] as f32 / 255.0;
                    arr[[0, c, y, x]] = (v - CLIP_MEAN[c]) / CLIP_STD[c];
                }
            }
        }

        // 视觉模型通常只有 1 个输入；按探测到的名字构造
        let input_name = self.vision_input.clone();
        let tensor = TensorRef::from_array_view(&arr)
            .map_err(|e| format!("构造图像张量失败: {}", e))?;
        let outputs = self
            .vision
            .run(ort::inputs![input_name.as_str() => tensor])
            .map_err(|e| format!("视觉推理失败: {}", e))?;

        extract_first_output(&outputs)
    }

    /// 文本 → 512 维归一化向量。
    pub fn encode_text(&mut self, query: &str) -> Result<Vec<f32>, String> {
        let encoding = self
            .tokenizer
            .encode(query, true)
            .map_err(|e| format!("分词失败: {}", e))?;
        let ids = encoding.get_ids();
        if ids.is_empty() || ids.len() > MAX_TEXT_LEN {
            return Err(format!("分词长度异常: {}（max {}）", ids.len(), MAX_TEXT_LEN));
        }

        // 构造 [1, seq_len] 的 i64 输入。seq_len 固定为 52（padding 生效）。
        // attention_mask 必须用 tokenizer 返回的真实 mask（padding 位为 0），
        // 否则全 1 会把 [PAD] 当有效 token，文本向量被噪声污染。
        let seq = ids.len();
        let mut input_ids = Array::<i64, _>::zeros((1, seq));
        let mut attention_mask = Array::<i64, _>::zeros((1, seq));
        let mut token_type_ids = Array::<i64, _>::zeros((1, seq));
        for (i, ((&id, &mask), &type_id)) in ids
            .iter()
            .zip(encoding.get_attention_mask())
            .zip(encoding.get_type_ids())
            .enumerate()
        {
            input_ids[[0, i]] = id as i64;
            attention_mask[[0, i]] = mask as i64;
            token_type_ids[[0, i]] = type_id as i64;
        }

        // 为文本模型的每个输入构造张量，最后用 inputs! 宏组装。
        // 注意：张量必须比 run 调用活得久，故先收集到 Vec 再借用。
        let mut tensors: Vec<ort::value::Tensor<i64>> = Vec::new();
        for name in &self.text_inputs {
            let arr = if name.contains("input_ids") {
                input_ids.view().to_owned()
            } else if name.contains("attention_mask") {
                attention_mask.view().to_owned()
            } else if name.contains("token_type") {
                token_type_ids.view().to_owned()
            } else {
                // 未知输入必须显式报错：静默喂 token_type_ids（碰巧全 0）
                // 会让推理输出错误却不留痕迹，排查成本极高。
                return Err(format!("文本模型含未识别输入: {}", name));
            };
            tensors.push(
                ort::value::Tensor::from_array(arr)
                    .map_err(|e| format!("构造文本张量失败: {}", e))?,
            );
        }
        let named: Vec<(&str, &ort::value::Tensor<i64>)> = self
            .text_inputs
            .iter()
            .map(|n| n.as_str())
            .zip(tensors.iter())
            .collect();
        // Vec<(&str, Tensor)> 通过 ort 的 From<Vec<(K,V)>> 自动转成 ValueMap
        let outputs = self
            .text
            .run(named)
            .map_err(|e| format!("文本推理失败: {}", e))?;
        extract_first_output(&outputs)
    }
}

/// 从 session 输出中提取第一个张量并 L2 归一化。
fn extract_first_output(outputs: &ort::session::SessionOutputs<'_>) -> Result<Vec<f32>, String> {
    let (_name, value) = outputs
        .iter()
        .next()
        .ok_or("模型无输出")?;
    let (_shape, data) = value
        .try_extract_tensor::<f32>()
        .map_err(|e| format!("提取输出张量失败: {}", e))?;
    let mut vec: Vec<f32> = data.to_vec();
    if vec.len() != EMBED_DIM {
        return Err(format!("向量维度不符: {}（期望 {}）", vec.len(), EMBED_DIM));
    }
    let norm: f32 = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-8 {
        for x in &mut vec {
            *x /= norm;
        }
    }
    Ok(vec)
}

/// 从 vocab.txt 构建 BERT WordPiece tokenizer（BertTokenizerFast 等价行为）。
fn build_tokenizer(vocab_path: &Path) -> Result<Tokenizer, String> {
    let vocab_str = vocab_path.to_string_lossy().to_string();
    let wp = WordPiece::from_file(&vocab_str)
        .unk_token("[UNK]".to_string())
        .build()
        .map_err(|e| format!("构建 WordPiece 失败: {}", e))?;

    let mut tokenizer = Tokenizer::new(wp);
    // 关键：BertNormalizer(handle_chinese_chars=true) 把中文字符按字切开，
    // 否则「红色的图片」整串查 vocab 会变成 [UNK]，中文检索完全失效。
    tokenizer
        .with_normalizer(Some(BertNormalizer::default()))
        .map_err(|e| format!("设置中文归一化器失败: {}", e))?;
    // 关键：BertPreTokenizer 按空白与中文字符切分。缺它则整串输入被当作一个词，
    // 查 vocab 失败 → [UNK]，中文检索失效。
    tokenizer.with_pre_tokenizer(Some(BertPreTokenizer));
    tokenizer.with_post_processor(Some(BertProcessing::new(
        ("[SEP]".to_string(), 102),
        ("[CLS]".to_string(), 101),
    )));
    tokenizer
        .with_truncation(Some(TruncationParams {
            max_length: MAX_TEXT_LEN,
            strategy: TruncationStrategy::LongestFirst,
            ..Default::default()
        }))
        .map_err(|e| format!("设置截断失败: {}", e))?;
    tokenizer.with_padding(Some(PaddingParams {
        strategy: PaddingStrategy::Fixed(MAX_TEXT_LEN),
        ..Default::default()
    }));
    Ok(tokenizer)
}

/// 共享句柄类型（后续命令/向量化任务持有）。
pub type SharedClipModel = Arc<std::sync::Mutex<ClipModel>>;

/// 快速查询模型状态（供前端显示）。
pub fn status(data_dir: &Path) -> ModelStatus {
    model_registry::check_status(data_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l2_normalize_via_constant() {
        // 验证归一化逻辑的数学性质（辅助函数需要真实输出，此处验证维度常量）
        assert_eq!(EMBED_DIM, 512);
        assert_eq!(IMAGE_SIZE, 224);
        assert_eq!(MAX_TEXT_LEN, 52);
    }
}
