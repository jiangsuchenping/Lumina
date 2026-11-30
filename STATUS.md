# Lumina 项目状态（交接班记录）

> 这是给 AI 同事看的"当前进度看板"。任何工具介入本项目，**先读 `AGENTS.md`（规则），再读本文件（进度）**。
> 每次完成一个阶段或做出重要决策，必须更新本文件。权威进度以本文件为准，不靠聊天记录。
> **注意**：`CLAUDE.md` 通过 `@AGENTS.md` 导入，内容在会话启动时加载一次。会话中途若本文件被更新，需重开会话才能拿到最新进度。

**最后更新**：2026-11-30 12:28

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

**阶段 0（数据模型）和阶段 1（扫描与浏览）已完成并实测通过，产品核心链路可跑：添加目录 → 扫描 → 缩略图网格浏览。下一步是阶段 2：CN-CLIP 语义检索。**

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
| **GUI 实机启动** | `target/debug/lumina.exe` | **2026-11-30 实测：窗口标题 Lumina、进程响应中、WebView2 已渲染、运行时 DB 26 表 user_version=2** |
| 多目录 + 排除目录管理 | `migrations/0002_scan_excludes.sql` + `commands.rs` + `App.vue` | Windows Search 风格：勾选/启停/删除/全部扫描 + 原生目录选择 + 排除子树；13 项 Rust 单测通过 |
| 迁移脚本 | `migrations/0001_init.sql` | 25 张表，7 项单测通过，SHA256 已记录 |
| 跨平台同步 | `.ps1`（Windows）+ `.sh`（Mac/Linux） | 双平台实测，安全冲突分支验证通过 |
| 开工自检 | `scripts/doctor.sh` | 26 项全通过 |
| 首次提交 | commit `5dfa165` | 已推送 origin/main |
| 阶段 1 扫描核心 | `src-tauri/src/{scanner,db,hash,exif_reader,thumbnail}.rs` | 目录扫描 + 增量比对 + 内容哈希去重 + EXIF + 缩略图，9 项单测通过 |
| 阶段 1 命令桥接 | `src-tauri/src/commands.rs` | 6 个 Tauri 命令（增删根目录/扫描/列表/统计/缩略图） |
| 阶段 1 前端 | `src/App.vue` | 目录管理 + 网格浏览 + 年份尺 + 扫描进度，npm build 通过 |
| 第三方致谢 | `THIRD_PARTY_NOTICES.md` | 阶段 1 全部依赖许可证已登记，Copyleft 零引入 |

## 未完成 / 下一步（⬜）

按 `docs/Lumina-技术评审与修订方案.md` 第 10 章的 8 阶段路线图执行：

| 阶段 | 目标 | 当前状态 |
|------|------|---------|
| **0. 数据模型** | 迁移脚本 + 单测 + Rust 工程骨架 + 跨平台同步 + 自检 | ✅ 完成（commit 5dfa165，已推送） |
| **1. 扫描与浏览** | 目录扫描 + EXIF + 缩略图 + 网格/年份尺 | ✅ 完成（9 单测 + 前端构建通过；缩略图用纯 Rust image crate，trait 预留 libvips） |
| **2. 语义检索** | CN-CLIP ONNX + USearch + 搜索 UI | ⬜ **下一步就做这个** |
| 3. OCR 检索 | RapidOCR + FTS5 + 高亮 | ⬜ 未开始 |
| 4. 人脸聚类 | FIQA + 增量 DBSCAN + 人工修正 | ⬜ 未开始 |
| 5. 任务与稳定性 | 任务队列 + 断点续跑 + WAL 恢复 | ⬜ 未开始 |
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

1. 跑 `bash scripts/doctor.sh` 自检（26 项全过才开工）。
2. 读 `AGENTS.md`（规则）+ 本文件（进度）。
3. 任务涉及代码/schema/依赖时，读 `.ai/skills/lumina-arch/SKILL.md`（架构规范）。
4. 需要技术细节时，读 `docs/Lumina-技术评审与修订方案.md` 对应章节。
5. 确认当前阶段，**只推进当前阶段**，不要跳阶段。
6. 做完按上面的「状态更新协议」更新本文件。

## 阶段 2 的具体起点（给下一个接手的同事）

- **输入**：方案文档第 10 章阶段 2 + 第 4 章借鉴清单 + ADR-002。
- **要做**：
  1. 下载 CN-CLIP ViT-B/16 ONNX（视觉 330MB + 文本 391MB，opset 18），加载前校验 SHA256（红线）。
  2. 接入 `ort` crate（ONNX Runtime，MIT）进程内推理，默认 CPU；建 `model_registry` 记录版本。
  3. `VectorStore` trait 落地：小库暴力扫描对照 + USearch（Apache-2.0）主实现。
  4. 扫描流程里追加向量化任务，写入 `embeddings` 表（带 model_version）。
  5. Tauri 命令 `search_text(query)` + 前端搜索框，Top-K 结果回填网格。
- **验收**：中文自然语言搜图 Top-10 命中率可用；端到端 P95 ≤ 1.5s（10 万张基线）；`cargo test` / `npm run build` / `doctor.sh` 全过。
- **约束**：先分析后编码；改动最小化；交付必实测；新增依赖先走 `.ai/prompts/02-引入依赖核查.md`；CN-CLIP 用现成 ONNX 不自行导出；模型加载前 SHA256 校验；默认纯 CPU。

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
