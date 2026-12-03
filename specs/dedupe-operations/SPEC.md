# SPEC · 去重决策与撤销闭环（P1-6）

| 项 | 值 |
|---|---|
| 规范 ID | P1-6 |
| 状态 | 草案 |
| 优先级 | P1（第一梯队，去重链后端） |
| 依赖 | 无（复用 `duplicate_groups` / `similar_groups` 现有命令） |
| 参考 | imgdd（感知哈希去重交互，只借鉴思路不抄代码）、digiKam（重复检测，GPL-2.0+） |
| 影响模块 | `migrations/0008_dedupe_actions.sql`（新增）、`src-tauri/src/dedupe.rs`（新增）、`commands.rs`、`db.rs`、`lib.rs` |
| 迁移编号 | 0008（已登记，未落地） |
| 验收编号 | L1–L6 |

---

## 1. 问题与证据

`commands.rs:2379-2505` 已有 `duplicate_groups`（按 content_hash 精确分组）与 `similar_groups`（按 pHash 汉明距离分组），前端也有入口，但**只有"列出分组"，没有"处理分组"**：

- 用户看到 3 张重复照片，无法在应用内选「保留这张、移除其余」；
- 即使移除了，也没有撤销通道——一旦误操作，用户只能靠重新扫描恢复，且无法恢复人工标签/归属；
- `grep -rn 'archive_actions\|undo' src-tauri/src` 无匹配——ADR-006 规划的操作记录表从未落地。

现状的「移除」若被实现成删原图，会直接违反项目第一红线。本模块把「决策」定义为**只从索引移除**（标记文件为 excluded / 从 photos 软删除），原图永不删除、移动、改名。

## 2. 目标

1. 提供 `dedupe_apply` 命令：输入 `groupId / keepPhotoId / removePhotoIds / confirm`，经二次确认后，把要移除的照片从**索引视图**中排除，原图不动。
2. 提供 `dedupe_undo` 命令：输入 `actionId / confirm`，整批撤销移除，恢复到决策前状态。
3. 提供 `dedupe_history` 命令：列出所有决策及撤销状态。
4. 新增 `dedupe_actions` 表：记录每次决策的时间、保留 ID、移除 ID 列表、撤销状态——撤销只改这张表 + 恢复索引标记，不重新扫描原图。
5. 二次确认双保险：前端弹窗 + 服务端 `confirm=true` 硬门槛；取消/Esc/点遮罩一律视为未确认。

## 3. 非目标

- 不删除、移动、重命名任何原图文件（**第一红线**）。
- 不做自动决策（「自动保留最大的那张」）——必须由用户选。
- 不做跨设备的去重同步。
- 不做相似照片的自动合并（similar_groups 只是候选展示）。
- 不做物理磁盘空间回收——用户如需释放空间须自行管理文件，应用只提示。
- 不做撤销的撤销（redo）。

## 4. 用户故事

- 我拍了 3 张一模一样的照片，想保留清晰度最高的那张，其余从应用视图里去掉，但文件本身我自行处理。
- 我误移除了一组，希望能一键恢复，且恢复后原来的标签/人物归属都在。
- 我移除时希望有明确的二次确认，告诉我"这只是从索引移除，不会删除你的原图"。

## 5. 设计

### 5.1 数据模型

迁移 0008 新建 `dedupe_actions`：

```sql
CREATE TABLE IF NOT EXISTS dedupe_actions (
  id            TEXT PRIMARY KEY,        -- ULID
  group_hash    TEXT NOT NULL,           -- content_hash 或 pHash 组标识
  kind          TEXT NOT NULL,           -- 'exact' | 'similar'
  keep_photo_id TEXT NOT NULL,
  removed_ids   TEXT NOT NULL,           -- JSON 数组字符串
  created_at    TEXT NOT NULL,
  undone_at     TEXT                     -- NULL = 未撤销
);
```

**索引移除方式（DESIGN 定稿）**：不删 `photos` 行（会连带删 faces/embeddings，无法无损撤销），而是加 `photos.dedupe_removed INTEGER NOT NULL DEFAULT 0` 列（在 0008 里 ALTER 加，用 `table_has_column` 守卫）。`list_photos_page` / 年份尺 / 搜索 / 人物相册统一加 `WHERE dedupe_removed=0` 过滤。撤销即 `UPDATE photos SET dedupe_removed=0`——标签、人物归属、向量全部保留。

### 5.2 接口

- `dedupe_apply({ groupHash, kind, keepPhotoId, removePhotoIds, confirm })` → `{ actionId, removed }`
- `dedupe_undo({ actionId, confirm })` → `{ restored }`
- `dedupe_history()` → `DedupeAction[]`

### 5.3 流程

**apply**：`confirm` 校验 → 校验 removePhotoIds 都属该组且不含 keepPhotoId → 事务：`UPDATE photos SET dedupe_removed=1 WHERE id IN (...)` + `INSERT dedupe_actions` → 返回。

**undo**：`confirm` 校验 → 查 action 且 `undone_at IS NULL` → 事务：`UPDATE photos SET dedupe_removed=0 WHERE id IN (removed_ids)` + `UPDATE dedupe_actions SET undone_at=now` → 返回 restored 数。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| confirm != true | `Err("移除照片需二次确认")`，DB 不变 |
| removePhotoIds 含 keepPhotoId | `Err("保留的照片不能同时移除")` |
| 某 photoId 不在该组 | `Err("有照片不属于该分组")`，整批回滚 |
| action 已撤销 | `Err("该操作已撤销")` |
| 组不存在 | `Err("分组不存在或已变化")` |

## 6. 红线与约束

- **第一红线（最高）**：原图永不移动/重命名/删除。`dedupe_apply` 只改 `photos.dedupe_removed` 标记，**绝不碰文件**。文案必须明说「仅从索引移除，不删除原图」。
- **二次确认（用户强约束）**：apply 与 undo 都要 `confirm=true` 兜底 + 前端弹窗；取消/Esc/遮罩视为未确认，不改状态。
- 索引可抛弃：撤销不依赖重建索引（标记位恢复即可），标签/归属/向量保留。
- 迁移遵守 `CONVENTIONS.md` §5：加列守卫、禁止重建表。
- 不引入新依赖。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| L1 | `dedupe_apply(confirm=false)` 被拒，`photos` 标记与 actions 表均不变 | 单测：`dedupe_apply_requires_confirm` |
| L2 | `dedupe_apply(confirm=true)` 后，移除项 `dedupe_removed=1`，原图文件仍存在且内容 SHA256 不变 | 单测（临时库 + 真文件）：`dedupe_apply_never_touches_files` |
| L3 | `dedupe_undo(confirm=true)` 后，所有移除项 `dedupe_removed=0`，标签/人物归属/向量完好 | 单测：`dedupe_undo_restores_everything` |
| L4 | `dedupe_undo(confirm=false)` 被拒；已撤销的 action 再次撤销被拒 | 单测：`dedupe_undo_requires_confirm_and_is_once` |
| L5 | 移除后 `list_photos_page` / 搜索 / 年份尺都不再返回移除项；撤销后恢复 | 单测：`dedupe_removed_hidden_from_all_views` |
| L6 | 契约键名双向校验（Rust serde + 前端 TS interface） | `tests/contract.test.mjs` + `hardening.rs` |

## 8. 测试计划

- 内存库跑到 v8，造 3 张同 content_hash 照片 + 2 张相似 pHash 照片。
- 单测 L1–L6；L2 额外用临时目录真实图片文件校验 SHA256 前后一致。
- 不碰真实库、不碰用户原图。

## 9. 任务拆分

1. `migrations/0008_dedupe_actions.sql`（建表 + 加 `dedupe_removed` 列语句单列）。
2. `db.rs`：`MIGRATION_0008` + 分支 + 加列守卫 + `SCHEMA_VERSION=8`。
3. `dedupe.rs`：`DedupeAction` 结构 + apply/undo/history core + 校验。
4. `commands.rs`：3 命令 + 注册；`list_photos_page` / 搜索 / 年份尺加 `dedupe_removed=0` 过滤。
5. 单测 L1–L6 + 契约 + 全量回归。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| **误删原图** | 硬编码：本模块无任何文件删除/移动 API 调用；L2 单测用 SHA256 钉死 |
| 误移除不可恢复 | 撤销只改标记位，标签/归属/向量全留；apply 必须 confirm |
| 视图过滤遗漏（某处仍显示移除项） | L5 覆盖所有视图；新增视图时必须加 `dedupe_removed=0`，写进 CONVENTIONS 提醒 |
| 撤销后与原扫描冲突 | 标记位幂等；扫描按 content_hash 去重不重建行 |
| 迁移加列与旧版本 exe 共存 | 旧 exe 不认识 `dedupe_removed`，会显示全部照片——可接受（降级为无去重） |
| 回滚 | 删迁移、回退 SCHEMA_VERSION；已写入的标记位留在库中不影响旧版本 |

**已知限制**：撤销只在当前索引库有效——如果用户随后清空/重建索引库，操作记录随之丢失（与原图无关，原图始终完好）。这是可抛弃索引模型的固有取舍，UI 需提示「建议在处理前导出操作记录」（导出属后续迭代）。
