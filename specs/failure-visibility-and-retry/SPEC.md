# SPEC · 失败可见与可重试

| 项 | 值 |
|---|---|
| 规范 ID | P0-2 |
| 状态 | 已验收（2026-12-09：真机 TC-B1–B6 全过，证据 `C:\t\evidence\TC-B3-B5-B6.txt` 及同目录 b3-retry/b5-dismiss/b6-search 脚本；B1/B3/B5 判定已由 P1-15 自动化覆盖，B5 按 §10「可逆」口径；期间修复 scanner/jobs 两处 Bug（6a8908d）） |
| 优先级 | P0 |
| 依赖 | P0-1（任务队列提供 `jobs.status='failed'` 与 `error_msg`） |
| 参考 | Immich（任务中心 / 失败可重试）、digiKam（批处理错误报告） |
| 影响模块 | `job_errors.rs`、`jobs.rs`、`commands.rs`、`src/App.vue`、`JobFailures.vue` |

---

## 1. 问题与证据

- 三个批处理命令失败时只 `eprintln!("[embed] 编码失败 ...")`，日志在 stderr，用户完全看不到。
- 真实后果：库里 2 张「扩展名与内容不符」的图片（`金价下跌原因及市场分析.jpeg` 实为 PNG、`4.png` 实为 JPEG）**从索引建立起就一直失败**，直到 2026-12-02 排查启动卡顿才被偶然发现——用户侧的感知只是"搜不到这两张"。
- 没有失败计数、没有失败清单、没有重试入口；`jobs` 表虽然能存 `error_msg` / `attempts`，但没人写入也没人读。

## 2. 目标

1. 任何一条照片处理失败都**必须**在 UI 上可见（数量 + 明细）。
2. 失败原因要可读（"格式损坏"而不是 `Format error decoding Jpeg: Illegal start bytes:8950`）。
3. 支持单条重试与批量重试；重试有次数上限，不会无限刷日志。
4. 失败不阻塞其他照片（一条坏图不能让整队停住）。

## 3. 非目标

- 不做自动修复（如自动改扩展名、自动转码）。
- 不做远程上报 / 崩溃收集（纯本地，红线）。

## 4. 用户故事

- 状态栏告诉我「2 张处理失败」，点开能看到文件路径和原因。
- 我把那两个文件修好后，点「重试」就能重新入库，不用重建整个索引。
- 我不想被同一张坏图反复打扰——它重试 3 次后就该安静地躺在失败列表里。

## 5. 设计

### 5.1 数据来源

失败项 = `jobs` 表中 `status='failed'` 的行。字段：

| 字段 | 用途 |
|---|---|
| `kind` | embed / ocr / face / face_backfill（P1-5 扩展），前端分组展示 |
| `photo_id` | 关联照片，取文件名与路径 |
| `error_msg` | 原始错误（截断 500 字符） |
| `error_hint` | 中文提示；**不入库**，查询时由 `ErrorKind::hint_zh()` 现算（见 CONTRACT v1 变更记录） |
| `attempts` | 已尝试次数（固定为 3） |
| `finished_at` | 失败时间，列表排序用 |

### 5.2 错误分类（展示层）

原始错误串保留在 `error_msg`，另在 Rust 侧生成 `error_kind`（不入库，查询时计算），映射规则：

| 关键字（小写包含） | error_kind | 中文提示 |
|---|---|---|
| `decode` / `format error` / `illegal start bytes` / `invalid png signature` | `decode` | 图片格式损坏或扩展名不符 |
| `no such file` / `os error 2` | `missing` | 文件已不存在（可能被移动/删除） |
| `permission denied` / `os error 5` | `permission` | 无读取权限 |
| `unsupported` | `unsupported` | 不支持的格式 |
| 其他 | `unknown` | 处理失败（附原始错误） |

> 只做展示层归类，不改 `error_msg` 原文——原始信息是排查依据，不能被翻译覆盖。

### 5.3 接口

| 命令 | 语义 | 返回 |
|---|---|---|
| `list_job_failures(kind, limit, offset)` | 失败清单 | `[{ jobId, kind, photoId, fileName, filePath, errorKind, errorHint, errorMsg, attempts, finishedAt }]` |
| `failure_counts` | 状态栏徽标（跨 kind 计数） | `{ embed, ocr, face, faceBackfill, total }`（P1-5 扩展 faceBackfill） |
| `retry_job(job_id)` | 单条重试：failed → pending，attempts 归零 | `{ ok: true }` |
| `retry_failed_jobs(kind)` | 批量重试 | `{ retried: N }` |
| `dismiss_failures(kind)` | 忽略：failed → cancelled（不再提示） | `{ dismissed: N }` |

> `failure_counts` 与 `errorHint` 是 CONTRACT v1 相对初版 SPEC 的两处补充，理由见 CONTRACT §7 变更记录；本表已同步，以本表为准。
> 2026-12-04（P1-5）：`kind` 集合与 `failure_counts` 增加 `face_backfill`/`faceBackfill`（CONTRACT v2），见下。

`job_stats` 增加 `failed` 字段（P0-1 已含）。

### 5.4 前端

- **状态栏**：`语义索引中… 120/3200 · 失败 2`，失败数可点击。
- **失败面板**（抽屉/弹层）：
  - 按 kind 分组，显示缩略图占位 + 文件名 + 中文原因 + 时间；
  - 行内「重试」、底部「全部重试」「忽略全部」；
  - 空态文案：「没有失败项」。
- **不打断**：失败不弹模态框，只在状态栏计数 + 面板入口；避免索引期间反复打扰。
- **首屏提示**：启动时若 `failed > 0`，在搜索框下方显示一条可关闭的提示条（不是弹窗）。

### 5.5 与 P0-1 的边界

- P0-1 负责"写入失败状态"（`settle` 的 err 分支）。
- P0-2 负责"读出、展示、重试"。
- 二者共用 `jobs` 表，不新增表。

## 6. 红线

- 失败清单只读，不删除任何文件。
- 「忽略」只是把任务置 `cancelled`，不影响原图与已建索引。
- 不上报、不联网。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| B1 | 构造 1 张坏图，跑完后 `list_job_failures` 返回 1 条，`errorKind='decode'` | 单测 |
| B2 | 状态栏显示「失败 1」，点击能打开面板并看到文件名 | 真机（CDP 读 DOM） |
| B3 | 点「重试」后该条重新进入 pending，处理成功后从失败列表消失 | 单测 + 真机 |
| B4 | 同一坏图重试 3 次后不再自动重试（attempts=3、status=failed） | 单测 |
| B5 | 「忽略全部」后失败数归零；忽略**可逆**（§10）——重新 `enqueue_jobs` 会补回 embed/ocr，face 例外 | 单测 + P1-15 e2e（原「不再自动重试」文案已按 §10 修正） |
| B6 | 失败面板不影响主流程：打开面板时搜索/浏览仍可用 | 真机 |

## 8. 测试计划

- 单测：错误分类映射表（6 类 + 兜底）、retry 状态转换、dismiss。
- 集成：mock 处理器对 10 条中的 3 条返回错误，验证 stats 与清单。
- 真机：用真实库那 2 个"假扩展名"文件（修复前）验证 `errorKind=decode` 与重试路径。

## 9. 任务拆分

1. `jobs.rs::list_failures` + `retry_job` / `retry_failed` / `dismiss`。
2. `error_kind` 分类函数 + 单测。
3. 命令层（4 个命令）。
4. 前端状态栏失败计数 + 失败面板 + 首屏提示条。
5. 与 P0-1 的 runner 联调（失败不阻塞队列）。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 失败项过多（如整批格式不支持）导致面板卡顿 | 分页（limit 50）+ 按 kind 分组，不做全量渲染 |
| 用户误点「忽略全部」 | 忽略可逆：重新 `enqueue_jobs` 会重新入队（忽略只改 job 状态，不改照片） |
| 回滚 | 前端隐藏入口即可，后端命令保留无害 |
