# Lumina 项目状态（交接班记录）

> 这是给 AI 同事看的"当前进度看板"。任何工具介入本项目，**先读 `AGENTS.md`（规则），再读本文件（进度）**。
> 每次完成一个阶段或做出重要决策，必须更新本文件。权威进度以本文件为准，不靠聊天记录。
> **注意**：`CLAUDE.md` 通过 `@AGENTS.md` 导入，内容在会话启动时加载一次。会话中途若本文件被更新，需重开会话才能拿到最新进度。

**最后更新**：2026-11-30 16:52

---

## 开发环境就绪状态（2026-11-30 实测）

新同事不用再探一遍环境，以下均已在本机验证：

| 组件 | 版本 | 用途 |
|------|------|------|
| Rust cargo | 1.89.0 | 阶段 0 Rust workspace |
| Rust rustc | 1.89.0 | 编译 |
| Node.js | v22.23.4 | Tauri 前端（Vite/Vue 3） |
| npm | 10.9.9 | 前端依赖 |
| Python | 3.13.14 | DDL 校验脚本、SKILL.md 批量编辑 |

- 产品代码目录（`src/` `src-tauri/` `migrations/` `Cargo.toml` `package.json`）**阶段 0 已建好**，从阶段 1 开始填充业务逻辑。
- **Rust 工具链**：项目级锁定 `rust-toolchain.toml` = 1.95.0（Tauri 2.13 要求 ≥1.92；本机稳定版 1.89 不满足，但已装 1.95）。项目级锁定不影响其他项目。
- Tauri CLI 未全局安装，但 `@tauri-apps/cli` 已作为 npm 开发依赖安装，用 `npm run tauri` 调用。
- 当前在 Windows（Git Bash + PowerShell 7）。同步脚本双平台：Windows 用 `sync-ai-assets.ps1`（junction），Mac/Linux 用 `sync-ai-assets.sh`（symlink）。
- 图标已生成（`src-tauri/icons/`）：32x32.png、128x128.png、128x128@2x.png、icon.ico。

## 一句话现状

**阶段 0~4 已完成并实测通过。产品核心链路：添加目录 → 扫描 → 缩略图网格浏览 → 语义搜图（CN-CLIP）→ 图片内文字检索（PP-OCRv5 + FTS5 bigram）→ 人物相册（YuNet + SFace + 增量 DBSCAN）。下一步是阶段 5：任务与稳定性。**

## 已完成（✅）

| 项 | 位置 | 状态 |
|----|------|------|
| 技术评审与修订方案 v2.0 | `docs/Lumina-技术评审与修订方案.md`（606 行 14 章） | 定稿，DDL 实测通过 |
| 6 项设计前提 + 8 条 ADR | 方案文档第 1、3 章 | 全部定稿，无待决项 |
| 许可证分级与借鉴清单 | 方案文档第 4 章 / `SKILL.md` 第 3 节 | 定稿 |
| AI 资产单一源 | `.ai/`（skills/rules/prompts/memory） | 已建，可提交 |
| AI 资产同步脚本 | `scripts/sync-ai-assets.ps1` | 实测幂等、安全分支验证通过 |
| 各工具入口文件 | `AGENTS.md` + 5 个专属入口 | 6 个全部 TRACKABLE |
| 技能分发 | 3 处 junction → `.ai/skills` | 实测可读，技能已被环境加载 |
| 工程骨架 | Tauri 2 + Vue 3 + Rust workspace | cargo check/test 通过，npm build 通过 |
| **GUI 实机启动** | `target/debug/lumina.exe` | **2026-11-30 实测：窗口标题 Lumina、WebView2 已渲染、运行时 DB 26 表** |
| 多目录 + 排除目录管理 | `migrations/0002_scan_excludes.sql` + `commands.rs` + `App.vue` | Windows Search 风格：勾选/启停/删除/全部扫描 + 原生目录选择 + 排除子树；13 项 Rust 单测通过 |
| 迁移脚本 | `migrations/0001_init.sql` | 25 张表，7 项单测通过，SHA256 已记录 |
| 跨平台同步 | `.ps1`（Windows）+ `.sh`（Mac/Linux） | 双平台实测，安全冲突分支验证通过 |
| 开工自检 | `scripts/doctor.sh` | **42 项全通过**（新增人脸模型 + SHA256 + E2E 素材检查） |
| 首次提交 | commit `5dfa165` | 已推送 origin/main |
| 阶段 1 扫描核心 | `src-tauri/src/{scanner,db,hash,exif_reader,thumbnail}.rs` | 目录扫描 + 增量比对 + 内容哈希去重 + EXIF + 缩略图，9 项单测通过 |
| 阶段 1 命令桥接 | `src-tauri/src/commands.rs` | 6 个 Tauri 命令（增删根目录/扫描/列表/统计/缩略图） |
| 阶段 1 前端 | `src/App.vue` | 目录管理 + 网格浏览 + 年份尺 + 扫描进度，npm build 通过 |
| 第三方致谢 | `THIRD_PARTY_NOTICES.md` | 阶段 1~3 全部依赖许可证已登记，Copyleft 零引入 |
| 阶段 2 语义检索 | `clip.rs` + `vector_store.rs` + `commands.rs` | CN-CLIP ONNX + USearch + 中文搜图；25 单测 + 2 E2E 通过 |
| **阶段 3 OCR 引擎** | `src-tauri/src/ocr.rs` + `rapidocr-core` 0.3.1 | PP-OCRv5 mobile det+rec，**真实模型 E2E：中文识别准确率 100%（3/3 行，平均置信度 0.9957）** |
| **阶段 3 存储与检索** | `src-tauri/src/ocr_store.rs` | ocr_docs + ocr_fts（FTS5 外部内容表）+ **bigram 中文分词**；8 项单测通过 |
| **阶段 3 全链路** | `tests/ocr_pipeline_e2e.rs` | 扫描 → OCR → 入库 → 检索 完整闭环实测通过 |
| **阶段 3 前端** | `src/App.vue` | 语义/文字双模式切换 + OCR 模型加载 + 识别文字 + 卡片高亮片段 |
| **阶段 4 人脸引擎** | `src-tauri/src/face.rs` | YuNet 检测 + SFace 识别（opencv_zoo，Apache-2.0，**权重可商用**）；**真实模型 E2E：同人余弦 0.72~0.96 / 异人 0.01~0.25，阈值 0.363 居中** |
| **阶段 4 FIQA** | `src-tauri/src/face_quality.rs` | 拉普拉斯方差（清晰度）+ 3×3 中值残差（噪声）+ 过小剔除；10 项单测 |
| **阶段 4 存储与聚类** | `src-tauri/src/{face_store,face_cluster}.rs` | faces/persons/face_person 三表 + 增量 DBSCAN（Seed 15→Mid 10→Dense 3）+ 锁定簇冻结 + 人工修正优先；19 项单测 |
| **阶段 4 隐私开关** | `commands.rs` + `src/components/ConfirmDialog.vue` | 默认关闭；**启用与停用都需二次确认**（停用会删数据）；服务端 `confirm=true` 兜底 |
| **阶段 4 前端** | `src/components/FaceAlbum.vue` | 人物相册视图：人物簇卡片 / 改名 / 锁定 / 改归属 / 排除 / 待确认区 |
| **阶段 4 全链路** | `tests/face_pipeline_e2e.rs` | 扫描→检测→入库→聚类→人工修正→重整；**锁定簇不破坏已实测**（未锁定挂接 1 张，锁定后挂接 0 张） |
| **阶段 4 模型分发** | `scripts/download-models.sh` + `download-face-fixtures.sh` | 人脸模型 SHA256 强校验 + E2E 素材自动下载（14 个，肖像不入 git） |
| **阶段 4 实机取证** | `scripts/capture_window.py` | DPI-aware 抓窗 + 颜色段分析；**人物相册面板、启用/停用二次确认弹窗均已在真机逐帧取证** |
| **阶段 4 依赖对齐** | `package.json` | `@tauri-apps/api` 钉 `~2.12.5` 对齐 Rust `tauri 2.12.7`（原先 `^2.13.0` 与 crate major.minor 不符，CLI 拒绝启动） |

## 未完成 / 下一步（⬜）

按 `docs/Lumina-技术评审与修订方案.md` 第 10 章的 8 阶段路线图执行：

| 阶段 | 目标 | 当前状态 |
|------|------|---------|
| **0. 数据模型** | 迁移脚本 + 单测 + Rust 工程骨架 + 跨平台同步 + 自检 | ✅ 完成（commit 5dfa165，已推送） |
| **1. 扫描与浏览** | 目录扫描 + EXIF + 缩略图 + 网格/年份尺 | ✅ 完成（9 单测 + 前端构建通过；缩略图用纯 Rust image crate，trait 预留 libvips） |
| **2. 语义检索** | CN-CLIP ONNX + USearch + 搜索 UI | ✅ 完成（真实模型 E2E：中文"红/蓝"查询 Top-1 命中；25 单测 + 2 E2E 通过） |
| **3. OCR 检索** | RapidOCR + FTS5 + 高亮 | ✅ 完成（rapidocr-core + PP-OCRv5；中文识别 100% 准确；34 单测 + 5 E2E 通过） |
| **4. 人脸聚类** | FIQA + 增量 DBSCAN + 人工修正 | ✅ 完成（YuNet+SFace；73 单测 + 8 E2E 通过；**锁定簇重整不破坏已实测**） |
| 5. 任务与稳定性 | 任务队列 + 断点续跑 + WAL 恢复 | ⬜ **下一步就做这个** |
| 6. 去重与归档 | 感知哈希 + 规则归档 + 二次确认 + 撤销 | ⬜ 未开始 |
| 7. 可选增强 | 智能相册 / 离线地图 / Qwen-VL / 加密索引导出 | ⬜ 未开始 |

## 状态更新协议（多工具/多会话并发规则）

本文件是**所有 AI 工具共享的交接班看板**，为防止并发写冲突，遵守以下规则：

1. **谁更新**：完成一个阶段或做出重要决策的同事，负责更新本文件。
2. **何时更新**：在工作结束前更新，不要中途更新——避免其他会话读到半成品状态。
3. **更新什么**：只改三个地方——"最后更新"时间、"已完成"表格、"未完成/下一步"表格的状态列。**不要重写整个文件**。
4. **先读后写**：更新前重新读取本文件最新版本（其他会话可能刚改过），在最新版本上做最小改动。
5. **冲突处理**：若你手里的版本与磁盘版本不一致，以磁盘为准，重新合并你的进度，不要覆盖。
6. **阶段标记**：`⬜` 未开始 / `🔄` 进行中 / `✅` 完成。同一时刻最多一个阶段为 `🔄`。
7. **会话时效**：`CLAUDE.md` 通过 `@AGENTS.md` 导入，内容在会话启动时加载一次。会话中途本文件被更新，需重开会话才能拿到最新进度。

## 新同事介入的标准动作

1. 跑 `bash scripts/doctor.sh` 自检（42 项全过才开工）。
2. 读 `AGENTS.md`（规则）+ 本文件（进度）。
3. 任务涉及代码/schema/依赖时，读 `.ai/skills/lumina-arch/SKILL.md`（架构规范）。
4. 需要技术细节时，读 `docs/Lumina-技术评审与修订方案.md` 对应章节。
5. 确认当前阶段，**只推进当前阶段**，不要跳阶段。
6. 做完按上面的「状态更新协议」更新本文件。

## 阶段 5 的具体起点（给下一个接手的同事）

- **输入**：方案文档第 10 章阶段 5。
- **要做**：
  1. 任务队列：把「扫描 / 向量化 / OCR / 人脸识别」等长任务统一进队列，支持并发度配置与进度上报。
  2. 断点续跑：任务中断（崩溃 / 关机）后能从断点继续，不重复已完成的部分。
  3. WAL 恢复：异常退出后索引库能自愈，避免 `database is locked`。
  4. 稳定性：长任务内存占用可控（大库不爆内存）、任务可取消、失败可重试并给出可读错误。
- **验收**：`cargo test` / `npm run build` / `doctor.sh` 全过；**真实长任务实测**（如 1 万张照片库跑完不中断、能断点续跑）。
- **约束**：先分析后编码；改动最小化；交付必实测；默认纯 CPU。
- **可复用**：阶段 2/3/4 的批处理命令（`embed_photos` / `ocr_photos` / `face_photos`）已是"一次跑完"的形态，阶段 5 需要把它们改造成可分片、可续跑、可取消的任务单元。

## 阶段 4 遗留（阶段 5 可顺手改善）

- 人脸识别目前是「一次跑完 500 张上限」的整批形态，需改造成任务队列里的可续跑单元。
- `face_photos` 的进度事件已推 `face-progress`，但没有"从第 N 张继续"的入参，阶段 5 需补 `offset` / `resume`。
- 人物簇封面目前用**整张照片**缩略图，不是按人脸 bbox 裁剪的人脸头像（digiKam 风格）。若要更像人物相册，需新增一个按 bbox 裁剪的缩略图命令。

## 已知坑（避免重复踩）

- 感知哈希库 `imgdd` 是 GPL-3.0，**不可用**，用 `fast-dhash`（MIT）或 `img_hash`。
- CN-CLIP 用现成 ONNX 模型，不要自己导出；中文检索默认它，不要退回多语言 CLIP。
- sqlite-vec 仍是 pre-v1，向量检索定稿用 USearch。
- 模型加载前校验 SHA256；GPU 默认关闭，需显式开启 + 自检。
- 改规范只改 `AGENTS.md` 或 `.ai/skills/lumina-arch/SKILL.md`，6 个入口文件保持指针状态。
- **crates.io 镜像坑**：用户全局用 rsproxy，`exif` 只有 0.0.1；改用 API 兼容的 `kamadak-exif` 0.6。其他新依赖若报版本不存在，先查镜像再决定是否换等价 crate。
- **SQLite 事务**：`rusqlite` 的 `transaction()` 要 `&mut Connection`，但 AppState 用 `Mutex<Connection>` 只拿到 `&`；用 `unchecked_transaction()`（外层 Mutex 已保证单写者）。
- **缩略图**：ADR-008 定 libvips（LGPL + Windows 分发复杂），阶段 1 先用纯 Rust `image` crate，通过 `Thumbnailer` trait 抽象，替换实现不动调用方。
- **Cargo.lock**：阶段 1 已随 kamadak-exif/base64 更新，提交时一并入库。
- **缩略图自索引**：扫描根目录下若有缩略图目录，生成中的缩略图会被再次索引。`scan_root_with_excludes` 已把 `thumb_dir` 完整路径注入临时排除列表（不能只按目录名 `lumina-thumbs` 匹配）。
- **实机验证必须重新 build**：`cargo test` 只编译 test profile，不会更新 `target/debug/lumina.exe`。验证 GUI 前必须先 `cargo build`，否则跑的是旧二进制（曾因此误判迁移未生效）。
- **Tauri dialog**：目录选择走前端 `open({ directory: true })` + `dialog:allow-open` 权限，不要在 Rust 命令里用 blocking dialog（主线程陷阱）。
- **CN-CLIP tokenizer 三件套缺一不可**：从 vocab.txt 手工构建必须同时配 `BertNormalizer`（中文按字切分）+ `BertPreTokenizer`（按空白/中文分词）+ `BertProcessing`（加 [CLS]/[SEP]）。（用 WordPiece::from_file）。缺 PreTokenizer 时整串变 [UNK]，中文检索完全失效——曾因此 E2E 失败，靠诊断输出 unk 数定位。attention_mask 也必须取 tokenizer 返回值，不能用全 1。
- **ort 依赖坑**：ort 1.x 全被 yanked，只能用 2.0.0-rc.15（MSRV 1.92）。默认 `download-binaries` 从 GitHub 下载，本环境不可达 → 用 `load-dynamic` feature + `ort::init_from(dll)` 运行时加载。需显式开 `api-19` feature（对应 ORT 1.19 DLL）+ `ndarray` feature。
- **onnxruntime.dll 来源**：PyPI onnxruntime 1.19.0 wheel（11MB，清华镜像）里有独立 `onnxruntime.dll`（1.16 的没有，只有 pyd）。提取后 SHA256=`7b3e0eaf...`。`scripts/download-models.sh` 一键重建全部模型+DLL，含哈希校验。
- **模型文件不提交**：`models/` 已 gitignore（755MB 衍生品）。新同事 clone 后跑 `bash scripts/download-models.sh` 再启用语义搜图。
- **E2E 实测开关**：`tests/clip_e2e.rs` 默认跳过；设 `LUMINA_E2E=1` + `LUMINA_MODELS_DIR` 才跑真实模型推理。这是语义检索验收的唯一可信证据。

### 阶段 3 新增（OCR）

- **⚠️ 1MB 栈数组会炸栈**：`model_registry::file_sha256` 原来用 `let mut buf = [0u8; 1024*1024]`，Windows 默认线程栈 1MB，debug 构建下直接 `STATUS_STACK_OVERFLOW`。**所有缓冲区放堆上（`vec![]`）**，这是全项目通用规则。
- **ort 动态库是进程级全局单例**：`ort::load_dynamic::G_ORT_LIB` 是 `OnceLock`，第一次 `init_from` 决定全进程用的 DLL。CLIP 与 OCR **必须共用同一个 `Environment`**（`model_registry::build_ort_environment()` + `AppState.ort_env`），否则会加载两份 DLL。
- **onnxruntime 必须 ≥ 1.24.x**：`rapidocr-core` 显式启用 `ort` 的 `api-24` 特性，而 `ort-sys` 的 api-XX 是**累加式**的（api-24 蕴含 api-23…api-17），最终请求 ORT API v24。1.19.0 只支持到 v19 → 加载失败。已把 DLL 升到 1.24.4（`ORT_API_VERSION` 24）。
- **ort 环境只能有一个**：`EnvironmentBuilder::build()` 里 `CURRENT_ENV.get().is_some()` 会直接报错 "only one environment is allowed per process"。所以共享 env 是硬要求，不是优化。
- **rapidocr-core 而非 paddle-ocr-rs**：前者把 `ort` 精确锁定 `=2.0.0-rc.15`（与本项目同一版本）；后者要求 `ndarray ^0.16`，与本项目 0.17 类型不兼容，会产生双版本共存。
- **模型哈希双来源交叉验证**：PP-OCRv5 三个文件的 SHA256 与 `rapidocr-core` crate 内置常量（`src/model.rs`）逐字节一致 —— 两个独立来源互证，来源可信。下载脚本用 ModelScope v3.9.0 路径。
- **FTS5 `unicode61` 对中文无效**：它把连续中文当**一个整词**（"本地照片管理" 是一个词），查 "照片"/"管理"/"语义" 全都命中不了；换 `trigram` 也不行（需 SQLite ≥3.34 且单字查不到）。**定稿方案：自建 bigram 索引** —— 入库切二元组写入 `ocr_fts`，查询同样切分并 `AND` 连接。详见 `src-tauri/src/ocr_store.rs` 模块文档。
- **FTS5 外部内容表必须手工维护索引**：`ocr_fts` 是 `content='ocr_docs'`，插入要 `INSERT INTO ocr_fts(rowid, text)` 且 rowid 与 ocr_docs 对齐；删除必须 `INSERT INTO ocr_fts(ocr_fts, rowid, text) VALUES('delete', ?, ?)` **并带上旧索引文本**，否则索引清不掉。
- **FTS5 MATCH 语法注入**：用户输入 `foo OR bar` 或 `"` 会破坏 MATCH 语法。bigram_terms 已做字符白名单过滤（只保留 CJK + ASCII 字母数字），查询再额外加引号，双保险。
- **模型加载前 SHA256 校验是红线**：`OcrEngine::load` 里三个文件全校验，不符拒绝加载（E2E 有反向断言）。
- **OCR 模型目录独立**：`models/ppocr-v5/`（`LUMINA_OCR_MODELS_DIR` 可覆盖），与 CLIP 的 `models/cn-clip-b16/` 分开。
- **测试素材**：`src-tauri/tests/fixtures/ocr_chinese.png` 是微软雅黑渲染的中文文本图，内容固定，仓库内可复现；E2E 断言三行文字逐行准确。

### 阶段 4 新增（人脸聚类）

- **⚠️ YuNet / SFace 输入值域是 [0,255]，不是 [0,1]**（本阶段最关键的坑）：opencv_zoo 的导出脚本已把归一化折进模型首层，与 OpenCV `blobFromImage` 默认 `scale=1/255` **相反**。用 [0,1] 时 YuNet 的 `obj` 分数全为 0.0000（**检测不到任何人脸**，且不报错）；SFace 用 [0,1] 时异人余弦虚高到 0.93（同人 0.93 / 异人 0.93，完全失去区分度）。**两个模型都要 `blob[..] = px as f32` 不除 255**。定位方法：写扫描器穷举「预处理 × 缩放」组合，看 `obj` 分数分布。
- **YuNet 输入尺寸固定 640×640**，不是 32 倍数动态补齐（模型 I/O 规格必须实测，别猜）。输出是**展平**的 `[1, N, C]`（N=6400/1600/400 = (640/stride)²），解网格要从展平索引反推 `r = idx / cols; c = idx % cols`。
- **关键点顺序不要交换**：YuNet 输出的 5 点顺序是 右眼/左眼/鼻/右嘴角/左嘴角，与 ArcFace 模板模板顺序一一对应。曾因扫描器"异人相似度更低"的表象误判为需交换 0↔1、3↔4 —— 导出对齐图目视 + numpy 数值对照证明**不交换才对**（不交换时 scale=0.18，人脸充满 112×112 画面；交换后 scale 掉到 0.0238，整个人缩成一点）。**已实证，勿改**。
- **ArcFace 五点对齐要自己实现正交 Procrustes**：目标模板 `[[38.2946,51.6963],[73.5318,51.5014],[56.0252,71.7366],[41.5493,92.3655],[70.7299,92.2041]]`，均值 `[56.0262,71.9008]`。2×2 闭式 SVD 有三个易错点：① 除的是**奇异值 √λ** 不是特征值 λ；② `v` 按行存储，V 的**第 j 列**是 `(v[0][j], v[1][j])`（行列别搞反）；③ `det(V)<0` 时翻转的是 **V 的第 1 列**（`v[0][1]`/`v[1][1]`），不是第 1 行。反射判定用 `det(A)` 的符号，不用 `det(U)·det(Vᵀ)`。numpy 对照验证重构误差 ≤ 8.9e-16。
- **FIQA 清晰度别用 FFT 高频能量比**：FFT 高频能量比几乎恒为 1（清晰 0.9999 / 模糊 1.0000），零区分度。改用**拉普拉斯响应方差**（清晰棋盘图 ≈14222，高斯模糊半径 2 后 ≈0.24，差 5 个数量级），归一化 `ln(1 + lv/10) / ln(1 + 500/10)`。
- **FIQA 噪声别用 Immerkær 估计量**：它对纹理图高估（纹理图 sigma=14.854，而干净平场仅 0.619），真实人脸会被误杀。改用 **3×3 中值滤波残差的中位数**（纹理图 1.0 → 噪声幅度 2/5/10/20/40 对应 1/2/4/8/16，线性且对纹理鲁棒），归一化 `medresid/(medresid+4)`。
- **噪声阈值需在真实照片库重新校准**：`NOISE_SCORE_MAX` 现为 0.55（≈实测基线上限的 1.6 倍），真实人脸纹理基线 medresid 本身就有 1~3。后续拿到更多真实照片应重新标定。
- **`quality > 0` 拦不住模糊脸**：模糊脸的 quality = `blur*0.65 + (1-noise)*0.35`，blur 很低时仍有 0.4~0.5，会照常参与聚类污染簇。故迁移 0003 新增 `faces.quality_rejected` 列**持久化 FIQA 判定结论**，聚类按它过滤。
- **迁移只能用 `ALTER TABLE ADD COLUMN`，绝不能重建表**：`face_person.face_id` 对 `faces(id)` 有 `ON DELETE CASCADE` 外键，`DROP TABLE faces` 会连带删掉全部人工/自动归属记录。且 SQLite 的 ADD COLUMN 不支持 `IF NOT EXISTS`，幂等靠 `db.rs` 里的列存在性检查（`PRAGMA table_info`）。
- **`build_ort_environment` 必须是进程级单例**：`EnvironmentBuilder::build()` 同进程只允许成功一次，第二次报 "only one environment is allowed per process"。已下沉为 `OnceLock` 缓存（`Environment` 内部是 Arc，克隆廉价安全），DLL 缺失的报错**不缓存**以便补齐后重试。
- **scanner 按 content_hash 去重**：想造"同一人但不同文件"的新照片，**复制文件不行**（哈希相同，不会被索引），必须改内容（如缩放 95%）—— 阶段 4 E2E 就是这么造变体照片的。
- **InsightFace 权重不可商用**：SCRFD/ArcFace 预训练权重带非商业限制，与项目红线冲突。已选 `opencv/opencv_zoo` 的 YuNet + SFace（Apache-2.0，权重可商用），是 digiKam 8.6+ 同款组合。详见 `THIRD_PARTY_NOTICES.md`。
- **聚类阈值 0.42 ≠ 官方「同一人」阈值 0.363**：SFace 官方 0.363 判"是不是同一个人"，聚类要求更严（避免把不同人并到一起）。实测同一人 0.72~0.96、异人 0.01~0.25，0.42 落在安全区。
- **前后端字段契约要用测试钉死**：Tauri 返回的 JSON 字段名与前端 TS 接口不一致时，**vue-tsc 查不出来**（前端接口是手写泛型，没有运行时校验），只会在用户点按钮时静默拿到 `undefined`。阶段 4 就踩到过：`faceTotal` 被 serde 序列化成 `face_total`，前端读 `faceTotal` → 聚类人数显示不出来。**修法**：后端结构体统一加 `#[serde(rename_all = "camelCase")]`（与项目其他命令一致），并在 Rust 侧加契约测试断言 JSON 的键名齐全（`face_store::tests::album_json_contract_matches_frontend_expectation`）。改后端结构体时**必须同步改前端并跑契约测试**。
- **人脸 E2E 素材用真实照片，肖像不入 git**：`scripts/download-face-fixtures.sh` 从 `ageitgey/face_recognition`（MIT）与 `opencv/opencv` samples/data（Apache-2.0）下载 14 张真实人脸照片，含 SHA256 校验，目录已 gitignore。
- **⚠️ 抓图必须 DPI-aware，否则会把「截图被裁」误判成「页面溢出」**：从 **DPI-unaware** 进程（多数 Python 脚本）调 `GetWindowRect`/`CreateCompatibleBitmap` 拿到的是**虚拟化逻辑坐标**，而 `PrintWindow` 画的是**物理像素** → 位图比内容小 1/dpr（125% 缩放下小 20%），截图右侧被齐刷刷切掉一条。阶段 4 据此误判「人物相册面板横向溢出」，差点去改 CSS —— 实为脚本自身问题，布局本来就正常。**判据**：截图里侧栏 CSS 宽 300px 实测 374px（≈dpr 1.25）即为踩坑。已固化 `scripts/capture_window.py`（脚本第一件事就是 `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)`），**实机取证一律用它**。
- **实机点击的屏幕坐标必须「当帧重算」**：窗口位置/客户区尺寸会变（重启后 origin 从 (192,153) 变 (64,64)）。用旧 origin + 新截图坐标换算，会把点击落到别的元素上 —— 阶段 4 曾因此「误以为点一次就启用了人脸识别」。**纪律**：截图 → 读 origin → 换算 → 点击，四步必须在同一轮里完成；origin 与截图不同源就不要点。
- **二次确认红线已在真机逐条验过（阶段 4 收尾）**：临时埋点实测事件时序 = `GATE BUTTON clicked → open=true → CONFIRM BUTTON CLICKED → applyEnable() → open=false`；点「取消」只有 `open=false`，**不触发 applyEnable、不改任何状态**；Esc / 点遮罩同样视为未确认。服务端 `set_face_enabled` 的 `confirm=true` 是第二道保险（`confirm=false` 直接报错）。**这是红线的验收证据，不要因为"看起来多余"就删掉前端弹窗。**
- **启用/停用状态不跨进程持久化**：重启应用后 `enabled` 回到 false（重新走二次确认），符合"每次启用都要确认"的红线语义。
- **`@tauri-apps/api` 的 npm 版本必须与 Rust `tauri` crate 同 major.minor**：CLI 会校验并报 "Found version mismatched Tauri packages"，应用直接起不来。本项目 Rust 侧锁 `tauri 2.12.7`，故 npm 侧钉 `~2.12.5`（npm 上 2.12.x 只到 2.12.5，下一个就是 2.13.0）。**想把 Rust 升到 2.13.0 需连带升 `tauri-plugin-dialog`** —— 它把 `tauri-utils` 锁在 `~2.10.4`，与 `tauri 2.13.0` 要求的 `~2.11.0` 冲突，属跨阶段依赖变更，勿顺手改。

### 阶段 4 收尾 / 实机缩略图排查（本轮新增）

> 背景：实机双击 release exe → 添加目录扫描后，主区域缩略图**全空白**且混有「异常信息」；DPI-aware 抓图取证后定位出两个互相独立、且单测/build 都查不出来的真 bug。

- **⚠️ Tauri CSP 默认不放行 `data:` 图片协议，base64 缩略图会被 WebView2 拦成裂图**：`read_thumbnail` 返回的是 `data:image/jpeg;base64,...`，但 `tauri.conf.json` 的 `csp` 原来是 `default-src 'self'`（**不含 `data:`**），`<img src="data:...">` 被 WebView2 直接拦截 → `naturalWidth=0` → 卡片渲染成占位灰底，266 张全白。**修法**：`img-src 'self' data: blob:`。**判据/对照**：Edge 里同 CSP 下 `data:` 图片显示为裂图 icon，即 CSP 拦截。教训：Tauri 的 `default-src` 只兜底同源资源，`data:`/`blob:`/`ipc:` 这类协议必须逐条显式放行。
- **⚠️ `flex:1` + `overflow-y:auto` 的 grid 容器，行轨道会塌缩成 1~2px**：`.grid` 只有 `grid-template-columns` 没有 `grid-auto-rows`，`flex:1` 子项 + `overflow-y:auto` + `align-content:start` 下，266 张卡片被挤进可视高度 → **每行高 ≈ 2px** → `.card overflow:hidden` 把 120px 高的图片裁成一条缝（DOM 里图片其实都在，`naturalWidth` 也正常，就是被 CSS 裁掉）。**修法**：`.grid` 加 `grid-auto-rows: min-content; min-height: 0`。**诊断证据**：`card0=174x2 wrap0=172x120`（卡片 2px 但内部 120px，溢出被裁）。
- **`aspect-ratio` 在 `display:grid; place-items:center` + 子元素 `height:100%` 下会塌成 0**：原 `.thumb-wrap` 用 `aspect-ratio:4/3`，在 Chromium 下父级 `height:100%` 解析为 0。改为**固定 `height:120px`** 最稳。
- **EXIF 时间戳脏数据会污染前端年份导航**：个别文件 EXIF `DateTimeOriginal` 取出来是 `'"2026-03-0T 11:14:3'`（带引号 + 残缺日期），`normalize_datetime` 原本只查长度 ≥19 就放行 → 脏值原样入库，前端 `slice(0,4)` 取到 `"202` 显示在年份 tab 上。**修法双保险**：① `exif_reader::normalize_datetime` 严格校验 EXIF 定长形 `YYYY:MM:DD HH:MM:SS`（逐字符数字校验 + 定长 19，拒带引号/残缺/带时区），非法返回 `None` 走 `now_iso()` 兜底；② 前端 `years` computed 只收前 4 位为纯数字的年份。历史脏行已用临时脚本清掉并按 scanner 语义（EXIF 命中→ISO，否则→UTC now）回填，脏值归 0。
- **实机验证前必须重新 `cargo build`**：`cargo test` 只编译 test profile，`target/debug/lumina.exe` 是旧的；实机看效果前先 `npm run tauri build` 出 release exe 并 `taskkill lumina.exe` 释放文件锁（否则报 "failed to remove file / 拒绝访问"）。
- **release exe 双击报「localhost 拒绝连接」= 没嵌前端**：`cargo build`（无论 debug/release）在 `tauri.conf.json` 同时有 `devUrl` 与 `frontendDist` 时**优先连 `devUrl`（localhost:5173）**；只有 `npm run tauri build`（内部临时把 devUrl 置空再编译）才强制嵌入 `frontendDist`。要双击即跑的 exe 必须走 `npm run tauri build` → `src-tauri/target/release/lumina.exe`。
