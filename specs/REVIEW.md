# 规范集评审报告

| 项 | 值 |
|---|---|
| 评审时间 | 2026-12-02 |
| 评审范围 | `specs/` 全部 33 份文档（6 目录 × 5 份 + README + CONVENTIONS + TEMPLATES）+ `scripts/check-specs.mjs` |
| 评审方法 | ① 逐份通读；② 把文档里引用的**函数 / 行号 / 表结构 / 返回字段 / 常量**逐条对照仓库源码与 `Cargo.lock`；③ 跨文档一致性检查（验收编号覆盖、契约与 SPEC 边界、命令名、迁移编号、DoD 命令）；④ 实际运行校验脚本 |
| 结论 | **3 项严重 / 5 项中等 / 4 项轻微**。规范集结构完整、可校验，但**不能直接进入实现**——S1/S2/S3 会让实现者写出错误代码或不可实现的契约 |

> 初版评审时未改动任何规范文档；用户确认后已按本报告建议**全部修复**（2026-12-02），修复证据见文末「修复记录」。

---

## 一、严重问题（实现前必须修）

### S1 · P0-1 契约把三个旧命令的返回结构写成"同构"，实际三者完全不同

**位置**：`specs/task-queue-and-resume/CONTRACT.md` §5 向后兼容表

**文档原文**：
```
| ocr_photos(limit?)   | 同构 | 同上 |
| face_photos(limit?)  | 同构 | 同上 |
```

**代码事实**（`src-tauri/src/commands.rs`）：

| 命令 | 真实返回 | 行号 |
|---|---|---|
| `embed_photos` | `{ processed, failed, total, vectorized }` | 560 |
| `ocr_photos` | `{ processed, failed, total, withText, ocrDocs }` | 741 |
| `face_photos` | `{ processed, faces, rejected, failed, total }` | 1137 |

前端早就按三个不同结构调用了（`src/App.vue:163` / `:175` / `:220`），其 TypeScript 类型互不相同。

**影响**：薄封装改造照"同构"写，会让 `withText` / `ocrDocs` / `faces` / `rejected` 丢失，前端读到 `undefined`——这正是 `ocr_store.rs` 注释里已经踩过的同类坑（`rename_all` 漏写导致前端读 `undefined`）。而且 SPEC 说"返回结构完全不变"是**兼容性承诺**，写错等于承诺了一个并不存在的现状。

**建议修法**：把表格三行改成完整结构，并直接引用 `App.vue` 的三处类型定义作为对照源；再加一条单测断言旧命令返回 key 集合不变。

---

### S2 · P0-6 无条件入队 face 任务，但人脸有隐私开关，会产生大批假失败

**位置**：`specs/file-watcher-incremental-index/DESIGN.md` §3.3（第 163 行）、`TASKS.md` T4.3

**文档原文**：
```
统计新增照片数 → 若 >0，jobs::enqueue_missing(Embed / Ocr / Face)
```

**代码事实**（`commands.rs:1005-1010`）：`face_photos` 在入口处检查 `state.face_enabled`，未启用时直接返回 `Err("人脸识别未启用，请先在设置中确认启用")`。而现状是**默认启用**，但用户可以显式停用（`settings` 表 `face_enabled=false`）。

**影响**：用户停用人脸识别后拷入 200 张照片 → 监听线程入队 200 个 face 任务 → runner 每条都失败 → 按 P0-1 的重试规则跑满 3 次 → 失败列表被 200 条"人脸识别未启用"淹没，真正的问题被埋掉。这不是小瑕疵：它同时违反 P0-2「不被同一类错误反复打扰」的用户故事。

**建议修法**：
- DESIGN §3.3 改为 `jobs::enqueue_missing(Embed / Ocr)`，face 单独判断 `settings.face_enabled` 为 true 才入队；
- T4.3 增加该前置条件与单测（造 `face_enabled=false` 的库，拷入新图，断言 `jobs WHERE kind='face'` 为 0）；
- 注意 `read_setting_bool` 当前是**私有**函数（`commands.rs:47`），需要提一个公开的读取入口给 watcher 用（见 L2）。

---

### S3 · P0-3 的"重建后重启"方案依赖 `app.exit(0)`，项目当前没有这个能力

**位置**：`specs/crash-recovery-and-wal/DESIGN.md` §3.4 / `CONTRACT.md` §2.3 与 §5

**文档原文**：写标记 `rebuild.pending` → 提示需重启 → "调用 `app.exit(0)`"。

**代码事实**：
- `package.json` 只有 `@tauri-apps/api`、`@tauri-apps/plugin-dialog`、`vue`，**没有** `@tauri-apps/plugin-process`；
- `src-tauri/Cargo.toml` 只有 `tauri-plugin-dialog`；
- 全仓库前端无 `exit` / `appWindow.close()` 调用。

**影响**：契约不可实现。实现者要么引入新依赖（违反 P0-3「不引入新依赖」红线），要么卡在"提示重启但按钮点了没反应"。

**建议修法**：用**已装依赖**里的 `@tauri-apps/api/window` → `getCurrentWindow().close()`（关闭最后一个窗口即退出），在 CONTRACT §2.3 写明具体调用；同时保留"用户手动重启"作为降级路径。若坚持用 process 插件，必须显式修改红线并登记新依赖与许可证。

---

## 二、中等问题（会造成返工或验收争议）

### M1 · P0-2 的契约超出 SPEC，但没有回改 SPEC 的任务

**位置**：`failure-visibility-and-retry/CONTRACT.md` §7 变更记录新增了 `failure_counts` 和 `errorHint`；`SPEC.md` §5.3 仍只列 4 个命令。

**问题**：变更记录写在 CONTRACT 里等于"契约自己批准了自己"。对照 P0-5 有 T0.1、P0-3 有 T7.3 专门回改 SPEC，P0-2 的 TASKS 里**没有**对应任务（T0.1 只是确认 P0-1 已交付）。

**影响**：验收时以 SPEC 为准会发现两个"多出来的接口"，实现者不知道该按哪份做。

**修法**：P0-2 TASKS 增加 T0.2「同步 SPEC §5.3 命令表与 §5.1 字段表」，并同步更新进度总数（现 16 → 17）。

### M2 · `npm run test:lru` 只出现在 P0-4 TASKS，DoD 里没有

**位置**：`virtual-scroll-and-paging/TASKS.md` T2.2 / T6.2 要求新增 `test:lru`；`CONVENTIONS.md` §8 和 `README.md` 的 DoD 只列 4 条命令（`test:rank` 是唯一前端单测）。

**影响**：验收者按 DoD 跑 4 条命令，会漏掉 LRU 淘汰测试；或者实现者加了脚本但 `CONVENTIONS` 不知道它存在。

**修法**：二选一——① 把 `test:lru` 加进 CONVENTIONS §8 与 README DoD（变成 5 条）；② 把 LRU 测试并入 `test:rank`，改名为中性名 `test:front`。推荐 ②，避免每加一个纯函数就多一条命令。

### M3 · P0-2 TESTPLAN 未覆盖验收 B4

**位置**：`failure-visibility-and-retry/TESTPLAN.md` §2.1 / §2.2 无 B4 用例；`TASKS.md` 验收映射把 B4 指向 **P0-1** 的 `settle_fails_after_three_attempts`。

**影响**：跨规范借用例本身没问题，但本规范的测试计划不自洽——TESTPLAN 顶部声明"把标准落成可执行用例"，B4 却没有落点。

**修法**：在 §2.1 增加一行 `retry_does_not_exceed_limit`，注明"复用 P0-1 的 settle 单测，本规范只验证失败清单不再增长"；§2.3 加一个真机步骤。

### M4 · 两处代码行号引用不准

| 文档 | 写的 | 实际 |
|---|---|---|
| `index-diagnostics-and-rebuild/DESIGN.md` §0.1 | `ocr_store.rs:151` 是 FTS 写入 | FTS 写入在 **148**；`'delete'` 命令在 **127**；`build_index_text` 在 **81/113/125** |
| `file-watcher-incremental-index/SPEC.md` §5.3、`DESIGN.md` §1 | `scanner.rs:161` 是 `content_hash` 复用 | 实际在 **157** |

**影响**：评审原则写的是"问题与证据必须可复现"，行号指错会让复核者第一时间找不到证据，降低整份规范的可信度。

**修法**：改成准确行号，或更稳妥地只写函数名 + `grep` 命令（行号会随代码变动漂移）。

### M5 · 校验器与文档对"完成项证据"的要求不一致

**位置**：`CONVENTIONS.md` §9 要求已完成行**必须**在行末补 `（验证：<证据>）`；`scripts/check-specs.mjs` §5 只发 `warn`，不报错。

**影响**：校验脚本会输出"✅ 全部通过（0 个错误）"，但文档规则被违反——给出虚假的安全感。

**修法**：把该检查从 `warn()` 改为 `err()`，或把 CONVENTIONS 的"必须"降级为"建议"。推荐前者。

---

## 三、轻微问题

### L1 · SQLite 版本表述不可验证
`task-queue-and-resume/DESIGN.md` §4.2 称"rusqlite 0.36 bundled 是 3.46+"。`src-tauri/Cargo.lock` 只能确认 `libsqlite3-sys 0.34.0`、`rusqlite 0.36.0`，无法从锁文件读出确切 SQLite 版本。结论本身没错（`RETURNING` 需要 ≥3.35，实际满足），但应改成可验证的说法：「要求 ≥3.35；`libsqlite3-sys 0.34.0` 满足，可用 `SELECT sqlite_version()` 实测确认」。

### L2 · `settings` 表结构未写进 P0-6 设计
`migrations/0001_init.sql:223` 是 `settings(key TEXT PRIMARY KEY, value_json TEXT NOT NULL)`，不是任意列；`read_setting_bool` 在 `commands.rs:47` 是私有函数。P0-6 CONTRACT §5 只列了键名，没说值类型与读写入口。实现者会卡在"watcher 怎么读到 face_enabled"（也是 S2 的前置）。建议在 DESIGN §2 补一小节。

### L3 · TC-A5 造数会污染失败清单
`task-queue-and-resume/TESTPLAN.md` §3.1 造 1 万条 `photos` 但不写 `files` 行；`process_one` 需要文件路径，因此 1 万条会**全部失败**并消耗重试次数。内存峰值仍可测，但测完不清会污染后续用例。建议在用例里注明「TC-A5 结束后必须 `DELETE FROM jobs` 并清理合成照片」。

### L4 · 跨规范任务依赖未被校验器覆盖
实际存在 5 条：`P0-3 T5.2 → P0-1 T1.6`、`P0-6 T4.3 → P0-1 T1.2`、`P0-6 T5.3 → P0-4 T4.1`、`P0-5 T4.1 → P0-1 T1.2`、`P0-5 T5.4 → P0-1 T3.3`。`check-specs.mjs` 原先只校验目录内任务数，不校验跨目录依赖文本是否存在。（初稿此处把 `P0-5 T5.4` 误写成 `P0-4 T5.3`，已按实际文件更正。）建议在脚本里加一条「`依赖 P0-N 的 Tx.y` 所指任务必须在对应 TASKS.md 中存在」。

---

## 四、核实通过的部分

| 检查项 | 结果 |
|---|---|
| 6 个目录 × 5 份文档齐全且非空 | ✅ |
| 每份 SPEC 的 10 个章节标题 | ✅ |
| 验收编号唯一且从 1 连续（A1–A6 / B1–B6 / C1–C6 / D1–D6 / E1–E6 / F1–F9） | ✅ |
| README 相对链接 | ✅ 6/6 有效 |
| TASKS 进度声明 vs 实际复选框数 | ✅ 修正 5 处后全对 |
| 迁移编号无撞号（0004=P0-1、0005=P0-6） | ✅ |
| `node scripts/check-specs.mjs` 实际运行 | ✅ 0 error / 0 warning |
| `list_years` 的窗口函数 `SUM(COUNT(*)) OVER (...)` 在 SQLite 可执行 | ✅ 实测 `(2021,1,2) / (2020,2,0)` |
| `files.path UNIQUE` / `idx_embeddings_model` / `thumbnails` 列 / `scan_state` 零引用 | ✅ 与文档一致 |
| 模型版本常量三个字符串 | ✅ 与源码逐字一致 |
| P0-5 的 FTS `'rebuild'` 陷阱、P0-1 的 `priority` 矛盾、P0-3 的 `share_mode(0)` 改进 | ✅ 证据成立，属于本轮文档的价值点 |

唯一覆盖缺口：B4（见 M3）。

---

## 五、修复建议顺序

1. **先修 S1 / S2 / S3**——这三条会让实现直接跑偏，且修完不需要改别的规范。
2. **再修 M1 / M2 / M3**——契约与 SPEC、DoD、TESTPLAN 的对齐，改完重跑 `check-specs.mjs`。
3. **然后 M4 / M5 / L1 / L2**——证据精度与工具一致性。
4. **最后 L3 / L4**，并把 S2 的 face 门控补进 P0-6 的验收映射（建议新增 F10）。

修完后建议把本报告状态改为「已修复」，并把修复证据（改了哪几行、校验输出）附在末尾，不要把问题清单直接删掉——保留评审痕迹对后续接手者有价值。

---

## 六、修复记录（2026-12-02，全部完成）

| 编号 | 状态 | 实际改动 | 回读核对 |
|---|---|---|---|
| S1 | ✅ | `task-queue-and-resume/CONTRACT.md` §5 三行改为三个真实返回结构，附 `commands.rs:560/741/1137` 与 `App.vue:163/175/220` 对照源 | `grep -n "withText, ocrDocs\|faces, rejected\|不同构"` → 3 处命中 |
| S2 | ✅ | `file-watcher-incremental-index/DESIGN.md` §3.3 改为 `enqueue_missing(Embed/Ocr)` + `face_enabled` 门控；`TASKS.md` T4.3 补单测；`SPEC.md` 新增 **F10**；`TESTPLAN.md` 新增 `watch_respects_face_privacy_switch` | `grep -rn "face_enabled=true\|F10\|watch_respects_face_privacy"` → 4 文件命中 |
| S3 | ✅ | `crash-recovery-and-wal/DESIGN.md` §3.4 与 `CONTRACT.md` §5 改用 `getCurrentWindow().close()`，明令禁止 `app.exit(0)` 与新插件 | `grep -rn "getCurrentWindow\|app.exit"` → 2 处，均为新写法，无残留 `app.exit` |
| M1 | ✅ | `failure-visibility-and-retry/SPEC.md` §5.1 加 `errorHint`、§5.3 加 `failure_counts` 并注明以本表为准；`TASKS.md` 新增 T0.2（进度 16→17） | `grep` → SPEC:72/77、TASKS:19 命中 |
| M2 | ✅ | `CONVENTIONS.md` §8 DoD 4→5 条（新增 `npm run test:lru`，注明 P0-4 前不适用）；`README.md` DoD 同步 | `grep -n "test:lru"` → 2 文件命中 |
| M3 | ✅ | `failure-visibility-and-retry/TESTPLAN.md` §2.1 新增 `retry_does_not_exceed_limit`（B4） | `grep` → :59 命中 |
| M4 | ✅ | `index-diagnostics-and-rebuild/DESIGN.md` §0.1 改 `:148/:127/:81/:113/:125`；`file-watcher-incremental-index/SPEC.md` 与 `DESIGN.md` 的 `scanner.rs:161` → `:157` | `grep -rn "ocr_store.rs:148\|scanner.rs:157"` → 3 处命中 |
| M5 | ✅ | `scripts/check-specs.mjs` 把"完成项无证据"从 `warn()` 改为 `err()` | 校验器行为已变，见下方输出 |
| L1 | ✅ | `task-queue-and-resume/DESIGN.md` §4.2 改为"≥3.35 + `libsqlite3-sys 0.34.0` 满足 + 用 `SELECT sqlite_version()` 实测"，删掉写死的 3.46+ | `grep -n "sqlite_version"` → :248 命中 |
| L2 | ✅ | `file-watcher-incremental-index/DESIGN.md` 新增 §2.4 settings 表结构与 4 个键，明确指出 `read_setting_bool` 私有、需提公开入口 | `grep -n "settings 表的读写入口"` → :90 命中 |
| L3 | ✅ | `task-queue-and-resume/TESTPLAN.md` §3.1 注明合成照片无 `files` 行会全失败，跑完必须 `DELETE FROM jobs` | `grep -n "跑完必须执行上面的清理"` → :78 命中 |
| L4 | ✅ | `scripts/check-specs.mjs` 新增第 7 项校验，从 SPEC 头部解析 P0 编号→目录映射，检查 `依赖 P0-N 的 Tx.y` 的目标规范与目标任务真实存在；同时更正了本报告初稿把 `P0-5 T5.4` 误写成 `P0-4 T5.3` 的错误 | 校验输出：`跨规范任务依赖 5 条，均已解析` |

**校验输出（修复后实际运行）**：

```
$ node scripts/check-specs.mjs
跨规范任务依赖 5 条，均已解析
specs/ 规范集校验 — 检查了 6 个功能目录（crash-recovery-and-wal、failure-visibility-and-retry、
file-watcher-incremental-index、index-diagnostics-and-rebuild、task-queue-and-resume、
virtual-scroll-and-paging）

✅ 全部通过（0 个错误，0 个警告）
```

**未做**：本轮只修规范文档与校验脚本，**没有写任何业务代码**。S2 的 `face_enabled` 门控、S3 的窗口关闭调用都属于"规范已定稿、实现待执行"，对应任务的复选框仍为未勾选状态，等按 TASKS 实施时再逐项勾掉并补验证证据。

---

## 七、P1 第一梯队深度评审与修订记录（2026-12-03）

### 7.1 阻断级发现

| 编号 | 问题 | 修订结果 |
|---|---|---|
| P1-B1 | exact 去重把 `DuplicateGroup` 当多 photo，撞 `photos.content_hash UNIQUE` | 改为 exact 操作 `files.id`，similar 操作 `photos.id`；新增 action_targets 与重叠保护 |
| P1-B2 | 筛选引用不存在的 `photos.camera_make/model/lens_model` | 全部改为 `JOIN metadata`，options 补相机组合与镜头聚合 |
| P1-B3 | 人脸补漏使用不存在的 cluster_id/face_clusters/feature_blob | 改用 `faces.vector`、`persons.centroids/is_locked`、`face_person(source)` |
| P1-B4 | 一脸一任务撞 `(kind,photo_id)` 唯一键，runner 仍走主文件推理 | 每照片一条 FaceBackfill 任务 + payload cursor；runner 在主文件查询前分派 |
| P1-B5 | XMP 手写解析无法保留未知字段，直接写文件会截断 | 引入 quick-xml 事件树 + atomicwrites；未知节点保留、备份、故障注入测试 |
| P1-B6 | 低优先级 50 与 `priority DESC` 相反；cancel_pending 永久 cancelled | priority=1；FaceBackfill 专用取消/续跑结算 |
| P1-B7 | 主色硬除 1024，且 RGB 均值不能保证 70% 绿归绿 | 改 4bit 直方图主簇，除数用实际像素数，补横竖非正方形测试 |
| P1-B8 | 标签表其实已存在，原规范重复建表 | 0006 改为既有表增量加列/索引，补事务回滚测试 |
| P1-B9 | 批量去标无确认；回填无状态机/终止条件 | 去标加 confirm；主色回填改 items 状态机 + remaining + attempts |
| P1-B10 | 真机测试假设存在临时 profile 启动能力 | 删除该假设；GUI 用例明确留用户，不以构建/后端测试替代 |

### 7.2 修订顺序

按依赖与风险顺序完成：P1-6 → P1-5 → P1-1 → P1-4 → P1-3 → P1-8 → P1-2/P1-7。实现顺序仍按迁移号 0006→0009，避免跳号。

### 7.3 本轮边界

- 只修订规范文档，没有写业务代码、没有迁移真实库、没有生成或伪造任何运行证据。
- 新依赖仅完成许可证/MSRV 初查，实现前仍须走项目依赖核查表并更新 NOTICE。
- 所有 P1 TASKS 保持未勾选；`check-specs` 通过只代表结构自洽，不代表功能已实现或已验收。

