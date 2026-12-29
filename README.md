# Lumina

纯本地、中文优先、可抛弃的 AI 照片管理工具。所有索引数据只存在你自己的电脑上——不上传云端、不收集隐私；原图永不被自动移动、重命名或删除。

技术栈：**Tauri 2 + Vue 3 + Rust（单进程）+ ONNX Runtime + SQLite**。

## 功能

### 核心链路（阶段 0–6，全部完成并真机验收）

| 能力 | 说明 |
|------|------|
| **目录扫描与浏览** | 多目录 + 排除子树管理；EXIF 读取；虚拟滚动缩略图网格 + 年份尺；文件监听自动增量索引 |
| **统一搜索** | 一个输入框四路融合（RRF 排序）：中文语义搜图（CN-CLIP）+ 图片内文字 OCR（PP-OCRv5）+ 文件名 + 查询扩展 |
| **人物相册** | 人脸检测识别（YuNet + SFace）+ 增量 DBSCAN 聚类，全后台自动；人脸裁剪特写、改名/合并/排除、夜间补漏 |
| **标签与筛选** | 标签增删改与打标；多维筛选（年份/相机/镜头/主色/标签/日期区间/星级）任意 AND 组合 |
| **重复与去重** | 完全重复（内容哈希）+ 几乎相同（64 位 pHash）检测；只标记不删图，操作可撤销 |
| **规则归档** | 按日期/星级/标签规则把照片移动到指定目录（二次确认 + SHA256 校验 + 可撤销），原图绝不被覆盖 |
| **元数据** | 照片星级设置、XMP sidecar 写回/导入（默认关闭，双重确认） |
| **稳定性** | 任务队列断点续跑、失败可见可重试、崩溃恢复与 WAL 自愈、单实例锁、落盘日志与性能埋点 |
| **在线升级** | 应用内检查更新（Ed25519 验签），不点检查不联网 |

### 质量保障

- Rust 单测 260+、13 项真实模型 E2E、前后端契约快照双向校验、迁移链幂等与故障注入测试
- 一键测试：`bash scripts/test-all.sh`（15+ 组，0 失败基准）
- 规范驱动开发：29 个功能模块 × 5 份文档（SPEC/DESIGN/CONTRACT/TASKS/TESTPLAN）全部已验收，见 [`specs/`](./specs/README.md)

## 下载安装

- **Windows**：前往 [Releases](https://github.com/jiangsuchenping/Lumina/releases) 下载 `Lumina_x.x.x_x64-setup.exe` 安装，或解压绿色 zip 直接运行。
- **在线升级**：应用内「检查更新」，已装 0.1.1+ 的客户端会自动发现新版本。
- 首次启动会提示选择照片目录并自动在后台完成索引（模型加载 / 向量化 / OCR / 人脸识别全部自动，无需手动操作）。

## 开发

### 环境要求

| 组件 | 版本 |
|------|------|
| Rust | 1.95.0（由 `rust-toolchain.toml` 锁定） |
| Node.js | ≥ 22 |
| Python | 3.x（仅 DDL 校验 / 性能报告脚本需要） |

### 常用命令

```bash
# 安装前端依赖
npm install

# 下载 AI 模型（ONNX，SHA256 强校验）
bash scripts/download-models.sh

# 开发模式（Vite + Tauri）
npm run tauri dev

# 生产构建（NSIS 安装包 + 更新产物）
npm run tauri build

# 一键全量测试（单测 + E2E + 规范校验 + doctor 自检）
bash scripts/test-all.sh

# 环境自检（42 项）
bash scripts/doctor.sh
```

> Windows 下测试脚本请用 **Git Bash** 执行，PowerShell 里的 `bash` 会解析到 WSL 导致假失败。

### 项目结构

```
Lumina/
├── src/                  # Vue 3 前端（App.vue + components/ + 纯逻辑 *.ts）
├── src-tauri/src/        # Rust 后端（scanner / clip / ocr / face / jobs / archive ...）
├── migrations/           # SQLite 迁移脚本（0001–0011，单事务执行）
├── models/               # ONNX 模型（cn-clip / ppocr-v5 / face，不入 git）
├── specs/                # 规范文档集（29 模块 × 5 文档）
├── docs/                 # 技术方案 / 真机验收手册 / 发版指南
├── scripts/              # 测试、自检、模型下载、AI 资产同步
└── .ai/                  # AI 资产唯一源（skills / memory / prompts）
```

## 文档导航

| 文档 | 内容 |
|------|------|
| [AGENTS.md](./AGENTS.md) | 给 AI 工具的入口：规则与红线 |
| [STATUS.md](./STATUS.md) | 交接班看板：当前进度、下一步、验收标准 |
| [specs/README.md](./specs/README.md) | 规范集清单与状态机 |
| [docs/Lumina-技术评审与修订方案.md](./docs/Lumina-技术评审与修订方案.md) | 完整技术方案（14 章，含全表 DDL） |
| [docs/真机验收操作手册.md](./docs/真机验收操作手册.md) | 真机验收 4 批次执行入口 |
| [docs/发版与在线升级.md](./docs/发版与在线升级.md) | 发版流程与升级链验证 |
| [THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md) | 第三方组件致谢与许可证声明 |

## 三条最高优先级约束

1. **原图安全**：原图永不自动移动、重命名、删除；归档必须二次确认 + 记录 `archive_actions` + 可撤销。
2. **索引可抛弃**：索引只是衍生数据，删库后能从原图完全重建。
3. **许可证红线**：Copyleft 代码零拷贝；Lap / digiKam / Immich / PhotoPrism / Ente 只借鉴思路。

## 路线图

- ✅ 阶段 0–6：数据模型 → 扫描浏览 → 语义检索 → OCR → 人脸聚类 → 任务与稳定性 → 去重与归档（全部已验收，v0.1.5 已发版）
- ⬜ 阶段 7（可选增强）：智能相册 / 离线地图 / Qwen-VL / 加密索引导出

## 许可证

[MIT](./LICENSE) © 2026 jiangsuchenping
