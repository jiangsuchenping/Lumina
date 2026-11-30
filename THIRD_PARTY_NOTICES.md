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

## 选型说明

- **kamadak-exif 而非 exif**：用户全局 crates.io 镜像（rsproxy）同步的 `exif` 仅 0.0.1，`kamadak-exif`（API 兼容的活跃 fork）0.6.2 完整可用。两者许可证相同。
- **image 而非 libvips（当前阶段）**：ADR-008 定 libvips 为最终缩略图引擎（LGPL-2.1+，动态链接）。阶段 1 用纯 Rust 的 `image` crate 跑通闭环，代码通过 `thumbnail::Thumbnailer` trait 抽象，替换 libvips 实现不影响调用方。libvips 引入时需在本文件补充 LGPL 合规义务（动态链接、提供源码获取途径）。

## 明确未引入（Copyleft）

以下项目只借鉴架构/算法思路，**未引入任何代码**，符合红线 4：
Lap (GPL-3.0)、digiKam (GPL-2.0)、Immich (AGPL-3.0)、PhotoPrism (AGPL-3.0)、Ente (AGPL-3.0)、imgdd (GPL-3.0)。
