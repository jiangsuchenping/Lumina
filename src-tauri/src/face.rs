//! 人脸引擎：YuNet 检测 + SFace 特征提取，复用阶段 2/3 的 ONNX Runtime。
//!
//! 选型与合规（ADR-005 + ADR-003）：
//! - **YuNet**（opencv_zoo，Apache-2.0）做检测，**SFace**（opencv_zoo，Apache-2.0）做识别。
//!   两者权重均为 Apache-2.0，**可商用**。
//! - 曾评估的 InsightFace（SCRFD / ArcFace）预训练权重带**非商业**限制，
//!   与本项目「宽松许可证代码可直接使用」的红线冲突，故排除。
//! - digiKam（GPL-2.0）8.6+ 正是「YuNet + SFace」组合，本项目**只借鉴算法思路**，
//!   解码数学依据 OpenCV（Apache-2.0）官方实现自行实现，未拷贝任何 Copyleft 代码。
//!
//! 工程要点：
//! - 加载前强制 SHA256 校验（model_registry），不符拒绝加载 —— 项目红线。
//! - 复用同一个 ort Environment：CLIP/OCR/人脸共用一份 onnxruntime.dll
//!   （ort 的动态库加载是进程级全局单例，见 model_registry 注释）。
//! - 默认纯 CPU：Environment 已在 build_ort_environment 中固定为 CPU EP。
//! - 大缓冲区一律放堆上（Windows 默认线程栈 1MB，栈数组会炸栈 —— 见工程铁律）。
//!
//! ## 两个模型的输入规格（实测，非猜测）
//!
//! 用 `examples/onnx_io_probe.rs` 直接读出：
//! - YuNet：`IN input = Tensor{f32, [1,3,640,640]}`（**固定** 640x640），
//!   `OUT cls_8 [1,6400,1]` / `bbox_8 [1,6400,4]` / `kps_8 [1,6400,10]`（已展平的网格）。
//! - SFace：`IN data = Tensor{f32, [1,3,112,112]}`（输入名是 `data` 不是 `input`），
//!   `OUT fc1 [1,128]`。
//!
//! ## 两个必须记住的预处理坑（都是实测踩出来的）
//!
//! 1. **YuNet 输入值域是 [0,255]，不归一化**。
//!    用 [0,1] 时 obj 分支全为 0，**一张脸都检测不到**。
//!    （与 OpenCV `blobFromImage` 默认 scale=1/255 相反 —— opencv_zoo 的
//!    YuNet 导出脚本已把归一化折进模型首层。）
//!    实测对比见 `examples/onnx_yunet_preproc_scan.rs`。
//! 2. **SFace 输入值域也是 [0,255]，不归一化**。
//!    用 [0,1] 时不同人的相似度虚高到 0.93（同一人 0.99），完全失去区分度；
//!    改回 [0,255] 后不同人降到 0.15~0.24，同一人 0.92~0.96，判定才可靠。
//!    依据 OpenCV `FaceRecognizerSF::feature` 的
//!    `blobFromImage(img, 1, Size(112,112), Scalar(0,0,0), true, false)`（scale=1）。
//!
//! ## 关键点顺序
//!
//! YuNet 输出 `[右眼, 左眼, 鼻尖, 右嘴角, 左嘴角]`，与 ArcFace 模板**同序**，
//! 直接一一对应，**不要交换**（详见 `align_face` 的文档）。

use crate::model_registry;
use ndarray::Array4;
use ort::session::Session;
use ort::value::TensorRef;
use std::path::{Path, PathBuf};

/// SFace 特征维度（MobileFaceNet 输出 128 维）。
pub const FACE_EMBED_DIM: usize = 128;

/// YuNet 模型固定输入尺寸（实测 IN input = Tensor{f32, [1,3,640,640]}）。
const DET_INPUT_SIZE: usize = 640;

/// SFace 对齐后输入尺寸（实测 IN data = Tensor{f32, [1,3,112,112]}）。
const REC_INPUT_SIZE: usize = 112;

/// SFace 模型的输入张量名（实测为 `data`，不是常见的 `input`）。
const REC_INPUT_NAME: &str = "data";

/// YuNet 检测置信度阈值。
pub const DET_CONF_THRESHOLD: f32 = 0.6;

/// YuNet NMS IoU 阈值。
pub const DET_NMS_THRESHOLD: f32 = 0.3;

/// YuNet NMS 前保留的最大候选框数。
const DET_TOP_K: usize = 5000;

/// YuNet 输出特征图步长（cls_8/16/32）。
const DET_STRIDES: [usize; 3] = [8, 16, 32];

/// SFace 官方余弦相似度阈值（同一人判定）。
///
/// 来源：opencv_zoo `models/face_recognition_sface/sface.py` 的 `_threshold_cosine` = 0.363。
///
/// 与 ADR-005 里「ArcFace 余弦 > 0.6」的说法不同——那是 ArcFace 512 维模型的常用值，
/// SFace 是 128 维且训练损失不同，阈值必须用模型自带的值，不能照搬。
///
/// 实测校准（6 张真实肖像，4 张 Obama + 2 张 Biden）：
/// - 同一人：0.92 ~ 0.96
/// - 不同人：0.15 ~ 0.24
/// 0.363 正好落在两者之间，判定可靠。
pub const FACE_COSINE_THRESHOLD: f32 = 0.363;

/// ArcFace 标准五点模板（112x112 目标坐标），SFace alignCrop 使用。
///
/// 来源：OpenCV `modules/objdetect/src/face_recognize.cpp` 的 `getSimilarityTransformMatrix`。
const ALIGN_TEMPLATE: [[f32; 2]; 5] = [
    [38.2946, 51.6963], // 右眼
    [73.5318, 51.5014], // 左眼
    [56.0252, 71.7366], // 鼻尖
    [41.5493, 92.3655], // 右嘴角
    [70.7299, 92.2041], // 左嘴角
];

/// 模板五点的均值（对齐变换的目标均值）。
const ALIGN_DST_MEAN: [f64; 2] = [56.0262, 71.9008];

/// 检测到的人脸（含五点关键点）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct FaceDetection {
    /// 边界框：左上角 x/y + 宽/高（原图像素坐标）。
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// 检测置信度（0..1）。
    pub score: f32,
    /// 五个关键点 [右眼, 左眼, 鼻尖, 右嘴角, 左嘴角]，原图像素坐标。
    pub landmarks: [[f32; 2]; 5],
}

/// 人脸引擎（两个 Session：检测 + 识别）。
pub struct FaceEngine {
    detector: Session,
    recognizer: Session,
}

impl FaceEngine {
    /// 加载并校验模型。任一文件哈希不符即返回错误（红线）。
    ///
    /// `env` 是应用级共享的 ort Environment —— 与 CLIP/OCR 共用同一份
    /// onnxruntime.dll，避免进程内加载两版 DLL。
    pub fn load(data_dir: &Path, env: &ort::environment::Environment) -> Result<Self, String> {
        let dir = model_registry::face_models_dir(data_dir);

        // —— 红线：加载前校验所有文件的 SHA256 ——
        model_registry::verify_file(
            &dir.join("face_detection_yunet_2023mar.onnx"),
            &model_registry::face_det_expected(),
        )?;
        model_registry::verify_file(
            &dir.join("face_recognition_sface_2021dec.onnx"),
            &model_registry::face_rec_expected(),
        )?;

        // 推理线程限 4：人脸模型小，4 线程够用；不限会把全部逻辑核吃满拖卡界面。
        let detector = Session::builder(env)
            .map_err(|e| format!("创建人脸检测会话失败: {}", e))?
            .with_intra_threads(4)
            .map_err(|e| format!("设置推理线程数失败: {}", e))?
            .commit_from_file(dir.join("face_detection_yunet_2023mar.onnx"))
            .map_err(|e| format!("加载人脸检测模型失败: {}", e))?;
        let recognizer = Session::builder(env)
            .map_err(|e| format!("创建人脸识别会话失败: {}", e))?
            .with_intra_threads(4)
            .map_err(|e| format!("设置推理线程数失败: {}", e))?
            .commit_from_file(dir.join("face_recognition_sface_2021dec.onnx"))
            .map_err(|e| format!("加载人脸识别模型失败: {}", e))?;

        Ok(Self { detector, recognizer })
    }

    /// 检测一张图片中的人脸。
    pub fn detect(&mut self, path: &Path) -> Result<Vec<FaceDetection>, String> {
        let img = image::open(path).map_err(|e| format!("无法读取图片 {}: {}", path.display(), e))?;
        self.detect_image(&img)
    }

    /// 检测内存中的图片（供 E2E 与批量复用）。
    pub fn detect_image(&mut self, img: &image::DynamicImage) -> Result<Vec<FaceDetection>, String> {
        let rgb = img.to_rgb8();
        let (w, h) = (rgb.width() as usize, rgb.height() as usize);
        if w == 0 || h == 0 {
            return Ok(Vec::new());
        }

        // YuNet 模型输入是**固定** 640x640（实测：IN input = Tensor{f32, [1,3,640,640]}），
        // 与 OpenCV FaceDetectorYN 的做法一致：先把图缩放到模型输入尺寸，
        // 在 640 空间解码，再把坐标映射回原图。
        //
        // 等比缩放 + 右侧/下侧补黑（letterbox），避免拉伸变形影响检测率。
        let scale = (DET_INPUT_SIZE as f32 / w as f32).min(DET_INPUT_SIZE as f32 / h as f32);
        let new_w = ((w as f32 * scale).round() as usize).min(DET_INPUT_SIZE);
        let new_h = ((h as f32 * scale).round() as usize).min(DET_INPUT_SIZE);
        let resized = image::imageops::resize(
            &rgb,
            new_w as u32,
            new_h as u32,
            image::imageops::FilterType::Triangle,
        );

        // HWC u8 -> NCHW f32。
        //
        // 关键：YuNet 的输入值域是 **[0, 255]（未归一化）**，不是 [0,1]。
        // 实测（examples/onnx_yunet_preproc_scan.rs，7 种预处理组合 x 2 种缩放）：
        //   [0,255] -> obj=0.997, score=0.92（框 220x282，人脸比例正确）
        //   [0,1]   -> obj=0.003, score=0.05（**检测不到人脸**）
        // 这一点与 OpenCV 的 blobFromImage 默认 scale=1/255 不同，
        // 说明 opencv_zoo 的 YuNet 导出脚本已把归一化折进模型首层。
        let mut blob = Array4::<f32>::zeros((1, 3, DET_INPUT_SIZE, DET_INPUT_SIZE));
        for y in 0..new_h {
            for x in 0..new_w {
                let px = resized.get_pixel(x as u32, y as u32);
                for c in 0..3 {
                    blob[[0, c, y, x]] = px[c] as f32;
                }
            }
        }

        let tensor = TensorRef::from_array_view(&blob)
            .map_err(|e| format!("构造检测张量失败: {}", e))?;
        let outputs = self
            .detector
            .run(ort::inputs!["input" => tensor])
            .map_err(|e| format!("人脸检测推理失败: {}", e))?;

        // 在 640 空间解码
        let dets = decode_yunet(&outputs)?;

        // 映射回原图坐标：letterbox 缩放因子为 1/scale
        let inv_scale = 1.0 / scale;
        let mapped: Vec<FaceDetection> = dets
            .into_iter()
            .map(|mut d| {
                d.x *= inv_scale;
                d.y *= inv_scale;
                d.w *= inv_scale;
                d.h *= inv_scale;
                for lm in d.landmarks.iter_mut() {
                    lm[0] *= inv_scale;
                    lm[1] *= inv_scale;
                }
                d
            })
            .collect();

        Ok(nms(mapped, DET_NMS_THRESHOLD, DET_TOP_K))
    }

    /// 对指定人脸做特征提取（112x112 对齐 + SFace 推理 + L2 归一化）。
    ///
    /// `landmarks` 必须是**原图坐标**的五点（与 `detect` 输出一致）。
    pub fn embed(
        &mut self,
        img: &image::DynamicImage,
        landmarks: &[[f32; 2]; 5],
    ) -> Result<Vec<f32>, String> {
        let rgb = img.to_rgb8();
        let aligned = align_face(&rgb, landmarks);
        self.embed_aligned(&aligned)
    }

    /// 对已对齐的 112x112 RGB 图做特征提取。
    pub fn embed_aligned(&mut self, aligned: &image::RgbImage) -> Result<Vec<f32>, String> {
        // 输入值域 [0,255]，**不归一化**。
        //
        // 依据 OpenCV `FaceRecognizerSF::feature`：
        //   `dnn::blobFromImage(_aligned_img, 1, Size(112, 112), Scalar(0,0,0), true, false)`
        //   —— scale=1（值域保持 [0,255]），swapRB=true（BGR->RGB）。
        // 本项目读入的已是 RGB，故通道顺序天然正确，只需保持 [0,255] 值域。
        //
        // 实测：用 [0,1] 会让不同人的相似度虚高到 0.93（同一人 0.99），失去区分度。
        let mut blob = Array4::<f32>::zeros((1, 3, REC_INPUT_SIZE, REC_INPUT_SIZE));
        for y in 0..REC_INPUT_SIZE {
            for x in 0..REC_INPUT_SIZE {
                let px = aligned.get_pixel(x as u32, y as u32);
                for c in 0..3 {
                    blob[[0, c, y, x]] = px[c] as f32;
                }
            }
        }

        let tensor = TensorRef::from_array_view(&blob)
            .map_err(|e| format!("构造识别张量失败: {}", e))?;
        let outputs = self
            .recognizer
            .run(ort::inputs![REC_INPUT_NAME => tensor])
            .map_err(|e| format!("人脸识别推理失败: {}", e))?;
        let (_name, value) = outputs.iter().next().ok_or("人脸识别模型无输出")?;
        let (_shape, data) = value
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("提取人脸特征失败: {}", e))?;
        let mut vec: Vec<f32> = data.to_vec();
        if vec.len() != FACE_EMBED_DIM {
            return Err(format!(
                "人脸特征维度不符: {}（期望 {}）",
                vec.len(),
                FACE_EMBED_DIM
            ));
        }
        let norm: f32 = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 1e-8 {
            for x in &mut vec {
                *x /= norm;
            }
        }
        Ok(vec)
    }
}

/// YuNet 输出解码。
///
/// 模型输出 12 个张量：`cls_{8,16,32}`、`obj_{8,16,32}`、`bbox_{8,16,32}`、`kps_{8,16,32}`。
/// 实测形状（`examples/onnx_io_probe.rs`）：
/// - `cls_8` [1, 6400, 1]、`cls_16` [1, 1600, 1]、`cls_32` [1, 400, 1]
/// - `bbox_8` [1, 6400, 4]、`kps_8` [1, 6400, 10]
/// 6400 = (640/8)^2，1600 = (640/16)^2，400 = (640/32)^2 —— 即**已展平的网格**。
///
/// 依据 OpenCV `modules/objdetect/src/face_detect.cpp` 的 `FaceDetectorYNImpl::postProcess`：
/// - 分数 = sqrt(clamp(cls) * clamp(obj))
/// - 中心 = (格点 + bbox[0..2]) * stride
/// - 宽高 = exp(bbox[2..4]) * stride
/// - 关键点 = (kps + 格点) * stride
///
/// 其中「格点」(r, c) 需从展平索引反推：`idx = r * cols + c`，cols = 640 / stride。
fn decode_yunet(outputs: &ort::session::SessionOutputs<'_>) -> Result<Vec<FaceDetection>, String> {
    let get = |name: &str| -> Result<Vec<f32>, String> {
        let (_, value) = outputs
            .iter()
            .find(|(n, _)| n.as_ref() as &str == name)
            .ok_or(format!("人脸检测模型缺少输出: {}", name))?;
        let (_shape, data) = value
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("提取 {} 失败: {}", name, e))?;
        Ok(data.to_vec())
    };

    let mut dets = Vec::new();
    for stride in DET_STRIDES {
        let cls_v = get(&format!("cls_{}", stride))?;
        let obj_v = get(&format!("obj_{}", stride))?;
        let bbox_v = get(&format!("bbox_{}", stride))?;
        let kps_v = get(&format!("kps_{}", stride))?;

        // 网格边长：N = (640/stride)^2
        let cols = DET_INPUT_SIZE / stride;
        let count = cols * cols;
        if cls_v.len() < count || obj_v.len() < count {
            return Err(format!(
                "人脸检测输出长度异常: cls={} obj={} 期望至少 {}",
                cls_v.len(),
                obj_v.len(),
                count
            ));
        }
        let stride_f = stride as f32;

        for idx in 0..count {
            let cls_score = cls_v[idx].clamp(0.0, 1.0);
            let obj_score = obj_v[idx].clamp(0.0, 1.0);
            let score = (cls_score * obj_score).sqrt();
            if score < DET_CONF_THRESHOLD {
                continue;
            }
            if bbox_v.len() < (idx + 1) * 4 || kps_v.len() < (idx + 1) * 10 {
                continue;
            }
            // 反推网格坐标
            let r = idx / cols;
            let c = idx % cols;

            let cx = (c as f32 + bbox_v[idx * 4]) * stride_f;
            let cy = (r as f32 + bbox_v[idx * 4 + 1]) * stride_f;
            let w = bbox_v[idx * 4 + 2].exp() * stride_f;
            let h = bbox_v[idx * 4 + 3].exp() * stride_f;

            let mut landmarks = [[0f32; 2]; 5];
            for n in 0..5 {
                landmarks[n] = [
                    (kps_v[idx * 10 + n * 2] + c as f32) * stride_f,
                    (kps_v[idx * 10 + n * 2 + 1] + r as f32) * stride_f,
                ];
            }

            dets.push(FaceDetection {
                x: cx - w / 2.0,
                y: cy - h / 2.0,
                w,
                h,
                score,
                landmarks,
            });
        }
    }
    Ok(dets)
}

/// 非极大值抑制（按 IoU 抑制重叠框，保留高分者）。
///
/// 对应 OpenCV `dnn::NMSBoxes` 的语义（此处为纯 CPU 单类别实现）。
fn nms(dets: Vec<FaceDetection>, iou_threshold: f32, top_k: usize) -> Vec<FaceDetection> {
    let mut sorted = dets;
    sorted.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));

    let mut keep: Vec<FaceDetection> = Vec::new();
    for det in sorted.into_iter().take(top_k) {
        let mut suppressed = false;
        for k in &keep {
            if iou(&det, k) >= iou_threshold {
                suppressed = true;
                break;
            }
        }
        if !suppressed {
            keep.push(det);
        }
    }
    keep
}

/// 两个框的 IoU。
fn iou(a: &FaceDetection, b: &FaceDetection) -> f32 {
    let ax2 = a.x + a.w;
    let ay2 = a.y + a.h;
    let bx2 = b.x + b.w;
    let by2 = b.y + b.h;
    let ix1 = a.x.max(b.x);
    let iy1 = a.y.max(b.y);
    let ix2 = ax2.min(bx2);
    let iy2 = ay2.min(by2);
    let inter = (ix2 - ix1).max(0.0) * (iy2 - iy1).max(0.0);
    if inter <= 0.0 {
        return 0.0;
    }
    let area_a = a.w.max(0.0) * a.h.max(0.0);
    let area_b = b.w.max(0.0) * b.h.max(0.0);
    let union = area_a + area_b - inter;
    if union <= 0.0 {
        0.0
    } else {
        inter / union
    }
}

/// 依据五点关键点做相似变换对齐，输出 112x112 RGB 图。
///
/// 算法等价于 OpenCV `face_recognize.cpp` 的 `getSimilarityTransformMatrix` + `warpAffine`：
/// 用 UMCP（最小二乘正交 Procrustes）求旋转+缩放，再解仿射矩阵实现双线性采样。
///
/// ## 关键点顺序（已实证，勿改）
///
/// YuNet 输出的五点顺序：`[右眼, 左眼, 鼻尖, 右嘴角, 左嘴角]`，
/// 其中的「右」是**被试的右**（正面照里出现在图像左侧），所以 index0 的 x **小于** index1 的 x。
///
/// ArcFace 标准 112x112 模板也是**图像视角**：
/// `[左眼 x=38.29, 右眼 x=73.53, 鼻尖, 左嘴角 x=41.55, 右嘴角 x=70.73]`
///
/// 两者同序，**直接一一对应，不要交换**。
/// 实测（Python 对照）：不交换时 src(395,537)→dst(38.29,51.70) 完美拟合，scale=0.18；
/// 一旦交换，scale 掉到 0.0238（整张脸缩成一个小点），特征随之失去区分度。
fn align_face(img: &image::RgbImage, landmarks: &[[f32; 2]; 5]) -> image::RgbImage {
    let src = *landmarks;

    let src_mean = [
        src.iter().map(|p| p[0] as f64).sum::<f64>() / 5.0,
        src.iter().map(|p| p[1] as f64).sum::<f64>() / 5.0,
    ];

    // 去均值后的源/目标坐标
    let mut src_demean = [[0f64; 2]; 5];
    let mut dst_demean = [[0f64; 2]; 5];
    for i in 0..5 {
        src_demean[i][0] = src[i][0] as f64 - src_mean[0];
        src_demean[i][1] = src[i][1] as f64 - src_mean[1];
        dst_demean[i][0] = ALIGN_TEMPLATE[i][0] as f64 - ALIGN_DST_MEAN[0];
        dst_demean[i][1] = ALIGN_TEMPLATE[i][1] as f64 - ALIGN_DST_MEAN[1];
    }

    // A = (1/5) * sum(dst_demean ⊗ src_demean)，2x2
    let mut a = [[0f64; 2]; 2];
    for i in 0..5 {
        a[0][0] += dst_demean[i][0] * src_demean[i][0];
        a[0][1] += dst_demean[i][0] * src_demean[i][1];
        a[1][0] += dst_demean[i][1] * src_demean[i][0];
        a[1][1] += dst_demean[i][1] * src_demean[i][1];
    }
    for row in a.iter_mut() {
        row[0] /= 5.0;
        row[1] /= 5.0;
    }

    let det_a = a[0][0] * a[1][1] - a[0][1] * a[1][0];
    // 反射修正：OpenCV 原文按 detA 的符号决定 d[1]（不是按 det(U)*det(Vt)）。
    // 这两者在数值上不等价，用错会导致对齐镜像、特征失去区分度。
    let flip = if det_a < 0.0 { -1.0 } else { 1.0 };

    // 2x2 矩阵的 SVD（闭式解，numpy 验证过可精确重构原矩阵）
    let (u, s, vt) = svd2x2(a);

    // T = U * D * V^T，其中 D = diag(1, flip)
    let mut t = [[0f64; 2]; 2];
    for i in 0..2 {
        for j in 0..2 {
            let mut sum = 0.0;
            for k in 0..2 {
                let d = if k == 1 { flip } else { 1.0 };
                sum += u[i][k] * d * vt[k][j];
            }
            t[i][j] = sum;
        }
    }

    // scale = (s0*1 + s1*flip) / (var_src_x + var_src_y)
    let mut var1 = 0.0;
    let mut var2 = 0.0;
    for i in 0..5 {
        var1 += src_demean[i][0] * src_demean[i][0];
        var2 += src_demean[i][1] * src_demean[i][1];
    }
    var1 /= 5.0;
    var2 /= 5.0;
    let denom = var1 + var2;
    let scale = if denom > 1e-12 {
        (s[0] + s[1] * flip) / denom
    } else {
        1.0
    };

    // 仿射矩阵：dst = scale * T * src + (dst_mean - scale * T * src_mean)
    let ts0 = t[0][0] * src_mean[0] + t[0][1] * src_mean[1];
    let ts1 = t[1][0] * src_mean[0] + t[1][1] * src_mean[1];
    let m = [
        [t[0][0] * scale, t[0][1] * scale, ALIGN_DST_MEAN[0] - scale * ts0],
        [t[1][0] * scale, t[1][1] * scale, ALIGN_DST_MEAN[1] - scale * ts1],
    ];

    warp_affine(img, &m)
}

/// 2x2 矩阵的 SVD，返回 (U, 奇异值, V^T)。
///
/// 闭式解：A^T A 的特征分解。2x2 的情形用解析特征值公式，避免引入额外依赖。
fn svd2x2(a: [[f64; 2]; 2]) -> ([[f64; 2]; 2], [f64; 2], [[f64; 2]; 2]) {
    let ata = [
        [a[0][0] * a[0][0] + a[1][0] * a[1][0], a[0][0] * a[0][1] + a[1][0] * a[1][1]],
        [a[0][1] * a[0][0] + a[1][1] * a[1][0], a[0][1] * a[0][1] + a[1][1] * a[1][1]],
    ];
    let tr = ata[0][0] + ata[1][1];
    let det = ata[0][0] * ata[1][1] - ata[0][1] * ata[1][0];
    let disc = (tr * tr / 4.0 - det).max(0.0).sqrt();
    let l1 = tr / 2.0 + disc;
    let l2 = (tr / 2.0 - disc).max(0.0);

    // 特征向量
    let eig = |lambda: f64| -> [f64; 2] {
        let mut v = [ata[0][1], lambda - ata[0][0]];
        if v[0].abs() < 1e-12 && v[1].abs() < 1e-12 {
            v = [lambda - ata[1][1], ata[0][1]];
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
    // 组成 V = [v1 v2]（按行存储：v[行][列]），并保证 det(V) > 0（与 OpenCV 的 Vt 约定一致）。
    // 关键：翻转的是 V 的**第 1 列**（v[0][1] 与 v[1][1]），不是第 1 行。
    let mut v = [[v1[0], v2[0]], [v1[1], v2[1]]];
    if v[0][0] * v[1][1] - v[0][1] * v[1][0] < 0.0 {
        v[0][1] = -v[0][1];
        v[1][1] = -v[1][1];
    }

    // 奇异值 = 特征值的平方根（按降序，与 V 的列顺序对应）
    let s = [l1.max(0.0).sqrt(), l2.max(0.0).sqrt()];

    // U = A * V * Sigma^-1。注意 Sigma 是**奇异值**（特征值的平方根），
    // 不是特征值本身 —— 除以 lambda 会导致重构错误。
    // 关键：`v` 按行存储，V 的**第 j 列**是 (v[0][j], v[1][j])，不要写成 v[j][..]。
    let mut u = [[0f64; 2]; 2];
    for i in 0..2 {
        for j in 0..2 {
            let av = a[i][0] * v[0][j] + a[i][1] * v[1][j];
            let sigma = s[j];
            // 秩亏时（sigma ≈ 0）该奇异向量无定义，取 0 即可：
            // 重构时该方向的贡献为 0，与 SVD 的语义一致。
            u[i][j] = if sigma > 1e-12 { av / sigma } else { 0.0 };
        }
    }

    let vt = [[v[0][0], v[1][0]], [v[0][1], v[1][1]]];
    (u, s, vt)
}

/// 仿射变换 + 双线性采样，输出 112x112。
fn warp_affine(img: &image::RgbImage, m: &[[f64; 3]; 2]) -> image::RgbImage {
    let (w, h) = (img.width() as f64, img.height() as f64);
    let mut out = image::RgbImage::new(REC_INPUT_SIZE as u32, REC_INPUT_SIZE as u32);

    for oy in 0..REC_INPUT_SIZE {
        for ox in 0..REC_INPUT_SIZE {
            // 反向映射：dst -> src
            let dx = ox as f64 + 0.5;
            let dy = oy as f64 + 0.5;
            let inv_det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
            let (sx, sy) = if inv_det.abs() < 1e-12 {
                (0.0, 0.0)
            } else {
                let sx = (m[1][1] * (dx - m[0][2]) - m[0][1] * (dy - m[1][2])) / inv_det;
                let sy = (-m[1][0] * (dx - m[0][2]) + m[0][0] * (dy - m[1][2])) / inv_det;
                (sx - 0.5, sy - 0.5)
            };

            let px = bilinear_sample(img, sx, sy, w, h);
            out.put_pixel(ox as u32, oy as u32, image::Rgb([px[0], px[1], px[2]]));
        }
    }
    out
}

/// 双线性采样（越界钳制到边界）。
fn bilinear_sample(
    img: &image::RgbImage,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> [u8; 3] {
    let x = x.clamp(0.0, w - 1.0);
    let y = y.clamp(0.0, h - 1.0);
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(img.width() - 1);
    let y1 = (y0 + 1).min(img.height() - 1);
    let dx = (x - x0 as f64) as f32;
    let dy = (y - y0 as f64) as f32;

    let p00 = img.get_pixel(x0, y0).0;
    let p10 = img.get_pixel(x1, y0).0;
    let p01 = img.get_pixel(x0, y1).0;
    let p11 = img.get_pixel(x1, y1).0;

    let mut out = [0u8; 3];
    for c in 0..3 {
        let top = p00[c] as f32 * (1.0 - dx) + p10[c] as f32 * dx;
        let bottom = p01[c] as f32 * (1.0 - dx) + p11[c] as f32 * dx;
        out[c] = (top * (1.0 - dy) + bottom * dy).round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// 导出对齐后的 112x112 人脸图（仅供诊断与人工检查）。
pub fn align_for_dump(img: &image::DynamicImage, landmarks: &[[f32; 2]; 5]) -> image::RgbImage {
    align_face(&img.to_rgb8(), landmarks)
}

/// 人脸模型就绪状态（供前端显示）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct FaceStatus {
    pub version: String,
    pub det_ready: bool,
    pub rec_ready: bool,
    pub ready: bool,
    pub det_path: String,
    pub rec_path: String,
    pub message: String,
}

/// 快速查询人脸模型状态（不校验哈希，只查文件存在；真正加载前再做完整校验）。
pub fn status(data_dir: &Path) -> FaceStatus {
    status_in_dir(&model_registry::face_models_dir(data_dir))
}

/// 查询指定目录下的人脸模型状态。
///
/// 与 [`status`] 分开是为了让单测能在不受 `LUMINA_FACE_MODELS_DIR` 环境变量影响下
/// 验证「目录为空时报告缺失」这一分支（与阶段 3 的 ocr::status_in_dir 同理）。
pub fn status_in_dir(dir: &Path) -> FaceStatus {
    let det = dir.join("face_detection_yunet_2023mar.onnx");
    let rec = dir.join("face_recognition_sface_2021dec.onnx");

    let d = det.is_file();
    let r = rec.is_file();
    let ready = d && r;

    let message = if ready {
        "人脸模型就绪".to_string()
    } else {
        let mut missing = Vec::new();
        if !d {
            missing.push("face_detection_yunet_2023mar.onnx");
        }
        if !r {
            missing.push("face_recognition_sface_2021dec.onnx");
        }
        format!("缺少: {}", missing.join(", "))
    };

    FaceStatus {
        version: model_registry::FACE_ENGINE_VERSION.to_string(),
        det_ready: d,
        rec_ready: r,
        ready,
        det_path: det.to_string_lossy().to_string(),
        rec_path: rec.to_string_lossy().to_string(),
        message,
    }
}

/// 人脸模型目录定位。
pub fn face_models_dir(data_dir: &Path) -> PathBuf {
    model_registry::face_models_dir(data_dir)
}

/// 计算两个 L2 归一化人脸特征的余弦相似度。
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let mut dot = 0f32;
    for i in 0..n {
        dot += a[i] * b[i];
    }
    dot
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_constants_are_pinned() {
        // 防止手滑改坏识别质量或对齐模板
        assert_eq!(FACE_EMBED_DIM, 128);
        assert_eq!(DET_INPUT_SIZE, 640);
        assert_eq!(REC_INPUT_SIZE, 112);
        assert_eq!(REC_INPUT_NAME, "data");
        assert_eq!(DET_STRIDES, [8, 16, 32]);
        assert!((FACE_COSINE_THRESHOLD - 0.363).abs() < 1e-6);
    }

    #[test]
    fn align_template_matches_arcface_standard() {
        // ArcFace 标准 112x112 五点模板（OpenCV face_recognize.cpp）
        assert!((ALIGN_TEMPLATE[0][0] - 38.2946).abs() < 1e-4);
        assert!((ALIGN_TEMPLATE[1][0] - 73.5318).abs() < 1e-4);
        assert!((ALIGN_TEMPLATE[2][1] - 71.7366).abs() < 1e-4);
        assert!((ALIGN_TEMPLATE[3][1] - 92.3655).abs() < 1e-4);
        assert!((ALIGN_TEMPLATE[4][1] - 92.2041).abs() < 1e-4);
    }

    #[test]
    fn status_reports_missing_models() {
        let dir = std::env::temp_dir().join(format!("lumina-face-status-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = status_in_dir(&dir);
        assert!(!s.ready, "空目录不应报就绪");
        assert!(s.message.contains("缺少"), "应说明缺什么: {}", s.message);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nms_suppresses_overlapping_boxes() {
        let base = FaceDetection {
            x: 10.0,
            y: 10.0,
            w: 100.0,
            h: 100.0,
            score: 0.9,
            landmarks: [[0.0; 2]; 5],
        };
        let mut near = base.clone();
        near.x = 12.0;
        near.y = 12.0;
        near.score = 0.8;
        let far = FaceDetection {
            x: 300.0,
            y: 300.0,
            w: 100.0,
            h: 100.0,
            score: 0.7,
            landmarks: [[0.0; 2]; 5],
        };
        let kept = nms(vec![base, near, far], 0.3, 5000);
        assert_eq!(kept.len(), 2, "重叠框应被抑制: {:?}", kept.len());
        assert!((kept[0].score - 0.9).abs() < 1e-6, "应保留高分框");
    }

    #[test]
    fn iou_of_identical_boxes_is_one() {
        let d = FaceDetection {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
            score: 1.0,
            landmarks: [[0.0; 2]; 5],
        };
        assert!((iou(&d, &d) - 1.0).abs() < 1e-6);
        let disjoint = FaceDetection {
            x: 100.0,
            y: 100.0,
            w: 10.0,
            h: 10.0,
            score: 1.0,
            landmarks: [[0.0; 2]; 5],
        };
        assert!(iou(&d, &disjoint).abs() < 1e-6);
    }

    #[test]
    fn cosine_similarity_of_normalized_vectors() {
        let a = vec![1.0f32, 0.0, 0.0];
        let b = vec![1.0f32, 0.0, 0.0];
        assert!((cosine_similarity(&a, &b) - 1.0).abs() < 1e-6);
        let c = vec![0.0f32, 1.0, 0.0];
        assert!(cosine_similarity(&a, &c).abs() < 1e-6);
    }

    #[test]
    fn svd2x2_reconstructs_matrix() {
        // 对秩 1 矩阵，SVD 后 U*Sigma*Vt 应还原原矩阵
        let a = [[2.0f64, 4.0], [1.0, 2.0]];
        let (u, s, vt) = svd2x2(a);
        for i in 0..2 {
            for j in 0..2 {
                let mut sum = 0.0;
                for k in 0..2 {
                    sum += u[i][k] * s[k] * vt[k][j];
                }
                assert!((sum - a[i][j]).abs() < 1e-6, "SVD 重建失败 [{}][{}] = {}", i, j, sum);
            }
        }
    }

    #[test]
    fn align_face_produces_112_square() {
        // 造一张 200x150 的灰图，给出居中的五点，验证输出尺寸与形状
        let img = image::RgbImage::from_pixel(200, 150, image::Rgb([128, 128, 128]));
        let lms = [
            [80.0, 60.0],
            [120.0, 60.0],
            [100.0, 80.0],
            [88.0, 100.0],
            [112.0, 100.0],
        ];
        let aligned = align_face(&img, &lms);
        assert_eq!(aligned.width(), 112);
        assert_eq!(aligned.height(), 112);
    }
}
