# 诊断探针（examples）

这些是**排查用的一次性工具**，不是正式测试。它们的存在意义是：模型 I/O 规格或预处理参数出问题时，
能在**几秒内**打印出决定性证据，而不是靠猜。

正式测试在 `src-tauri/tests/`（`face_e2e.rs` / `face_pipeline_e2e.rs` 等），
默认跳过，设 `LUMINA_E2E=1` 且模型就绪时才跑真实推理。

## 运行前置

```bash
bash scripts/download-models.sh          # CN-CLIP + PP-OCRv5 + onnxruntime.dll
bash scripts/download-face-fixtures.sh   # 人脸 E2E 素材（14 张真实照片）
```

## 人脸相关（阶段 4）

| 工具 | 用途 | 用法 |
|------|------|------|
| `onnx_io_probe` | 打印任意 ONNX 模型的**输入/输出名与 dtype** —— 模型 I/O 规格**不许猜**，一律用它实测 | `cargo run --example onnx_io_probe -- <model.onnx>` |
| `onnx_yunet_probe` | 打印 YuNet 各 stride 的 `cls`/`obj` 分数分布与最佳候选框 —— 判断是阈值问题还是解码问题 | `cargo run --example onnx_yunet_probe -- <image>` |
| `onnx_yunet_preproc_scan` | **穷举「预处理 × 缩放」组合**，对每组报告最高 `obj` 分数 —— 定位 YuNet 的正确输入值域（答案是 **[0,255]**，不是 [0,1]） | `cargo run --example onnx_yunet_preproc_scan -- <image>` |
| `onnx_sface_scan` | 扫描 SFace 的输入值域 × 通道序 × 关键点顺序对「同一人/不同人」相似度的影响 | `cargo run --example onnx_sface_scan -- <图A> <图B> ...` |
| `sface_sanity` | 同一张图推理两次，应恒为余弦 1.000000 —— 证明推理确定、无随机性 | `cargo run --example sface_sanity -- <image>` |
| `face_probe` | 完整人脸诊断：检测数、bbox、landmark、FIQA 三项分数、特征前 6 维、两两余弦；`LUMINA_FACE_DUMP_DIR` 可导出对齐图目视验证 | `cargo run --example face_probe -- <image> ...` |

### 对齐图目视验证（重要）

关键点顺序**不要靠相似度数字推断**。导出对齐图后人工看：

```bash
LUMINA_FACE_DUMP_DIR=./aligned cargo run --example face_probe -- <image>
```

人脸应**端正、双眼水平、充满 112×112 画面**（缩放系数 ≈0.18）。
若缩放系数掉到 0.02 量级，说明关键点顺序错了（整个人被缩成一点）。

## OCR / 语义相关（阶段 2、3）

| 工具 | 用途 |
|------|------|
| `ocr_probe` | OCR 单张图识别结果与各行置信度 |
| `ocr_pipeline_probe` | 扫描 → OCR → 入库 → 检索的完整链路探针 |
