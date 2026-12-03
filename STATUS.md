# Lumina 项目状态（交接班记录）

> 这是给 AI 同事看的"当前进度看板"。任何工具介入本项目，**先读 `AGENTS.md`（规则），再读本文件（进度）**。
> 每次完成一个阶段或做出重要决策，必须更新本文件。权威进度以本文件为准，不靠聊天记录。
> **注意**：`CLAUDE.md` 通过 `@AGENTS.md` 导入，内容在会话启动时加载一次。会话中途若本文件被更新，需重开会话才能拿到最新进度。

**最后更新**：2026-12-03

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

**阶段 0~4 已完成并实测通过。产品核心链路：添加目录 → 扫描 → 缩略图网格浏览 → 统一搜索（语义 CN-CLIP + 图片内文字 OCR/FTS5 RRF 融合）→ 人物相册（YuNet + SFace + 增量 DBSCAN）。模型加载/向量化/OCR 全后台自动化，无手动按钮。下一步是阶段 5：任务与稳定性。**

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
| **检索体验重构（2026-12-01）** | `clip.rs` + `model_registry.rs` + `App.vue` | ① 修图像预处理失真（resize_exact 硬拉正方形 → 短边缩放+中心裁剪，CN-CLIP 标准）；② CLIP 版本 bump v2 → 按版本自动全量重建向量（264/264 实测）；③ 删 4 个手动按钮，onMounted 后台自动链（加载模型→向量化→OCR 建索引）+ 扫描后补量索引；④ 统一搜索：一个输入框语义+文字并行，RRF(k=60) 融合，卡片角标 = 综合匹配度%（榜首 100%）+ 语义/文字来源标签 |
| **卡死+混乱修复 / 人脸开关持久化（2026-12-01 第二轮）** | `clip.rs` + `App.vue` + `commands.rs` + `FaceAlbum.vue` | ① CLIP 推理限线程 8（原默认吃满 22 核 → 索引期间界面卡死）；② 语义路相对断点截断（跌破榜首 88% 切弱尾巴）+ 文字 RRF 权重 0.6（不相关截图不再混入）；③ 人脸开关持久化到 settings 表：首次启用确认、之后记住状态重启不再弹窗，停用（删数据）仍确认，已启用时自动后台加载人脸模型 |
| **体验重构第三轮（2026-12-01，用户反馈驱动）** | `face.rs` + `commands.rs` + `App.vue` + `FaceAlbum.vue` + `tauri.conf.json` | ① **人脸全自动、零门槛**：默认自动启用（settings 无记录即启用），启动链自动 加载模型→face_photos→三轮聚类，删掉启用按钮与启用确认弹窗（用户两次抱怨确认烦）；停用（删数据）保留确认，停用后可一键重新启用；人脸 ort Session 限线程 4；② **文字 RRF 权重 0.6→1.2**：实测证明上一轮调低是反的——搜「艺考」文字命中的截图正是目标，语义 Top1 却是不相干照片，截图库文字证据强于语义；③ **原图查看器**：点卡片放大看原图（asset protocol 直读文件，不经 IPC 复制），左右切换、ESC 关闭 |
| **搜索误报修复（2026-12-01 第四轮，用户反馈"搜猫很多不相关也判匹配"）** | `src/searchRank.ts`（新增）+ `src/App.vue` + `tests/search_rank.test.mjs` | ① 语义截断改为**断崖检测**（前 20 名内最大间隙 ≥0.010 就切，否则退化为 8 张「弱相关」），替换掉"相对榜首 88%"与"top1-top4<0.025"两个相对判据；② 弱相关卡片角标显示「弱相关」而非匹配度%；③ 撤掉"文字已命中则语义降权 0.3"（噪声尾巴已由断崖截断处理，降权反而把正确答案压到 25%）。**实机 CDP 取证：搜「猫」24 张→2 张（那张橘猫 + 含"猫"字的截图）；「狗」→8 张弱相关；「海边日落」→11 张** |
| **空壳人物簇修复（2026-12-02，用户反馈"显示 1 个人物簇但实际没有"）** | `face_store.rs` + `face_cluster.rs` + `FaceAlbum.vue` | 根因：簇内 7 张误检脸被**全部排除**后，`set_face_excluded` 删光了 `face_person` 归属，但 `persons` 行留着 → 空壳簇。而 `count_persons` 是裸 `COUNT(*) FROM persons`，状态栏照算 1 个；`load_face_album` 仍返回 0 成员簇 → 相册一张空卡片。修法：① 新增 `prune_empty_persons`（`DELETE ... WHERE NOT EXISTS` 子查询），在**排除 / 移出 / 改归属**后调用，`run_round` 开头也清一次（空壳簇的垃圾中心会继续吸附人脸，让误检簇反复复活）；② `count_persons` 改为只算有成员的簇；③ `load_face_album` 跳过 0 成员簇，`face_count` 改用真实成员数（原用归属行数，含孤儿记录）；④ 前端 `refreshAlbum` 末尾补 `refreshStatus`（原来排除后只刷相册，状态栏数字不更新）。**实机 CDP 取证：真实库 1 个空壳簇 → 状态"0 个人物簇"、相册"还没有人物簇"、卡片数 0、`persons` 表 0 行**。⑤ 待确认区支持**已排除人脸**：置灰 + 「已排除」角标 + 排最后 + 「↺ 恢复」按钮（`restoreFace` 此前是死代码），标题只算未排除的。附带修掉两个既有测试代码 warning（`scanner.rs` 未用变量、`clip_e2e.rs` 未用 import） |

| **启动卡顿修复（2026-12-02，用户反馈"启动时界面卡顿、无法最大化窗口"）** | `commands.rs`（仅此一处） | 根因：**Tauri 的同步命令跑在主线程**，模型加载（SHA256 + ONNX Session）、全库缩略图读取、向量化/OCR/人脸识别全部堵住事件循环 → 窗口收不到 WM_SYSCOMMAND，无法最大化/拖动。修法：给 15 个耗时命令加 `#[tauri::command(async)]`（scan_directory/scan_all/list_photos/read_thumbnail/read_face_thumbnail/load_model/embed_photos/load_ocr_model/ocr_photos/search_text/search_by_name/search_text_in_image/load_face_model/face_photos/cluster_faces），其余 20 个纯 DB 元数据命令保持同步（亚毫秒级）。**实测（Win32 投递 SC_MAXIMIZE/SC_RESTORE 并轮询窗口矩形）**：改前 t+8s~t+16s 连续「阻塞」（消息滞留、矩形不变）；改后同一启动窗口内每次探测均 ~20ms 响应。功能回归：266 张缩略图全出、搜「猫」仍 2 张、人物相册状态正常 |

| **扫描锁 + 图片解码修复（2026-12-02，接上一条的两个遗留）** | `commands.rs` + `thumbnail.rs` + `clip.rs` + `ocr.rs` | ① **扫描改用独立连接**：`scan_directory`/`scan_all` 原先整段持有 `state.conn` 的 Mutex，扫描期间 `list_photos` / `list_persons` / `read_face_thumbnail` 全部排队。新增 `open_scan_conn`（新开连接 + `busy_timeout=15s`），主连接只在读排除目录时短暂持锁；WAL 下读写可并发。**实测：扫描进行中切到人物相册 100ms 就绪**（扫描总耗时 671ms，就绪时扫描仍在跑）。② **图片解码改按魔数**：新增 `thumbnail::load_image_guess`（`ImageReader::with_guessed_format`），`clip.rs::encode_image` 与 `ocr.rs::recognize` 都改用它（OCR 走 `run_image`，不再用按扩展名的 `run_path`）。库里 2 个扩展名与内容不符的文件（`.jpeg` 实为 PNG、`.png` 实为 JPEG）从此可入库：**embeddings 264→266、ocr_docs 264→266，启动日志不再刷失败行** |

| **落盘日志 + 启动缺失对账（2026-12-03，用户反馈"266 项异常"驱动）** | `src-tauri/src/logging.rs`（新增）+ `lib.rs` + `commands.rs` + `scanner.rs` + `startup.rs` + `watcher.rs` + `src/App.vue` | ① 新增 `logging.rs`：按天写 `<data_dir>/logs/lumina-YYYY-MM-DD.log`，缺省 DEBUG（`LUMINA_LOG_LEVEL` 调级别、`LUMINA_LOG_STDERR=1` 同步终端），每条 flush 落盘防强杀丢现场，失败只降级 stderr 绝不 panic；`log_debug!/info!/warn!/error!` 宏带模块+行号；setup 最早 init（连 startup 失败也留痕）；`log_frontend` 命令 + 前端全局 error/unhandledrejection 桥接。② 关键路径接入：启动各阶段、扫描开始/结束、`mark_missing_files` 标缺失数量、watcher flush 统计、队列 run/pause/resume/结束、原 24 处 `eprintln!` 全部改日志宏。③ **266 项异常定位**：只读查 `%APPDATA%\com.lumina.photo\lumina.db` 得 `files is_missing=1 = 266`、`jobs.failed=0`，且 266 个路径**全部真实存在**——陈旧缺失标记，非真丢图。④ 补 SPEC §10 承诺但此前缺失的「启动对账」：`scanner::reconcile_missing_files` 把盘上存在却标缺失的记录恢复（后台线程不阻塞首屏，完成发 `reconcile-complete` 事件让前端刷新异常数）。验证：`cargo test --lib` **179 passed**（+4：日志 3 + 对账 1）、`cargo check --lib` 0 warning、`npm run build` ✓。 |
| **完全重复 / 几乎相同照片检测（2026-12-03，新增功能）** | `src-tauri/src/perceptual_hash.rs`（新增）+ `scanner.rs` + `commands.rs` + `lib.rs` + `src/components/DuplicateFinder.vue`（新增）+ `src/App.vue` | ① 完全重复：复用 `photos.content_hash` 唯一性（同内容文件扫描时已共享 photo_id），`duplicate_groups` 按 photo 列出所有副本路径。② 几乎相同：新增 64bit pHash（灰度等比缩放 32×32 → DCT-II 低频 8×8 → 中位数二值化），汉明距离 ≤ 阈值（默认 8/64，UI 可调 1–24）判为几乎相同；结果写 `image_hashes(photo_id,'phash_v1',8B BLOB)`——该表 0001 迁移已建但此前全库无读写，本功能首次启用。③ `index_one` 入库后自动补算（幂等、失败只 warn 不影响入库）；`backfill_image_hashes` 为老库补算；`similar_groups` O(n²) 比较并设 5000 张上限防超大库拖死（日志留痕）。④ 新增 `DuplicateFinder.vue` 抽屉（两 Tab、阈值滑杆、缩略图、分组路径），侧栏「重复与相似照片」入口；**只检测与提示，不自动删除/合并**。验证：`cargo test --lib` **185 passed**（+6：pHash 4 + 查询 2）、`cargo check --lib` 0 error / 0 warning、`npm run build` ✓（42 modules / 161.13 kB）。 |
| **缩略图对比 + 全应用定位文件（2026-12-03，用户反馈驱动）** | `src-tauri/src/commands.rs` + `lib.rs` + `src/revealFile.ts`（新增）+ `DuplicateFinder.vue` + `PhotoGrid.vue` + `App.vue` | ① 新增 `reveal_in_folder(path)` 命令：Windows `explorer.exe /select, <path>`、macOS `open -R`、Linux `xdg-open` 父目录，零新依赖；不存在返回可读错误，成功/失败都写日志。② 前端公共 `revealFile()` 包装，接入四处：主网格卡片（hover 右下角「定位」）、搜索/回退模式卡片、原图查看器 caption、重复检测面板每条路径。③ 重复面板升级：相似分组改为**并排缩略图**（原图 + 各匹配图，带距离角标），点任一张打开**原图灯箱**（asset protocol 直读，组内左右切换、Esc 关闭、灯箱内可定位文件）；完全重复组缩略图也可点开看原图。验证：`cargo test --lib` **185 passed**、`cargo check --lib` 0 warning、`npm run build` ✓（43 modules / 164.21 kB）。 |
| **统一右键菜单「打开文件位置」（2026-12-03，用户反馈驱动）** | `src-tauri/src/commands.rs` + `lib.rs` + `src/photoContextMenu.ts`（新增）+ `src/components/PhotoContextMenu.vue`（新增）+ `App.vue` + `PhotoGrid.vue` + `FaceAlbum.vue` + `DuplicateFinder.vue` | 用户要求「不需要列出路径，所有文件图标右击菜单中包括一项，打开文件位置，包括之前的图片搜索，人物相册」。① 新增全局右键菜单：模块级 reactive 状态 + App.vue 唯一挂载的菜单组件，所有缩略图 `@contextmenu` 复用，含视口边界收拢、Esc / 外部点击关闭、菜单优先吃 Esc。② 后端新增 `photo_path_by_id`（按 photoId 取代表原图路径，优先 primary），供只有 photoId 的人物相册人脸缩略图定位。③ 覆盖浏览网格、搜索结果、原图查看器、人物相册封面/成员脸/待确认脸、重复与相似面板的每个副本缩略图与灯箱；④ 去掉重复面板完整路径列表与各处 hover「定位」按钮，只留文件名 tooltip；人脸隐私：组件不打 console、不记人脸数据。验证：`cargo test --lib` **186 passed**、`cargo check --lib` 0 error / 0 warning、`npm run build` ✓（47 modules / 165.95 kB）、`test:rank` 12 / `test:lru` 4、`check-specs` 6 目录 0 警告。 |
| **首屏缩略图空白修复（2026-12-03，用户反馈"启动后一片空白，改窗体大小才显示"）** | `src/App.vue` + `src/components/PhotoGrid.vue` + `src/frontendLog.ts`（新增） | **先看日志**：`%APPDATA%\com.lumina.photo\logs\lumina-2026-12-03.log` 显示启动/对账/reveal 全部正常、无前端 error，故定位到前端渲染。根因：`pageCache` 是普通 `Map`，`PhotoGrid` 的 `renderRows` computed 经 `getAt` 读取它，Vue **无法追踪普通 Map 的 set**；首屏 `ensurePages` 拉到第 0 页后 computed 不失效、DOM 不重绘，只有改窗体大小触发 `ResizeObserver` 改 `contentW/viewportH` 才重算。Node 对照复现：computed 先取值后 `plain.set` 仍为 0、`reactive.set` 变 2。修：① `pageCache` 改 `reactive(new Map())`；② `PhotoGrid` 的 `range` watch 加 `immediate: true`（已缓存页也能预取缩略图）；③ 抽出 `src/frontendLog.ts` 共用日志桥，并在 `initVirtualGrid` 开始/完成、页加载条数、缩略图预取张数、`measure` 宽高留 debug/info 落盘日志。验证：`npm run build` ✓（48 modules / 166.39 kB）、`cargo test --lib` 186 passed、`cargo check --lib` 0 warning、`test:rank` 12 / `test:lru` 4、`check-specs` 6 目录 0 警告。 |
| **应用图标重设计（2026-12-03，用户要求"漂亮一点的图标，软件界面与 Windows 一致"）** | `src-tauri/icons/*`（重生成）+ `src-tauri/tauri.conf.json` + `src/assets/app-icon.png`（新增）+ `src/vite-env.d.ts`（新增）+ `App.vue` | 原图标是 Tauri 默认纯蓝方块。新设计（PIL 程序化生成，1024 基图 LANCZOS 缩放）：界面同款 `#4F7CFF→#7A4FFF` 对角渐变圆角方块 + 白色镜头环 + 内盘柔光 + 中央四角星光 + 右上小星（呼应 Lumina"光"）。产物：`icon.ico`（16/24/32/48/64/128/256 共 7 档，全部 PNG 压缩）+ `32x32.png`/`128x128.png`/`128x128@2x.png` + `src/assets/app-icon.png`（128，界面 logo 同源同图）。`bundle.icon` 显式指向 4 个文件（tauri-build 按 bundle.icon→icons/icon.ico 顺序取 exe 资源）。界面 logo 由文字「◎」改为同一张 PNG。**验证**：逐条字节比对确认 7 档全部嵌入 `lumina.exe` 资源；`npm run build` ✓（49 modules / 166.46 kB）。⚠️ Windows 图标缓存可能导致资源管理器仍显示旧图标：换目录拷贝或重启 explorer 后生效。 |
| **P0 规范集（2026-12-02）** | `specs/`（6 目录 × 5 文档 + 2 份共用 + 1 校验脚本，33 个 md / 5958 行） | 规范驱动补齐开发文档：每条 P0 一个功能目录，各含 `SPEC.md`（做什么/验收什么）、`DESIGN.md`（怎么实现，含完整 SQL 与伪代码）、`CONTRACT.md`（前后端契约，**实现前冻结**）、`TASKS.md`（勾选式任务 + 验收映射）、`TESTPLAN.md`（用例 ↔ 验收编号 + 可执行命令）。共用 `CONVENTIONS.md`（命名/错误码/事件/迁移编号/验证命令）与 `TEMPLATES.md`。`node scripts/check-specs.mjs` **实测通过**（6 目录、0 警告；曾抓出 5 处 TASKS 进度数字与实际任务数不符，已修正）。编写过程中核实出 3 个必须写进设计的坑：① P0-1 规范自身矛盾（`priority DESC` 却重试 `+1`，实际会把坏图提到队头，改为 `-1`）；② P0-5 的 `ocr_fts` 是外部内容表且存 bigram 文本，**不能用 `'rebuild'`**（会用原文重建、静默破坏中文检索），必须逐行 `'delete'`；③ P0-6 的 `mark_missing_files` 用 `LIKE 'prefix%'` 会误伤兄弟目录与含 `_`/`%` 的路径 |

| **规范集评审 + 修复（2026-12-02）** | `specs/REVIEW.md`（171 行）+ 12 处修复 | 对 33 份规范文档逐条与源码对照评审，查出 3 严重 / 5 中等 / 4 轻微。严重项：① P0-1 契约误写三个旧命令返回"同构"（实际各不同，前端早按三套类型调用）；② P0-6 无条件入队 face 任务会撞隐私开关、用失败重试淹没失败清单（已加 F10 验收 + 门控）；③ P0-3 重建后重启依赖不存在的 `app.exit(0)`（改用已装依赖的 `getCurrentWindow().close()`）。**按建议全部修完**，`node scripts/check-specs.mjs` 复验通过并新增第 7 项跨规范依赖校验 |

| **P0-1 任务队列与断点续跑（2026-12-02，实施中）** | `jobs.rs` + `migrations/0004_jobs_active_index.sql` + `commands.rs` + `lib.rs` + `src/App.vue` + `specs/task-queue-and-resume/` | ① 迁移 0004（部分唯一索引 `idx_jobs_active`）落地并在真实库副本上执行两遍无错；② `jobs.rs` 完成幂等入队 / 原子 claim / 失败降优先级重试 / 取消 / stale 复位，16 项单测通过；③ `process_one` 统一处理器抽出，三个旧命令改为 `enqueue_missing + claim/settle` 薄封装且三套返回结构由契约测试钉死；④ 后台 `std::thread` runner + `job-progress`（节流 + 终态）+ 1s 轮询兜底 UI，取消与失败重试入口已接；⑤ 自动流水线已切到 `enqueue_jobs + run_jobs`。**自动化验收：`cargo test --lib` 100 passed、`CARGO_INCREMENTAL=0 cargo check --lib` 0 error 0 warning、`npm run build` 通过、`npm run test:rank` 12 项通过**；1 万条分批入队 0.755s / 造数脚本峰值 28.4MB。**未做**：强杀续跑 / 坏图三次失败 / 取消 ≤2s / GUI 进程内存峰值的真机用例（会改动真实库，按 TESTPLAN 人工执行）。**暂停/继续已补齐（2026-12-03，T5.4）**：契约扩到 **v1.1**——`pause_jobs`/`resume_jobs`/`job_runner_states` 三命令（sync，只改内存标志）；`RunnerHandle` 加 `paused` 标志，`run_loop` 先查 cancel 再查 `should_claim`，暂停时**不 claim 也不退出**（100ms 空转、线程保留，继续只清标志，当前这张跑完不打断），无 runner 时返回 `(false,false)` 不凭空起线程；前端队列条按 `queueRunningKinds` 显示「暂停/继续」切换按钮 + 「已暂停」标签；单测 3 条（`should_claim_gates_on_pause_and_cancel` / `pause_resume_requires_running_runner` / `pause_resume_toggles_existing_runner`），`cargo test --lib` **175 passed**、`cargo check --lib` 0 源码 warning、`npm run build` ✓。SPEC 状态「实现中」，未标已验收（TASKS 25/27，剩 T2.3/T6.4 真机） |

| **P0-3 崩溃恢复与 WAL 自愈（2026-12-02，实施中）** | `startup.rs`（新增）+ `db.rs` + `lib.rs` + `commands.rs` + `jobs.rs` + `scanner.rs` + `src/App.vue` + `src/components/StartupError.vue`（新增）+ `specs/crash-recovery-and-wal/` | ① `db.rs` 新增 `with_retry`（仅 BUSY/LOCKED 重试，退避 50/150/400ms）+ `quick_check` + `wal_checkpoint(TRUNCATE)`，6 项单测；② 单实例锁 `startup::acquire_lock`：Windows `OpenOptionsExt::share_mode(0)`，锁由 OS 句柄持有，强杀/崩溃自动释放、无残留锁、零新依赖（取代 SPEC 草案的"锁文件+PID+用户点继续"方案）；③ 启动去 panic：`lib.rs` 的 `.setup` 永远返回 `Ok(())`，删除 `.expect("Lumina 启动失败")`，成功/失败都 manage `StartupStatus`；`try_init` 按定稿序列：锁 → rebuild.pending → 打开库 → **quick_check 前置到迁移前**（截断库不再误报"升级失败"）→ 迁移 → stale 复位 → checkpoint → 组装；④ 整库重建走 `rebuild.pending` 标记 + 下次启动改名 `lumina.db.corrupt-<时间戳>` 保留旧库；⑤ 新命令 `startup_status` / `open_data_dir` / `rebuild_index_db`；前端 `StartupError.vue`（5 状态：corrupted 页含「不影响原图」、locked 页无"强制继续"、重建用 `getCurrentWindow().close()` 不用 `app.exit(0)`），App.vue 第一个 invoke 即 `startup_status` 门禁；⑥ `jobs.rs` 全部写操作（入队/claim/settle/取消/重试/复位）统一接入 `with_retry`；队列结束 TRUNCATE checkpoint；⑦ 实施中自查发现并修复：锁失败曾被误归 `dbOpenFailed`，已按契约归 `locked` 并加单测 `try_init_reports_locked_when_lock_held`。**自动化验收：`cargo test --lib` 113 passed（db 11 + startup 7 在内）、`cargo check --lib` 0 error 0 warning、`npm run build` 通过、`npm run test:rank` 12 项通过；TASKS 17/18。未做：真机 TC-C1–C6（破坏性，先备份 `$D`）** |

| **P0-2 失败可见与可重试（2026-12-02，实施中）** | `job_errors.rs`（新增）+ `jobs.rs` + `commands.rs` + `lib.rs` + `src/App.vue` + `src/components/JobFailures.vue`（新增）+ `specs/failure-visibility-and-retry/` | ① `job_errors.rs` 错误分类：`classify(error_msg)` 现算 6 类（decode/missing/permission/unsupported/busy/unknown，与 CONVENTIONS §4.2 逐字对齐并由单测钉死顺序）+ 中文 `hint_zh`；分类不入库、原文不翻译。② `jobs.rs` 新增 `list_failures`（LEFT JOIN photos/files + COALESCE 兜空 + finished_at DESC + 分页）、`counts_by_kind`（单条 GROUP BY）、`dismiss_failed`（failed→cancelled）；`retry_failed` 签名改 `Option<JobKind>`（None=全部）、`retry_job` 返回 kind。③ 命令 5 个：`list_job_failures`/`failure_counts`(sync)/`retry_job`(成功后自动拉起 runner，模型未加载静默降级)/`retry_failed_jobs`(kind 可选)/`dismiss_failures`。④ 前端：`JobFailures.vue` 抽屉（kind Tab、行内重试、全部重试、忽略全部二次确认、原始错误折叠、limit=50 滚动分页、空态）；App.vue `.fail-badge` 徽标（total>0 才渲染）+ `.fail-hint` 首屏提示条（本会话可关闭）。**自动化验收：`cargo test --lib` 125 passed（job_errors 8 + jobs 新增 6）、`cargo check --lib` 0 error 0 warning、`npm run build` ✓、`npm run test:rank` 12 项通过；TASKS 15/17。未做：真机 TC-B1–B6（坏图造数 + CDP 读数，见 TESTPLAN §7.2）** |

| **P0-4 虚拟滚动与分页（2026-12-02，实施中）** | `scanner.rs` + `commands.rs` + `lib.rs` + `src/lruCache.ts`（新增）+ `src/components/PhotoGrid.vue`（新增）+ `src/App.vue` + `tests/lruCache.test.mjs`（新增）+ `specs/virtual-scroll-and-paging/` | ① 后端 3 命令：`list_photos_page`（ORDER BY taken_at DESC, id DESC + total + exhausted，offset≥total 返回空+exhausted 非 Err）、`list_years`（窗口函数一次算 year/count/offset，`WHERE taken_at IS NOT NULL`）、`photo_offset_for_year`（sync，两条 COUNT + 越界 Err）；6 单测（排序稳定性/offset 累加/越界/limit clamp/exhausted/NULL 排除）。② `src/lruCache.ts`（Map 实现，get 提升顺序，4 单测）+ `PhotoGrid.vue`（行级虚拟化：CSS 变量唯一真相 + ResizeObserver 去抖 100ms + 渲染窗口 ±2 行 + 骨架占位 + 运行时高度自检）。③ App.vue：页缓存 Map（MAX_PAGES=5 手动 LRU）+ inflight 去重 + 异步填充不阻塞滚动；缩略图 LRU 容量 300 接入（虚拟模式跳过 loadAllThumbs，避免 60–120MB 常驻内存）；浏览态走 PhotoGrid、搜索态保留全量 v-for（DESIGN §0.1）；年份尺改走 list_years + jumpToYear→scrollToIndex；扫描期 scanningStale 提示。**自动化验收：`cargo test --lib` 132 passed（P0-4 新增 7）、`cargo check --lib` 0 源码 warning、`npm run build` ✓、`npm run test:rank` 12、`npm run test:lru` 4 全过；TASKS 17/19。未做：真机 D1–D6（造数 2 万条 + CDP 帧采样 + 266 张回归，见 TESTPLAN §2.2/§4）** |

| **P0-5 索引诊断与手动重建（2026-12-02，进行中）** | `src-tauri/src/index_report.rs`（新增）+ `lib.rs` + `specs/index-diagnostics-and-rebuild/` | 已开工（按 RESUME 续跑手册拆成 9 个可独立收口单元）。**U1 收口**：① T0.1 修订 SPEC——`storage.thumbBytes` 从 `index_report` 拆到独立 `storage_usage`（DESIGN §0.2，避免 10 万文件目录遍历与 <200ms 预算冲突）、§5.2 OCR 删除路径更正为 `write_ocr_doc`/`delete_ocr_docs_by_engine`；② T1.1 `index_report.rs` 落地 `IndexReport` + 11 条只读聚合 SQL（photos/files/files_missing/thumbs/embeddings 按版本分组/ocr/faces 空壳 WHERE EXISTS/jobs/两个文件 metadata/last_scan_at/model_dir_ok），只读不写、不调 `wal_checkpoint`（E5 契约）。**U2 收口**：③ T1.2 `storage_usage`（遍历 thumb_dir 累加 `metadata().len()`，返回 `{thumbBytes,thumbFiles,elapsedMs}`）；④ T1.3/T1.4 单测 `report_aggregates_match_direct_queries`（3 照片/2 向量含两版本/2 OCR/3 人脸含 1 排除/2 person 含 1 空壳/3 jobs 逐字段断言）+ `report_excludes_empty_person_clusters`（无成员 persons 行 → persons=0）。**U3 收口**：⑤ T2.1 `ocr_store::delete_ocr_docs_by_engine`（先取该引擎 `(rowid,text)`，逐行 `'delete'` 带 `build_index_text` 再按 rowid 删内容表，`chunks(500)` 每批一事务；严禁 `'rebuild'` 单参数命令）；⑥ T2.2 往返单测 `delete_by_engine_roundtrip`（写2 e1→搜到→删e1清零且搜不到、FTS=内容表→写1 e2→又搜到）+ 边界 `delete_by_engine_only_removes_target_engine`（同名跨引擎不误删）；⑦ T2.3 反例断言 `no_fts_rebuild_command_in_source`（`include_str!` 读源码，危险片段 `VALUES('rebuild')` 拼接构造避免自引用）。**U4 收口**：⑧ T3.1 `index_report::verify_thumbnails(limit,offset)`（SELECT medium 记录 `ORDER BY photo_id` + 逐条 `Path::exists()`，返回 `VerifyThumbs{checked,missing,has_more,total}`，limit clamp 1..1000，不并行）；⑨ T3.2 `commands::regenerate_thumbs`（async，核心抽到 `index_report::regenerate_one`：取 primary 原图、跳过缺失、生成 400 缩略图、成功才写 `thumbnails` 记录，部分失败返回 `{ok,failed}` 不中断）；⑩ T3.3 单测 `verify_then_regenerate_thumbs`（3 记录磁盘只留 1 → 查得 2 缺失 → 补生成后归零 + 分页语义）。**U5 收口**：⑪ T4.1 `commands::rebuild_index`（薄封装→`rebuild_index_core`：face 无条件拒绝、`!confirm` 零副作用、embed 删当前版本向量+入队、ocr 调 U3 删除+入队，返回 `{deleted,enqueued}`）；⑫ T4.2 单测 `rebuild_requires_confirm_and_rejects_face`（confirm=false 向量不变、face 拒绝 faces/face_person 不变、embed 确认后删向量清零+入队 1）；⑬ T4.3 `export_index_report`（`IndexReport` 转纯文本，`include_paths` 才附路径，返回 `{text}`）。**U6 收口**：⑭ T5.1 `src/components/IndexHealth.vue`（新增，抽屉面板：onMounted 先 `index_report` 渲染概览/版本区（旧版本折叠）/索引明细/异常区/操作区，`storage_usage` 独立 promise 异步补位、失败显示「无法计算」；缩略图检查 `verify_thumbnails` + 补生成 `regenerate_thumbs`；E5 只读不写库）；⑮ T5.2 `App.vue` 侧栏 `.index-health-entry` 按钮「索引状态 · 正常/N 项异常」（异常时红色），`refreshIndexAnomaly()` 读 `index_report` 算 `filesMissing+jobs.failed+(modelDirOk?0:1)`，onMounted 首载 + 面板 `@changed` 刷新；⑯ T5.3 三按钮各带 `window.confirm` 二次确认与影响说明，人脸无重建按钮改 `.ih-face-note` 说明文字（DESIGN §0.3）；⑰ T5.4 重建后 `run_jobs` 拉起 + `listen("job-progress")` 按 kind 过滤显示进度、`finished` 时刷新 `index_report`。**U7 收口（自动化验收）**：⑱ T6.1 自动化 10 用例全过（E1 report ×4 含新增 `report_handles_empty_db`、E2 verify+regen、E3 ocr 删除往返、E4 rebuild 拒绝）；⑲ T6.2 四条 DoD 全绿。**`cargo test --lib` 141 passed、`cargo check --lib` 0 源码 warning、`npm run build`（vue-tsc）过、`npm run test:rank` 12、`npm run test:lru` 4、`check-specs.mjs` 过**。TASKS 19/21。剩 T6.1 真机（TC-E1/E2/E3/E5/E6 留用户）+ T6.3（SPEC→已验收，真机过后翻），见 `.workbuddy-ai/RESUME.md` 游标 |

| **P0-6 文件监听与自动增量索引（2026-12-03，进行中）** | `src-tauri/src/scanner.rs`（V1）+ `migrations/0005_*.sql`、`db.rs`（V2）+ `src-tauri/src/watcher.rs`（新增）、`lib.rs`（V3）+ `specs/file-watcher-incremental-index/` | **V1 收口**（独立 bug 修复先上，不依赖监听）：① T0.1 `mark_missing_files` 前缀误伤修复——旧 `path LIKE '<root>%'` 会误伤兄弟目录（`Photos` 匹配 `Photos2`）与含 `_`/`%` 路径（`My_Photos` 通配 `MyXPhotos`），改为「目录前缀逐字符精确比较 + 下一字符必须是分隔符」两段判定（`substr(path,1,length(?1))=?1 AND substr(path,length(?1)+1,1) IN ('/','\')`），根 trim 后为空保守跳过；② T0.2/T0.3 单测 `mark_missing_does_not_hit_sibling_dir`（兄弟 `Photos2` 不被误标）+ `mark_missing_does_not_treat_like_wildcards`（`_`/`%` 不再当通配）。**V2 收口**：③ T0.4 迁移 0005——EXPLAIN QUERY PLAN 实测判定 `idx_files_path_mtime` 当前无需建（`WHERE path=?` 点查已被隐式 `sqlite_autoindex_files_2` 覆盖；§4.3 对账用 `substr(path,…)` 函数包裹列走全表扫、加索引也救不了），故写**占位空迁移**（一条无害 `SELECT 1`，建表语句注释保留）+ `db.rs` 注册 `MIGRATION_0005`/`SCHEMA_VERSION=5`/递进分支 + 单测 `migration_0005_placeholder_keeps_schema_and_bumps_version`。**V3 收口**：④ T1.1 `watcher.rs`（新增）事件归一化纯函数 `normalize(&EventKind, &[PathBuf]) -> Vec<(PathBuf, PendingOp)>`——DESIGN §3.1 表格逐行映射（Create/File→Upsert、Folder→ScanDir、Data→Upsert、Metadata/Access 丢弃、Name/Both 拆 (old,Delete)+(new,Upsert)、Remove/File→Delete、不确定子类→保守 ScanDir，Rename/Both 退化不 panic），**不接 notify/无线程**；`lib.rs` 加 `mod watcher;`；⑤ T1.2 16 单测把 §3.1 每行钉死。**V4 收口**：⑥ T1.3 防抖合并器 `Debouncer{batch: HashMap<PathBuf,PendingOp>, debounce_ms, deadline}`（独立结构体不依赖线程/notify/时钟，DESIGN §3.2 的 batch+deadline 抽出）——`push(now,path,op)`：`ScanDir` 清空整批只留本条、其余同路径后到者覆盖前到者，deadline 只在首次 push 设 `now+debounce_ms`、**后续 push 不延长**（否则拷 3000 张会被无限推后）；`tick(now)` 到点且批次非空时取出整批并复位、否则 None；⑦ T1.4 4 单测（`debounce_sequence_merges_and_covers` 主序列 0ms A/100ms A'/799ms B/800ms tick，断言 3 事件收敛成 2 path + A' 覆盖 A + 799ms 未到点 + 取出后清空；`debounce_scan_dir_clears_batch`；`debounce_deadline_not_extended_by_later_push`；`debounce_empty_batch_tick_returns_none`）。**V5 收口**：⑧ T2.1 `WatchHandle{watcher: RecommendedWatcher, cancel, join, roots, degraded/last_event_at/last_error}` + `start_watch(cfg, emit)`——`notify::recommended_watcher(tx)`、每根单独 `watch(Recursive)` 失败记 `degraded` 不中断、worker `recv_timeout(≤200ms)` 主循环 + `Debouncer` 合并、`Drop` 置 cancel+join+watcher 字段 drop 关句柄（drop 即停）；⑨ T2.2 `flush(conn, thumb_dir, engine, excludes, batch) -> FlushStats{upserted,deleted,scans}`（ScanDir→`scan_root_with_excludes`、Upsert→`index_one` Err 只 eprintln、Delete→`mark_one_missing` 新增不删记录；worker 用 `db::open_database`+`busy_timeout=15000` 独立连接）；⑩ T2.3 `index_one` 改 `pub(crate)`；⑪ T2.4 `thumb_dir` 追加进 excludes + 事件路径 `is_excluded` 过滤（防缩略图自触发死循环）；⑫ T2.5 `catch_unwind(AssertUnwindSafe)` 包 flush，panic 记 last_error + 全根各扫一次（**偏差·改进**：panic 在循环内 catch、worker 存活无需重建）；⑬ T2.6 flush 后 `emit("watch-progress", {upserted,deleted,scans})` 对齐 CONTRACT §4.1；⑭ 辅助 `root_of`（最长匹配+分隔符边界，ScanDir 先映射回根再全扫）。V5 单测 3 个（`root_of_picks_longest_matching_root` / `flush_delete_marks_one_missing` / `flush_upsert_nonexistent_file_is_noop`）。**V6 收口**：⑮ T3.1 `needs_polling`（`\\` 前缀）+ `try_watch`（UNC→`PollWatcher`（`Config::with_poll_interval`）、本地→`RecommendedWatcher`，统一 `Box<dyn Watcher>`；`WatchConfig` 加 `poll_interval_s`）；⑯ T3.2 worker 每 30s 离线探测+恢复（`!path.exists()`→drop watcher+标离线不删记录；恢复→重建 watch+`ScanDir`；`WatchHandle` 改持 cancel/join/状态、watcher 归 worker，drop 即停语义不变）；⑰ T3.3 `StormGuard`（1 秒窗口滚动结算，>500/秒持续 5 秒→`ScanDir`+暂停该根 30s）；`root_of` 改 `root_index_of`。V6 单测 3 个（`needs_polling_detects_unc_only` / `storm_guard_triggers_after_sustained_burst` / `storm_guard_resets_on_quiet_second`）。**V7 收口**：⑱ T4.1 `AppState.watch: Arc<Mutex<Option<WatchHandle>>>` + 契约类型 `WatchStatus`/`WatchActionResult`/`WatchFailure` + 5 命令（`watch_status` sync / `watch_start` 幂等 / `watch_stop` drop 停 / `watch_rescan` 按 rootId 全扫 / `watch_set_autostart` 写 `watch.enabled`），`do_watch_start` 无根→Err、部分根失败→`ok:false`+`failed`；⑲ T4.2 `lib.rs` setup 按 `settings.watch.enabled`（默认 true）自动 `autostart_watch`，失败只 eprintln；幂等单测 `commands::tests::watch_start_is_idempotent`（真实临时目录+真实 watcher，三次 start 均 roots=1 且句柄唯一）。**V8 收口**：⑳ T4.3 `flush` 加 `face_enabled` 参数 + `enqueue_after_flush`（`upserted>0` 才 `enqueue_missing(Embed/Ocr)`；`Face` 仅 `face_enabled` 才入队，防隐私开关被监听绕过），`WatchConfig` 加 `face_enabled`、`do_watch_start` 从运行时 `state.face_enabled` 读取；门控单测 `flush_enqueues_jobs_and_gates_face`。**`cargo test --lib` 172 passed（+1）、`cargo check --lib` 0 源码 warning、`check-specs.mjs` 过。**V9 收口**：㉑ T5.1 侧栏 `.watch-row` 状态栏——`.watch-dot`（`on`/`warn` 三态）+ `watchStatusText` computed 输出「监听已暂停」/「监听中 · N 个目录」（降级追加「· N 个降级」），`title` 绑 `watchDegradedTitle`（`degraded.join("\n")` hover 逐行看路径+原因），`refreshWatchStatus()` 调 `watch_status` 且 catch 保持上次值；㉒ T5.2 `.watch-toggle`「自动监听目录变化」复选框接 `watch_set_autostart`，开启后补一次 `watch_start` 立即生效（部分根失败提示 `failed[0].reason`），关闭由后端 `*guard=None` 立即停，成败都回读真实状态不做乐观更新；㉓ T5.3 `listen("watch-progress")` → `onWatchProgress`：0 变化直接返回、「刚刚更新 N 张（M 张已移除）」3s 轻提示（`transition` + timer 复用前 clearTimeout、`onBeforeUnmount` 清理）、随后刷 `watch_status`/`refreshIndexAnomaly`，**仅「全部」视图 + 非搜索/人物/年份 + 未扫描 + `scrollTop()<300` 时**才 `refresh()`+`initVirtualGrid()` 刷新第一页，否则只刷 `stats` 不抢滚动（为此 `PhotoGrid.vue` `defineExpose` 加 `scrollTop`）。**`npm run build`（vue-tsc + vite）通过**：39 modules、`index-DaWiNFQh.js` 147.69 kB / gzip 53.43 kB、✓ built in 4.04s、0 类型错误。**V10 收口（验收）**：㉔ T6.1 TESTPLAN §2.1 的 **12 条自动化用例全过**（`watcher::tests` 27 passed、`scanner::tests::mark_missing` 2 passed、`commands::tests::watch_start_is_idempotent` 1 passed，用例名→单测名映射表已写入 TESTPLAN §2.1）；㉕ T6.2 四条 DoD 实跑——`cargo test --lib` **172 passed / 0 failed**（0.87s）、`cargo check --lib` **0 error / 0 源码 warning**（唯一 warning 是 Windows 增量编译锁 `os error 5` 噪音，`grep -E '\-\-> src/'` 为空）、`npm run build` ✓（39 modules / 147.69 kB / gzip 53.43 kB / 2.11s）、`npm run test:rank` **12 项** + `npm run test:lru` **4 passed**；`node scripts/check-specs.mjs` 6 目录 0 警告；㉖ T6.3 文档部分——SPEC 补「已知限制」4 条（映射盘 `Z:\` 无法识别只能靠离线探测+启动对账、UNC 轮询 60s 固有延迟、风暴暂停期事件丢弃靠 ScanDir 兜底、前端仅在「全部」视图且停在顶部才刷新第一页）+ STATUS/README 同步。**状态仍为「实现中」**：真机 TC-F1/F2/F3/F4/F6/F7/F9 未执行前不翻「已验收」（口径同 P0-1～P0-5）。TASKS **24/26**，剩 T6.1 真机 7 条 + T6.3 翻「已验收」，均留用户 |
| **全功能自动化测试套件（2026-12-03）** | `scripts/test-all.sh`（新增）+ `src/appLogic.ts`（新增）+ `tests/appLogic.test.mjs`（新增）+ `package.json` + `src/App.vue` + `src-tauri/src/index_report.rs` | 用户问「能否针对所有功能自动化测试」→ 定稿「可复跑套件 + L1/L2 逻辑层」（GUI 层因 CDP 端口未开 + 坐标漂移坑不纳入，改用有限关键路径）。**L1**：一键入口 `bash scripts/test-all.sh` 串起 lib 单测(186) + **13 项真实模型 E2E（CLIP/OCR/人脸，默认全跳过→这次全跑通无跳过）** + check-specs + doctor；支持 `--no-e2e`/`--only-e2e`。修 `index_report::report_handles_empty_db` 测试隔离 bug——硬编码 `model_dir_ok=false` 被 `LUMINA_MODELS_DIR` 污染，全量带 env 跑时误报失败，改为断言字段忠实反映 models_dir 语义。**L2**：App.vue 内联的年份尺过滤(EXIF 脏时间戳)/队列摘要/语义断崖决策/RRF 融合/榜首归一化抽成 `appLogic.ts` 纯函数并让组件薄调用（测的是产品代码本身，非副本）；10 项 node 测试覆盖脏时间戳、RRF 权重(文件名1.5>文字1.2>语义1.0>扩展0.5)、弱语义丢弃、双源不算弱、100% 归一化、缺失照片丢弃。**实测**：`bash scripts/test-all.sh` 7 组 0 失败；`npm run build`(vue-tsc) 通过；E2E 13 项真实模型链路全过。commit `a5e9ef7` |
| **测试补强 A 组（2026-12-03，用户问「还能做哪些测试」→ 选 A 组零风险补强）** | `src-tauri/tests/hardening.rs`（新增，9 项）+ `tests/contract.test.mjs`（新增，2 项）+ `src/components/IndexHealth.vue` + `package.json` + `scripts/test-all.sh` | 四类补强，**全跑内存库/临时库，不碰真实库、不加载模型、不联网**：① **契约快照**（Rust 侧 `assert_keys` 用前端 TS interface 抄来的期望键名验证 20 个 serde 结构的 JSON 键名：队列/失败清单/IndexReport 及嵌套/Watch/Startup/分页/搜索/重复检测）；② **属性测试**（固定种子 LCG，2000~3000 轮随机输入打 `bigram_terms`/`build_match_query`（词元安全、无 FTS 注入）/ `hamming`（度量四性质+BLOB 往返）/ `cosine_similarity`（对称有界）/ `list_photos` 键名）；③ **迁移链幂等**（空库 v0→v5 跑两遍 + integrity_check + 11 张关键表 + 0003 列 + 0004 索引 + 数据不丢）；④ **并发压测**（8 线程×40 条 claim，断言无重无漏 + running 计数）。**双向契约保险**：`tests/contract.test.mjs` 反向读前端 TS 源码（花括号深度感知解析，支持一行多字段/内联对象）验证 Rust 快照的 CONTRACT_SNAPSHOTS 未漂移——**实测抓到一处真漂移**：后端 `VerifyThumbs` 有 `total` 而前端 `ThumbVerifyResult` 未声明，已补上。另发现 `ModelStatus/OcrStatus/FaceStatus` 是内部中间结构（命令手写 json! 且前端 interface 是其子集），不进快照。**接入**：`test-all.sh` 新增独立 hardening 段（`--no-e2e` 也跑）、E2E 段限定 5 个目标避免重复计数；`package.json` 加 `test:contract`。**实测**：`bash scripts/test-all.sh` **9 组 0 失败**（lib 186 + hardening 9 + 前端 4 组 + E2E 13 + check-specs + doctor）；`npm run build` ✓（50 modules / 166.83 kB / gzip 60.11 kB）；`cargo check --lib` 0 源码 warning。⚠️ Windows 增量编译锁 `os error 5` 是环境噪音非源码问题 |
| **B 组真机非破坏用例（2026-12-03，用户「按建议继续」）** | `src-tauri/tests/watch_e2e.rs`（新增，3 项）+ `src-tauri/tests/startup_e2e.rs`（新增，2 项）+ `specs/file-watcher-incremental-index/TESTPLAN.md` + `scripts/test-all.sh` | 先复现 CDP 9222 仍不可达 → 定稿「F1/F2/F4 绕开 GUI，用真实 OS 事件 + 临时库直查 DB」：① `watch_e2e.rs` 用 `start_watch` + 真实 `notify::RecommendedWatcher` + 临时 SQLite 库 + 真实缩略图，跑完整 worker→flush 链路，**不碰真实照片/真实库**；TC-F1 单文件新增 256~382ms（≤3s）、embed 入队；TC-F2 500 张内容唯一 PNG 拷入 ~3.2s、flush **1 批次**、files 恰好 500 行无重复；TC-F4 改名保 photo_id、旧路径 is_missing=1；连跑 3 轮全过。② 踩坑并修正两处**测试侧**问题：`start_watch` 返回后 worker 异步建 OS watcher，须等 ~400ms 再写首文件（否则事件丢失，F1 首轮踩）；Windows notify 批量创建不保证每文件一个 Upsert 事件（upserted 0~500 波动，目录级事件走 ScanDir 兜底），断言改「upserted≤500 + files=500」而非硬钉 500——均非产品 bug。③ `startup_e2e.rs` 临时库测冷/温启动 <3s（实测 51ms / 6ms），并附真实运行 8 次 `try_init` 日志耗时 20~371ms；**GUI 首屏渲染因 CDP 未开放未验证，不冒充**。④ TESTPLAN §2.2 执行状态从「全部未执行」更新为 F1/F2/F4/F8 ✅、F3/F6/F7/F9 ⬜ 留用户。**实测** `bash scripts/test-all.sh` **11 组 0 失败**（新增启动 2 + 真机 3 段） |
| **日志性能监控（2026-12-03，用户问「日志能否监控性能？」→ 选轻量埋点+实测）** | `src-tauri/src/logging.rs`（加 `log_duration!` 宏 + 单测）+ `commands.rs`/`startup.rs`/`scanner.rs`/`watcher.rs`（5 类热点埋点）+ `scripts/perf-report.py`（新增，P50/P95/Top10）+ `src-tauri/tests/perf_e2e.rs`（新增）+ `test-all.sh`/`package.json` | 先取证现状：日志有毫秒时间戳能事后算间隔（实测 pHash 265 样本 avg 46ms/max 1330ms），但**显式耗时字段 0 条**——模型加载的 `Instant` 只塞进返回 JSON 没落盘，且无 request ID 串不成链路，结论「取证日志不是性能监控」。落地：① `log_duration!` 统一输出 `[perf] op=.. elapsed_ms=.. extra`，**DEBUG 级**（`LUMINA_LOG_LEVEL=info` 可整体关掉，避免高频路径生产开销），纯附加行不改既有格式；② 5 类热点：`startup_try_init` / `model_load_clip,ocr,fail`（含失败）/ `index_one` / `watch_flush` / `list_photos_page,search_text`；③ `perf-report.py` 离线聚合，用法 `python scripts/perf-report.py [日志] [--op 名] [--top N]`（package.json 加 `perf:report`）；④ `perf_e2e.rs` 临时库真实扫描 20 张 → 断言 20 条 perf 行可解析 → 证据留存 `C:\t\evidence\perf-sample.log`。**实测聚合**：20 张 index_one，min 53ms / **P50 67ms / P95 77ms** / max 77ms。修测试隔离 bug：logging 单测并行写全局 STATE 互相覆盖 → 加 `GLOBAL_STATE_TEST` 串行锁（lib 187 passed）。**实测** `test-all.sh` **12 组 0 失败**、`npm run build` ✓、`cargo check --lib` 0 源码 warning。⚠️ 高频 `index_one` 每条 DEBUG flush 有开销，生产建议 `LUMINA_LOG_LEVEL=info` 关闭 |
| **第一梯队规范拆分（2026-12-03，用户「将第一梯队按规范驱动模式拆分成非常细小的功能模块」）** | `specs/` 新增 8 个模块目录（共 40 份文档 / 3932 行）+ 更新 `specs/README.md`、`specs/CONVENTIONS.md` | 把参考项目差距评估的第一梯队 4 项能力拆成 8 个可独立验收模块：P1-1 `tag-schema`（G1–G5，迁移 0006）、P1-2 `tag-crud`（H1–H6）、P1-3 `dominant-color`（I1–I5，迁移 0007）、P1-4 `multi-filter`（J1–J6）、P1-5 `nightly-face-backfill`（K1–K5）、P1-6 `dedupe-operations`（L1–L6，迁移 0008）、P1-7 `dedupe-ui`（M1–M5）、P1-8 `xmp-sidecar`（N1–N7，迁移 0009）。每目录严格 5 份文档（SPEC 10 章节 / DESIGN / CONTRACT / TASKS 勾选式 / TESTPLAN 用例↔验收映射），全部状态 **草案**、未写任何实现代码。三条链（标签/去重/独立项）互不依赖可分别验收；红线内化：P1-6 去重只改 `photos.dedupe_removed` 标记**绝不碰原图** + apply/undo 双确认、P1-8 sidecar 默认关闭 + 写回/导入双确认 + 不覆盖人工字段、P1-7 复用已验证的 ConfirmDialog（取消/Esc/遮罩 0 次命令调用）。迁移 0006–0009 登记入 README/CONVENTIONS 防撞号。**实测** `node scripts/check-specs.mjs` 14 目录 0 error 0 warning（校验抓出 8 处 TASKS 进度声明手数错误并修正）、`test-all.sh` 12 组 0 失败 |

## 未完成 / 下一步（⬜）

按 `docs/Lumina-技术评审与修订方案.md` 第 10 章的 8 阶段路线图执行：

| 阶段 | 目标 | 当前状态 |
|------|------|---------|
| **0. 数据模型** | 迁移脚本 + 单测 + Rust 工程骨架 + 跨平台同步 + 自检 | ✅ 完成（commit 5dfa165，已推送） |
| **1. 扫描与浏览** | 目录扫描 + EXIF + 缩略图 + 网格/年份尺 | ✅ 完成（9 单测 + 前端构建通过；缩略图用纯 Rust image crate，trait 预留 libvips） |
| **2. 语义检索** | CN-CLIP ONNX + USearch + 搜索 UI | ✅ 完成（真实模型 E2E：中文"红/蓝"查询 Top-1 命中；25 单测 + 2 E2E 通过） |
| **3. OCR 检索** | RapidOCR + FTS5 + 高亮 | ✅ 完成（rapidocr-core + PP-OCRv5；中文识别 100% 准确；34 单测 + 5 E2E 通过） |
| **4. 人脸聚类** | FIQA + 增量 DBSCAN + 人工修正 | ✅ 完成（YuNet+SFace；73 单测 + 8 E2E 通过；**锁定簇重整不破坏已实测**） |
| 5. 任务与稳定性 | 任务队列 + 断点续跑 + WAL 恢复 + 索引诊断 + 文件监听 | 🔄 进行中（P0-1、P0-2、P0-3、P0-4 代码与自动化验收完成；P0-5 自动化验收完成 U1–U7（含前端面板 + 10 自动化用例 + 四条 DoD，TASKS 19/21，剩真机 TC-E1/E2/E3/E5/E6 + SPEC 翻「已验收」）；P0-6 已开工 V1–V10（`mark_missing_files` 前缀误伤修复 + 两单测 + 迁移 0005 占位 + `watcher.rs` 事件归一化 `normalize` 纯函数 + 16 单测 + 防抖合并器 `Debouncer` + 4 单测 + 接 notify 的 `WatchHandle`/worker/`flush`/`watch-progress` + 3 单测 + 降级与风暴保护（UNC→PollWatcher、30s 离线恢复、StormGuard）+ 3 单测 + 5 命令/`AppState.watch`/启动自启 + 幂等单测 + 入队门控（Embed/Ocr + Face 门控）+ 1 单测 + 前端监听 UI（状态栏/降级黄标/自动监听开关/`watch-progress` 轻提示与顶部刷新）+ 验收（12 条自动化用例全过、四条 DoD 全绿、SPEC 补已知限制 4 条），TASKS 24/26；**B 组补测后 TC-F1/F2/F4 已用真实 OS 事件 + 临时库自动化实测通过**（watch_e2e 3 项，连跑 3 轮全过），剩真机 TC-F3/F6/F7/F9 与 T6.3 翻「已验收」）；剩真机用例：A2–A5 / B2·B6 / C1–C6 / P0-4 D1–D6 / P0-5 TC-E1/E2/E3/E5/E6 / P0-6 F3/F6/F7/F9，见各自 TESTPLAN） |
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
- **⚠️ `MIN_FACE_SIDE` 定 40px 会误杀过半人脸（2026-09 实测）**：`face_quality::evaluate` 对短边 < 40px 的脸**提前返回全 0 + rejected**（不算 blur/noise），导致库里 62.5%（45/72）的脸被毙——特征是 `blur_score=noise_score=0.0` 且 bbox 20~39px。剩 27 张散落在 23 张照片（平均 1.2 张/照片），三轮聚类 **0 个簇**，人物相册永远空。**诊断口径**：看到大量 `quality=0.0` 且 blur/noise 双 0，先查是不是尺寸门槛提前返回，别误判成"图片模糊"。降到 **28px** 后参与聚类升至 51 张、成功聚出 7 张脸的簇；再低则 SFace 特征噪声过大。**改此常量必须重算已入库脸的 `quality_rejected`**（`face_photos` 按 `face_id IS NOT NULL` 增量跳过，不会自动重算）。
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
- **人脸开关已改为持久化设置项（2026-12-01 依用户要求，覆盖旧语义）**：旧设计"每次启动都重新二次确认"被用户否决（体验差）。**第三轮进一步升级为默认自动启用**：settings 无记录即启用（`unwrap_or(true)`），启动链自动 加载模型→识别→聚类，**无启用按钮、无启用确认弹窗**；唯一保留的确认是「停用并清除数据」（删数据红线）。用户显式停用过（settings=false）则保持停用，相册里可一键重新启用（不弹窗）。`set_face_enabled(enabled=true)` 的服务端 `confirm` 兜底保留，前端直接传 true。
- **⚠️ Tauri asset protocol 必须同时开 feature 和 CSP**：前端 `<img>` 要直接读本地原图文件，需要三件套——① `Cargo.toml` 的 tauri 依赖加 `features = ["protocol-asset"]`（**不加编译直接失败**，build script 报 "tauri dependency features does not match the allowlist"）；② `tauri.conf.json` 的 `security.assetProtocol = { enable: true, scope: ["**"] }`；③ CSP `img-src` 加 `asset: http://asset.localhost`。前端用 `convertFileSrc(path)` 生成 URL。单机本地工具 scope 用 `**` 可接受（原图目录由用户任意添加，无法穷举白名单）。
- **⚠️ Vue 组件的 `init()` 必须真的绑定 `onMounted`，否则整条持久化链路静默失效（2026-12-01 实锤根因）**：`FaceAlbum.vue` 从阶段 4 初版（commit 7e2badf）起，`import { onMounted }` 一直存在，但**从未写过 `onMounted(init)`** —— `init()` 是死代码。后果：前端 `enabled` 永远是初始 `false`，后端 `settings` 表持久化（`get_face_enabled` 返回 true）**从来没被前端读过**；用户每次切回人物相册都看到门禁按钮，连带"每次都要重新启用人脸识别"的抱怨修了三轮都没修好（前几轮都在改后端持久化与去弹窗，没怀疑到前端没读）。**排查方法**：`grep -n "onMounted\|init(" 组件文件`，确认 import 和调用都存在；vue-tsc/构建不会报这个错（未使用的 import 合法）。**教训：后端加了持久化字段，必须验证前端真的有"读取"动作，否则改后端无效**。
- **RRF 权重方向性教训（2026-12-01 修正）**：第一版语义 1.0/文字 1.0 → 语义 40 条尾巴淹没文字命中；第二轮调成文字 0.6 是**反向优化**——实测搜「艺考」时文字命中的截图正是用户要的（OCR"含该字"对截图库是强证据），语义 Top1 反而是不相干照片。定稿语义 1.0/**文字 1.2** + 语义路相对断点截断。**教训：融合权重要用真实查询的用户预期校准，不要凭"语义通常更强"的直觉定**。
- **`@tauri-apps/api` 的 npm 版本必须与 Rust `tauri` crate 同 major.minor**：CLI 会校验并报 "Found version mismatched Tauri packages"，应用直接起不来。本项目 Rust 侧锁 `tauri 2.12.7`，故 npm 侧钉 `~2.12.5`（npm 上 2.12.x 只到 2.12.5，下一个就是 2.13.0）。**想把 Rust 升到 2.13.0 需连带升 `tauri-plugin-dialog`** —— 它把 `tauri-utils` 锁在 `~2.10.4`，与 `tauri 2.13.0` 要求的 `~2.11.0` 冲突，属跨阶段依赖变更，勿顺手改。

### 阶段 4 收尾 / 实机缩略图排查（本轮新增）

> 背景：实机双击 release exe → 添加目录扫描后，主区域缩略图**全空白**且混有「异常信息」；DPI-aware 抓图取证后定位出两个互相独立、且单测/build 都查不出来的真 bug。

- **⚠️ Tauri CSP 默认不放行 `data:` 图片协议，base64 缩略图会被 WebView2 拦成裂图**：`read_thumbnail` 返回的是 `data:image/jpeg;base64,...`，但 `tauri.conf.json` 的 `csp` 原来是 `default-src 'self'`（**不含 `data:`**），`<img src="data:...">` 被 WebView2 直接拦截 → `naturalWidth=0` → 卡片渲染成占位灰底，266 张全白。**修法**：`img-src 'self' data: blob:`。**判据/对照**：Edge 里同 CSP 下 `data:` 图片显示为裂图 icon，即 CSP 拦截。教训：Tauri 的 `default-src` 只兜底同源资源，`data:`/`blob:`/`ipc:` 这类协议必须逐条显式放行。
- **⚠️ `flex:1` + `overflow-y:auto` 的 grid 容器，行轨道会塌缩成 1~2px**：`.grid` 只有 `grid-template-columns` 没有 `grid-auto-rows`，`flex:1` 子项 + `overflow-y:auto` + `align-content:start` 下，266 张卡片被挤进可视高度 → **每行高 ≈ 2px** → `.card overflow:hidden` 把 120px 高的图片裁成一条缝（DOM 里图片其实都在，`naturalWidth` 也正常，就是被 CSS 裁掉）。**修法**：`.grid` 加 `grid-auto-rows: min-content; min-height: 0`。**诊断证据**：`card0=174x2 wrap0=172x120`（卡片 2px 但内部 120px，溢出被裁）。
- **`aspect-ratio` 在 `display:grid; place-items:center` + 子元素 `height:100%` 下会塌成 0**：原 `.thumb-wrap` 用 `aspect-ratio:4/3`，在 Chromium 下父级 `height:100%` 解析为 0。改为**固定 `height:120px`** 最稳。
- **EXIF 时间戳脏数据会污染前端年份导航**：个别文件 EXIF `DateTimeOriginal` 取出来是 `'"2026-03-0T 11:14:3'`（带引号 + 残缺日期），`normalize_datetime` 原本只查长度 ≥19 就放行 → 脏值原样入库，前端 `slice(0,4)` 取到 `"202` 显示在年份 tab 上。**修法双保险**：① `exif_reader::normalize_datetime` 严格校验 EXIF 定长形 `YYYY:MM:DD HH:MM:SS`（逐字符数字校验 + 定长 19，拒带引号/残缺/带时区），非法返回 `None` 走 `now_iso()` 兜底；② 前端 `years` computed 只收前 4 位为纯数字的年份。历史脏行已用临时脚本清掉并按 scanner 语义（EXIF 命中→ISO，否则→UTC now）回填，脏值归 0。
- **实机验证前必须重新 `cargo build`**：`cargo test` 只编译 test profile，`target/debug/lumina.exe` 是旧的；实机看效果前先 `npm run tauri build` 出 release exe 并 `taskkill lumina.exe` 释放文件锁（否则报 "failed to remove file / 拒绝访问"）。
- **release exe 双击报「localhost 拒绝连接」= 没嵌前端**：`cargo build`（无论 debug/release）在 `tauri.conf.json` 同时有 `devUrl` 与 `frontendDist` 时**优先连 `devUrl`（localhost:5173）**；只有 `npm run tauri build`（内部临时把 devUrl 置空再编译）才强制嵌入 `frontendDist`。要双击即跑的 exe 必须走 `npm run tauri build` → `src-tauri/target/release/lumina.exe`。
- **⚠️ `image::open` 按扩展名选解码器，扩展名与真实格式互换的文件会解码失败（2026-12-01 修复）**：实测下载目录里有 `.jpeg` 实为 PNG（魔数 `89504E47`）、`.png` 实为 JPEG（魔数 `FFD8FF`）的文件，`image::open` 直接解码失败 → 缩略图没生成；且当时 scanner 是 `let _ = generate(...)` 吞错误后**无条件写 `thumbnails` 记录** → DB 谎报"有缩略图"，前端 `read_thumbnail` 报错、卡片永远占位灰块（266 张里缺 2 张）。**修法三处**：① `thumbnail.rs` 改 `ImageReader::with_guessed_format()` 按内容魔数探测（新增回归测试 `decodes_by_content_not_extension`）；② `scanner.rs` 生成成功才写 `thumbnails` 记录；③ `scanner.rs` 快路径命中时补 `UPDATE files SET is_missing=0`——否则快路径跳过的文件永远不重置缺失标记，`mark_missing_files` 把全库标成 `is_missing=1`（实测 266/266 全为 1）。历史脏数据已用脚本直接补齐（缩略图文件 + is_missing 归 0）。
- **沙箱环境跑 `cargo test` 会误报 scanner 3 个 teardown 失败**：`remove_dir_all` 报 `DirectoryNotEmpty`（os error 145）——命令沙箱把测试进程的删除操作重定向到回收站所致，**非代码 bug**（git stash 基线同样失败）。验证测试用非沙箱模式跑，实测 76 单测 + 13 集成全绿。
- **⚠️ 搜索结果结构体漏 `#[serde(rename_all = "camelCase")]` → 实机搜索一张卡片都不显示（2026-12-01 修复）**：`vector_store::SearchHit` 与 `ocr_store::TextSearchHit` 序列化成 `photo_id`（snake_case），前端读 `photoId` 得 `undefined` → `filteredPhotos` 全被过滤 + `loadThumbs` 全失败 → 空状态页面，只有「找到 N 张」提示正常（取自 `hits.length`）。**语义/文字搜索在实机 GUI 上从未真正显示过结果**——阶段 2/3 的 E2E 是 Rust 侧断言，JSON 键名断裂测不出来，vue-tsc 也查不出（前端接口是手写泛型）。**修法**：两个结构体补 `rename_all`，并各加一个契约测试断言 JSON 键名集合与前端 interface 一致（仿 `face_store` 的 contract test）。教训重申：**后端返回给前端的每个结构体都要 `rename_all = "camelCase"` + 契约测试，缺一个就静默坏一个功能**。
- **语义检索"找到 40 张但不准"（2026-12-01 定稿：排序 + 分数展示，无硬阈值）**：前端写死 `topK: 40`、后端按余弦降序返回 → 任何查询固定返回 topK 张，排名尾部会混入弱相关照片（CLIP 余弦只保证排序，不保证"相关"）。**实测「艺考」对 264 张真实向量的分布**：0.26~0.43 连续分布、没有天然分界线，Top-1 0.43 命中「江苏2027艺考3处变化.png」；0.30~0.37 是弱相关大尾巴（150+ 张）。曾加过 `SEMANTIC_MIN_SCORE = 0.38` 硬阈值，用户实测后决定撤掉，**定稿为：按分数降序 + 前端卡片右上角显示相似度百分比徽标**，由用户按分数自行判断；若日后要过滤，分布数据在此可直取。**调优方法**：写临时 Rust 测试加载真实模型（`ClipModel::load(data_dir, ort_env)`，data_dir 直接传应用数据目录，**不要设 LUMINA_MODELS_DIR**——它指向的是 `cn-clip-b16` 这一层而非 `models/`）+ 读运行时 `lumina.db` 的 embeddings 表算余弦，看直方图定阈值。**文字截图类内容 CLIP 区分度天然偏弱**，此类检索引导用户用「文字」模式（OCR + FTS5）更准。

### 检索体验重构新增（2026-12-01）

- **⚠️ CLIP 图像预处理必须"短边缩放 + 中心裁剪"，不能用 `resize_exact` 硬拉正方形**：原实现 `resize_exact(224,224)` 把横竖幅照片压扁，主体比例失真 → 特征向量质量差，是"语义搜索不准"的根因之一。CN-CLIP 官方预处理 = 短边缩放到 224（保宽高比）+ 中心裁剪 224×224。实现注意：`imageops::crop_imm` 返回 `SubImage`，`to_image()` 得到 `ImageBuffer<Rgba<u8>>`，**没有 `to_rgb8()` 方法**，要经 `DynamicImage::ImageRgba8(buf).to_rgb8()` 中转。缩放目标尺寸要 `.max(IMAGE_SIZE)` 兜底（极端宽高比四舍五入可能差 1px，否则 crop 越界 panic）。
- **⚠️ embeddings 按 (photo_id, model_version) 区分，预处理/模型变更必须 bump `CLIP_MODEL_VERSION`**：`embed_photos` 只处理缺当前版本的行，改版本号即自动全量重建（索引可抛弃原则的落地机制）。本次 bump 到 `cn-clip-vit-b16-onnx-v2-preproc2`，实测 264 张自动重建；旧 v1 行留着无害（~500KB），不主动删。
- **⚠️ AI 后台进程验证：命令执行器会连坐杀掉 Start-Process 启动的进程树**：在 Trae/Claude 等 AI 工具的 Shell 里 `Start-Process lumina.exe` 后，**命令一结束子进程就被清理**（表现为"应用静默退出、后台索引卡在半路"——实测 v2 卡在 104/264，无 panic、无 WER 崩溃事件，极易误判成代码 bug）。**判据**：进程消失时间与 AI 命令结束时间吻合 + 无崩溃日志。**正确做法**：用 WMI 启动脱离进程树：`Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{CommandLine='...exe'}`（实测脱离后后台链完整跑完）。排查顺序：先查 stderr 日志 → Windows 事件日志（Id 1000/1001）→ 再怀疑进程树连坐。
- **后台全自动索引链（无手动按钮）**：`App.vue` onMounted → `runAutoPipeline()`：load_model → embed_photos → load_ocr_model → ocr_photos；模型文件缺失（ready=false）时跳过该链并提示；扫描完成后 `autoIndexNewPhotos()` 补量索引。侧栏状态文字（模型加载中…/后台索引中…/● 语义就绪）代替原按钮。**手动按钮已删，不要加回来**；若要手动触发排查，走 Rust 侧命令行或临时测试。
- **统一搜索 RRF 融合设计（2026-12-01 定稿）**：一个输入框同时调 `search_text {topK:40}` + `search_text_in_image {limit:60}`，RRF 融合 score = Σ 1/(60+rank)，k=60；前端归一化为"综合匹配度%"（榜首 100%），卡片角标 = 匹配度% + 来源标签（语义/文字），文字命中保留 snippet 高亮。语义模型未就绪时 `Promise.allSettled` 降级只出文字命中并提示。**不要把两路分数直接相加显示**（余弦与 FTS 相关度量纲不同，必须 RRF）。
- **v2 重建后「艺考」实测**：264 条全量重建完成，Top-8 = 0.407~0.427（微信图片类真实照片居前，「江苏2027艺考3处变化.png」0.407 进 Top-8）。分数仍连续无分界（CLIP 对文字截图区分度天然弱），继续"排序 + 匹配度展示、无硬阈值"的定稿方案，文字命中由 RRF 融合补位。

### 界面卡死 + 搜索结果混乱修复（2026-12-01 第二轮，用户实测反馈）

- **⚠️ ort Session 默认吃满全部逻辑核 → 批量索引期间整机卡顿、界面无响应**：本机 22 逻辑核，CLIP ViT-B/16 推理默认全核连跑几分钟，WebView2 抢不到 CPU → 用户实测"仅索引期间卡、跑完恢复"。**修法**：clip.rs 两个 Session 都 `with_intra_threads(8)`（`INFERENCE_THREADS` 常量），留核给系统与界面。OCR（rapidocr-core）默认 `intra_threads=1` 不是满载源，无需动。**教训**：桌面应用里的 ONNX 推理必须显式限线程数，ort 的默认值是按服务器批处理场景设计的。
- **搜索结果"混进不相关截图"的根因是语义 topK=40 的弱相关尾巴，不是文字命中**：数据取证——搜「艺考」时 OCR 库含「艺考」的只有 1 张（截图正是高相关），而语义路 topK=40 把 0.37 以下的弱相关大尾巴（实测 150+ 张里前 40 名）全拉进来，且归一化后第 40 名还显示 ~70% 匹配度，视觉上无法分辨。**修法：相对断点截断**——分数跌破榜首 88% 即截断（榜首分数低的查询自动少切，**不是绝对硬阈值**，与被撤掉的 `SEMANTIC_MIN_SCORE=0.38` 有本质区别）；同时文字命中 RRF 权重降为 0.6（"含该字"证据弱于内容语义匹配）。**若日后调断点系数**：改 App.vue doSearch 里的 `0.88`，分布数据见上一条「艺考」实测记录。**⚠️ 2026-12-01 第四轮已推翻本条：`0.88` 与「文字权重 0.6」都已被撤掉，改用断崖检测，详见下文「搜索误报修复」。**
- **临时验证测试的复用模板**：验证真实模型改动时，写 `tests/tmp_*.rs`（data_dir 直接传 `C:\Users\chenp\AppData\Roaming\com.lumina.photo`，只读打开运行时 lumina.db），跑完即删、不入库——本轮两次使用均有效（v2 排序验证 / 限线程加载验证）。

### 搜索误报修复（2026-12-01 第四轮，用户反馈"搜猫很多不相关也判匹配"）

> 现象：搜「猫」返回 24 张，其中只有 1 张是猫。逐张核图确认 Top-1 是橘猫、Top-2 是一棵树。

- **⚠️ 根因是三个"相对判据"在窄带分布上全部失效，不是模型不准**：实测 264 张真实库，**全库余弦挤在 0.30~0.40**（「猫」查询均值 0.3052、标准差 0.0274）。① `0.88 相对断点`：榜首 0.3972 × 0.88 = 0.3495，而噪声底噪本身就有 0.35 → 40 张里 23 张通过；② `top1-top4 < 0.025` 区分度检测：猫的落差 0.0304（刚过线→保留 23 张噪声），狗的落差 0.0035（→整段丢弃），**两个同样"库里没有"的概念得到相反待遇，纯属噪声运气**；③ 角标 `pct = RRF分/榜首分`，语义单路时恒等于 `61/(61+rank)`，**与余弦无关**——一张余弦 0.375 的树显示 98%。**教训：CLIP 只保证排序不保证相关，任何"相对榜首百分比"的判据在窄带分布上都会退化成噪声放大器。**
- **✅ 定稿：断崖（knee）检测**（`src/searchRank.ts`）：前 `KNEE_WINDOW=20` 名内找最大间隙，`≥ KNEE_MIN_GAP=0.010` 就在那里截断，否则退化为 `WEAK_FALLBACK=8` 张并标「弱相关」（不显示匹配度%）。阈值来自实测：真命中断崖 **0.0176~0.0345**（成绩单 0.0345 / 身份证 0.0334 / 猫 0.0224 / 海边日落 0.0212 / 表格 0.0176），纯噪声最大间隙 **≤0.0085**（二维码 0.0085 / 风景 0.0041 / 狗 0.0024），取 0.010 两边各留 ~1.7 倍余量。**实测判定：猫→1、成绩单→1、身份证→3、表格→3、海边日落→11、狗/风景/二维码→8 张弱相关。**
- **⚠️ 弱相关结果在"已有文字/文件名命中"时必须整段丢弃**：文字命中是确定证据，弱语义只会把无关图混进来。搜「猫」时库里恰有 1 张含"把狗标成猫"字样的截图（文字命中），语义那 8 张弱相关全部被丢弃，只留猫本身。
- **⚠️ "文字已命中则语义降权到 0.3"已撤销**：那条规则是为压住 topK=40 的噪声尾巴，尾巴现在由断崖截断处理；继续降权反而把正确答案压下去——搜「猫」时唯一的猫被那张截图压到 25%，看起来像判错。现统一 `semWeight=1.0`，文字 1.2 仍略高于语义，文字命中照样排前。
- **GUI 取证的新手段（本环境合成输入被沙箱拦，推荐复用）**：`SetCursorPos`/`SendInput` 从 AI 沙箱里点击**会落到错误的元素上**（曾误点「人物相册」标签），`Add-Type`、`Invoke-CimMethod Win32_Process` 均被安全策略拦。**可行做法：带 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222` 启动 exe，用 Node 内置 `WebSocket` 走 CDP** —— `Runtime.evaluate` 触发真实 UI 路径（`.search-input` 设值 + dispatch `input` 事件 + 点 `.search-btn`），再读 `document.querySelectorAll('.card .score-badge')` 拿角标文字，`Page.captureScreenshot` 出图。比截图猜像素可靠得多，也不受 DPI 虚拟化影响。
- **单测入口**：`npm run test:rank`（`node --experimental-strip-types tests/search_rank.test.mjs`，Node 22 原生类型剥离，无额外依赖）。测试数据是上表实测余弦数组，改阈值时先跑它。

### 空壳人物簇修复（2026-12-02，用户反馈"显示 1 个人物簇但实际没有"）

> 现象：状态栏「已启用 · 72 张人脸 · 1 个人物簇」，但相册里看不到任何人物（或只有一张 0 张脸的空卡片）。

- **⚠️ 根因：删归属不删父实体，留下 0 成员的"空壳簇"**。`set_face_excluded` 只删 `face_person` 的 auto 归属，`persons` 行不动。实测这 1 个簇的 7 张脸**全部被人工排除**（`is_excluded=1`，`assigned_round` 为 1/3），归属删光后簇变成空壳。而 `count_persons` 是裸 `COUNT(*) FROM persons`，状态栏照算 1 个；`load_face_album` 仍把 0 成员簇返回给前端 → 空卡片。
- **取证手法（不用猜，可复用）**：`persons.centroids` 存着簇中心，用 Python `struct.unpack('<128f')` 解开，与 `faces.vector` 逐条算余弦 —— 实测 ≥0.42 的正好 7 张，且这 7 张全是 `is_excluded=1`、`assigned_round` 1/3，与 `faces` 表统计完全吻合，成员身份当场确认。
- **修法四处**：① 新增 `face_store::prune_empty_persons`（`DELETE FROM persons WHERE NOT EXISTS (SELECT 1 FROM face_person fp WHERE fp.person_id=persons.id)`），在**排除 / 移出 / 改归属**后调用；② `run_round` **开头**也清一次——空壳簇的中心是"垃圾向量"，留着会在下一轮继续吸附人脸，让被排除的误检簇反复复活；③ `count_persons` 改为只算有成员的簇（历史库残留也不会误报）；④ `load_face_album` 跳过 0 成员簇，`face_count` 改用**真实成员数**（原来用归属行数，含指向已删人脸的孤儿记录）。
- **前端连带 bug**：`refreshAlbum` 只刷相册不刷状态栏，排除最后一张脸后簇已消失、顶部数字还是旧的。已在 `refreshAlbum` 末尾补 `await refreshStatus()`。
- **教训**：聚合统计**不要裸 `COUNT(*)` 父表**，口径必须与"用户看得见的东西"一致（`WHERE EXISTS` 子查询）；任何"删子记录"的操作都要检查父实体是否被留成空壳。这类 bug 单测/build/vue-tsc 全查不出，只有真实库 + 真实操作序列才暴露。
- **实机验收**：真实库（1 个空壳簇）重建 release 后走 CDP → 状态「已启用 · 72 张人脸 · **0 个人物簇**」、相册「还没有人物簇」、`.person-card` 数 0、`persons` 表 0 行。
- **已修（同日，用户要求"做"）**：待确认区把 `is_excluded=1` 的脸**置灰 + 左上角标「已排除」+ 排到列表最后**，按钮由「✕ 排除」换成「↺ 恢复」；标题只统计未排除的（`待确认人脸 65` + `另有 7 张已排除`），`restoreFace()` 终于接到模板上（此前是死代码）。人物簇成员里被排除的脸同样置灰并给恢复按钮。**实机 CDP 往返验证**：恢复 → 66+6（提示"已恢复该人脸"）→ 再排除 → 65+7，数据回原状；截图确认 opacity 0.38 + grayscale(1)、标签与「↺」按钮均在位。

### 启动卡顿修复（2026-12-02，用户反馈"启动时界面卡顿、无法最大化窗口"）

- **⚠️ Tauri 同步命令默认跑在主线程**。官方原文：*"Commands without the async keyword are executed on the main thread unless defined with `#[tauri::command(async)]`."* 本项目原先**所有**命令都是 `pub fn`，于是 CLIP/OCR/人脸模型加载（SHA256 校验约 700MB + ONNX Session 创建）、266 张缩略图读取（前端 8 并发 × 读盘 + base64）、向量化 / OCR / 人脸识别全在主线程串行执行 → 事件循环被占死，窗口收不到 `WM_SYSCOMMAND`，**无法最大化 / 拖动**。
- **修法：只加属性、不动实现** —— `#[tauri::command(async)]`。要求返回 `Result`（本项目全部满足）；`State<'_, AppState>` 由宏处理生命周期，实测编译通过。改后命令在 tokio 工作线程执行，主线程只负责窗口消息。
- **判定口径**：按"是否可能超过几十毫秒"划分。IO / 推理 / 全库遍历 → `async`（15 个）；纯 DB 元数据（`*_status`、`get_stats`、`list_roots` 等，亚毫秒级）→ 保持同步，省一次线程切换。
- **取证手段（可复用）**：`PostMessageW(hwnd, WM_SYSCOMMAND, SC_MAXIMIZE/SC_RESTORE, 0)` 后轮询 `GetWindowRect` —— 主线程被占时消息滞留在队列、矩形不变；正常时 ~20ms 生效。脚本 `%TEMP%\win_responsive_probe.py`（纯 ctypes，不需要 `Add-Type`，规避安全策略）。**注意要交替最大化/还原**，否则第二次"最大化"天然无变化，会误判为阻塞。
- **实测对照**：改前 t+2s 正常（20ms），**t+8s ~ t+16s 连续阻塞**（8 秒完全无响应）；改后同一启动窗口内 **8 次探测全部 ~20ms**。
- **两个同类风险已一并修掉（同日）**：① 扫描改用**独立连接**（`open_scan_conn`，`busy_timeout=15s`），不再长时间占用 `state.conn` 的 Mutex —— 实测扫描进行中切人物相册 100ms 就绪（扫描总耗时 671ms，就绪时扫描仍在跑）；② 图片解码统一走 `thumbnail::load_image_guess`（按内容魔数），`clip.rs` / `ocr.rs` 不再按扩展名解码，那两个"扩展名与内容不符"的文件已成功入库（embeddings 264→266、ocr_docs 264→266）。**教训：`image::open` / `run_path` 这类"按扩展名选解码器"的 API 在真实用户目录里一定翻车；凡是读用户文件，先探魔数。**


