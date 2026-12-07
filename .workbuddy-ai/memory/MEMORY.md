# Lumina 项目 · 长期工作约定（跨会话）

## 工作流程铁律（用户明确要求）

### 约定 0：开发/排障优先使用日志（2026-12-03 用户明确要求："以后开发或解决问题都优先使用日志"）

- **先看日志再猜**：用户报告问题时，第一动作是读 `<data_dir>/logs/lumina-YYYY-MM-DD.log`（发布版在 `%APPDATA%\com.lumina.photo\logs\`），不是凭现象推代码。日志同时记录前端全局错误（`log_frontend` 命令）与后端关键流程。
- **新增路径必须留日志**：启动阶段、扫描开始/结束、标缺失数量、watcher flush 统计、队列 claim/settle/失败、用户主动命令（run/pause/resume/rebuild）都要有 `log_info!`/`log_debug!`；异常用 `log_warn!`/`log_error!`。缺省级别 **debug**（开发阶段优先留证据），可用 `LUMINA_LOG_LEVEL` 调高、`LUMINA_LOG_STDERR=1` 同步打终端。
- **日志不能拖垮业务**：写失败只降级到 stderr，绝不 panic；每条 flush 落盘（强杀/崩溃现场不丢）。
- 日志模块：`src-tauri/src/logging.rs`；入口在 `lib.rs` setup **最早**处（连 startup 失败也要留痕）。

### 约定 1：每完成一个"小任务"立即同步进度到文档（2026-12-02 用户原话："要求每次完成一个小任务后都要更新最新的状态"）

**"小任务"的粒度**：完成一个可独立验证的单元即算一个 —— 一条规范的一个阶段（如 P0-4 的后端 3 命令、前端网格、文档回填各算一个），或一次 `git commit`。
**必须做的动作**：
1. 更新 `STATUS.md`（"已完成"表 + "未完成/下一步"表的阶段状态行）——最小改动，不重写整个文件（遵循其"状态更新协议"）。
2. 更新对应 `specs/<feature>/TASKS.md` 的「当前进度」数字 + 完成记录；`SPEC.md` 状态行；`specs/README.md` 实现状态行。
3. 跑 `node scripts/check-specs.mjs` 确认校验器通过（进度数字、"验证："证据、跨规范依赖都要过）。
4. 在 `.workbuddy-ai/memory/YYYY-MM-DD.md` 追加当日日志（append-only）。
**不要做的**：攒着多个小任务一起回填；改完代码忘改 STATUS/README；提交 git 后才第一次更新文档。

### 约定 2：git 提交与推送需用户明确指令（沿用既有纪律）

- 改完代码**不主动** `git add`/`commit`/`push`，把改动留在工作区、在回复里说清"改了哪些文件、未提交"，等用户明确说"提交/推送"再动。
- 用户明确要提交时：`git add` 目标文件（**排除 `.workbuddy-ai/`**，每日日志不入库）→ `git status --short` 核对暂存清单 → `git commit -F -`（多行消息用 here-doc）→ `git show --stat HEAD` 复核只有自己的文件。
- 只读 git（`status`/`diff`/`log`/`show`）随时可用。

## 环境要点（本机 Windows + Git Bash）

- 编译验证走 `C:\tmp\wsbuild.cmd`（内部 `set "ProgramFiles(x86)=..."` 再 call build.cmd）；**不要用 `env` 注入 ProgramFiles(x86)**（沙箱会静默吞输出，假装成功）。
- `cargo check/test` 在 `src-tauri/` 下直接跑可用；唯一 warning 噪音是 Windows 增量编译锁 `os error 5`，用 `grep -E '\-\-> src'` 确认无源码级 warning。
- 四条 DoD：`cargo test --lib` / `cargo check --lib`（0 源码 warning）/ `npm run build`（vue-tsc）/ `npm run test:rank` + `npm run test:lru`。
- 规范校验器：`node scripts/check-specs.mjs`（完成项必须带"验证："证据，进度数字须与勾选数一致）。

## 当前进度快照（P0 六份规范）

| 规范 | TASKS 进度 | SPEC 状态 | 剩余 |
|---|---|---|---|
| P0-1 任务队列+断点续跑 | 25/27 | 实现中（T5.4 暂停/继续已补齐，契约 v1.1） | 真机 A2–A5 + T2.3 |
| P0-2 失败可见+可重试 | 15/17 | 实现中 | 真机 B2/B6 |
| P0-3 崩溃恢复+WAL 自愈 | 17/18 | 实现中 | 真机 C1–C6 |
| P0-4 虚拟滚动+分页 | 17/19 | 实现中 | 真机 D1–D6 |
| P0-5 索引诊断+手动重建 | 19/21 | 实现中（U1–U7 自动化完成） | 真机 TC-E1/E2/E3/E5/E6 + T6.3 SPEC 翻已验收 |
| P0-6 文件监听+增量索引 | 24/26 | 实现中（V1–V10 收口，自动化验收全过） | 真机 TC-F1/F2/F3/F4/F6/F7/F9 + T6.3 翻「已验收」 |

> 代码与自动化验收全过；P0-1～P0-4 真机用例需用户执行（造数/CDP/破坏性），执行前不标"已验收"。P0-1 T5.4 暂停/继续已于 2026-12-03 补齐：`RunnerHandle.paused` + `should_claim` 门（暂停不 claim、不退出、当前这张跑完）+ `pause_jobs`/`resume_jobs`/`job_runner_states` 三命令（契约 v1.1，sync 只改内存标志）+ 前端队列条暂停/继续按钮；3 单测，`cargo test --lib` 175 passed、TASKS 25/27，剩 T2.3/T6.4 真机。P0-5 自动化验收完成 U1–U7（U1–U5：只读聚合 + storage_usage + 单测 + OCR 按引擎删除往返 + 缩略图检查补生成 + rebuild_index/export_index_report；U6：前端诊断面板 `IndexHealth.vue` + `App.vue` 侧栏入口；U7：补 `report_handles_empty_db` 空库用例，TESTPLAN §2.1 10 个自动化用例全映射到通过单测，`cargo test --lib` 141 passed、四条 DoD 全绿），TASKS 19/21，剩真机 TC-E1/E2/E3/E5/E6（留用户）+ T6.3 SPEC 翻「已验收」，口径同 P0-1～P0-4。P0-6 已开工 V1–V9（V1：`mark_missing_files` 前缀误伤修复——旧 `LIKE '<root>%'` 误伤兄弟目录/`_`/`%` 通配，改目录前缀逐字符精确比较 + 下一字符须为分隔符 + 两单测；V2：迁移 0005 占位，EXPLAIN 判定 `idx_files_path_mtime` 当前无需建（点查走隐式 autoindex、对账用 `substr` 全表扫加索引也救不了），仅注册 `SCHEMA_VERSION=5` + 单测；V3：`watcher.rs` 事件归一化纯函数 `normalize(&EventKind, &[PathBuf])`（DESIGN §3.1 逐行映射，不接 notify，写前核实 notify 6.1.1 变体名）+ 16 单测；V4：`Debouncer{batch,debounce_ms,deadline}` 防抖合并器——`push(now,path,op)`（ScanDir 清空整批、其余同路径后到覆盖前到、deadline 只在首次 push 设 `now+debounce_ms` 且不延长）+ `tick(now)`（到点且非空取出整批并复位），时间注入 u64 ms 可单测 + 4 单测；V5：接 notify——`WatchHandle{watcher: RecommendedWatcher,cancel,join,roots,degraded/last_event_at/last_error}` + `start_watch(cfg,emit)`（每根单独 watch(Recursive) 失败记 degraded、worker recv_timeout(≤200ms)+Debouncer、Drop 置 cancel+join+watcher drop 关句柄）、`flush(conn,thumb_dir,engine,excludes,batch)->FlushStats`（ScanDir→scan_root_with_excludes、Upsert→index_one、Delete→mark_one_missing 新增、独立连接 busy_timeout=15000）、index_one 改 pub(crate)、thumb_dir 追加 excludes + 事件 is_excluded 过滤防自触发、catch_unwind 包 flush（panic 循环内 catch、worker 存活无需重建）、emit watch-progress、root_of 最长匹配+分隔符边界 + 3 单测；V6：降级与风暴保护——`needs_polling`（`\\` 前缀）+ `try_watch`（UNC→PollWatcher（Config::with_poll_interval）、本地→RecommendedWatcher，统一 Box<dyn Watcher>；WatchConfig 加 poll_interval_s）、worker 每 30s 离线探测+恢复（!exists→drop watcher 标离线不删记录、恢复→重建+ScanDir；WatchHandle 改持 cancel/join/状态、watcher 归 worker，drop 即停不变）、StormGuard（1 秒窗口，>500/秒持续 5 秒→ScanDir+暂停 30s）、root_of→root_index_of + 3 单测；V7：5 命令/状态——`AppState.watch: Arc<Mutex<Option<WatchHandle>>>` + 契约类型 WatchStatus/WatchActionResult/WatchFailure + `do_watch_start`（幂等、无根 Err、部分失败 ok:false+failed）+ 5 命令 watch_status(sync)/watch_start/watch_stop(drop 停)/watch_rescan/watch_set_autostart + lib.rs setup `autostart_watch`（settings.watch.enabled 默认 true）+ 幂等单测 watch_start_is_idempotent；V8：flush 加 face_enabled 参数 + enqueue_after_flush（upserted>0 才 enqueue_missing Embed/Ocr、Face 仅 face_enabled 才入队）+ 门控单测，`cargo test --lib` 172 passed；V9：前端监听 UI——`App.vue` 侧栏 `.watch-row`（`.watch-dot` 三态 + `watchStatusText`「监听已暂停」/「监听中 · N 个目录」+降级数，`title` 绑 `degraded.join("\n")`）+ `.watch-toggle`「自动监听目录变化」接 `watch_set_autostart`（开启补 `watch_start`、关闭由后端 `*guard=None` 停、成败都回读不乐观更新）+ `listen("watch-progress")`→`onWatchProgress`（0 变化返回、3s 轻提示、仅「全部」视图+非搜索/人物/年份+未扫描+`scrollTop()<300` 才 `refresh()`+`initVirtualGrid()`，否则只刷 stats）、`PhotoGrid.vue` expose `scrollTop`；`npm run build` 通过 39 modules / 147.69 kB / 0 类型错误；V10：验收——TESTPLAN §2.1 自动化 12 条全过（watcher::tests 27 / mark_missing 2 / watch_start_is_idempotent 1，映射表入 TESTPLAN）+ 四条 DoD 全绿（cargo test --lib 172 passed、cargo check --lib 0 源码 warning、npm run build ✓、test:rank 12 + test:lru 4）+ SPEC 补「已知限制」4 条：映射盘 `Z:\` 无法识别（只按 `\\` 判 UNC，SMB 映射可能静默失效，靠 30s 离线探测+启动对账兜底、不丢数据）、UNC 轮询 60s 固有延迟、风暴暂停 30s 内事件丢弃靠 ScanDir 兜底、前端仅在「全部」视图且 `scrollTop()<300` 才刷新第一页），TASKS 24/26，剩真机 TC-F1/F2/F3/F4/F6/F7/F9 + T6.3 翻「已验收」（口径同 P0-1～P0-5，真机前不标已验收）。全部 P0 代码与自动化验收完成，见 `.workbuddy-ai/RESUME.md` 游标。

## P1-9～P1-12 补链（2026-12-06～07，均已收口，等真机）

三个模块的共同点：**后端能力早已就绪、前端/查询侧零入口**，属于断链而非新功能。

| 规范 | 补的是什么 | TASKS | 剩余 |
|---|---|---|---|
| P1-9 `tag-ui`（P1–P7） | P1-2 的 7 个标签命令无前端入口 → `TagPanel.vue` + `TagPicker.vue` + 右键「🏷 标签…」+ 查看器标签 chips | 16/16 | 真机 TC-P1～P7 |
| P1-10 `rating-ui`（Q1–Q5） | `photos.rating` 只被读不被写（归档/XMP 都在读）→ `rating.rs` + `photo_rating`/`set_photo_rating` + 查看器 5 星 | 11/11 | 真机 TC-Q4a–d、Q5 |
| P1-11 `rating-filter`（R1–R5） | `filter_photos` 8 个条件无星级 → `FilterInput.min_rating` + 面板「星级下限」 | 12/12 | 真机 TC-R6a～e |
| P1-12 `rating-badge`（S1–S5） | 列表 item 无 rating、网格看不出星级 → 三处查询加 `COALESCE(p.rating,0)` + 网格 `★N` 角标 | 12/12 | 真机 TC-S4a～e、S5a/b |

**踩过的坑（复用价值高）**：
- `check-specs.mjs` 的「验证：」证据是**逐行**判定，必须与 `- [x]` 同行，写在缩进子项里不算。
- 同一文件多处编辑必须分多条消息（铁律 3），改完 `grep -n` 回读核对。
- 沙箱 Bash 无 cargo：`cargo test` 与 `npm run tauri build` **都要先** `export PATH="/c/Users/chenp/.cargo/bin:$PATH"`，
  否则 `tauri build` 报 `failed to run 'cargo metadata' ... program not found`。
- 新单测用 `.unwrap_err()` 会要求 `Ok` 类型实现 `Debug`；`PhotoPage` 没实现，改用 `.err().expect(...)`。
- Vue `v-for` 内的 `ref` 会被收成数组，聚焦/选择要 `Array.isArray(raw) ? raw[0] : raw`。
- 面板控件改 `draft` 后**不要额外 emit**：`watch(draft)` 已覆盖赋值与 `delete`，双发会造成两套提交时机。
- `replace_all` 只对**逐字相同**片段生效：两处 JSON 的 `}))` 缩进差一格就只改一处，编辑仍报成功 → 改完 `grep -n` 数次数。
- vite 清 `dist/` 偶发 `[safe-delete] ETIMEDOUT`（`vue-tsc` 已过）：`rm -rf dist` 后重建即可，与代码无关。
- **P1-13 `crash-recovery-automation`（2026-12-07，T1–T5，14/14）**：C 组真机减负——自动化抓到并修复 `is_lock_contention` 把「数据目录被同名文件占位」误判成双开的真缺陷（`try_init` 加 `data_dir.is_dir()` 守卫）；`StartupStatus`/页面模型抽到 `src/startupStatusModel.ts`（契约 PAIRS 同步改源文件）；新增 `crash_recovery_e2e.rs` 三条（强杀守恒 / 200 任务并发零 locked / WAL 770472→0）。上游 P0-3 TESTPLAN §2.2 六行拆成「已自动化覆盖 / 真机复核」，真机只剩窗口/进程/画面/10 分钟并发。
- **证据里的日志数值必须实际跑出来再写**（`cargo test -- ... --nocapture`）：我曾凭印象写 `before=4096`，实际 770472，已当场改正。`check-specs` 的进度总数也按实际复选框数核对——写 12/14 但实际 14 项会被判错。
- **P1-14 `virtual-grid-automation`（2026-12-07，W1–W5，13/13）**：D 组真机减负——抓到 `App.vue` 缩略图淘汰写在 `LruCache.set` 之后判 `size>300`（恒假，`thumbUrls` 无限增长、TC-D3 必挂），改为 `thumbEvictions` 在 set 前算淘汰并同步删渲染源；新增 `src/virtualGridLogic.ts` 抽网格几何/年份定位（PhotoGrid 薄调用），dev 挂 `window.__debugCacheSize`（发布产物 0 次）；`pagination_scale_e2e.rs` 2 万条 40 页无重无漏 1.808s。上游 P0-4 TESTPLAN §2.2 标注自动化覆盖，D2 帧率/D5 截图/D6 全链路仍留真机。
- 新写纯函数测试时**断言期望值也要按实际计算核对**：末行含 buffer 是 15 张不是 6、`contentW=344` 仍是 1 列；实现与旧逻辑逐字等价时应改测试，不要为了过测试反改实现。
- **P1-15 `failure-automation`（2026-12-07，X1–X5，12/12）**：B 组真机减负——`failureModel.ts` 抽失败徽标/面板判定（`errorHint` 仍由后端 `hint_zh()` 唯一权威现算）；`failure_e2e.rs` 4 条（真实坏图解码→decode/hint、hint 逐字、重试 embedding 0→1、忽略可逆 embed/ocr 补回而 face 不复活）。**抓到规范矛盾而非代码缺陷**：TESTPLAN B5 写「忽略后不再重试」与 SPEC §10「忽略可逆」相反，按设计意图改文档、**实现未动**（误点忽略可恢复是产品红线）。踩坑：`settle(Err)` 每次退回 pending，模拟三次耗尽必须每轮重新认领（`fail_three_times`）。
- 遇到「自动化抓到缺陷」时先判断**是代码错还是文档错**：以 SPEC 设计意图与产品红线为准；文档写反就修文档，不要为迎合错误期望改实现。
- **P1-16 `queue-automation`（2026-12-07，Y1–Y5，12/12）**：A 组真机减负——A1 步骤过时（「开始索引」按钮已不存在）改 `runQueueKind('embed')` + `do_enqueue_jobs` 幂等单测；新增 `queue_e2e.rs` 两条 A4（取消守恒 `cancelled=200/pending=0/running=1/done=2/total=203` + 不被 enqueue 复活）；A2 强杀补「中断前 settle 2 条 done → 重启 done 不回退 → 剩余 48 续跑」；A3 口径是 **runner 的 attempts 上限**（三次 failed 不再被 claim），**不是**阻止显式补队（与 P1-15「可逆」一致，`enqueue_missing` 新建 pending 不改原 failed 行）；随机字节 `.jpg` 无魔数 → `with_guessed_format` 后 `.decode()` 报错「解码失败 …: The image format could not be determined」→ 归类 `unknown`（不硬凑 decode）。四个轻量 e2e 纳入 `scripts/test-all.sh`。`cargo test --lib` 271 passed / 13 e2e passed / check-specs 23 目录 0 警告。A5 RSS 留真机。
- `scripts/test-all.sh` 在沙箱里也要 `export PATH="/c/Users/chenp/.cargo/bin:$PATH"`，否则 6 个 Rust 组全报 `cargo: command not found`（环境非代码）；合并脚本长跑可能被沙箱 SIGTERM 中断——**逐组命令复跑并在证据里如实写明**，不要谎称脚本一次跑完。
- `image` 0.25 对无魔数文件：`with_guessed_format()` 不直接报错，随后 `.decode()` 才失败且错误串前缀为「解码失败」；写分类断言前先核对 crate `error.rs` 的 Display 文案。
- **真机用例统一入口**：`docs/真机验收操作手册.md`（2026-12-07）——12 份 TESTPLAN 的 57 项手工用例按风险分 4 批（只读 / GUI 轻写入 / 造数+CDP / 破坏性），标出每项「自动化已覆盖、真机只复核什么」；`STATUS.md`「新同事介入的标准动作」第 3 条指向它。后续真机用例有增删要同步手册与勾选表。
- **数据目录真值 `%APPDATA%\com.lumina.photo\`**（`tauri.conf.json` 的 identifier = `com.lumina.photo`）。早期规范里写的 `com.lumina.app` 是错的，2026-12-07 已在 crash-recovery-and-wal TESTPLAN、index-diagnostics TESTPLAN、crash-recovery-automation SPEC 更正；引用路径前先核对 identifier，别照抄旧文档。
- **盘点前后端断链的方法**（2026-12-07，抓到 P1-17）：用 Python 从 `lib.rs` 的 `generate_handler![...]` 提取后端命令集，从 `src/**/*.ts|vue` 正则提取 `invoke(?:<...>)?("cmd"` 得前端集，`comm`/集合差即候选；要剔除模块名误匹配（`commands`/`sidecar`）与有意保留的 legacy（`embed_photos`/`ocr_photos`）。P1-9～P1-12 与 P1-17 都是这模式：**后端就绪、前端零入口**。
- **P1-17 `color-backfill-ui`（2026-12-07，Z1–Z5，12/12）**：P1-3 三命令前端零入口 + App.vue 两个死 interface，历史库颜色筛选永远为空。新增 `src/colorBackfillLogic.ts`（类型唯一来源 + 6 纯函数）、`ColorBackfillPanel.vue`（报告/回填/取消）、app 侧栏入口与联动刷新、contract PAIRS 改指新文件。不改后端/不自动回填/不做轮询（P1-3 CONTRACT §4 无事件）。真机 TC-Z2～Z5 留用户。
- **P1-18 `watch-rescan-ui`（2026-12-07，U1–U4，10/10）**：同法又抓 P0-6 `watch_rescan`（指定某扫描根手动全扫、补监听漏掉的变化）前端零入口。候选三查结论：`watch_stop` 被 `watch_set_autostart(false)` 等价替代、`face_backfill_status` 已有替代路径，唯 `watch_rescan` 是真缺口。新增 `src/watchRescanLogic.ts`（3 纯函数 + 8 用例）+ `App.vue` 监听状态区「重扫目录…」下拉 + 「重扫」按钮（复用 `list_roots`，**监听未启动不门控重扫**——`watch_rescan` 直接扫库不依赖 watcher）。不改后端、契约 PAIRS 不动。真机 TC-U2～U4 留用户。
- `grep -c` 期望 0 命中时退出码是 1，会让整条 Bash 命令显示 Exit 1；这是预期结果不是失败，交付说明里要讲清，别误判为构建错误。

