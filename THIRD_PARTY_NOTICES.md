# 第三方组件致谢与许可证声明

Lumina 遵循「宽松许可证代码可直接使用、Copyleft 只借鉴思路」的原则（见 `.ai/skills/lumina-arch/SKILL.md` 第 3 节）。
本文件记录实际引入的组件及其许可证。组件源码的 LICENSE/NOTICE 以 crates.io / npm 发布包内附文件为准。

## 阶段 1：扫描与浏览（2026-11-30 引入）

| 组件 | 版本 | 许可证 | 用途 | 链接方式 |
|------|------|--------|------|---------|
| tauri | 2.x | MIT / Apache-2.0 | 桌面应用框架 | 源码依赖 |
| serde / serde_json | 1.x | MIT / Apache-2.0 | 序列化 | 源码依赖 |
| rusqlite | 0.36 | MIT | SQLite 绑定 | bundled（编译 SQLite 源码，public domain） |
| sha2 / hex | 0.10 / 0.4 | MIT / Apache-2.0 | 内容哈希 | 源码依赖 |
| walkdir | 2.x | MIT / Apache-2.0 | 目录遍历 | 源码依赖 |
| notify | 6.x | MIT / Apache-2.0 | 文件监听（阶段 2 启用） | 源码依赖 |
| kamadak-exif | 0.6 | MIT / Apache-2.0 | EXIF 读取（exif crate 的活跃 fork） | 源码依赖 |
| image | 0.25 | MIT / Apache-2.0 | 缩略图（MVP 纯 Rust 引擎） | 源码依赖 |
| chrono | 0.4 | MIT / Apache-2.0 | 时间处理 | 源码依赖 |
| thiserror | 2.x | MIT / Apache-2.0 | 错误类型 | 源码依赖 |
| ulid | 1.x | MIT / Apache-2.0 | ULID 生成 | 源码依赖 |
| base64 | 0.22 | MIT / Apache-2.0 | 缩略图 data URL 编码 | 源码依赖 |
| vue | 3.5 | MIT | 前端框架 | 源码依赖 |
| @tauri-apps/api | 2.x | MIT / Apache-2.0 | 前端 IPC | 源码依赖 |
| tauri-plugin-dialog | 2.x | MIT / Apache-2.0 | 原生目录选择对话框 | 源码依赖 |
| @tauri-apps/plugin-dialog | 2.x | MIT / Apache-2.0 | 前端调用原生目录对话框 | 源码依赖 |
| vite / vue-tsc / typescript | — | MIT | 构建工具 | 开发依赖 |

## 阶段 2：语义检索（2026-11-30 引入）

| 组件 | 版本 | 许可证 | 用途 | 链接方式 |
|------|------|--------|------|---------|
| ort | 2.0.0-rc.15 | MIT / Apache-2.0 | ONNX Runtime Rust 绑定 | load-dynamic，运行时加载 DLL |
| ndarray | 0.17 | MIT / Apache-2.0 | 张量数组构造 | 源码依赖 |
| usearch | 2.26.6 | Apache-2.0 | HNSW 向量检索 + i8 量化 | 源码依赖（cxx 编译 C++ 核心） |
| cxx / cxx-build | 1.x | MIT | Rust↔C++ 桥接（usearch 依赖） | 源码依赖 |
| tokenizers | 0.23.2 | Apache-2.0 | BERT WordPiece 分词 | 源码依赖（fancy-regex 纯 Rust） |

### AI 模型与运行时（可抛弃衍生品，不提交 git，下载脚本见 `scripts/download-models.sh`）

| 资源 | 来源 | 许可证 | SHA256（加载前强制校验） |
|------|------|--------|------------------------|
| cn_clip_vision.onnx (330MB) | `felixdu/chinese-clip-vit-base-patch16-onnx` @ HuggingFace | 基座 Chinese-CLIP (MIT) | `980020bf...046b628` |
| cn_clip_text.onnx (391MB) | 同上 | 同上 | `5ddc2d89...4bd0fcea` |
| vocab.txt (107KB) | `OFA-Sys/chinese-clip-vit-base-patch16` @ HuggingFace | 基座 Chinese-CLIP (MIT) | `45bbac6b...27b291c` |
| onnxruntime.dll (13MB) | 微软 onnxruntime 1.19.0（PyPI wheel 提取） | MIT | `7b3e0eaf...5a456cc4` |

**哈希来源**：ONNX 模型的 SHA256 取自 HuggingFace tree API 的 LFS oid（权威值）；DLL 的 wheel SHA256 取自 PyPI 官方元数据并与下载文件核对一致。所有资源在 `ClipModel::load()` 中强制校验，不符拒绝加载。

> ⚠️ 阶段 3 已将 `onnxruntime.dll` 升级为 **1.24.4**（见下节），1.19.0 的哈希仅作历史记录。

## 阶段 3：OCR 检索（2026-11-30 引入）

| 组件 | 版本 | 许可证 | 用途 | 链接方式 |
|------|------|--------|------|---------|
| rapidocr-core | 0.3.1 | Apache-2.0 | Rust 版 RapidOCR 流水线（DB 检测 + CRNN 识别） | 源码依赖 |

`rapidocr-core` 的传递依赖全部为宽松许可证：`image` 0.25（MIT/Apache-2.0）、`imageproc` 0.25（MIT）、`ndarray` 0.17（MIT/Apache-2.0）、`sha2` 0.10（MIT/Apache-2.0）、`toml` 0.8（MIT/Apache-2.0）、`thiserror` 2（MIT/Apache-2.0）。本项目以 `default-features = false, features = ["load-dynamic"]` 引入，**关闭其 model-download 与 download-binaries**，模型与运行时统一由本项目的下载脚本管理并做 SHA256 校验。

### AI 模型与运行时（可抛弃衍生品，不提交 git）

| 资源 | 来源 | 许可证 | 大小 | SHA256（加载前强制校验） |
|------|------|--------|------|------------------------|
| ch_PP-OCRv5_det_mobile.onnx | `RapidAI/RapidOCR` @ ModelScope v3.9.0 | Apache-2.0 | 4,819,576 | `4d97c44a...ae78ae` |
| ch_PP-OCRv5_rec_mobile.onnx | 同上 | Apache-2.0 | 16,631,306 | `5825fc7e...742c5` |
| ppocrv5_dict.txt（18383 字符） | 同上（PaddleOCR 字典衍生） | Apache-2.0 | 74,012 | `d1979e9f...42af1b` |
| onnxruntime.dll (15MB) | 微软 onnxruntime 1.24.4（PyPI wheel 提取） | MIT | 16,119,840 | `ef720fc4...3b7850` |
| onnxruntime_providers_shared.dll | 同上 | MIT | 22,040 | `f123ce89...9f02c` |

**哈希来源**：三个 OCR 资源的 SHA256 与 `rapidocr-core` crate 内置常量（`src/model.rs`）**逐字节一致** —— 两个独立来源互相印证，来源可信。DLL 的 wheel SHA256 取自 PyPI 官方元数据并与下载文件核对一致。

**字典许可证说明**：SKILL.md ADR-007 曾标注「字典与字体资源需单独核对」。本次核对结论：PP-OCRv5 字典源自 PaddleOCR 官方 `ppocr_keys_v1.txt`，随 PaddleOCR 仓库以 Apache-2.0 发布，RapidOCR 的 ModelScope 模型包原样分发该文件，**字典本身在 Apache-2.0 覆盖范围内**。本项目不使用任何字体文件（不做本地文字渲染）。

### 阶段 3 选型说明

- **rapidocr-core 而非 paddle-ocr-rs**：两者均为 Apache-2.0。`rapidocr-core` 把 `ort` 精确锁定为 `=2.0.0-rc.15`，与本项目阶段 2 的 ort 依赖**同一版本**，不会出现双版本共存导致的类型错配；`paddle-ocr-rs` 要求 `ndarray ^0.16`，与本项目的 0.17 不兼容。
- **onnxruntime 1.19.0 → 1.24.4（必须升级）**：`rapidocr-core` 显式启用 `ort` 的 `api-24` 特性，而 `ort-sys` 的 api-XX 是累加式的（api-24 蕴含 api-23…api-17），最终请求 ORT API v24。1.19.0 的运行时只支持到 API v19，无法加载。已实测 DLL 1.24.4 的 `GetApi(24)` 返回有效指针。
- **DLL 单例共享**：ort 的动态库加载是进程级全局单例（`ort::load_dynamic::G_ORT_LIB`）。CLIP 与 OCR 必须共用同一个 `Environment`，否则进程内会尝试加载两份 DLL。实现见 `model_registry::build_ort_environment()` 与 `AppState.ort_env`。
- **关闭方向分类（cls）**：照片中的文字多为正向，MVP 保持 det+rec 最小链路，省一次推理。需要时可开启 `PipelineConfig::full()` 并补下 cls 模型。
- **中文分词用 bigram 而非 FTS5 内置分词器**：SQLite FTS5 的 `unicode61` 把连续中文当作一个整词（"本地照片管理" 是一个词），导致中文子串检索完全失效；换 `trigram` 亦无效（需 SQLite ≥ 3.34 且单字查不到）。定稿方案为自建 bigram 索引：入库时切二元组写入 `ocr_fts`，查询时同样切分并以 `AND` 连接。详见 `src-tauri/src/ocr_store.rs` 模块文档。

## 选型说明

- **kamadak-exif 而非 exif**：用户全局 crates.io 镜像（rsproxy）同步的 `exif` 仅 0.0.1，`kamadak-exif`（API 兼容的活跃 fork）0.6.2 完整可用。两者许可证相同。
- **image 而非 libvips（当前阶段）**：ADR-008 定 libvips 为最终缩略图引擎（LGPL-2.1+，动态链接）。阶段 1 用纯 Rust 的 `image` crate 跑通闭环，代码通过 `thumbnail::Thumbnailer` trait 抽象，替换 libvips 实现不影响调用方。libvips 引入时需在本文件补充 LGPL 合规义务（动态链接、提供源码获取途径）。
- **ort 2.0.0-rc.15 而非 1.x**：ort 1.x 全部被 crates.io yanked，唯一可用的是 2.0 RC（MSRV 1.92，本机 1.95 满足）。
- **load-dynamic 而非 download-binaries**：ort 默认从 GitHub 下载 ONNX Runtime 二进制，本环境 GitHub 不可达。改用 `load-dynamic` feature，运行时加载随模型分发的 `onnxruntime.dll`（从 PyPI 官方 wheel 提取，wheel 哈希已核对），构建期完全不联网。
- **暴力扫描 + USearch 双实现**：小库用 `BruteForceStore`（100% 正确，作为基准），`USearchStore` 提供 HNSW + i8 量化（Apache-2.0）。两者通过 `VectorStore` trait 统一，10 万级可切换。

## 明确未引入（Copyleft）

以下项目只借鉴架构/算法思路，**未引入任何代码**，符合红线 4：
Lap (GPL-3.0)、digiKam (GPL-2.0)、Immich (AGPL-3.0)、PhotoPrism (AGPL-3.0)、Ente (AGPL-3.0)、imgdd (GPL-3.0)。
