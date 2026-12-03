# Lumina 项目长期记忆（策展版）

> 详细进度见 `STATUS.md`；每日流水见 `.workbuddy/memory/YYYY-MM-DD.md`。
> 本文件只记**跨会话仍然成立**的定稿决策与纪律，不记流水。

## 当前进度

- 阶段 0~4 已完成并实测通过（扫描 / 缩略图 / 语义检索 CN-CLIP / OCR 检索 PP-OCRv5+FTS5 bigram / 人脸聚类 YuNet+SFace）。
- **下一步 = 阶段 5：任务队列 / 断点续跑 / WAL 恢复 / 稳定性**。
- 验收基线：`cargo test`（74 单测 + 13 E2E）、`npm run build`、`scripts/doctor.sh`（42 项）全过。

## 定稿技术选型（勿轻易改动）

| 领域 | 定稿 | 理由 |
|------|------|------|
| 人脸检测/识别 | YuNet + SFace（opencv_zoo，Apache-2.0，**权重可商用**） | InsightFace 权重带非商业限制，与红线冲突；digiKam 8.6+ 同款 |
| ONNX Runtime | `ort 2.0.0-rc.15` + `load-dynamic` + api-24 | ort 1.x 全 yanked；GitHub 不可达改运行时加载 DLL |
| 语义检索 | CN-CLIP（`felixdu/chinese-clip-vit-base-patch16-onnx`）+ USearch | sqlite-vec 仍是 pre-v1 |
| OCR | rapidocr-core 0.3.1（精确锁 ort=2.0.0-rc.15）+ 自建 bigram 索引 | FTS5 unicode61/trigram 对中文均不可用 |
| 缩略图 | 纯 Rust `image` crate + `Thumbnailer` trait | libvips 在 Windows 分发复杂，trait 抽象后替换不动调用方 |

## 结构性约束（踩过才知道的）

- **`EnvironmentBuilder::build()` 同进程只允许成功一次** → `model_registry::build_ort_environment` 必须是 `OnceLock` 进程级单例，CLIP/OCR/人脸共用同一个 `Environment`。
- **迁移只能用 `ALTER TABLE ADD COLUMN`，绝不能重建表** → `face_person.face_id` 对 `faces(id)` 有 `ON DELETE CASCADE`，重建表会连带删掉全部人工归属。ADD COLUMN 不支持 `IF NOT EXISTS`，幂等靠 `PRAGMA table_info` 列检查。
- **`@tauri-apps/api` 的 npm 版本必须与 Rust `tauri` crate 同 major.minor**，否则 CLI 报 "version mismatched" 拒绝启动。当前 `~2.12.5` ↔ `tauri 2.12.7`；想升 Rust 侧到 2.13.0 需连带升 `tauri-plugin-dialog`（它锁 `tauri-utils ~2.10.4`，与 2.13.0 要求的 `~2.11.0` 冲突）。
- **scanner 按 content_hash 去重** → 造"同图不同文件"必须改内容（如缩放 95%），复制文件不会被索引。
- **前后端字段契约要用测试钉死**：serde 与前端 TS 接口字段名不一致时 `vue-tsc` 查不出（前端接口是手写泛型，无运行时校验），只会在用户点按钮时静默拿到 `undefined`。后端结构体统一 `#[serde(rename_all = "camelCase")]`，并在 Rust 侧加契约测试断言 JSON 键名齐全。
- **契约快照必须双向校验**：`src-tauri/tests/hardening.rs` 的期望键名从前端 TS interface 抄来（`assert_keys`），`tests/contract.test.mjs` 再反向读前端源码验证快照未漂移——单靠后端序列化结果自证等于没测。这套已抓到真漂移（`ThumbVerifyResult` 缺 `total`）。解析 TS interface 必须花括号深度感知（一行多字段 + 内联对象），按行 split 必漏。
- **全量回归入口 = `bash scripts/test-all.sh`**（11 组：lib 186 + hardening 9 + 启动 E2E 2 + 前端 4 组 + 真实模型 E2E 13 + 真机监听 E2E 3 + check-specs + doctor）——新增测试要接进去，`--no-e2e` 也要跑 hardening / 启动 E2E（都不依赖模型）。`cargo test --lib` **不跑** `tests/` 下的集成测试，别拿它冒充全量。
- **真机非破坏用例的做法**：`data_dir` 无环境变量覆盖（Tauri `app_data_dir()` 固定），启动 GUI 必碰真实库 → 用 `start_watch` + 真实 notify OS 事件 + **临时 SQLite 库**跑完整 worker→flush 链路（`tests/watch_e2e.rs`）。`start_watch` 返回后 worker 才异步建 OS watcher，测试须等 ~400ms 再写首文件；Windows notify 批量创建不保证每文件一个 Upsert 事件（`upserted` 会波动，目录级事件走 ScanDir 兜底），断言钉 files 行数而非 upserted。CDP 9222 实测不可达，GUI 首屏渲染时刻测不了，**不得拿后端 `try_init` 耗时冒充首屏**。
- **WAL 并发测试的主连接不能提前 drop**：多线程 claim 同一文件库时，最后一个连接关闭会 checkpoint 并删 `-shm`/`-wal`，此时并发打开会报 `attempt to write a readonly database`；setup 连接要活到所有子线程 join 完。
- **日志性能监控的定稿做法**：`log_duration!`（`logging.rs`）统一输出 `[perf] op=.. elapsed_ms=.. extra`，DEBUG 级（生产 `LUMINA_LOG_LEVEL=info` 可整体关掉高频打点）；热点 = 启动/三个模型加载/index_one/watch_flush/list_photos_page/search_text。聚合用 `scripts/perf-report.py`（`npm run perf:report`）。**现有日志只是取证日志**：模型加载的 `Instant` 原本只塞返回 JSON 没落盘，靠时间戳差只能算单点间隔，无 request ID 串不成链路。实测证据走 `tests/perf_e2e.rs` 临时库真实扫描，别拿合成数据当证据。
- **进程级全局状态的单测必须串行**：logging 是 `Mutex<Option<LogState>>` 全局单例，多个测试同时 init/置 None 会互相覆盖目录导致随机失败；用 `static Mutex<()>` 守卫所有写全局 STATE 的用例。

## 实机取证纪律（本项目血泪）

1. **抓图必须 DPI-aware**：DPI-unaware 进程调 `GetWindowRect`/`CreateCompatibleBitmap` 拿到的是虚拟化逻辑坐标，而 `PrintWindow` 画的是物理像素 → 位图小 1/dpr，截图右侧被切掉一条，**极易误判成"页面横向溢出"**。判据：截图里侧栏 CSS 300px 实测 374px（≈dpr 1.25）即踩坑。用 `scripts/capture_window.py`。
2. **屏幕坐标必须同源同轮**：截图 → 读窗口 origin → 换算 → 点击，四步要在同一轮完成；应用重启后 origin 会变，用旧 origin 会点错元素（曾误判成"点一次就启用了人脸识别"）。
3. **产品有疑问先埋点看事件时序**，不要靠截图猜。阶段 4 的临时埋点直接拿到 `GATE BUTTON clicked → open=true → CONFIRM BUTTON CLICKED → applyEnable() → open=false`，一次说清。
4. **实机验证前必须重新 `cargo build`**：`cargo test` 只编译 test profile，`target/debug/lumina.exe` 还是旧的。

## 模型文件存哪里（反复被问，已定稿）

- **应用运行时读的是 `%APPDATA%\com.lumina.photo\models\`**（`model_registry::models_dir` 用 `data_dir` 定位；Tauri `app_data_dir` 在 Windows = `%APPDATA%\<identifier>` = `com.lumina.photo`）。**不是**仓库 `C:\Git\Lumina\models\`。
- 仓库 `models/`（CLIP 734M / OCR 36M / 人脸 38M，共 808M）被 `.gitignore` 忽略，是「已下载待归位」的落脚地，不是应用读取位置。
- **已就位**：三子目录已拷到 `%APPDATA%\com.lumina.photo\models\{cn-clip-b16,ppocr-v5,face}`，直接双击 release exe 即可，**无需设任何 `LUMINA_*` 环境变量**。
- `LUMINA_MODELS_DIR` / `LUMINA_OCR_MODELS_DIR` / `LUMINA_FACE_MODELS_DIR` 是官方覆盖入口（团队共享盘等场景用），但每次启动要 set，不如放 APPDATA 省心。
- **前端「加载模型」≠ 报错**：`ready`（文件齐全）与 `loaded`（已加载进内存）是两个状态。文件在 APPDATA 后冷启动 `ready=true` 黄条消失，但按钮仍显示「加载模型」（因 `loaded=false`），**点一次**真正载入内存后即变「生成索引」+ 绿点。OCR / 人脸同理。
- 定位"应用实际读了哪个模型路径"的可靠手段：临时在 `commands.rs::model_status` 里把 `status.vision_path/dll_path` 等写到 `data_dir/.model_dbg.txt`，跑一次读它，再删调试代码（`data_dir` 即真实落点，可顺带确认）。

## 项目红线

- 原图**永不移动 / 重命名 / 删除**；索引是可随时重建的衍生数据。
- 模型加载前**强制 SHA256 校验**，不符拒绝加载。
- 默认**纯 CPU**，GPU 需显式开启 + 自检。
- **隐私功能启用 / 数据删除操作一律二次确认**（前端弹窗 + 服务端 `confirm=true` 兜底）；取消 / Esc / 点遮罩一律视为未确认。已实测：点「取消」不触发 applyEnable、不改任何状态。
- **交付必实测**：所有脚本/代码/文档都要真跑过并验证，不拿 build 或单测冒充可用；证据类产物不得伪造。
- 引入新依赖前先走 `.ai/prompts/02-引入依赖核查.md`；Copyleft 项目只借鉴思路，绝不拷贝代码。
