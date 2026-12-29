# Lumina 项目 · 长期工作约定（跨会话，2026-12-08 精简重写）

> 只留「跨会话仍然成立」的东西。逐日细节看 `.workbuddy-ai/memory/YYYY-MM-DD.md`，进度真值看 `STATUS.md` + `specs/*/TASKS.md`。

## 一、工作流程铁律（用户明确要求）

### 约定 0 · 排障先看日志（2026-12-03）
- 用户报问题，第一动作是读 `<data_dir>/logs/lumina-YYYY-MM-DD.log`（发布版 `%APPDATA%\com.lumina.photo\logs\`），不是凭现象推代码。日志含前端全局错误（`log_frontend`）。
- 新增路径必须留日志：启动、扫描开始/结束、标缺失数量、watcher flush 统计、队列 claim/settle/失败、用户命令。缺省级别 **debug**；`LUMINA_LOG_LEVEL` 调高、`LUMINA_LOG_STDERR=1` 同步终端。
- 写日志失败只降级到 stderr，绝不 panic；每条 flush 落盘（强杀现场不丢）。模块 `src-tauri/src/logging.rs`，入口在 `lib.rs` setup 最前。

### 约定 1 · 每完成一个小任务立即同步文档（2026-12-02）
粒度＝一个可独立验证的单元（一条规范的一个阶段，或一次 commit）。动作四件套：
1. `STATUS.md`：「最后更新」前置一句 + 「已完成」表 + 阶段状态行（最小改动，遵守其状态更新协议）。
2. 对应 `specs/<feature>/`：`TASKS.md` 进度数字 + 勾选 + 「验证：」证据同行 + 完成记录；`SPEC.md` 状态行；`specs/README.md` 状态行。
3. `node scripts/check-specs.mjs` 必须通过（进度数字须等于实际勾选数）。
4. 追加 `.workbuddy-ai/memory/YYYY-MM-DD.md`（append-only）。
**不要**攒批回填、不要改完代码忘改 STATUS、不要提交后才第一次更新文档。

### 约定 2 · git 提交/推送要用户明确指令
- 改完不 `git add/commit/push`、不 `stash/checkout/reset`、不建分支；只读 git 随时可用。
- 用户明确要提交：`git add` 目标文件（排除 `.workbuddy-ai/`）→ `git status --short` 核对 → `git commit -F -` → `git show --stat HEAD` 复核。

## 二、环境与 DoD（Windows + Git Bash）

- **PATH**：沙箱 Bash 无 cargo。`cargo test` / `npm run tauri build` 前先 `export PATH="/c/Users/<你>/.cargo/bin:$PATH"`，否则 `tauri build` 报 `cargo metadata ... program not found`。
- **全量测试**：`bash scripts/test-all.sh` 前台会被沙箱 SIGTERM，**用后台任务（`run_in_background: true`）一次跑完**（实测 6m44s、EXIT=0、26 组）。别再默认逐组复跑。
- **四条 DoD**：`cargo test --lib` / `cargo check --lib`（0 源码 warning；唯一噪音是 Windows 增量锁 `os error 5`，用 `grep -E '\-\-> src'` 判定）/ `npm run build`（vue-tsc）/ node 组（`test:rank`、`test:lru` 等 15 组）。
- **编辑纪律（铁律 3）**：同一文件多处编辑**必须分多条消息**（同消息会静默丢改动且都报 success）；改完 `grep -n` 回读核对。`replace_all` 只对逐字相同片段生效。
- **.NET 侧**（若碰其他项目）：编译走 `C:\tmp\wsbuild.cmd`，**不要用 `env` 注入 ProgramFiles(x86)**（沙箱吞输出、假成功）。
- 规范校验器 `node scripts/check-specs.mjs`：「验证：」证据**逐行**判定，必须与 `- [x]` 同行。

## 三、当前进度快照

**一句话**：阶段 0~4 完成；阶段 5（P0-1~P0-6）与阶段 6（P1-x）代码与自动化验收全部完成，**剩余只有需要用户本人操作的真机用例**（RSS/遮挡/CDP/UNC/破坏性），执行前不标「已验收」。

| 规范 | 进度 | 剩余 |
|---|---|---|
| P0-1 队列+续跑 / P0-2 失败重试 / P0-3 崩溃恢复 / P0-4 虚拟滚动 / P0-5 索引诊断 / P0-6 文件监听 | 25/27、15/17、17/18、17/19、19/21、24/26 | 真机 A/B/C/D/E/F 组 + SPEC 翻「已验收」 |
| P1-9 tag-ui / P1-10 rating-ui / P1-11 rating-filter / P1-12 rating-badge | 16/16、11/11、12/12、12/12 | 真机 P/Q/R/S 组 |
| P1-13~P1-16 自动化减负（C/D/B/A 组） | 14/14、13/13、12/12、12/12 | 真机只复核界面/帧率/RSS |
| P1-17 color-backfill-ui / P1-18 watch-rescan-ui | 12/12、11/11（2026-12-08 入口合并） | 真机 Z 组 / U 组（改对 ▶ 复核） |
| P1-19~P1-22（F3/E6/F6 自动化 + 测试入口修复） | 8/8、8/8、8/8、— | 真机只核界面 |
| P2-1 archive-rules | 18/18 已验收 | GUI 走查留用户 |
| P2-2 online-update（在线升级） | 12/13 | 真机 T4–T6（需先发布 v0.1.1） |

- **真机用例统一入口**：`docs/真机验收操作手册.md`（57 项分 4 批，标出「自动化已覆盖、真机只复核什么」）。增删用例要同步手册 + 勾选表。
- **数据目录真值 `%APPDATA%\com.lumina.photo\`**（identifier = `com.lumina.photo`；早期文档里的 `com.lumina.app` 是错的）。

## 四、踩过的坑（按主题合并，均可复用）

**在线升级（P2-2，2026-12-08）**
- 用官方 `tauri-plugin-updater` + `tauri-plugin-process`；清单放 GitHub Release 资产 `latest.json`（`releases/latest/download/latest.json`），公钥进 `plugins.updater.pubkey`（**必须是内容不是路径**），私钥在 `C:\Users\<你>\.tauri\lumina.key`（**不在库内，丢了就无法再推送更新**）。
- **权限坑**：`process:allow-relaunch` 不存在，只有 `process:default` / `allow-exit` / `allow-restart`；写错会在 tauri-build 权限校验阶段编译失败。
- **NSIS 缓存坑**：构建要下 `nsis-3.13.zip` 与 `nsis_tauri_utils.zip`；缓存目录名是 `%LOCALAPPDATA%\tauri\NSIS-3.13`（把已有 NSIS 树复制过去可跳过前者），后者下载 502 时**重试一次**即过（curl 手下的 zip 会被锁成不可读，别走这条路）。
- 发版三件套：`bundle/nsis/Lumina_<ver>_x64-setup.exe` + `.sig` + `release/latest.json`（`node scripts/gen-latest-json.mjs`）；流程见 `docs/发版与在线升级.md`。版本号三处（tauri.conf.json / Cargo.toml / package.json）必须同步。
- 绿色 zip 里的 exe **不在安装目录**，在线升级覆盖不到；只有 NSIS 安装版能被自动升级。

**架构/语义**
- **软删除标志位必须一次改全可见性过滤**：`files.is_missing=1` 只标数据，`dedupe::photo_visible_where` 与 `visible_file_path_select` 都要带 `is_missing=0`，否则「删了还在、点定位报文件不存在」。判定删除是否生效要看**两层**：`photos` 行数（不删）与 `stats()` 可见数（下降）。
- **同一能力三个入口 = 用户必然问「重复吗」**：加新 UI 入口前先查已有入口是否已覆盖同一后端调用。本轮删掉最弱的「重扫目录」下拉（`watch_rescan` 返回无 added/skipped/errors、无 `scan-progress`），保留目录行 ▶ 与「全部扫描」。
- **按钮反馈不能只写全局提示条**：`message` 条被 `v-if="message && !faceMode"` 门控，人物视图点击侧栏按钮＝完全无反馈（用户报「点击无反应」）。反馈要贴在**按钮附近**且不依赖当前视图（`faceBackfillMsg`）。
- **盘点前后端断链**：Python 从 `lib.rs` 的 `generate_handler![...]` 取后端命令集，从 `src/**/*.ts|vue` 正则 `invoke\("cmd"` 取前端集，差集即候选（剔除模块名误匹配与有意 legacy）。P1-9~P1-12/17/18 都是这个模式。
- **自动化抓到缺陷先判断「代码错还是文档错」**：以 SPEC 设计意图与产品红线为准；文档写反就修文档（P1-15 B5「忽略不可逆」实为可逆）。

**测试方法**
- **反向验证**：新增回归单测后故意还原缺陷，确认测试会 FAILED，否则可能是假保护。
- **判断「事件是否由本次操作产生」用增量计数**（`scans > scans_before`），不能用累计存在性。
- **纯函数断言要按实际计算核对**；实现与旧逻辑逐字等价时改测试，不要为过测试反改实现。
- 证据里的数值必须真跑出来再写（`cargo test -- --nocapture`）；进度数字按实际复选框数核对。
- **文档声称「某用例不进某组」必须落到执行入口**（`#[ignore]`/filter），否则 L1 组照样把它跑进去。
- `.unwrap_err()` 要求 `Ok` 类型实现 `Debug`（`PhotoPage` 没有，用 `.err().expect(...)`）。

**crate / 前端细节**
- `image` 0.25：无魔数文件 `with_guessed_format()` 不报错，`.decode()` 才失败，错误串前缀「解码失败」→ 归类 `unknown`，不硬凑 decode。凡读用户文件先探魔数。
- `notify` 6.1.1 变体名要先核实；UNC 走 PollWatcher（60s 固有延迟），映射盘 `Z:\` 只按 `\\` 判 UNC 会漏（靠 30s 离线探测 + 启动对账兜底）。
- Vue `v-for` 内 `ref` 会收成数组（`Array.isArray(raw) ? raw[0] : raw`）；面板控件改 `draft` 后不要额外 emit（`watch(draft)` 已覆盖）。
- vite 清 `dist/` 偶发 `[safe-delete] ETIMEDOUT`（`vue-tsc` 已过）→ `rm -rf dist` 重建，与代码无关。
- `grep -c` 期望 0 命中时退出码 1 会让 Bash 显示 Exit 1，是预期不是失败。

## 五、沙箱能力边界（重要）

- **沙箱 agent 无法启动可交互 GUI 真机**（2026-12-08 实测）：从 agent 会话启动 `lumina.exe`，进程在、窗口标题正常，但前端空白 + CDP 悬挂 + 今日日志 0 字节；用户桌面双击完全正常。**判断看日志是否生成，别只看进程状态**。GUI 真机自动化在本环境不可行 → 走纯库层 Rust e2e，或「用户启动 + agent 只读连接」。
- 因此 A5（RSS）/B6（遮挡）/F7/F9（CDP/UNC）/D2（帧率）/D5（截图）等只能留用户手工执行。
