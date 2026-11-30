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

## 选型说明

- **kamadak-exif 而非 exif**：用户全局 crates.io 镜像（rsproxy）同步的 `exif` 仅 0.0.1，`kamadak-exif`（API 兼容的活跃 fork）0.6.2 完整可用。两者许可证相同。
- **image 而非 libvips（当前阶段）**：ADR-008 定 libvips 为最终缩略图引擎（LGPL-2.1+，动态链接）。阶段 1 用纯 Rust 的 `image` crate 跑通闭环，代码通过 `thumbnail::Thumbnailer` trait 抽象，替换 libvips 实现不影响调用方。libvips 引入时需在本文件补充 LGPL 合规义务（动态链接、提供源码获取途径）。
- **ort 2.0.0-rc.15 而非 1.x**：ort 1.x 全部被 crates.io yanked，唯一可用的是 2.0 RC（MSRV 1.92，本机 1.95 满足）。它基于 ONNX Runtime 1.19，故 DLL 取自 1.19.0 的官方 wheel。
- **load-dynamic 而非 download-binaries**：ort 默认从 GitHub 下载 ONNX Runtime 二进制，本环境 GitHub 不可达。改用 `load-dynamic` feature，运行时加载随模型分发的 `onnxruntime.dll`（从 PyPI 官方 wheel 提取，wheel 哈希已核对），构建期完全不联网。
- **暴力扫描 + USearch 双实现**：小库用 `BruteForceStore`（100% 正确，作为基准），`USearchStore` 提供 HNSW + i8 量化（Apache-2.0）。两者通过 `VectorStore` trait 统一，10 万级可切换。

## 明确未引入（Copyleft）

以下项目只借鉴架构/算法思路，**未引入任何代码**，符合红线 4：
Lap (GPL-3.0)、digiKam (GPL-2.0)、Immich (AGPL-3.0)、PhotoPrism (AGPL-3.0)、Ente (AGPL-3.0)、imgdd (GPL-3.0)。
