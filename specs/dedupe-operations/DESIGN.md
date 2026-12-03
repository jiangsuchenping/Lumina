# DESIGN · 去重决策与撤销闭环（P1-6）

> 上游：[`SPEC.md`](./SPEC.md)。通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-6 |
| 设计版本 | v2（2026-12-03） |
| 新增文件 | `migrations/0008_dedupe_actions.sql`、`src-tauri/src/dedupe.rs` |
| 修改文件 | `db.rs`、`commands.rs`、`lib.rs`、`scanner.rs`、`ocr_store.rs`、`vector_store.rs`、`face_store.rs` |
| 新增依赖 | 无 |

---

## 1. 模块划分

| 文件 | 职责 | 可见性 |
|---|---|---|
| `migrations/0008_dedupe_actions.sql` | 两张操作表与索引 | 文件级 |
| `db.rs` | 迁移常量、事务、加列守卫、`SCHEMA_VERSION=8` | 已有 |
| `dedupe.rs` | 类型、分组键、成员校验、apply/undo/history、可见性 SQL | `pub(crate)` core、`pub` 类型 |
| `commands.rs` | 扩展 `DuplicateGroup`，3 个命令薄封装 | `pub` |
| 各查询模块 | 复用可见性 SQL，确保主路径不指向隐藏文件 | 已有 |

## 2. 数据结构

### 2.1 迁移 SQL

```sql
CREATE TABLE IF NOT EXISTS dedupe_actions (
  id           TEXT PRIMARY KEY,
  group_key    TEXT NOT NULL,
  kind         TEXT NOT NULL,
  keep_kind    TEXT NOT NULL,
  keep_id      TEXT NOT NULL,
  created_at   TEXT NOT NULL,
  undone_at    TEXT
);
CREATE INDEX IF NOT EXISTS idx_dedupe_actions_undone ON dedupe_actions(undone_at);

CREATE TABLE IF NOT EXISTS dedupe_action_targets (
  action_id   TEXT NOT NULL REFERENCES dedupe_actions(id) ON DELETE CASCADE,
  target_kind TEXT NOT NULL,
  target_id   TEXT NOT NULL,
  PRIMARY KEY (action_id, target_kind, target_id)
);
CREATE INDEX IF NOT EXISTS idx_dedupe_targets_active_target
  ON dedupe_action_targets(target_kind, target_id);
```

Rust 守卫内加列：

```rust
if !table_has_column(conn, "files", "dedupe_removed")? {
    conn.execute("ALTER TABLE files ADD COLUMN dedupe_removed INTEGER NOT NULL DEFAULT 0", [])?;
}
if !table_has_column(conn, "photos", "dedupe_removed")? {
    conn.execute("ALTER TABLE photos ADD COLUMN dedupe_removed INTEGER NOT NULL DEFAULT 0", [])?;
}
```

### 2.2 Rust 类型

```rust
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateFile { pub file_id: String, pub path: String }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeTarget { pub target_kind: String, pub target_id: String }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeAction {
    pub id: String,
    pub group_key: String,
    pub kind: String,
    pub keep_kind: String,
    pub keep_id: String,
    pub targets: Vec<DedupeTarget>,
    pub created_at: String,
    pub undone_at: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeApplyResult { pub action_id: String, pub removed: i64 }
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeUndoResult { pub restored: i64 }
```

## 3. 关键流程

### 3.1 分组键与成员校验

```rust
fn exact_group_key(hash: &str) -> String { format!("exact:{}", hash) }
fn similar_group_key(threshold: u8, representative: &str) -> String {
    format!("similar:v1:{}:{}", threshold, representative)
}
```

- exact：`keepFileId` 与 `removeFileIds` 必须属于同一 `photoId`，且该照片 `content_hash` 与 `groupKey` 匹配。
- similar：重新运行候选校验，保留项与移除项必须同时出现在代表照片的 `matches` 中，或移除项是代表照片；阈值从 `groupKey` 解析并限制 1..24。
- 所有目标去重；空列表、保留项混入、kind/字段混用均拒绝。

### 3.2 apply

```text
命令层 confirm 检查
core:
  解析 kind / groupKey / 目标
  校验成员与保留项
  检查 dedupe_action_targets 是否被未撤销 action 引用
  BEGIN
    写 files.dedupe_removed 或 photos.dedupe_removed
    INSERT dedupe_actions
    INSERT dedupe_action_targets
  COMMIT
```

写标记必须按 `target_kind` 分表，禁止把 exact 的 fileId 当 photoId 更新。

### 3.3 undo

```text
confirm 检查 → 读 action/targets → undone_at 非空则拒绝
BEGIN
  FOR target:
    EXISTS 其他未撤销 action 引用同一 target?
      是 → 跳过恢复
      否 → UPDATE 对应表 SET dedupe_removed=0
  UPDATE action SET undone_at=now
COMMIT
```

### 3.4 可见性 SQL

提供常量/函数供所有查询拼接：

```sql
-- 照片可见性
p.dedupe_removed = 0
AND (
  NOT EXISTS (SELECT 1 FROM files f WHERE f.photo_id=p.id)
  OR EXISTS (SELECT 1 FROM files f WHERE f.photo_id=p.id AND f.dedupe_removed=0)
)

-- 主文件路径
SELECT f.path FROM files f
WHERE f.photo_id=p.id AND f.dedupe_removed=0
ORDER BY CASE WHEN f.role='primary' THEN 0 ELSE 1 END, f.id
LIMIT 1
```

接入点：

| 文件 | 查询 |
|---|---|
| `scanner.rs` | `list_photos`、`list_photos_page`、`list_years`、`photo_offset_for_year`、`stats` |
| `ocr_store.rs` | OCR 搜索返回照片的关联查询 |
| `vector_store.rs` / `commands.rs` | 语义搜索候选照片 |
| `face_store.rs` | 人物相册成员照片 |

**线程与锁**：命令为短事务，标 `#[tauri::command(async)]`；事务使用 `db::with_retry` 包裹单次 SQL，失败整体回滚。

## 4. 核心伪代码

```rust
pub fn apply_core(conn: &Connection, input: &DedupeApplyInput) -> Result<DedupeApplyResult, String> {
    let plan = validate_membership(conn, input)?;
    ensure_no_active_overlap(conn, &plan.targets)?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for target in &plan.targets {
        match target.target_kind.as_str() {
            "file" => tx.execute("UPDATE files SET dedupe_removed=1 WHERE id=?1", [&target.target_id])?,
            "photo" => tx.execute("UPDATE photos SET dedupe_removed=1 WHERE id=?1", [&target.target_id])?,
            _ => return Err("未知目标类型".into()),
        };
    }
    insert_action_and_targets(&tx, &plan)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(DedupeApplyResult { action_id: plan.action_id, removed: plan.targets.len() as i64 })
}
```

## 5. 完整 SQL 片段

```sql
-- 活跃重叠检查
SELECT 1 FROM dedupe_action_targets t
JOIN dedupe_actions a ON a.id=t.action_id
WHERE a.undone_at IS NULL AND t.target_kind=?1 AND t.target_id=?2 LIMIT 1;

-- 历史
SELECT a.id,a.group_key,a.kind,a.keep_kind,a.keep_id,a.created_at,a.undone_at,
       t.target_kind,t.target_id
FROM dedupe_actions a
LEFT JOIN dedupe_action_targets t ON t.action_id=a.id
ORDER BY a.created_at DESC, t.target_kind, t.target_id;
```

## 6. 性能预算

| 操作 | 目标 |
|---|---|
| apply（≤50 目标） | < 50ms |
| undo（≤50 目标） | < 50ms |
| history（1000 条） | < 100ms |
| 可见性过滤增加 | 分页 P95 增量 < 10ms |

## 7. 失败模式与处置

| 现象 | 处置 |
|---|---|
| exact 传入 photoId | 参数校验拒绝，提示刷新分组 |
| 与活跃操作重叠 | 拒绝并返回冲突提示 |
| 事务失败 | 回滚标记与操作记录 |
| 视图漏过滤 | L6 逐视图测试；新增视图必须复用统一 SQL |
| 主路径指向隐藏文件 | 路径子查询过滤并排序回退 |

## 8. 实现顺序建议

1. 迁移 0008 与迁移测试。
2. 扩展 `DuplicateGroup.files`，先修复分组契约。
3. `dedupe.rs` 类型、校验、apply/undo/history。
4. 统一可见性 SQL 并接入所有视图。
5. 命令注册、L1–L8、契约与全量回归。
