# SPEC · 去重决策与撤销闭环（P1-6）

| 项 | 值 |
|---|---|
| 规范 ID | P1-6 |
| 状态 | 已验收（2026-12-04：TASKS 16/16，自动化 L1–L8 全过、`test-all.sh` 12 组 0 失败；本模块无 UI，GUI 走查留用户、归 P1-7） |
| 优先级 | P1（去重链后端） |
| 依赖 | 无；视图过滤规则后续由 P1-4 复用 |
| 参考 | imgdd、digiKam（只借鉴交互与思路，不拷贝代码） |
| 影响模块 | `migrations/0008_dedupe_actions.sql`、`src-tauri/src/dedupe.rs`、`db.rs`、`commands.rs`、`scanner.rs`、`ocr_store.rs`、`vector_store.rs`、`face_store.rs` |
| 迁移编号 | 0008 |
| 验收编号 | L1–L8 |

---

## 1. 问题与证据

`commands.rs::duplicate_groups_core` 返回的 `DuplicateGroup` 是**一个 `photoId` + 多个 `paths`**，不是多个照片：`photos.content_hash` 有 UNIQUE 约束，`scanner::index_one` 按 content_hash 复用同一 `photo_id`。`similar_groups_core` 则以一个代表 `photoId` 加多个 `SimilarMatch` 返回候选。

因此去重必须区分两种操作对象：

- **exact（完全相同）**：同一照片下的多个文件副本，操作粒度是 `files.id`；保留一个文件并隐藏其余副本。只有全部文件副本都被隐藏时，照片才从视图消失。（2026-12-08 补充：`is_missing=1` 的副本同样视为不可见——`photo_visible_where` 与 `visible_file_path_select` 均要求 `dedupe_removed=0 AND is_missing=0`，所以「全部副本缺失」也会让照片从视图消失，见 `missing_files_hidden_from_all_views` 单测。）
- **similar（可能相似）**：不同 `photos.id`，操作粒度是照片；隐藏整张照片（含其索引数据），原图不动。

现状只有分组展示，没有决策、撤销和统一视图过滤。本模块只改索引标记，绝不删除、移动、重命名原图。

## 2. 目标

1. 提供 `dedupe_apply`：exact 按文件 ID 处理，similar 按照片 ID 处理；服务端强制 `confirm=true`。
2. 提供 `dedupe_undo`：整批恢复，但不得恢复仍被另一条未撤销操作引用的目标。
3. 提供 `dedupe_history`：返回操作及规范化目标列表，供前端展示与撤销。
4. 新增 `dedupe_actions` / `dedupe_action_targets`，并给 `files` / `photos` 各增加 `dedupe_removed` 标记。
5. 所有照片视图统一遵守可见性规则：照片级隐藏，或全部文件副本隐藏时不可见；主文件路径优先取未隐藏文件。
6. 分组键稳定可复现：exact 使用 `exact:<content_hash>`；similar 使用 `similar:v1:<threshold>:<representative_photo_id>`。

## 3. 非目标

- 不删除、移动、重命名任何原图或 sidecar。
- 不自动选择保留项。
- 不做物理磁盘空间回收。
- 不做 redo、跨设备同步或相似照片自动合并。
- 不改 `duplicate_groups` / `similar_groups` 的既有分组语义，只扩展 exact 组返回文件 ID。

## 4. 用户故事

- 我有 3 个字节完全相同的文件，想保留 1 个在应用里显示，其余只是不再参与索引视图；原文件我自己保管。
- 我把相似照片误隐藏了，希望一键恢复，标签、人物归属和向量都还在。
- 我希望确认弹窗明确说明“仅从索引移除，不删除原图”。

## 5. 设计

### 5.1 数据模型

迁移 0008：

```sql
CREATE TABLE IF NOT EXISTS dedupe_actions (
  id           TEXT PRIMARY KEY,
  group_key    TEXT NOT NULL,
  kind         TEXT NOT NULL,          -- exact | similar
  keep_kind    TEXT NOT NULL,          -- file | photo
  keep_id      TEXT NOT NULL,
  created_at   TEXT NOT NULL,
  undone_at    TEXT
);
CREATE INDEX IF NOT EXISTS idx_dedupe_actions_undone ON dedupe_actions(undone_at);

CREATE TABLE IF NOT EXISTS dedupe_action_targets (
  action_id   TEXT NOT NULL REFERENCES dedupe_actions(id) ON DELETE CASCADE,
  target_kind TEXT NOT NULL,           -- file | photo
  target_id   TEXT NOT NULL,
  PRIMARY KEY (action_id, target_kind, target_id)
);
CREATE INDEX IF NOT EXISTS idx_dedupe_targets_active_target
  ON dedupe_action_targets(target_kind, target_id);
```

加列（Rust 守卫内执行）：

```sql
ALTER TABLE files ADD COLUMN dedupe_removed INTEGER NOT NULL DEFAULT 0;
ALTER TABLE photos ADD COLUMN dedupe_removed INTEGER NOT NULL DEFAULT 0;
```

`duplicate_groups` 增加 `files: Vec<DuplicateFile>`，保留原 `paths` 字段兼容前端：

```rust
pub struct DuplicateFile { pub file_id: String, pub path: String }
```

### 5.2 接口

- `dedupe_apply(DedupeApplyInput)` → `DedupeApplyResult`
- `dedupe_undo(DedupeUndoInput)` → `DedupeUndoResult`
- `dedupe_history()` → `DedupeAction[]`

exact 输入使用 `keepFileId` / `removeFileIds`；similar 输入使用 `keepPhotoId` / `removePhotoIds`。禁止混用。

### 5.3 流程

**apply**：确认 → 校验 kind 与字段 → 校验保留项存在且属于该组 → 校验移除项属于该组、去重、不含保留项 → 拒绝与任何未撤销 action 重叠的目标 → 事务内写标记、action、targets → 提交。

**undo**：确认 → 查 action 且未撤销 → 对每个目标检查是否仍被其他未撤销 action 引用 → 仅清除无其他引用的标记 → 写 `undone_at` → 提交。即便未来出现重叠数据，也不会错误恢复。

**可见性规则**：统一 SQL 片段由 `dedupe.rs` 提供，所有视图复用：

```sql
p.dedupe_removed = 0
AND (
  NOT EXISTS (SELECT 1 FROM files f WHERE f.photo_id = p.id)
  OR EXISTS (SELECT 1 FROM files f WHERE f.photo_id = p.id AND f.dedupe_removed = 0)
)
```

主文件路径子查询必须加 `f.dedupe_removed=0`，优先 `role='primary'`，再回退到首个可见文件。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| confirm != true | `Err("移除照片需二次确认")` 或 `Err("撤销移除需二次确认")`，DB 不变 |
| kind 与字段不匹配 | `Err("去重参数与类型不匹配")` |
| 保留项同时被移除 | `Err("保留的文件不能同时移除")` / `Err("保留的照片不能同时移除")` |
| 目标不属于该组 | `Err("有目标不属于该分组")`，整批回滚 |
| 与未撤销操作重叠 | `Err("所选目标已在另一条未撤销操作中")` |
| action 已撤销 | `Err("该操作已撤销")` |

## 6. 红线与约束

- 原图永不移动、重命名、删除；本模块不调用任何文件写 API。
- apply 与 undo 均需前端弹窗 + 服务端 `confirm=true`；取消/Esc/遮罩视为未确认。
- 只改衍生索引；撤销不重建向量、OCR、人脸或标签。
- 迁移禁止重建表；加列用 `table_has_column` 守卫。
- 不引入新依赖。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| L1 | apply/undo 未确认均被拒，标记与 action 表无变化 | `dedupe_apply_requires_confirm`、`dedupe_undo_requires_confirm` |
| L2 | exact 隐藏 2/3 文件后照片仍可见，主路径切换到保留文件；原图 SHA256 不变 | `dedupe_exact_partial_keep_photo_visible` |
| L3 | exact 隐藏全部文件后照片从所有视图消失；undo 后全部恢复 | `dedupe_exact_all_files_hides_photo` |
| L4 | similar 按照片隐藏，标签/归属/向量保留，undo 完整恢复 | `dedupe_similar_undo_restores_everything` |
| L5 | 已撤销 action 再次 undo 被拒；与活跃 action 重叠的 apply 被拒 | `dedupe_rejects_overlap_and_double_undo` |
| L6 | 分页/年份/统计/OCR/语义/人物视图均遵守可见性规则 | `dedupe_removed_hidden_from_all_views` |
| L7 | exact 造数通过真实扫描生成同 hash 多文件，不手工插入重复 content_hash | `duplicate_groups_exact_fixture_uses_scanner` |
| L8 | Rust serde 与前端 TS interface 键名双向一致 | `tests/contract.test.mjs` + `hardening.rs` |

## 8. 测试计划

- 临时目录生成 3 个字节相同 PNG，用真实 `scanner::index_one` 入库，断言同一 photoId、3 个 fileId。
- similar 使用不同内容、pHash 距离 ≤ 阈值的真实图片。
- 所有用例使用内存库/临时库；L2/L3 记录原图 SHA256 前后值。
- 不碰真实库、不碰用户原图。

## 9. 任务拆分

1. 迁移 0008 + db.rs 分支/守卫/版本。
2. 扩展 `DuplicateGroup.files` 与契约快照。
3. `dedupe.rs`：类型、分组校验、apply/undo/history、重叠保护。
4. 统一可见性 SQL 并接入全部视图。
5. 命令封装与注册。
6. L1–L8 测试、契约与全量回归。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 把 exact 当照片级操作 | L2/L3/L7 钉死文件粒度；代码评审检查 UNIQUE 约束 |
| 撤销误恢复其他操作隐藏的目标 | apply 拒绝重叠 + undo 二次引用检查 |
| 视图遗漏过滤 | 统一 SQL 片段，L6 逐视图断言 |
| 主文件指向已隐藏副本 | 路径子查询过滤 `dedupe_removed=0` |
| 迁移失败 | 0008 DDL、加列、版本号在同一事务内，失败回滚 |
| 回滚 | 保留迁移文件；旧版本忽略新列/表，不影响原图 |

**已知限制**：操作历史属于可抛弃索引；清空索引库后历史丢失，但原图始终完好。exact 只隐藏文件副本，不改变 `photos.content_hash` 身份模型。
