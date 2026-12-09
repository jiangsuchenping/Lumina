# Lumina 规范集（P0 + P1）

本目录是 **规范驱动（spec-driven）** 的落点：一条 P0 功能一个目录，目录名 = 功能名（kebab-case），每个目录内 **5 份文档**。
规范先于代码存在——实现前先改规范，实现后按「验收标准」逐条核对。

---

## 文档地图

每个功能目录固定 5 份，各回答一个问题，**内容不许互相抄**：

| 文件 | 回答的问题 | 谁在看 | 什么时候改 |
|---|---|---|---|
| `SPEC.md` | 做什么、为什么、验收什么 | 所有人 | 需求变化时 |
| `DESIGN.md` | 怎么实现（模块 / 数据流 / 完整 SQL / 伪代码 / 性能预算） | 后端 | 实现前定稿，实现中修正 |
| `CONTRACT.md` | 前后端怎么对接（签名 / 类型 / 错误 / 事件） | 前后端同时 | **实现前冻结**，改要双方确认 |
| `TASKS.md` | 按什么顺序做（勾选式，带文件路径与依赖） | 执行者 | 每完成一项就勾 |
| `TESTPLAN.md` | 怎么证明做对了（用例 ↔ 验收编号映射，可执行命令） | 验收者 | 验收前补齐证据 |

跨规范共用：

| 文件 | 内容 |
|---|---|
| [`CONVENTIONS.md`](./CONVENTIONS.md) | 命名 / 错误码 / 事件 / 迁移编号 / 连接并发 / 前端约定 / 验证命令。**6 条规范共用的契约层** |
| [`TEMPLATES.md`](./TEMPLATES.md) | 5 份文档的骨架，新建 P0 时直接复制 |
| [`REVIEW.md`](./REVIEW.md) | 规范集评审报告：3 严重 / 5 中等 / 4 轻微，逐条附证据与修法。**实现前先看严重项** |

---

## 清单

| 目录 | 功能 | 验收编号 | 依赖 | 对应路线图 |
|---|---|---|---|---|
| [`task-queue-and-resume/`](./task-queue-and-resume/SPEC.md) | 任务队列 + 断点续跑 | A1–A6 | 无（是 2/3/6 的前置） | 阶段 5 |
| [`failure-visibility-and-retry/`](./failure-visibility-and-retry/SPEC.md) | 失败可见 + 可重试 | B1–B6 | P0-1 | 阶段 5 |
| [`crash-recovery-and-wal/`](./crash-recovery-and-wal/SPEC.md) | 崩溃恢复 / WAL 自愈 | C1–C6 | P0-1 | 阶段 5 |
| [`virtual-scroll-and-paging/`](./virtual-scroll-and-paging/SPEC.md) | 虚拟滚动 + 分页 | D1–D6 | 无 | 阶段 5（性能） |
| [`index-diagnostics-and-rebuild/`](./index-diagnostics-and-rebuild/SPEC.md) | 索引诊断 + 手动重建 | E1–E6 | 无（可选展示 P0-2 的失败） | 阶段 5 |
| [`file-watcher-incremental-index/`](./file-watcher-incremental-index/SPEC.md) | 文件监听 + 自动增量索引 | F1–F9 | P0-1 | 阶段 1 延伸 |

**实现状态（2026-12-03 立，2026-12-07 更新真机口径，2026-12-09 真机批次 1–4 + UP1–UP3 全过并回填全部状态）**：P0 六模块代码与自动化验收**全部完成**，真机用例经 P1-13～P1-16「真机减负」后缩为轻量复核（C 组→窗口/进程/画面、D 组→DOM/内存/耗时/画面、B 组→B6+DOM、A 组→5 项），**执行入口统一为 [`../docs/真机验收操作手册.md`](../docs/真机验收操作手册.md) 4 批次**，不再逐份翻 TESTPLAN；P0-1 = **已验收**（2026-12-09，27/27，真机 A1–A5 全过，A5 RSS 884MB 经用户裁决接受为环境偏差）；P0-2 = **已验收**（2026-12-09，17/17，真机 TC-B1–B6 全过，期间修复 scanner/jobs 两处 Bug `6a8908d`）；P0-3 = **已验收**（2026-12-09，18/18，真机 C1–C6 全过；偏差：C3 stderr 改用文件日志口径、C6 第二进程不自动退出需手动 kill）；P0-4 = **已验收**（2026-12-09，19/19，真机 TC-D1–D6 全过；D2 P95=29.8ms、D3 dev-only 指标经用户裁决接受为环境偏差）；P0-5 = **已验收**（2026-12-09，21/21，真机 TC-E1/E2/E3/E5/E6 全过）；P0-6 = **已验收**（2026-12-09，26/26，真机 F3/F6/F7/F9 全过，F1/F2/F4/F8 自动化实测；偏差：F9 degraded 语义与手册期望不符已记待裁决）。各模块详细进度与证据见 STATUS.md 已完成表及对应 `TASKS.md` 完成记录。

**建议实现顺序**：P0-1 → P0-3 → P0-2 → P0-4 → P0-5 → P0-6。
P0-1 是三个规范的前置；P0-3 紧随其后（队列一落地就会踩到 stale running 与并发 BUSY）；P0-4 无依赖，可并行插队。

---

## P1 扩展规范集（第一梯队，2026-12-03 立）

来源：参考项目差距评估的第一梯队 4 项能力，按「一个可独立验收的能力 = 一个目录」拆成 8 个细小模块。**八个模块已于 2026-12-04 全部实现并验收**（进度与证据见各 `TASKS.md` 完成记录）；编号前缀 G–N 与 P0 的 A–F 隔离，便于 TESTPLAN 对照。

**P1-9 `tag-ui`（2026-12-06 补立）**：P1-2 的 7 个标签命令已实现并验收，但前端始终没有入口（只有 `ArchivePanel.vue` 读了一次 `list_tags` 做下拉），用户无法创建标签、无法给照片打标。本模块补「标签管理面板 + 单张照片打标入口」，验收编号 P1–P7，编号前缀接在 P1-8 之后。

**P1-10 `rating-ui`（2026-12-06 补立）**：`photos.rating` 自 0001 就存在，归档规则的星级下限、XMP 写回、XMP 导入三处都在读它，却**没有任何命令或界面能设置**——评分只能靠 XMP 导入。本模块补「读/写两个命令 + 查看器内点星设置」，验收编号 Q1–Q5；不改 `Photo` / `FilterInput` 契约（网格角标与按星级筛选另立规范）。

**P1-11 `rating-filter`（2026-12-06 补立）**：P1-10 能设星级之后，筛选面板仍不能按星级筛，评分链在「筛选」这一环断开。本模块给 `filter_photos` 加**可选** `minRating`（1–5，`p.rating >= N`，缺省/0 = 不限），并给面板加「星级下限」控件，验收编号 R1–R5。属向后兼容扩展：不传该字段时结果与 P1-4 定稿时逐行一致（有测试钉死）。**2026-12-06 实现收口**：TASKS 12/12，R1–R5 自动化全过（`cargo test --lib` 268 passed、`test:filter` 9 passed、`test:contract` 2 passed、`hardening` 16 passed、`check-specs` 18 目录 0 警告）；真机 TC-R6a～e 留用户。

**P1-12 `rating-badge`（2026-12-06 补立）**：P1-10 能设星、P1-11 能按星筛，但网格卡片上看不出哪张打了几星——三处列表查询（`list_photos` / `list_photos_page` / `filter_photos`）的 item 都只有 7 个键，没有 rating，用户必须逐张点开查看器才知道，筛完也无法核对结果。本模块给 item 加 `rating`（`COALESCE(p.rating,0)`，永不为 null）并在网格缩略图右下角渲染 `★N` 角标，验收编号 S1–S5。属**纯增量契约扩展**：只加键不改既有键名，旧前端忽略多余键不受影响。**2026-12-06 实现收口**：TASKS 12/12，S1–S3 自动化全过（`cargo test --lib` 269 passed、`hardening` 16 passed、`test:rating` 10 passed、`check-specs` 19 目录 0 警告）；真机 TC-S4/S5 留用户。

**P1-13 `crash-recovery-automation`（2026-12-07 补立）**：P0-3 的 6 条真机用例（TC-C1～C6）全部带破坏性，且判定环节从未自动化——目录占位被 `is_lock_contention` 误判成双开、强杀续跑无守恒断言、并发写测试不做 photos 写入、错误页文案/按钮不可被 node 测。本模块把判定逻辑与页面模型自动化，真机只留「窗口真的出现 / 进程真的被杀 / 画面真的对」，验收编号 T1–T5；不改 P0-3 验收结论。**2026-12-07 实现收口**：TASKS 14/14，T1–T5 自动化全过（`cargo test --lib` 270 passed、e2e 3 passed + `hardening` 16 passed、`test:startup-model` 6 passed、`check-specs` 20 目录 0 警告）；上游 TESTPLAN §2.2 已把 6 条真机拆成「已自动化覆盖 / 真机复核」。

**P1-14 `virtual-grid-automation`（2026-12-07 补立）**：P0-4 的 6 条真机用例（TC-D1～D6）要造 2 万条 + CDP 采样，但判定里有大块纯计算从没自动化，且 `App.vue:449-450` 的缩略图淘汰是**死代码**（`LruCache.set` 内部已钳容量，`if (size>300)` 永假）导致 `thumbUrls` 无限增长——TC-D3 真机必挂。本模块抽网格几何/缓存淘汰/年份定位纯函数并补 2 万条后端量级测试，D2 帧率、D5 截图对比、D6 全链路回归仍留真机，验收编号 W1–W5；不改 P0-4 验收结论。**2026-12-07 实现收口**：TASKS 13/13，W1–W5 自动化全过（`npm run test:virtual-grid` 8 passed、`cargo test --lib` 270 passed、`pagination_scale_e2e` 2 passed / 40 页 2 万条 1.808s、`check-specs` 21 目录 0 警告）；上游 TESTPLAN §2.2 已标注自动化覆盖。

**P1-15 `failure-automation`（2026-12-07 补立）**：P0-2 的 B1/B2/B3/B5 四条真机判定全在库内与页面文案里，从没自动化；且 TESTPLAN 的 B5 期望「忽略后不再自动重试」与 SPEC §10「忽略可逆，重新 enqueue 会重新入队」自相矛盾——实现符合设计意图，是文档写反。本模块抽失败页纯模型 + 三条后端 e2e（真实坏图解码错误 → 清单分类、重试闭环 + embedding +1、忽略可逆与 Face 例外），按 SPEC §10 统一文档口径；B6 面板打开时的搜索/切年份/不遮挡仍留真机，验收编号 X1–X5。**2026-12-07 实现收口**：TASKS 12/12，X1–X5 自动化全过（`npm run test:failure` 5 passed、`cargo test --lib` 270 passed、`failure_e2e` 4 passed、`check-specs` 22 目录 0 警告）；上游 TESTPLAN/SPEC 的 B5 期望已统一为「可逆」口径，实现未改。

**P1-16 `queue-automation`（2026-12-07 补立）**：P0-1 剩余 5 条真机里，A1 的「开始索引」按钮在当前 UI 已不存在（步骤过时），A4 取消计数、A2 的 done 不回退、A3 的 attempts 上限都可在库内钉死；A5 进程内存峰值必须真机。本模块补命令层幂等单测、A4 取消 e2e、A2/A3 断言补强，并把前三轮新增的 3 个 Rust e2e 纳入 `scripts/test-all.sh`，验收编号 Y1–Y5。**2026-12-07 实现收口**：TASKS 12/12，Y1–Y5 自动化全过（`cargo test --lib` 271 passed、四个轻量 e2e 13 passed、`cargo check --lib` 0 源码 warning、`npm run build` 73 modules / 4.11s、12 个 node 脚本全 OK、`check-specs` 23 目录 0 警告）；上游 TESTPLAN §2.2 已标注 A1/A2/A3/A4 自动化覆盖并澄清 A3「attempts 上限 ≠ 阻止显式补队」，A5 仍留真机。

| 目录 | 功能 | 验收编号 | 依赖 | 对应梯队项 |
|---|---|---|---|---|
| [`tag-schema/`](./tag-schema/SPEC.md) | 既有标签表增量迁移 | G1–G6 | 无 | 标签体系 |
| [`tag-crud/`](./tag-crud/SPEC.md) | 标签增删改 + 照片打标/去标 | H1–H7 | P1-1 | 标签体系 |
| [`dominant-color/`](./dominant-color/SPEC.md) | 主色提取与可恢复回填 | I1–I6 | 无 | 多维筛选 |
| [`multi-filter/`](./multi-filter/SPEC.md) | 多维筛选查询 + 筛选面板 | J1–J7 | P1-1、P1-2、P1-3、P1-6 | 多维筛选 |
| [`nightly-face-backfill/`](./nightly-face-backfill/SPEC.md) | 人脸聚类夜间补漏 | K1–K6 | P0-1；联动 P0-2 | 夜间补漏 |
| [`dedupe-operations/`](./dedupe-operations/SPEC.md) | 文件级/照片级去重与撤销 | L1–L8 | 无 | 去重闭环 |
| [`dedupe-ui/`](./dedupe-ui/SPEC.md) | 去重前端流程与二次确认 | M1–M6 | P1-6 | 去重闭环 |
| [`xmp-sidecar/`](./xmp-sidecar/SPEC.md) | XMP sidecar 写回（默认关） | N1–N9 | P1-1、P1-2 | XMP sidecar |
| [`tag-ui/`](./tag-ui/SPEC.md) | 标签管理面板 + 打标入口 | P1–P7 | P1-2、P1-4 | 标签体系（补前端） |
| [`rating-ui/`](./rating-ui/SPEC.md) | 照片星级设置（查看器内） | Q1–Q5 | 无 | 评分元数据（补写入） |
| [`rating-filter/`](./rating-filter/SPEC.md) | 按星级筛选（扩展 filter_photos） | R1–R5 | P1-4、P1-10 | 评分链闭环 |
| [`rating-badge/`](./rating-badge/SPEC.md) | 网格卡片星级角标（扩展 items） | S1–S5 | P0-4、P1-4、P1-10 | 评分链可见性 |
| [`crash-recovery-automation/`](./crash-recovery-automation/SPEC.md) | 崩溃恢复真机用例自动化（判定+页面模型） | T1–T5 | P0-3、P0-1、P1-4 | 真机减负 |
| [`virtual-grid-automation/`](./virtual-grid-automation/SPEC.md) | 虚拟滚动真机用例自动化（几何+缓存） | W1–W5 | P0-4、P1-13 | 真机减负 |
| [`failure-automation/`](./failure-automation/SPEC.md) | 失败可见真机用例自动化（模型+e2e） | X1–X5 | P0-2、P0-1 | 真机减负 |
| [`queue-automation/`](./queue-automation/SPEC.md) | 任务队列真机用例自动化（幂等+取消） | Y1–Y5 | P0-1、P1-13、P1-15 | 真机减负 |
| [`color-backfill-ui/`](./color-backfill-ui/SPEC.md) | 主色回填前端入口（报告+回填+取消） | Z1–Z5 | P1-3、P1-4 | 多维筛选（补前端） |
| [`watch-rescan-ui/`](./watch-rescan-ui/SPEC.md) | 监听重扫目录前端入口（指定根全扫；2026-12-08 入口合并到目录行 ▶） | U1–U4 | P0-6 | 监听（补前端） |
| [`watcher-f3-automation/`](./watcher-f3-automation/SPEC.md) | 文件监听 F3 真机用例自动化（删除与放回） | V1–V2 | P0-6 | 真机减负 |
| [`index-report-scale/`](./index-report-scale/SPEC.md) | 索引报告 10 万条量级自动化（E6 计时） | R1–R2 | P0-5 | 真机减负 |
| [`watcher-f6-automation/`](./watcher-f6-automation/SPEC.md) | 文件监听 F6 真机用例自动化（离线与恢复） | W1–W2 | P0-6、P1-19 | 真机减负 |

**P1-17 `color-backfill-ui`（2026-12-07 补立）**：全量盘点前后端命令覆盖时发现 P1-3 的 `backfill_colors` / `cancel_color_backfill` / `color_report` 三条命令**前端零入口**，而 `App.vue` 里两个契约 interface 定义了却从未使用（死代码）；`scanner.rs` 只在扫描时顺带算主色，历史库的颜色筛选因此永远为空。本模块把类型来源抽到 `src/colorBackfillLogic.ts`，补报告面板 + 回填/取消入口，回填完成刷新筛选选项，验收编号 Z1–Z5；不改后端、不改 schema、不自动回填。**2026-12-07 实现收口**：TASKS 12/12，Z1–Z5 自动化全过（`npm run test:color-backfill` 5 passed、`test:contract` 2 passed、`cargo test --lib` 271 passed、`npm run build` 77 modules / 2.23s、13 个 node 脚本全 OK、`check-specs` 24 目录 0 警告）；真机 TC-Z2～Z5 留用户。

**P1-18 `watch-rescan-ui`（2026-12-07 补立）**：继续用前后端命令覆盖盘点，发现 P0-6 的 `watch_rescan`（指定某扫描根手动全扫、补漏监听漏掉的变化）前端零入口——监听只被动收事件，用户没有「这一根重新扫一遍」的主动手段。本模块复用已有 `list_roots` 数据（每根带 `id`）在监听状态区加「重扫目录…」入口，调 `watch_rescan({rootId})`，验收编号 U1–U4；不改后端、监听未启动也不禁用重扫。**2026-12-07 实现收口**：TASKS 10/10，U1–U4 自动化全过（`npm run test:watch-rescan` 8 passed、`cargo test --lib` 271 passed、`cargo check --lib` 0 源码 warning、`npm run build` 78 modules / 4.25s、14 个 node 组全 OK、`check-specs` 25 目录 0 警告）；release `lumina.exe` 27,304,960 B、zip 9,855,224 B。真机 TC-U2～U4 留用户。**2026-12-08 真机反馈后入口合并**：用户指出「重扫目录」与目录行 ▶ /「全部扫描」重复，核实三者底层同为 `scan_root_with_excludes`、`watch_rescan` 返回最弱，遂删除监听区下拉与按钮（TASKS 加 Y4.1，11/11），保留 ▶/全部扫描；`watch_rescan` 命令与 `watchRescanLogic.ts` 保留但暂无 UI 调用方，唯一丢失能力＝重扫「已停用」的根，真机 U 组改为对 ▶ 复核。

**P1-19 `watcher-f3-automation`（2026-12-08 补立）**：P0-6 TC-F3（删除与放回）此前标「需用户真实目录删图，按红线留用户」，但已有 `watch_e2e.rs` 的临时库 + 真实 OS 事件框架（F1/F2/F4 已跑通），F3 的 `files.is_missing` 与 photos 行判定完全可在临时库自动化、不碰用户原图。本模块加 `tc_f3_delete_and_restore`，验收编号 V1–V2；不改后端/schema/契约。**2026-12-08 实现收口**：TASKS 8/8，F3 连跑 3 轮稳定；**自动化抓到真实生产缺陷并修复**——`scan_root_with_excludes` 的 `mark_missing_files` 时序颠倒（walk 后 mark 把扫描到的文件全标缺失），已移到 walk 前；lib 282 passed、watch_e2e 4 passed、check-specs 26 目录 0 警告。真机 TC-F3-real 只留界面复核。

**P1-20 `index-report-scale`（2026-12-08 补立）**：P0-5 TC-E6（10 万条造数库，`index_report` 5 次计时中位数 < 200ms）此前只靠真机 CDP 计时，从未自动化——而真正耗时来源是 `build_index_report` 的 SQLite 聚合查询。本模块用内存库造 10 万 photos + embeddings，直接测聚合 5 次取中位数并断言数字正确（防假达标），验收编号 R1–R2；不改后端/schema/契约。**2026-12-08 实现收口**：TASKS 8/8，内存库 10 万条 5 次中位数 **11ms**（阈值 200ms）+ 数字断言防假达标；`test-all.sh` L1 组补进 `watch_e2e` + `index_report_scale_e2e`；lib 282 passed、check-specs 27 目录 0 警告。真机 TC-E6-real 只测含 IPC 总耗时。

**P1-21 `watcher-f6-automation`（2026-12-08 补立）**：P0-6 TC-F6（目录离线与恢复）此前标「需让目录不可访问 ≥30s，按红线留用户」，但 degraded/is_missing/ScanDir 判定全在后端，可用 `watch_e2e` 临时库 + 真实 OS 事件自动化（目录改名模拟离线）；恢复补扫还顺带回归 P1-19 的 is_missing 时序修复。验收编号 W1–W2；不改后端/schema/契约；用例约 60–90s，不进 L1 轻量组。实现进行中。

**2026-12-03 深度评审修订顺序（仅文档）**：P1-6 产品语义 → P1-5 数据/队列模型 → P1-1 既有表迁移 → P1-4 查询契约 → P1-3 算法/状态机 → P1-8 XML/文件安全 → P1-2/P1-7 确认与测试闭环。

**实现顺序仍按迁移号**：P1-1（0006）→ P1-3（0007）→ P1-6（0008）→ P1-8（0009）；P1-2 接在 P1-1 后，P1-4 等 P1-6，P1-5 可在 P0-1 后独立实现。修订顺序不等于迁移执行顺序。

✅ P1 八个模块**全部已验收**（2026-12-04 P1-8 收口）：README 的 P0 状态段不包含 P1。P1 里凡涉及用户数据的操作（P1-2 删除/去标、P1-6 去重移除/撤销、P1-8 开启/写回/导入）一律二次确认，见各自 SPEC 红线段。

---

## P2 扩展规范集（第二梯队，2026-12-04 立）

来源：路线图阶段 6「去重与归档」的收尾能力——STATUS.md 未完成表标记的「规则归档」。验收编号前缀 O 紧接 P1 的 N。

| 目录 | 功能 | 验收编号 | 依赖 | 对应梯队项 |
|---|---|---|---|---|
| [`archive-rules/`](./archive-rules/SPEC.md) | 规则归档与可撤销移动 | O1–O11 | P1-1、P1-2、P1-6、P0-6 | 规则归档 |
| [`online-update/`](./online-update/SPEC.md) | 应用内检查更新与自动安装 | T1–T7 | 无（复用 GitHub Releases） | 分发能力 |

✅ 状态**已验收**（2026-12-04 P2-1 实现收口，TASKS 18/18、test-all 15 组 0 失败）。凡涉及移动文件的操作（执行/撤销/删规则）一律二次确认，见其 SPEC 红线段；迁移 `0010` 已落地（`SCHEMA_VERSION=10`）。

**P2-2 `online-update`（2026-12-08 补立）**：用户提问「工具现在实现在线升级功能了吗？」，核查结论是完全没有任何升级能力——无 updater 插件、无 `plugins.updater` 配置、无版本显示、CSP 还挡住了前端联网，用户只能靠人告知去 GitHub 下载 zip 手动覆盖。本模块接官方 `tauri-plugin-updater` + `tauri-plugin-process`（Ed25519 验签、NSIS passive 安装、装完重启），把判定与文案抽到 `src/updateLogic.ts` 纯函数（node 单测 5 条），发版侧补 `scripts/gen-latest-json.mjs` 与 [`../docs/发版与在线升级.md`](../docs/发版与在线升级.md)，验收编号 T1–T7。**红线**：不点「检查更新」不联网、验签失败必须中止、私钥不入库、更新不碰照片库。T1–T3/T7 已自动化；T4–T6 已于 2026-12-09 随 v0.1.4 发版真机执行完毕（UP1/UP2/UP3 全过，证据 `C:\t\evidence\TC-UP1-3.txt`，三处行为偏差已记录在 SPEC 状态行），**已验收**。

---

## 迁移编号分配（防并行开发撞号）

| 编号 | 归属 | 内容 | 状态 |
|---|---|---|---|
| `0001`–`0003` | — | 已存在（init / scan_excludes / face_quality_rejected） | 已上线 |
| `0004` | P0-1 | `idx_jobs_active`（部分唯一索引） | 已占用（2026-12-02 落地） |
| `0005` | P0-6 | `idx_files_path_mtime`（**占位空迁移**：EXPLAIN 判定当前无需建索引，仅注册 `SCHEMA_VERSION=5`；建表语句注释保留） | 已占用（2026-12-03 V2 落地占位） |
| `0006` | P1-1 | 既有 `tags` / `photo_tags` 增量加 `color` / `created_at` 与索引 | 已占用（2026-12-03 落地，`SCHEMA_VERSION=6`） |
| `0007` | P1-3 | `photos.dominant_color/color_bucket/color_version` + 回填状态表 | 已占用（2026-12-04 落地，`SCHEMA_VERSION=7`） |
| `0008` | P1-6 | `dedupe_actions` / `dedupe_action_targets` + files/photos 移除标记 | 已占用（2026-12-04 落地，`SCHEMA_VERSION=8`） |
| `0009` | P1-8 | `photos.xmp_synced_at`（sidecar 同步状态） | 已占用（2026-12-04 落地，`SCHEMA_VERSION=9`） |
| `0010` | P2-1 | `archive_rules` / `archive_actions` / `archive_action_targets` 三表 | 已占用（2026-12-04 落地，`SCHEMA_VERSION=10`） |
| `0010+` | 先到先得 | 新增前必须在 `TASKS.md` 登记 | — |

---

## 统一约定（摘要，详见 CONVENTIONS.md）

**状态机**：`草案` → `已评审` → `实现中` → `已验收`。改状态时同步改 SPEC.md 头部表格与本文清单表。

**红线（任何 P0 都不得违反）**：

1. 原图永不移动、重命名、删除；所有 P0 只处理衍生数据。
2. 索引可抛弃：删掉 `jobs` / `embeddings` / `ocr_docs` / `faces` 后能从原图完整重建。
3. Copyleft 代码零拷贝：只借鉴思路（Immich AGPL、digiKam GPL、Lap GPL、PhotoPrism AGPL）。
4. 纯本地：不联网、不上传；任何网络能力默认关闭且需显式开启。
5. 改 schema 只允许 `ALTER TABLE ADD COLUMN` / `CREATE INDEX`，**禁止重建表**（`face_person` 外键会连带删数据）。

**完成定义（DoD）**：`cargo test --lib` / `npm run build` / `npm run test:rank` / `npm run test:lru`（P0-4 交付后）全过；`CARGO_INCREMENTAL=0 cargo check --lib` 0 error 0 warning；每条「验收标准」有对应实测证据（真实库或可复现测试），不接受"应该没问题"。

---

## 校验

改完规范跑一次（只读，不改任何文件）：

```bash
node scripts/check-specs.mjs
```

它检查 6 项：目录下 5 份文档齐全且非空、SPEC.md 的 10 个章节标题齐全、验收编号唯一且从 1 连续、README 链接有效、TASKS.md 的「当前进度 x / y」与实际复选框数量一致、迁移编号无跨规范撞号。

---

## 规范编写原则

1. **问题与证据必须可复现**：写 `文件:行号`、贴 `grep` 输出、给实测数字。禁止"一般来说"、"我觉得"。
2. **设计要给出完整 SQL**，不能只写"建一个索引"——实现者不该再去猜列名。
3. **契约要冻结**：`CONTRACT.md` 定稿后改字段要双方确认并升版本号，避免前后端各写一套。
4. **验收标准必须带数字阈值**："响应快"不是标准，"`index_report` < 200ms" 是。
5. **写清已知限制**：SPEC 末尾单独一段，把不覆盖的场景写明，防止实现完被当 bug 反复报。
