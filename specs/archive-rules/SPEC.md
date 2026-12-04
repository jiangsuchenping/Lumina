# SPEC · 规则归档与可撤销移动（P2-1）

| 项 | 值 |
|---|---|
| 规范 ID | P2-1 |
| 状态 | 已验收（2026-12-04：TASKS 18/18，test-all 15 组 0 失败） |
| 优先级 | P1（阶段 6 收尾能力） |
| 依赖 | P1-1（标签）、P1-2（tag core）、P1-6（可见性 SQL）、P0-6（watcher 时序） |
| 参考 | digiKam / Immich（归档思路，不拷贝代码） |
| 影响模块 | `migrations/0010_archive_rules.sql`（新增）、`src-tauri/src/archive.rs`（新增）、`db.rs`、`commands.rs`、`lib.rs`、`watcher.rs`、`src/components/ArchivePanel.vue`（新增）、`src/App.vue` |
| 迁移编号 | 0010 |
| 验收编号 | O1–O11 |

---

## 1. 问题与证据

- 路线图阶段 6「去重与归档」中，感知哈希去重（P1-6/P1-7）已验收，**规则归档仍是空白**（STATUS.md 未完成表标记「规则归档未开始」）。
- 用户有「把 2023 年之前 / 低星级 / 某主题的照片整批挪到外部目录」的整理诉求，目前只能手动逐个移动，无法预览影响、无法撤销。
- ADR-006 已定稿约束：原图永不**自动**移动；归档必须「规则定义 → 预览 → 二次确认 → 记录 `archive_actions` → 可整批撤销」。本规范是该 ADR 的落地载体。

## 2. 目标

1. 规则持久化：按**拍摄时间范围 + 星级下限 + 标签**（可空组合，空=不限）定义归档规则，可增删改查。
2. 预览先行：执行前展示影响文件数、逐条 `src → dst` 路径，空结果不报错。
3. 移动执行：二次确认后把匹配文件移动到目标根目录（默认按拍摄年月 `YYYY/MM` 分层），逐文件记录 `src_path`/`dst_path`。
4. 索引一致：移动后**只更新 `files.path`，不重新索引**（§7.4），watcher 事件不得把已移动文件误标缺失。
5. 整批撤销：按 action 反向移回原路径，同样二次确认；部分失败可重试，幂等。
6. 原图内容永不变：归档只改位置，不改字节；同名冲突绝不覆盖。

## 3. 非目标

- 不做智能归档（不按语义/人脸自动分组）。
- 不删除、不重命名（目标冲突只跳过，不改名绕开）。
- 不归档缩略图/向量等衍生数据（它们是索引的一部分，随路径更新继续有效）。
- 不支持归档到压缩包/云盘/移动到应用外目录之外的特殊目标（就是本地目录）。
- 不做定时自动归档（一切执行都要用户点击 + 二次确认）。

## 4. 用户故事

- 我想把 2023 年之前的照片整批移到外置盘的 `2023/` 下，先看清楚会影响哪些文件再动手。
- 我确认执行后，发现选错规则了，希望一键撤销回原位，且索引照常能搜到这些照片。
- 归档过程中有 3 个文件被占用挪不动，其他照常完成，失败的我能看到原因，重试或撤销都不丢记录。

## 5. 设计

### 5.1 数据模型

迁移 0010 新增三表（DDL 见 DESIGN §2.1）：

- `archive_rules`：规则定义（名称、`taken_from/taken_to`、`min_rating`、`tag_ids` JSON 数组、`target_root`、`by_month`）。
- `archive_actions`：一次执行一条（ULID、`rule_id`、`rule_name` 冗余快照、`created_at`、`undone_at` NULL=活跃）。
- `archive_action_targets`：逐文件明细（`action_id+file_id` 主键、`src_path`、`dst_path`、`status` moved/skipped/failed、`error_msg`）——ADR-006 要求「含操作前后路径」。

`SCHEMA_VERSION` 9→10，单事务 + 加列守卫 + 幂等（CONVENTIONS §5）。

### 5.2 接口

| 命令 | 线程 | 入参 | 返回 |
|---|---|---|---|
| `archive_rule_list` | sync | — | `{rules: ArchiveRule[]}` |
| `archive_rule_save` | sync | `{rule}`（id 空=新建） | `{rule}` |
| `archive_rule_delete` | sync | `{id, confirm}` | `{ok: true}` |
| `archive_preview` | async | `{ruleId}` | `ArchivePreview` |
| `archive_execute` | async | `{ruleId, confirm}` | `ArchiveExecResult` |
| `archive_history` | sync | — | `{actions: ArchiveAction[]}` |
| `archive_undo` | async | `{actionId, confirm}` | `ArchiveUndoResult` |

冻结错误文案见 CONTRACT §3；`archive-progress` 事件见 §5.5。

### 5.3 规则与匹配语义

- 条件之间为「且」；`tag_ids` 内部为「或」（与 P1-4 筛选一致）；空条件=不限。
- 日期按 `substr(taken_at,1,10)` 与 `YYYY-MM-DD` 含两端比较（CONVENTIONS §5.4-4）。
- 星级 `min_rating`：`photos.rating >= min_rating`；0 或缺省=不限。
- 只匹配**可见**照片的主文件（复用 P1-6 `photo_visible_where`，排除 `dedupe_removed`、隐藏行）。
- **不以 `is_missing` 过滤**（2026-12-04 实现期决策）：既有扫描语义下 `mark_missing_files` 在扫描末尾会把根下文件整体标 `is_missing=1`（P0 已知行为，靠启动对账恢复），归档若按它过滤会在「扫描后」出现 0 命中。改为候选集含这些行、由 `move_item` 按磁盘实况处理：src 不存在 → skipped。

### 5.4 目标路径与执行

1. `dst = target_root / YYYY-MM / 文件名`（`by_month=1`）或 `target_root / 文件名`；`YYYY-MM` 取 `substr(taken_at,1,7)`，`taken_at` 无效（空/格式不符）→ 落 `undated/` 子目录，不丢弃不阻塞。
2. 目标目录逐级 `create_dir_all`；**`dst` 已存在 → 该文件 skipped**（绝不覆盖、绝不改名）。
3. 同盘 `fs::rename`；跨盘（EXDEV/`InvalidInput`）回退 copy → `file_sha256` 双向校验 → 删源；任何一步失败 → failed 且清理半成品 dst。
4. 每个 moved 文件：`UPDATE files SET path=:dst, is_missing=0 WHERE id=:fid`（**不重索引**）。
5. 预览与执行共用同一 `resolve` 函数（预览什么就执行什么）。
6. 单次执行 resolve 总数 > 5000 → Err（冻结文案），防止误规则搬空图库。

### 5.5 watcher 时序

移动会产生「旧路径 Remove + 新路径 Create」两类事件，与我们的 `files.path` 更新存在竞争。处置（DESIGN §3.4 详析）：

- 事件先到：Remove 找旧 path → 此时 path 已/将改为 dst，按 path 匹配不到 → 无操作；Create 到 dst → `index_one` 发现 path 已存在 → 幂等更新。
- 事件后到：UPDATE 已把 `is_missing` 复位为 0；旧 path 的 Remove 事件匹配不到记录 → 无操作。
- 结论：**靠「UPDATE 同时复位 `is_missing`」+「`mark_one_missing` 按 path 精确匹配」+「`index_one` 幂等」三点保证索引一致**，无需暂停 watcher。

### 5.6 撤销

1. `confirm` → action 存在且 `undone_at IS NULL`，否则 Err「该归档已撤销」。
2. 逐 `status=moved` 的 target：dst 存在 → 反向移回 `src_path`（src 已存在 → failed 不覆盖）→ `UPDATE files SET path=:src, is_missing=0`。
3. **全部 `failed=0` 才写 `undone_at`**；有失败保持活跃可重试（已移回的 dst 不存在 → 计 skipped，幂等）。

## 6. 红线与约束

- 移动文件必须 `confirm=true`；撤销同样二次确认；取消/Esc/遮罩零调用（复用 ConfirmDialog）。
- 同名冲突只跳过，**绝不覆盖目标、绝不改名**。
- 原图字节永不改变（跨盘 copy 必须 SHA256 校验后才删源）。
- 只更新 `files.path`，禁止借归档触发全量重索引。
- `archive_action_targets` 必须在**每个文件移动成功/失败后立即落库**（先记录后移动 or 逐条事务），中途崩溃可恢复可撤销。
- 错误文案按 CONTRACT §3 冻结。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| O1 | 规则 CRUD + 校验（名称必填、日期合法且 from≤to、星级 0..5、目标目录必须存在） | `archive_rule_validation` |
| O2 | 预览匹配正确：时间/星级/标签「且」+标签内「或」，空条件=全部可见 | `archive_preview_matches_filters` |
| O3 | 目标路径：`YYYY/MM` 分层、`undated` 兜底、同名 dst 存在 → skipped 不覆盖 | `archive_target_path_rules` |
| O4 | execute/undo/delete 未确认 → Err 且零文件/零行变化 | `archive_commands_require_confirm` |
| O5 | 执行后文件在 dst、`files.path` 已更新、`is_missing=0`、原图 SHA256 前后一致 | `archive_execute_moves_and_updates_index` |
| O6 | 跨盘移动回退 copy+校验+删源，校验不一致时源文件保留 | `archive_cross_device_move` |
| O7 | 撤销反向移回 + 路径还原 + 重复撤销被拒 + 部分失败可重试幂等 | `archive_undo_restores_and_is_idempotent` |
| O8 | 移动中途失败：failed 计数、已移动记录完整、targets 全程可查 | `archive_partial_failure_keeps_records` |
| O9 | `archive_actions`/`targets` 记录完整（src/dst、整批 undone_at 语义） | `archive_actions_record_paths` |
| O10 | 迁移 0010 幂等 + 契约三类型双向一致 | `migration_0010_*` + contract/hardening |
| O11 | watcher 不把已移动文件误标缺失（事件竞争下索引一致） | `archive_watch_events_keep_index_consistent` |

## 8. 测试计划

- 临时目录造 3–5 张真实 PNG + 内存库 v10；目标目录含同名文件制造冲突。
- 跨盘用例：Windows 下用不同盘符不可控时，以「注入 copy 回退路径」触发同一代码分支（同 P1-8 N7b 注入思路）。
- watcher 用例：真实 `start_watch` + 移动文件 + flush 后断言（同 watch_e2e 模式，临时库）。
- 所有用例不碰真实库、不碰真实照片。

## 9. 任务拆分

1. 迁移 0010 三表 + `SCHEMA_VERSION=10` + 幂等单测。
2. `archive.rs`：规则 CRUD core + 校验 + 目标路径计算 + `resolve`。
3. 执行/撤销 core（rename/copy 回退、逐条落库、路径更新）+ watcher 时序加固。
4. 7 命令 + `archive-progress` 事件 + 注册。
5. 前端 `ArchivePanel.vue` + App.vue 入口 + 契约双向 + 全量回归 + 文档收口。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 误规则搬空图库 | 预览必看 + 5000 上限 + 二次确认 + 整批撤销 |
| 同名覆盖用户文件 | dst 存在即 skipped，测试 O3 钉死 |
| 跨盘半成品（copy 成功删源失败=双份） | 校验通过才删源；失败清 dst 保源，记 failed |
| watcher 把移动当删除 → 索引误标 | §5.5 三点处置 + O11 用例 |
| 撤销时原位被占用/已有同名 | failed 不覆盖，可重试 |
| 崩溃中断执行 | targets 逐条落库；重跑规则幂等（已移动的 src 不存在→skipped） |

**已知限制**：首版仅本地目录目标；`by_month` 只有开/关两态（无自定义模板）；跨盘校验用 SHA256 全量读（超大文件会慢，接受）。
