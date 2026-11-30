# Lumina 技术评审与修订版方案

> 版本：v2.0（定稿版）
> 日期：2026-11-30
> 评审对象：《Lumina — 本地 AI 照片管理工具 · 方案汇总》
> 基线：v1.0 评审 → v2.0 按用户决策全面定稿
> 核心原则：**不 fork 任何开源项目，充分吸收各自最佳实践与最优代码，站在巨人的肩膀上做得更好。**
> 说明：本文技术现状均于 2026-11-30 联网核对，关键数据标注来源与版本。

---

## 0. 执行摘要

v1.0 提出的 6 个问题已全部按推荐方案定稿，并补充了对 8 个开源项目的最佳实践调研。相对 v1.0 有 5 处**实质性升级**：

| # | v1.0 建议 | v2.0 定稿 | 升级原因 |
|---|----------|----------|---------|
| 1 | 全 Rust + ONNX Runtime | 保持，但**直接复用经过验证的 Rust crate 组合** | Lap 已验证该栈，无需重新试错 |
| 2 | 向量检索先暴力扫描，预留切换 | **定稿为 USearch（Apache-2.0）**，暴力扫描仅作对照组 | 调研发现 USearch 单头文件、SIMD、支持 i8 量化、有 Rust 绑定；SIFT-100K 单核 10 万 QPS，召回率 0.92+ |
| 3 | CN-CLIP ViT-B/16「需自行导出 ONNX」 | **直接用现成 ONNX 模型**（视觉 330MB / 文本 391MB，512 维） | 已找到公开转换模型，PyTorch vs ONNX 余弦相似度 = 1.0 |
| 4 | 人脸聚类三段式（自研思路） | **定稿为 Immich 式增量 DBSCAN + digiKam 式 FIQA 质量预筛 + 人工锁定** | 两个项目已踩过坑，算法思路可直接借鉴 |
| 5 | OCR 用 PP-OCR | **定稿为 RapidOCR**（Apache-2.0 代码 + 模型，~20MB） | 比完整 PaddlePaddle 轻，推理用 ONNX Runtime，许可证干净 |
| 6 | fork Lap 评估 | **不 fork 任何项目**，改为「借鉴清单 + 许可证分级」 | 用户明确决策；用许可证分级表规避 Copyleft 风险 |

**一句话结论：** 用 Lap 的架构骨架、Immich 的聚类算法、digiKam 的质量筛选、USearch 的向量引擎、RapidOCR 的文字识别、libvips 的缩略图性能，拼出一个纯本地、中文优先、可抛弃的桌面照片管理工具。

---

## 1. 已定稿的 6 项设计前提

v1.0 第 10 章的 6 个待确认问题，按推荐方案全部定稿如下：

| # | 问题 | 定稿答案 | 影响 |
|---|------|---------|------|
| 1 | 开发路线 | **参考自研，不 fork 任何项目**；充分借鉴最佳实践，宽松许可证代码可直接使用 | 新增第 4 章许可证分级与借鉴清单 |
| 2 | 目标规模 | **10 万张照片为设计基准**，纯 CPU 可跑通；50 万张启用低内存模式；100 万张需量化 + 分批索引 | 性能目标按 10 万张验收 |
| 3 | 媒体类型 | **完整支持 JPEG/PNG/HEIC/RAW/视频/Live Photo**，复用 LibRaw + libheif + libjpeg-turbo + FFmpeg | 阶段 2 必须引入解码依赖 |
| 4 | 中文模型 | **CN-CLIP ViT-B/16 ONNX**（现成模型，512 维）；ViT-L/14 作为高精度可选 | 模型下载体积约 720MB（fp32），需提供 fp16 版本 |
| 5 | OCR 优先级 | **提前到阶段 4**（紧跟语义检索），因为中文截图搜文字是高频刚需 | 路线图重排 |
| 6 | 同步态度 | **MVP 不同步**；原图靠外部工具，索引每设备重建；V2 可选做「加密索引导出/导入」（借鉴 Ente） | ADR-004 增加 V2 路径 |

---

## 2. 原方案问题清单与处置状态

| # | 原问题 | 处置 | 落点 |
|---|--------|------|------|
| P0-1 | 进程边界未定义 | 已定稿：全 Rust + ONNX Runtime 单进程 | ADR-001 |
| P0-2 | 向量库未决策 | 已定稿：USearch（Apache-2.0），暴力扫描仅作对照 | ADR-002 |
| P0-3 | MVP 跳过数据模型 | 已修正：新增阶段 0/1，schema 定稿 | 第 6 章 + 第 10 章 |
| P1-1 | 人脸增量聚类缺失 | 已定稿：Immich 增量 DBSCAN + 人工锁定 | ADR-005 |
| P1-2 | 同步与定位冲突 | 已定稿：MVP 不同步索引，V2 加密导出导入 | ADR-004 |
| P1-3 | 「1 秒返回」不可验收 | 已修正：拆成 8 项可测指标 | 第 8 章 |
| P1-4 | 归档与原图不动矛盾 | 已定稿：独立 archive_actions 表 + 二次确认 + 撤销 | ADR-006 |
| P2-1 | Qwen-VL 硬件门槛 | 已修正：独立可选模块，不计入 MVP 基线 | 第 3.2 节 |
| P2-2 | 婴儿期识别过度承诺 | 已修正：降级为研究项，不写进 MVP 承诺 | 风险 R-06 |
| P2-3 | watchdog 与栈不一致 | 已修正：改用 Rust `notify` crate | 第 3.2 节 |

---

## 3. 关键架构决策（ADR）

### ADR-001：进程边界与主语言

- **状态**：已定稿
- **决策**：全 Rust + ONNX Runtime 单进程；Python 仅作为可选高级模块的独立进程，通过本地 IPC 通信。
- **理由**：Lap 已用该栈做到 10 万+ 照片，且完全离线、文件夹优先。单进程避免 Python 环境打包、依赖冲突等分发噩梦。
- **代价**：Rust 学习曲线较陡。缓解方式是大量复用成熟 crate（见第 4 章），不重复造轮子。

### ADR-002：向量检索方案（v2.0 升级）

- **状态**：已定稿（v1.0 的「暴力扫描」被 USearch 取代）
- **调研事实（2026-11-30）**：
  - **USearch**：Apache-2.0，单头文件 C++ HNSW，内置 SIMD 距离核，提供 Rust 绑定，支持 f16/i8 量化与 WASM。SIFT-100K 单核测试：10 万 QPS @ Recall 0.92；官方 SIFT-1M 测试 12 万 QPS @ Recall 0.98。
  - **FAISS**：MIT，但依赖重、量化调参复杂，桌面端不划算。
  - **sqlite-vec**：仍为 `v0.1.10-alpha.4`（pre-v1），官方提示 breaking changes。
  - **SQLite 官方 Vec1**：0.8 随 3.54.0 进主仓库，未 1.0，社区报告内存安全问题。
- **决策**：
  1. 定义 `VectorStore` trait，主实现为 **USearch**（内存索引 + 磁盘快照）。
  2. 暴力扫描保留为单元测试对照组和 1000 张以下小库的默认路径（避免索引文件开销）。
  3. `vec0` / `Vec1` 作为观察项，待 1.0 稳定后再评估。
- **理由**：USearch 的 Apache-2.0 许可证允许直接使用代码；单文件部署与 SQLite 契合；i8 量化可把 10 万张 512 维向量内存从 200MB 压到 50MB。
- **规模阈值**：< 1 万张用暴力；1 万~50 万用 USearch f32；> 30 万张用 i8 量化。

### ADR-003：不 fork，借鉴与代码复用

- **状态**：已定稿（用户决策）
- **决策**：不 fork 任何开源项目。按第 4 章许可证分级，宽松许可证组件可直接使用源码，Copyleft 项目只借鉴算法思路与架构设计。
- **差异化目标**（"做得更好"的具体含义）：
  1. **中文优先**：CN-CLIP + RapidOCR，中文查询效果优于默认多语言 CLIP（Immich 默认模型对中文无效是已知痛点）。
  2. **纯桌面单文件**：无服务端、无容器、无 PostgreSQL，SQLite 单文件即可迁移。
  3. **可抛弃性**：软件消失照片不丢，索引库可随时删除重建。
  4. **质量预筛**：引入 digiKam 的 FIQA 思路，避免模糊照片污染人物簇。
  5. **统一评分检索**：语义 + OCR + 人脸 + 标签四路结果加权融合，而非单一路径。

### ADR-004：跨设备同步边界

- **状态**：已定稿
- **决策**：MVP 不做同步。V2 可选实现「加密索引导出/导入」。
- **依据（新调研）**：Ente 证明了「索引端上生成、加密后同步」可行——其文档明确说明所有 ML 在设备端完成，索引加密后同步，服务端看不到明文。但 Ente 是 AGPL-3.0，只能借鉴思路。
- **推荐策略**：
  - 主路径：原图靠 Syncthing / Resilio / 网盘客户端同步，Lumina 不参与。
  - V2 增强：导出加密的索引包（含向量、人脸簇、标签），在另一台设备导入。避免重新索引数小时。
  - Ente 的实用建议也纳入：大库先在桌面端索引，再让索引同步到移动端（桌面更快）。

### ADR-005：人脸聚类策略（v2.0 升级）

- **状态**：已定稿
- **新调研事实**：
  - **Immich**：使用改进的 DBSCAN，核心点机制由「最小识别人脸数」控制。默认 3，官方建议大库（约 10 万资产）先设 20 建立高质量种子簇，再逐步降到 10、3，每档跑一次 Missing 模式。夜间作业处理未分配人脸。高维向量索引用 Top-K 近似代替范围查询以提升性能。
  - **digiKam 8.6+**：完整重写人脸框架，用 YuNet 检测 + SFace 特征，分类器改用 KNN + SVM 交叉验证集成（比纯余弦距离更准）。引入 FIQA（人脸图像质量评估）：FFT 检测模糊、卷积/高斯检测噪声，把低质量图片排除出训练集。流水线速度提升 25%~50%。
- **定稿方案（融合两者）**：
  1. **质量预筛**：检测后先算 FIQA 分数（模糊/噪声/过小），低于阈值的人脸不进入聚类（借鉴 digiKam）。
  2. **增量 DBSCAN**：核心点机制 + Top-K 近似邻域搜索（借鉴 Immich）。
  3. **分步调优**：新库首次索引用高阈值（如 15~20）建种子簇，完成后降到 3 跑 Missing 模式挂接低密度人脸。
  4. **人工锁定**：用户命名/合并/排除的簇打 `is_locked`，重整时绝不自动改动。
  5. **夜间补漏**：后台低优先级任务处理未分配人脸。
- **相似度阈值**：ArcFace 余弦 > 0.6 初始判定（Immich 默认 minScore 0.6），需用真实照片库校准。
- **已知短板**：双胞胎、妆发大变、婴儿期与成年期、艺术照/画作误检——保留人工修正入口，不写入 MVP 承诺。

### ADR-006：原图处理原则

- **状态**：已定稿
- **决策**：原图永不自动移动、重命名、删除。所有归档操作记录 `archive_actions`，含操作前后路径，支持整批撤销。执行前必须二次确认。
- **理由**：用户手动整理会打乱路径映射；卸载软件不应影响原图。这是「可抛弃性」的核心。

### ADR-007：OCR 引擎

- **状态**：已定稿（v1.0 未单列）
- **调研事实**：RapidOCR 是 PP-OCR 模型的 ONNX 轻量封装，代码 Apache-2.0，模型权重 Apache-2.0（含 PP-OCRv3/v4/v5/v6），约 20MB，中文识别强，CPU 可跑。注意：字典（dict_url）与字体资源不在 Apache 覆盖范围内，需单独核对。
- **决策**：主力 OCR 用 RapidOCR + PP-OCRv5 mobile；表格/版面分析作为远期可选（PP-StructureV3）。
- **安全要求**：模型文件加载前校验 SHA256，防止本地文件被替换（借鉴_dump 中的实际做法）。

### ADR-008：缩略图与解码

- **状态**：已定稿
- **调研事实**：libvips 内存优势显著（45MP 图像：0.5s / 52MB，对比 GD 5.9s / 1420MB、Imagick 4.1s / 1180MB）。关键是善用 shrink-on-load，避免全尺寸解码。
- **决策**：libvips 作为主缩略图引擎；libjpeg-turbo 用于 JPEG 快路径；RAW 用 LibRaw；HEIC 用 libheif；视频用 FFmpeg（仅解码，注意其许可证组合）。

---

## 4. 最佳实践借鉴清单（v2.0 新增核心章节）

### 4.1 许可证分级红线

这是「站在巨人肩膀上」的法律边界。**Copyleft 项目只借鉴思路，绝不拷贝代码。**

| 类别 | 项目 | 许可证 | 代码可否直接用 | 说明 |
|------|------|--------|--------------|------|
| 宽松 | USearch | Apache-2.0 | **可以** | 保留 LICENSE 与 NOTICE 即可 |
| 宽松 | img_hash / imagehash-rs | Apache-2.0 / MIT | **可以** | 感知哈希，选 MIT/Apache 双许可版本 |
| 宽松 | fast-dhash | MIT | **可以** | 多线程 dHash，不缩放不转换，单次遍历 |
| 宽松 | RapidOCR | Apache-2.0 | **可以** | 代码与模型权重均可；字典/字体需单独核对 |
| 宽松 | PaddleOCR / PP-OCR | Apache-2.0 | **可以** | 模型权重同样 Apache-2.0 |
| 宽松 | Chinese-CLIP | Apache-2.0 | **可以** | 模型权重可用；ONNX 转换版需看具体仓库声明 |
| 宽松 | ONNX Runtime | MIT | **可以** | 推理引擎 |
| 宽松 | notify / rusqlite / ort | MIT 或 Apache-2.0 | **可以** | Rust 生态基础件 |
| 弱 Copyleft | libvips | LGPL-2.1+ | **动态链接可以** | 静态链接需注意衍生作品条款 |
| 弱 Copyleft | LibRaw / libheif | LGPL-2.1+ | 动态链接可以 | RAW/HEIC 解码 |
| 复杂 | FFmpeg | LGPL 或 GPL（取决于编解码器） | 视构建而定 | 仅用解码、动态链接、不启用 GPL 编码器可保持 LGPL |
| 强 Copyleft | **Lap** | GPL-3.0 | **不可用** | 只借鉴架构与功能组合 |
| 强 Copyleft | **digiKam** | GPL-2.0-or-later | **不可用** | 只借鉴 FIQA 与分类器思路 |
| 强 Copyleft | **Immich** | AGPL-3.0 | **不可用** | 只借鉴增量 DBSCAN 与调优流程 |
| 强 Copyleft | **PhotoPrism** | AGPL-3.0 | **不可用** | 只借鉴标签体系与筛选维度 |
| 强 Copyleft | **Ente** | AGPL-3.0 | **不可用** | 只借鉴加密索引同步思路 |
| 强 Copyleft | imgdd | GPL-3.0-or-later | **不可用** | 感知哈希改用 img_hash 或 fast-dhash |

> 合规提示：即使代码可用，也必须在项目中保留原始 LICENSE / NOTICE 并在致谢文档中列明来源。若未来有商业化计划，AGPL/GPL 项目连「借鉴思路」都应留存设计记忆（design memory）证据，避免被认定为实质性复制。

### 4.2 逐项借鉴清单

| 能力 | 最佳来源 | 借鉴内容 | 可用性 | Lumina 实现 |
|------|---------|---------|--------|------------|
| 架构骨架 | Lap | Tauri+Rust+Vue+SQLite 单进程、文件夹优先零导入、XMP sidecar 写回、10 万+ 库 | 思路（GPL-3.0） | 自己的 Rust 工程，同样分层 |
| 语义检索 | Chinese-CLIP / felixdu ONNX | 现成 ViT-B/16 ONNX（视觉 330MB + 文本 391MB，512 维，opset 18） | **代码/模型可用**（Apache-2.0） | 直接下载 ONNX，BertTokenizerFast max_length=52 |
| 向量引擎 | USearch | 单文件 HNSW、SIMD、i8 量化、Rust 绑定、磁盘快照 | **代码可用**（Apache-2.0） | `VectorStore` trait 主实现 |
| 人脸检测 | InsightFace / YuNet+SFace | 检测-识别两阶段流水线，RGB 输入优化 | 模型需核对 | ONNX Runtime 进程内推理 |
| 人脸聚类 | Immich | 增量 DBSCAN、核心点机制、分步阈值调优、夜间补漏、Top-K 代替范围查询 | 思路（AGPL-3.0） | 自研 Rust 实现，AI 辅助生成 |
| 人脸质量 | digiKam | FIQA：FFT 模糊检测 + 卷积/高斯噪声检测，低质样本不入训练集 | 思路（GPL-2.0） | 检测阶段加 quality 评分与过滤 |
| 人脸分类 | digiKam | KNN+SVM 交叉验证集成分类器，比纯余弦更准 | 思路（GPL-2.0） | 作为第二阶段增强，MVP 先用余弦 |
| OCR | RapidOCR + PP-OCRv5 | ONNX 轻量封装、~20MB、中文强、SHA256 校验 | **代码/模型可用**（Apache-2.0） | 直接用其 ONNX 模型 |
| 缩略图 | libvips + libjpeg-turbo | shrink-on-load、低内存批量处理 | 代码可用（LGPL） | Rust 绑定或 CLI 调用 |
| 感知哈希 | img_hash / fast-dhash | aHash/dHash/pHash，Hamming 距离去重 | **代码可用**（Apache/MIT） | 阶段 6 连拍去重 |
| 元数据 | exiftool-rs / exif crate | EXIF/IPTC/XMP 读取与 sidecar 写回 | 代码可用 | 阶段 2 |
| 文件监听 | notify crate | 跨平台增量监听 | 代码可用（MIT/Apache） | 阶段 2 |
| 地图 | Leaflet | 交互地图 + 年份尺导航 | 代码可用（BSD-2） | 阶段 8；默认离线瓦片 |
| 加密同步 | Ente | ML 端上运行、索引加密后同步、桌面先索引再同步移动端 | 思路（AGPL-3.0） | V2 加密索引导出/导入 |
| 标签体系 | PhotoPrism | 相机/镜头/日期/国家/主色/标签多维筛选 | 思路（AGPL-3.0） | 高级筛选面板 |
| 虚拟滚动 | Immich | 年份尺拖动、大库虚拟列表 | 思路（AGPL-3.0） | 阶段 2 UI |

### 4.3 关键坑位（从别人的失败里学）

| 坑 | 来源证据 | Lumina 规避措施 |
|----|---------|----------------|
| 默认 CLIP 模型对中文无效 | Immich 用户需手动换多语言模型并重跑索引，安装过程不提醒 | 默认 CN-CLIP，首启即中文可用 |
| 增量 DBSCAN 在分批导入时聚类次优 | Immich 官方文档承认：若导入太慢或处理快于上传，结果次优；需夜间作业补漏 | 分步阈值调优 + 夜间补漏任务 |
| OpenCL/GPU 驱动不全导致崩溃 | digiKam 8.7 专门加了关闭 OpenCL 的开关和自检 | 默认纯 CPU；GPU 加速需显式开启 + 自检 |
| 人脸误检（画作、雕像） | digiKam 8.6 移除 SSD/YOLO/OpenFace，改用 YuNet 降低误报 | FIQA 质量过滤 + 用户排除入口 |
| 模型升级导致向量全失效 | 行业通病 | `model_version` 字段，新旧向量并存直到重建完成 |
| 向量库 API 破坏性变更 | sqlite-vec pre-v1 | `VectorStore` trait 抽象，USearch 为主实现 |
| 把软件当备份 | Immich README 顶部警告 3-2-1 备份原则 | UI 明确提示：Lumina 不是备份工具 |

---

## 5. 修订后的架构

```
┌────────────────────────────────────────────────────────────┐
│ 应用层        Tauri 2 + Vue 3 + Vite + Tailwind            │
│               搜索 / 时间线 / 人物 / 任务中心 / 归档预览     │
├────────────────────────────────────────────────────────────┤
│ 应用服务层    Rust Core（单进程）                           │
│   搜索编排 │ 扫描调度 │ 归档服务 │ 任务队列 │ 设置管理      │
├────────────────────────────────────────────────────────────┤
│ 索引存储层    SQLite（WAL）                                 │
│   元数据 │ FTS5 │ 向量BLOB │ 人脸/簇 │ 感知哈希 │ 任务表      │
│   VectorStore trait ── USearch（f32/i8 量化 + 磁盘快照）    │
├────────────────────────────────────────────────────────────┤
│ AI 推理层     ONNX Runtime（进程内，默认 CPU）              │
│   CN-CLIP ViT-B/16（现成 ONNX）│ InsightFace │ RapidOCR     │
│   模型版本注册表 + SHA256 校验 + 显式 GPU 开关              │
├────────────────────────────────────────────────────────────┤
│ 扫描预处理层  notify（监听）│ libvips 缩略图 │ 感知哈希      │
│   LibRaw / libheif / libjpeg-turbo / FFmpeg（解码）          │
│   EXIF/IPTC/XMP（exiftool-rs / exif crate）                 │
├────────────────────────────────────────────────────────────┤
│ 可插拔扩展    独立进程（可选，IPC）                         │
│   Qwen-VL 描述 / 复杂推理查询 / 表格版面分析                 │
└────────────────────────────────────────────────────────────┘
```

---

## 6. 数据模型（v2.0 更新）

### 6.1 设计原则

1. `photos.id`（ULID）稳定；`content_hash` 是文件身份；路径只是当前位置。
2. 所有衍生数据带 `model_version`，换模型即失效旧向量。
3. 索引是纯衍生数据，删库可完全重建，原图永远不受影响。
4. 人工修正优先：`is_locked` / `source='user'` 保护算法结果。
5. **v2.0 新增**：人脸质量分、感知哈希表、模型下载状态、加密索引导出记录。

### 6.2 核心表结构（SQLite DDL，已实测执行通过）

```sql
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE scan_roots (
    id              TEXT PRIMARY KEY,
    path            TEXT NOT NULL UNIQUE,
    recursive       INTEGER NOT NULL DEFAULT 1,
    enabled         INTEGER NOT NULL DEFAULT 1,
    last_scan_at    TEXT,
    created_at      TEXT NOT NULL
);

CREATE TABLE photos (
    id              TEXT PRIMARY KEY,
    content_hash    TEXT NOT NULL UNIQUE,
    display_name    TEXT,
    width           INTEGER,
    height          INTEGER,
    duration_ms     INTEGER,
    taken_at        TEXT,
    tz_offset       TEXT,
    latitude        REAL,
    longitude       REAL,
    orientation     INTEGER DEFAULT 1,
    primary_file_id TEXT,
    is_favorite     INTEGER DEFAULT 0,
    rating          INTEGER DEFAULT 0,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);
CREATE INDEX idx_photos_taken_at ON photos(taken_at);
CREATE INDEX idx_photos_hash ON photos(content_hash);

CREATE TABLE files (
    id              TEXT PRIMARY KEY,
    photo_id        TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    path            TEXT NOT NULL UNIQUE,
    size_bytes      INTEGER NOT NULL,
    mtime           TEXT NOT NULL,
    file_type       TEXT NOT NULL,
    role            TEXT DEFAULT 'primary',
    is_missing      INTEGER DEFAULT 0,
    indexed_at      TEXT
);
CREATE INDEX idx_files_photo ON files(photo_id);

CREATE TABLE metadata (
    photo_id        TEXT PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    exif_json       TEXT,
    iptc_json       TEXT,
    xmp_json        TEXT,
    camera_make     TEXT,
    camera_model    TEXT,
    lens_model      TEXT,
    aperture        REAL,
    shutter         TEXT,
    iso             INTEGER,
    focal_length    REAL
);

CREATE TABLE thumbnails (
    photo_id        TEXT PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    size            TEXT NOT NULL,
    path            TEXT NOT NULL,
    generated_at    TEXT NOT NULL
);

-- 语义向量：与模型版本强绑定
CREATE TABLE embeddings (
    photo_id        TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    model_version   TEXT NOT NULL,
    dim             INTEGER NOT NULL,
    vector          BLOB NOT NULL,
    quantized_i8    BLOB,
    normalized      INTEGER NOT NULL DEFAULT 1,
    created_at      TEXT NOT NULL,
    PRIMARY KEY (photo_id, model_version)
);
CREATE INDEX idx_embeddings_model ON embeddings(model_version);

-- 人脸检测记录（v2.0 增加 FIQA 质量字段、聚类轮次）
CREATE TABLE faces (
    id              TEXT PRIMARY KEY,
    photo_id        TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    bbox_x          REAL NOT NULL,
    bbox_y          REAL NOT NULL,
    bbox_w          REAL NOT NULL,
    bbox_h          REAL NOT NULL,
    quality         REAL,
    blur_score      REAL,
    noise_score     REAL,
    model_version   TEXT NOT NULL,
    vector          BLOB NOT NULL,
    is_excluded     INTEGER DEFAULT 0,
    assigned_round  INTEGER DEFAULT 0,
    created_at      TEXT NOT NULL
);
CREATE INDEX idx_faces_photo ON faces(photo_id);
CREATE INDEX idx_faces_model ON faces(model_version);

CREATE TABLE persons (
    id              TEXT PRIMARY KEY,
    display_name    TEXT,
    is_locked       INTEGER DEFAULT 0,
    is_hidden       INTEGER DEFAULT 0,
    centroids       BLOB,
    cover_photo_id  TEXT REFERENCES photos(id) ON DELETE SET NULL,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);

CREATE TABLE face_person (
    face_id         TEXT NOT NULL REFERENCES faces(id) ON DELETE CASCADE,
    person_id       TEXT NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
    confidence      REAL,
    source          TEXT NOT NULL,
    assigned_at     TEXT NOT NULL,
    PRIMARY KEY (face_id, person_id)
);
CREATE INDEX idx_faceperson_person ON face_person(person_id);

-- 感知哈希（v2.0 新增：连拍去重/相似图）
CREATE TABLE image_hashes (
    photo_id        TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    algorithm       TEXT NOT NULL,
    hash            BLOB NOT NULL,
    created_at      TEXT NOT NULL,
    PRIMARY KEY (photo_id, algorithm)
);

-- OCR：FTS5 外部内容表
CREATE TABLE ocr_docs (
    photo_id        TEXT PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    text            TEXT NOT NULL,
    engine_version  TEXT NOT NULL,
    created_at      TEXT NOT NULL
);
CREATE VIRTUAL TABLE ocr_fts USING fts5(
    text,
    content='ocr_docs',
    content_rowid='rowid',
    tokenize='unicode61'
);

CREATE TABLE tags (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL UNIQUE,
    kind            TEXT DEFAULT 'auto',
    source          TEXT,
    confidence      REAL
);
CREATE TABLE photo_tags (
    photo_id        TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    tag_id          TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    confidence      REAL,
    source          TEXT,
    PRIMARY KEY (photo_id, tag_id)
);

CREATE TABLE albums (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    rule_json       TEXT NOT NULL,
    is_smart        INTEGER DEFAULT 1,
    created_at      TEXT NOT NULL
);

CREATE TABLE archive_actions (
    id              TEXT PRIMARY KEY,
    photo_id        TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    from_path       TEXT NOT NULL,
    to_path         TEXT NOT NULL,
    rule_id         TEXT,
    executed_at     TEXT NOT NULL,
    undone_at       TEXT,
    is_batch        TEXT
);

CREATE TABLE scan_state (
    root_id         TEXT PRIMARY KEY REFERENCES scan_roots(id) ON DELETE CASCADE,
    last_path       TEXT,
    last_mtime      TEXT,
    pending_count   INTEGER DEFAULT 0,
    updated_at      TEXT NOT NULL
);

CREATE TABLE jobs (
    id              TEXT PRIMARY KEY,
    kind            TEXT NOT NULL,
    photo_id        TEXT REFERENCES photos(id) ON DELETE CASCADE,
    payload_json    TEXT,
    priority        INTEGER NOT NULL DEFAULT 5,
    status          TEXT NOT NULL DEFAULT 'pending',
    attempts        INTEGER DEFAULT 0,
    error_msg       TEXT,
    created_at      TEXT NOT NULL,
    started_at      TEXT,
    finished_at     TEXT
);
CREATE INDEX idx_jobs_status_priority ON jobs(status, priority, created_at);

CREATE TABLE model_registry (
    model_version   TEXT PRIMARY KEY,
    kind            TEXT NOT NULL,
    file_hash       TEXT NOT NULL,
    dim             INTEGER,
    is_active       INTEGER DEFAULT 0,
    download_url    TEXT,
    download_state  TEXT DEFAULT 'not_downloaded',
    installed_at    TEXT NOT NULL
);

-- v2.0 新增：加密索引导出/导入记录（V2 功能预留）
CREATE TABLE index_exports (
    id              TEXT PRIMARY KEY,
    kind            TEXT NOT NULL,
    file_path       TEXT NOT NULL,
    photo_count     INTEGER,
    created_at      TEXT NOT NULL,
    imported_at     TEXT
);

CREATE TABLE settings (
    key             TEXT PRIMARY KEY,
    value_json      TEXT NOT NULL
);
```

### 6.3 关键查询模式

| 查询 | 索引/结构 | 说明 |
|------|----------|------|
| 语义搜索 | USearch 内存索引 | 按激活 model_version 建索引 |
| 文字搜索 | FTS5 + 文件名 LIKE | 合并加权排序 |
| 相似图/去重 | image_hashes Hamming 距离 | 精确去重走 content_hash |
| 人物筛选 | `idx_faceperson_person` | 人物相册 |
| 时间浏览 | `idx_photos_taken_at` | 年份尺 |
| 待处理任务 | `idx_jobs_status_priority` | 调度 |

---

## 7. 关键流程设计

### 7.1 语义检索

1. 中文输入 → CN-CLIP 文本编码器（ONNX，BertTokenizerFast，max_length=52）→ L2 归一化 512 维向量。
2. USearch 索引 Top-K 检索（默认 K=50）。
3. 若有关键词，FTS5 结果用 RRF（倒数排名融合）合并。
4. 查元数据组装结果；全程无网络。

### 7.2 人脸聚类（Immich + digiKam 融合版）

1. **检测**：预览图 → InsightFace 检测 → 边界框 + 分数。
2. **质量预筛**：FIQA（FFT 模糊 + 噪声检测），低质人脸不入库（借鉴 digiKam）。
3. **特征提取**：对齐人脸 → ArcFace 512 维向量（ONNX）。
4. **分步聚类**：
   - 首轮：高阈值（minFaces=15~20）建立高质量种子簇；
   - 次轮：降到 10 跑一次 Missing 模式；
   - 末轮：降到 3 挂接低密度人脸，孤立者入「待确认区」。
5. **人工锁定**：命名/合并/排除后 `is_locked=1`，后续重整不动。
6. **夜间补漏**：低优先级任务处理未分配人脸（借鉴 Immich）。

### 7.3 增量扫描

notify 事件 + 启动比对 → content_hash → 新文件投递任务 → 修改文件失效旧向量 → 移动改名只更新路径 → 删除标记 `is_missing`（30 天恢复窗口）。

### 7.4 归档（可撤销）

规则定义 → 预览影响文件与目标路径 → **二次确认** → 执行并记录 `archive_actions` → 支持整批撤销 → 撤销后更新路径但不重新索引。

---

## 8. 性能目标与验收标准

| 场景 | 指标 | 测试条件 | 目标值 |
|------|------|---------|--------|
| 语义检索（端到端） | P95 延迟 | 10 万张、32G 内存、纯 CPU | ≤ 1.5 s |
| 向量纯计算 | 单次耗时 | 10 万 × 512 维 USearch | ≤ 100 ms |
| 文本编码 | 单次耗时 | CN-CLIP ViT-B/16 ONNX CPU | ≤ 300 ms |
| 全文搜索 | P95 延迟 | 10 万条 OCR 文档 | ≤ 300 ms |
| 首次全量索引 | 总耗时 | 1 万张、纯 CPU 全链路 | ≤ 4 h |
| 增量单图索引 | 平均耗时 | 单张 2000×1500 JPEG | ≤ 3 s |
| 缩略图浏览 | 滚动帧率 | 10 万张库、网格视图 | ≥ 30 fps |
| 内存占用 | 峰值 RSS | 10 万张索引完成后（i8 量化） | ≤ 1.5 GB |

**硬件基线**：32G 内存笔记本纯 CPU 跑通全流程；Qwen-VL 增强、4K 视频、50 万+ 库不在此基线内。

---

## 9. 风险清单

| ID | 风险 | 等级 | 缓解措施 |
|----|------|------|---------|
| R-01 | Rust 开发效率低于预期 | 高 | 大量复用成熟 crate（第 4 章）；核心模块可用 AI 辅助生成后人工审查 |
| R-02 | USearch API 或版本变更 | 低 | `VectorStore` trait 抽象；锁定版本 |
| R-03 | 人脸聚类漂移 | 高 | 分步阈值调优 + 夜间补漏 + 人工锁定 |
| R-04 | 模型升级导致全量重建 | 高 | `model_version` 字段；新旧向量并存直到重建完成 |
| R-05 | 中文 OCR 在图表截图上失败 | 中 | 不承诺 100%；提供手动标注；FTS5 兜底文件名 |
| R-06 | 婴儿期与成年期识别失败 | 高 | 列为研究项；手动合并；不写进 MVP 承诺 |
| R-07 | 双胞胎 / 妆发大变误判 | 中 | 人工修正入口 + 置信度显示 |
| R-08 | RAW/HEIC/Live Photo 解码坑 | 中 | 复用 LibRaw/libheif 方案；准备测试样本集 |
| R-09 | 文件被外部移动导致索引失效 | 中 | content_hash + is_missing 30 天恢复窗口 |
| R-10 | 隐私承诺被打破 | 高 | 所有联网显式授权；默认离线瓦片；崩溃日志不含路径 |
| R-11 | **许可证合规风险** | 高 | 严格执行第 4.1 节分级；Copyleft 项目只借鉴思路；保留设计记忆证据 |
| R-12 | 大库内存暴涨 | 中 | i8 量化（200MB→50MB）；分块扫描 |
| R-13 | FFmpeg 许可证传递 | 中 | 仅解码、动态链接、不启用 GPL 编码器 |
| R-14 | AI 生成代码的版权/质量 | 中 | 所有 AI 辅助生成的代码必须人工审查 + 运行测试 |

---

## 10. 修订后的 MVP 路线图

| 阶段 | 目标 | 交付物 | 验收标准 |
|------|------|--------|---------|
| 0. 数据模型 | 把 schema 定死 | 第 6 章 DDL + 迁移脚本 + 单测 | SQL 全部执行通过 |
| 1. 扫描与浏览 | 出雏形 | 目录扫描 + EXIF + libvips 缩略图 + 网格 + 时间线 | 1 万张扫描正确；≥30fps |
| 2. 语义检索 | 最出效果 | CN-CLIP ONNX + USearch + 搜索 UI | 中文 Top-10 命中率 ≥ 70% |
| 3. OCR 检索 | 中文刚需（已提前） | RapidOCR + FTS5 + 高亮 | 中文印刷体截图可检索 |
| 4. 人脸聚类 | 人物相册 | FIQA + 增量 DBSCAN + 分步调优 + 人工修正 | 1000 张人像样本可用且误判可修正 |
| 5. 任务与稳定性 | 可长期使用 | 任务队列 + 断点续跑 + WAL 恢复 | 强制杀进程后重启可恢复 |
| 6. 去重与归档 | 文件整理 | 感知哈希去重 + 规则归档 + 二次确认 + 撤销 | 归档/撤销后索引一致 |
| 7. 可选增强 | 差异化 | 智能相册 / 离线地图 / Qwen-VL / 加密索引导出 | 独立模块，不影响主流程 |

**相对 v1.0 的变化**：阶段 0 路线决策已消失（已定稿）；OCR 提前到阶段 3；去重独立成阶段 6；新增加密索引导出到阶段 7。

---

## 11. 参考项目对比

| 项目 | 技术栈 | 许可证 | 对 Lumina 的价值 |
|------|--------|--------|----------------|
| Lap | Tauri+Rust+Vue+SQLite+ONNX | GPL-3.0 | 架构骨架、文件夹优先、10 万+ 库验证（思路） |
| Immich | NestJS+Flutter+PostgreSQL+ML 服务 | AGPL-3.0 | 增量 DBSCAN、分步调优、虚拟滚动（思路） |
| digiKam | C++/Qt+OpenCV | GPL-2.0+ | FIQA 质量预筛、KNN+SVM 分类器（思路） |
| PhotoPrism | Go+TensorFlow | AGPL-3.0 | 标签体系、多维筛选（思路） |
| Ente | 端上 ML + E2E 加密 | AGPL-3.0 | 加密索引同步、桌面先索引策略（思路） |
| Chinese-CLIP | PyTorch→ONNX | Apache-2.0 | **现成中文 CLIP ONNX 模型（直接可用）** |
| USearch | C++ HNSW + Rust 绑定 | Apache-2.0 | **向量引擎（直接可用）** |
| RapidOCR | ONNX 封装 PP-OCR | Apache-2.0 | **OCR 引擎与模型（直接可用）** |

---

## 附录：核对来源（2026-11-30）

- Lap：https://github.com/julyx10/lap ——架构、功能、10 万+ 规模、GPL-3.0、v0.4.x
- sqlite-vec：https://github.com/asg017/sqlite-vec —— v0.1.10-alpha.4，pre-v1
- SQLite Vec1：https://www.sqlite.org/forum/info/05739661f1243a4d —— 0.8 随 3.54.0，未 1.0
- USearch：https://github.com/unum-cloud/usearch 、 https://whichdb.com/compare/hnswlib-vs-usearch —— Apache-2.0、SIMD、量化、多语言绑定
- USearch 基准：https://www.phoronix.com/forums/...1664103 —— SIFT-100K 单核 100K QPS @ Recall 0.92
- Chinese-CLIP：https://github.com/OFA-Sys/Chinese-CLIP —— Apache-2.0、模型列表、MUGE R@10 84.4%
- CN-CLIP ONNX 模型：https://huggingface.co/felixdu/chinese-clip-vit-base-patch16-onnx —— 视觉 330MB / 文本 391MB，opset 18，512 维，余弦相似度 1.0
- CN-CLIP 官方部署：https://github.com/OFA-Sys/Chinese-CLIP/blob/master/deployment_En.md —— ONNX 4.92ms vs PyTorch 11.12ms（T4）
- Immich 人脸识别：https://docs.v3.1.0.archive.immich.app/features/facial-recognition —— 增量 DBSCAN、核心点、夜间作业、分步调优
- digiKam 8.6/8.7：https://digikam.org/news/2025-03-15-8.6.0_release_announcement 、 https://digikam.org/news/2025-06-30-8.7.0_release_announcement —— YuNet+SFace、KNN+SVM、FIQA、25%-50% 提速
- PhotoPrism：https://selfhostedworld.com/software/photoprism —— AGPL-3.0、Open Core、Go+TensorFlow
- Ente ML：https://ente.io/help/photos/features/search-and-discovery/machine-learning —— 端上 ML、加密索引同步、桌面先索引
- RapidOCR 许可：https://rapidai.github.io/RapidOCRDocs/latest/model_licenses/ —— 代码与模型 Apache-2.0，字典/字体除外
- OCR 对比：https://paddleocr.dev/compare —— PP-OCRv6、RapidOCR、许可证对照
- 感知哈希库：https://github.com/takebayashi/imagehash-rs （Apache-2.0）、 https://lib.rs/crates/fast-dhash （MIT）、 https://git.tdem.in/qarmin/img_hash （Apache/MIT）
- libvips 性能：https://github.com/libvips/libvips/discussions/4710 —— 45MP 0.5s/52MB
