---
name: lumina-arch
description: Lumina 本地 AI 照片管理工具的架构与合规规范。当编写或审查本项目 Rust/Tauri/Vue 代码、设计或修改 SQLite schema、引入第三方依赖或 AI 模型、实现向量检索/人脸聚类/OCR/扫描/归档时必须使用。包含 8 条已定稿 ADR、许可证分级红线、schema 变更规范与代码审查清单。
---

# Lumina 架构与合规规范

> **维护提示**：本文件是 `.ai/skills/` 中的源文件，由 `scripts/sync-ai-assets.ps1` 分发到 `.workbuddy/skills/`、`.claude/skills/`、`.agents/skills/`。
> 要修改规范请改本文件，然后重新运行同步脚本并**重开 AI 会话**；直接改分发目录会在下次同步时被覆盖。
> 如果当前工具不支持技能自动发现，请手动读取本文件并在任务匹配时遵循。

> 本文件是 `docs/Lumina-技术评审与修订方案.md`（v2.0）的可执行摘要。
> 两者冲突时以方案文档为准；修改本文件必须同步更新方案文档。
> 权威来源中的技术数据均于 2026-11-30 联网核对。

## 0. 不可违反的红线

1. **原图永不自动移动、重命名、删除**（ADR-006）。归档必须二次确认 + 记录 `archive_actions` + 可整批撤销。
2. **索引是可抛弃的衍生数据**。删掉索引库后必须能从原图完整重建，原图永远不受影响。
3. **所有联网行为显式授权**。默认离线，崩溃日志不含用户路径（R-10）。
4. **Copyleft 项目只借鉴思路，绝不拷贝代码**（R-11，见第 3 节）。
5. **启用隐私功能或删除数据必须二次确认**，取消视为未确认。
6. 密钥、API key 不进代码仓库；只存个人 IMA 知识库。
7. AI 辅助生成的代码必须人工审查并实际运行测试，不得直接提交。

## 1. 项目定位

本地运行的智能照片管理工具：自动识别 + 自动归档 + 强搜索。不依赖云端，中文优先。

- 设计基准：**10 万张照片**，纯 CPU 跑通；50 万启用低内存模式；100 万需量化 + 分批索引。
- 媒体类型：JPEG/PNG/HEIC/RAW/视频/Live Photo 全支持。
- 开发路线：**参考自研，不 fork 任何开源项目**；宽松许可证代码可直接使用。
- 硬件基线：32G 内存笔记本纯 CPU；Qwen-VL、4K 视频、50 万+ 库不在此基线内。

## 2. 八条架构决策（ADR）

### ADR-001 进程边界与主语言
全 Rust + ONNX Runtime 单进程；Python 仅作为可选高级模块的独立进程，通过本地 IPC 通信。
理由：Lap 已用该栈做到 10 万+ 照片，避免 Python 打包分发问题。代价：Rust 学习曲线，靠复用成熟 crate 缓解。

### ADR-002 向量检索
定义 `VectorStore` trait，主实现 **USearch**（Apache-2.0，单文件 HNSW + SIMD + i8 量化 + 磁盘快照）。
- `< 1 万张`：暴力扫描（小库默认，避免索引文件开销，同时作为单测对照组）
- `1 万 ~ 30 万张`：USearch f32
- `> 30 万张`：USearch i8 量化（内存 200MB → 50MB）
- `sqlite-vec`（仍 pre-v1）、SQLite Vec1（0.8，未 1.0）仅作观察项，不进主线。

### ADR-003 不 fork，借鉴与代码复用
不 fork 任何项目。按第 3 节许可证分级：宽松许可证组件可直接使用源码，Copyleft 只借鉴算法思路与架构设计。
差异化目标：中文优先（CN-CLIP + RapidOCR）、纯桌面单文件、可抛弃性、FIQA 质量预筛、语义+OCR+人脸+标签四路加权融合。

### ADR-004 跨设备同步边界
MVP 不做同步。原图靠 Syncthing / Resilio / 网盘客户端同步，Lumina 不参与。
V2 可选：导出加密索引包（含向量、人脸簇、标签）在另一设备导入，避免重复索引数小时。Ente 是 AGPL-3.0，只借鉴思路。

### ADR-005 人脸聚类
融合 Immich 增量 DBSCAN + digiKam FIQA 质量预筛 + 人工锁定：
1. **质量预筛**：检测后算 FIQA 分数（清晰度 + 噪声 + 过小），低质人脸不进入聚类。
2. **增量 DBSCAN**：核心点机制 + Top-K 近似邻域搜索（不用范围查询）。
3. **分步调优**：首轮高阈值（minFaces 15~20）建种子簇 → 降到 10 跑 Missing → 降到 3 挂接低密度人脸。
4. **人工锁定**：命名/合并/排除后 `is_locked=1`，重整时绝不自动改动。
5. **夜间补漏**：低优先级后台任务处理未分配人脸。
双胞胎、妆发大变、婴儿期、艺术照/画作误检保留人工修正入口，**不写进 MVP 承诺**。

**阶段 4 落地结论（2026-12-01 实测，模型 YuNet + SFace）**：
- **模型选型**：用 `opencv/opencv_zoo` 的 **YuNet（检测）+ SFace（识别）**，Apache-2.0、**权重可商用**。
  **排除 InsightFace**：其 SCRFD/ArcFace 预训练权重带非商业限制，与「宽松许可证可直接使用」红线冲突。SFace 特征 128 维（非 ArcFace 的 512 维），官方「同一人」余弦阈值 **0.363**。
- **聚类阈值 0.42**（高于官方 0.363）：官方阈值判"是不是同一个人"，聚类要求更严（避免把不同人并到一起）。实测同一人余弦 **0.72~0.96**、异人 **0.01~0.25**，0.42 落在安全区。
- **不引入任何新 crate**：`rusty_scrfd`/`rustface`/`insight-face-rs`/`face_id` 均需 C++/OpenCV 构建链或与本项目 ort 版本冲突。YuNet 的 12 个输出张量解码、ArcFace 五点相似变换对齐自行实现（依据 OpenCV 官方 `face_detect.cpp`/`face_recognize.cpp`，算法与数学公式的独立实现）。
- **隐私红线落地**：人脸识别**默认关闭**；**启用与停用都要应用内二次确认**（停用会清空 `faces`/`persons`/`face_person` 全部数据，属数据丢失操作）；服务端 `set_face_enabled(enabled, confirm)` 强制 `confirm=true` 兜底，前端漏弹窗也不会误开/误删。特征向量与坐标绝不写日志。

**工程铁律（人脸/多模态模型通用，从阶段 4 血泪教训提炼）**：
- **模型 I/O 规格必须实测，不许猜**：用探针直接读 ONNX 的输入名/shape/dtype 与输出张量数量与形状。YuNet 输入固定 640×640、输出展平为 `[1,N,C]`，与直觉差别很大。
- **预处理值域必须实证，不许照搬默认值**：opencv_zoo 的 YuNet/SFace 输入值域是 **[0,255]**，与 OpenCV `blobFromImage` 默认 `scale=1/255` 相反。值域错了**不报错**，YuNet 是"检测不到人脸"、SFace 是"异人余弦虚高到 0.93"。定位法：写扫描器穷举「预处理 × 缩放」组合，看中间分数分布。
- **关键点顺序必须目视验证**：导出对齐图人工看，并做数值对照（缩放系数是否合理）。扫描器的"相似度更低"可能是伪信号。
- **聚类/匹配类代码要有可运行的 ground truth**：用真实照片 + 真实模型跑出区分度数据（同人 vs 异人分布），阈值必须落在两组分布之间，而不是照抄论文。
- **"判定结论"要落库，不能只存分值**：模糊脸的 quality 分仍为正，只靠 `quality > 0` 过滤会漏。迁移 0003 用 `faces.quality_rejected` 持久化 FIQA 结论。
- **迁移加列只能用 `ALTER TABLE ADD COLUMN`**：有 `ON DELETE CASCADE` 外键时重建表会连带删数据；SQLite 不支持 `IF NOT EXISTS`，幂等靠 `PRAGMA table_info` 列存在性检查。
- **聚类落库逻辑要下沉到可复用层**（`face_cluster::run_round`），让 Tauri 命令与 E2E 测试跑**同一份代码**，避免"测试通过但产品行为不同"。

### ADR-006 原图处理原则
原图永不自动移动、重命名、删除。所有归档操作记录前后路径，执行前二次确认，支持整批撤销。撤销后更新路径但不重新索引。

### ADR-007 OCR 引擎
主力 **RapidOCR + PP-OCRv5 mobile**（代码与模型权重 Apache-2.0，约 20MB，CPU 可跑）。

**阶段 3 落地结论（2026-11-30 实测）**：
- Rust 侧用 `rapidocr-core` 0.3.1（Apache-2.0），它把 `ort` 精确锁定 `=2.0.0-rc.15`，与本项目阶段 2 的 ort 依赖同版本，零冲突。**不要用 `paddle-ocr-rs`**：它要求 `ndarray ^0.16`，与本项目 0.17 类型不兼容。
- `rapidocr-core` 强制 `ort` 的 `api-24` 特性 → onnxruntime DLL **必须 ≥ 1.24.x**（1.19.0 只支持 API v19）。
- ort 动态库加载是**进程级全局单例**，CLIP 与 OCR 必须共用同一个 `Environment`。
- 字典 `ppocrv5_dict.txt` 已核对：源自 PaddleOCR 官方 `ppocr_keys_v1.txt`，随 PaddleOCR 以 Apache-2.0 发布，**在 Apache-2.0 覆盖范围内**。不使用任何字体文件。
- **中文全文检索不能直接用 FTS5 `unicode61`**：它把连续中文当一个整词，子串查询全部失效。定稿方案为**自建 bigram 索引**（见 `src-tauri/src/ocr_store.rs`）。
- 方向分类（cls）MVP 默认关闭（照片文字多为正向，省一次推理）。

安全要求：模型文件加载前校验 SHA256，防止本地文件被替换。
表格/版面分析（PP-StructureV3）作为远期可选。

### ADR-008 缩略图与解码
主引擎 **libvips**（45MP 图像 0.5s/52MB，GD 是 5.9s/1420MB），关键是 shrink-on-load，避免全尺寸解码。
JPEG 快路径用 libjpeg-turbo；RAW 用 LibRaw；HEIC 用 libheif；视频用 FFmpeg（仅解码）。

## 3. 许可证分级红线（R-11 高风险）

**Copyleft 项目只借鉴思路，绝不拷贝代码。**即使代码可用，也必须保留原始 LICENSE / NOTICE 并在致谢文档列明来源。

| 类别 | 项目 | 许可证 | 代码可否直接用 |
|------|------|--------|--------------|
| 宽松 | USearch | Apache-2.0 | **可以**，保留 LICENSE 与 NOTICE |
| 宽松 | img_hash / imagehash-rs | Apache-2.0 / MIT | **可以** |
| 宽松 | fast-dhash | MIT | **可以** |
| 宽松 | RapidOCR | Apache-2.0 | **可以**，字典/字体除外 |
| 宽松 | PaddleOCR / PP-OCR | Apache-2.0 | **可以** |
| 宽松 | Chinese-CLIP | Apache-2.0 | **可以**，ONNX 转换版看具体仓库声明 |
| 宽松 | ONNX Runtime | MIT | **可以** |
| 宽松 | notify / rusqlite / ort | MIT 或 Apache-2.0 | **可以** |
| 弱 Copyleft | libvips | LGPL-2.1+ | **动态链接可以**，静态链接需注意衍生作品条款 |
| 弱 Copyleft | LibRaw / libheif | LGPL-2.1+ | 动态链接可以 |
| 复杂 | FFmpeg | LGPL 或 GPL（取决于编解码器） | 仅解码 + 动态链接 + 不启用 GPL 编码器可保持 LGPL |
| 强 Copyleft | Lap | GPL-3.0 | **不可用**，只借鉴架构与功能组合 |
| 强 Copyleft | digiKam | GPL-2.0-or-later | **不可用**，只借鉴 FIQA 与分类器思路 |
| 强 Copyleft | Immich | AGPL-3.0 | **不可用**，只借鉴增量 DBSCAN 与调优流程 |
| 强 Copyleft | PhotoPrism | AGPL-3.0 | **不可用**，只借鉴标签体系 |
| 强 Copyleft | Ente | AGPL-3.0 | **不可用**，只借鉴加密索引同步思路 |
| 强 Copyleft | imgdd | GPL-3.0-or-later | **不可用**，感知哈希改用 img_hash 或 fast-dhash |

若未来有商业化计划，AGPL/GPL 项目连"借鉴思路"都应留存设计记忆（design memory）证据，避免被认定为实质性复制。

## 4. Schema 变更规范

设计原则：
1. `photos.id`（ULID）稳定；`content_hash` 是文件身份；路径只是当前位置。
2. 所有衍生数据带 `model_version`，换模型即失效旧向量。
3. 索引是纯衍生数据，删库可完全重建。
4. 人工修正优先：`is_locked` / `source='user'` 保护算法结果。

变更铁律：
- 新字段必须有 DEFAULT 值或可空，保证旧库能原地迁移。
- 禁止破坏性迁移（删列、改列类型），除非同时提供完整重建路径。
- `model_version` 变更后新旧向量并存，直到重建完成才清理旧版本。
- 每次迁移脚本必须实际用 `sqlite3` 在旧库样本上执行验证，不得只写不测。
- 全库 DDL 基准见方案文档第 6.2 节（25 张表，已实测执行通过）。

## 5. 代码审查清单

提交前逐项勾选，任一项不通过不得提交：

- [ ] 新增依赖已核对许可证（第 3 节），Copyleft 代码零拷贝
- [ ] 保留所有引入组件的 LICENSE / NOTICE，致谢文档已更新
- [ ] 衍生数据（向量、人脸、OCR、标签）带 `model_version` 或 `engine_version`
- [ ] 模型文件加载前有 SHA256 校验
- [ ] 文件移动/删除/归档有二次确认且记录 `archive_actions`，可撤销
- [ ] 崩溃日志与遥测不含用户绝对路径
- [ ] 默认纯 CPU；GPU 加速需显式开启并通过自检（digiKam 驱动崩溃教训）
- [ ] SQL 迁移脚本已在真实旧库上执行验证
- [ ] 默认中文模型为 CN-CLIP，未退回对中文无效的多语言模型
- [ ] AI 辅助生成的代码已人工审查并运行测试
- [ ] 未承诺 MVP 边界外能力（婴儿期识别、复杂推理查询、"最开心那张"等）

## 6. 性能验收标准（不可拿"1 秒返回"当整体验收线）

| 场景 | 目标值 | 条件 |
|------|--------|------|
| 语义检索端到端 P95 | ≤ 1.5 s | 10 万张、32G、纯 CPU |
| 向量纯计算 | ≤ 100 ms | 10 万 × 512 维 USearch |
| 文本编码 | ≤ 300 ms | CN-CLIP ViT-B/16 ONNX CPU |
| 全文搜索 P95 | ≤ 300 ms | 10 万条 OCR 文档 |
| 首次全量索引 | ≤ 4 h | 1 万张全链路 |
| 增量单图索引 | ≤ 3 s | 2000×1500 JPEG |
| 缩略图浏览 | ≥ 30 fps | 10 万张网格视图 |
| 峰值 RSS | ≤ 1.5 GB | 10 万张索引完成（i8 量化） |

## 6.1 工程铁律（踩过坑，务必遵守）

1. **大缓冲区一律放堆上**。`[0u8; 1024*1024]` 这类栈数组在 Windows 上会触发 `STATUS_STACK_OVERFLOW`（默认线程栈 1MB，debug 构建更早爆）。用 `vec![]`。
2. **进程内只能有一个 ort Environment**。`EnvironmentBuilder::build()` 会拒绝第二个。所有模型共享同一个 env 与同一份 `onnxruntime.dll`。
3. **模型 DLL 版本必须满足 `ort` 的 api 特性**。`ort-sys` 的 api-XX 是累加式的（api-24 蕴含 api-17…api-23），最终请求 ORT API v24 → 运行时必须 ≥ 1.24.x。
4. **SQLite FTS5 外部内容表要手工维护索引**，且中文检索必须自建 bigram 索引（`unicode61` 对中文无效）。
5. **模型哈希要做双来源交叉验证**：下载脚本的 SHA256 应与上游 crate/仓库内置常量逐字节一致。

## 7. 高风险项速查

R-01 Rust 效率 / R-03 人脸聚类漂移 / R-04 模型升级全量重建 / R-06 婴儿期识别 / R-10 隐私承诺 / R-11 许可证合规 —— 均为高风险，改动相关模块时必须在 PR 中显式说明如何缓解。
完整 14 条风险清单见方案文档第 9 节。
