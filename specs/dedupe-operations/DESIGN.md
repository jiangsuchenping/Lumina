# DESIGN · 去重决策与撤销闭环（P1-6）

> 上游：[`SPEC.md`](./SPEC.md)（P1-6）。本文件只写「怎么实现」，验收标准在 SPEC。
> 通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)，不重复。

| 项 | 值 |
|---|---|
| 对应规范 | P1-6 |
| 设计版本 | v1（2026-12-03） |
| 新增文件 | `migrations/0008_dedupe_actions.sql`、`src-tauri/src/dedupe.rs` |
| 修改文件 | `db.rs`、`commands.rs`、`lib.rs`、`scanner.rs`（视图过滤）、`ocr_store.rs`/`vector_store.rs`（视图过滤） |
| 新增依赖 | 无 |

---

## 1. 模块划分

| 文件 | 职责 | 可见性 |
|---|---|---|
| `migrations/0008_dedupe_actions.sql` | 建表 DDL；加列语句单列 | 文件级 |
| `db.rs` | `MIGRATION_0008` + 分支 + 加列守卫 + `SCHEMA_VERSION=8` | 已有 |
| `dedupe.rs` | `DedupeAction` 结构 + `apply_core` / `undo_core` / `history_core` | `pub(crate)` core、`pub` 结构 |
| `commands.rs` | 3 命令封装 + 4 处视图过滤改动 | `pub` |
| `lib.rs` | 注册命令 | — |

## 2. 数据结构

`migrations/0008_dedupe_actions.sql`：

```sql
CREATE TABLE IF NOT EXISTS dedupe_actions (
  id            TEXT PRIMARY KEY,
  group_hash    TEXT NOT NULL,
  kind          TEXT NOT NULL,        -- 'exact' | 'similar'
  keep_photo_id TEXT NOT NULL,
  removed_ids   TEXT NOT NULL,        -- JSON array of photo id
  created_at    TEXT NOT NULL,
  undone_at     TEXT
);
CREATE INDEX IF NOT EXISTS idx_dedupe_actions_undone ON dedupe_actions(undone_at);
```

加列（不在 SQL 文件，在 db.rs 守卫内）：`ALTER TABLE photos ADD COLUMN dedupe_removed INTEGER NOT NULL DEFAULT 0`。

```rust
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeAction {
    pub id: String,
    pub group_hash: String,
    pub kind: String,           // "exact" | "similar"
    pub keep_photo_id: String,
    pub removed_ids: Vec<String>,
    pub created_at: String,
    pub undone_at: Option<String>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeApplyResult { pub action_id: String, pub removed: i64 }

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeUndoResult { pub restored: i64 }
```

前端 TS interface 镜像在 `src/components/DuplicatesPanel.vue`（P1-7 落地），由 `tests/contract.test.mjs` 双向校验。

## 3. 关键流程

### 3.1 apply（含二次确认）

```
命令层:
  if confirm != true -> Err("移除照片需二次确认")   // 不碰 DB
  let conn = state.conn.lock()
  dedupe::apply_core(&conn, group_hash, kind, keep_id, remove_ids)

core:
  1. 校验 remove_ids 非空、不含 keep_id、去重
  2. 校验每个 remove_id 属于该组:
     - exact: SELECT content_hash FROM photos WHERE id=?  == group_hash
     - similar: pHash 汉明距离 <= 阈值（复用 similar_groups_core 的分母口径）
  3. BEGIN 事务:
     - UPDATE photos SET dedupe_removed=1 WHERE id IN (...)
     - INSERT INTO dedupe_actions (id, group_hash, kind, keep_photo_id, removed_ids, created_at)
       VALUES (ULID, ?, ?, ?, json(removed_ids), now_iso())
     - COMMIT
  4. 返回 DedupeApplyResult
```

### 3.2 undo（含二次确认）

```
命令层:
  if confirm != true -> Err("撤销移除需二次确认")
core:
  1. SELECT removed_ids, undone_at FROM dedupe_actions WHERE id=?
  2. if undone_at IS NOT NULL -> Err("该操作已撤销")
  3. BEGIN: UPDATE photos SET dedupe_removed=0 WHERE id IN (...)
            UPDATE dedupe_actions SET undone_at=now_iso() WHERE id=?
     COMMIT
  4. 返回 DedupeUndoResult { restored }
```

### 3.3 视图过滤（必须全部覆盖）

以下查询的 WHERE 追加 `AND p.dedupe_removed=0`（或等价别名）：

| 文件 | 查询 |
|---|---|
| `scanner.rs` | `list_photos_page`、`list_photos`、`list_years`、`photo_offset_for_year`、`get_stats` 的 photos 计数 |
| `ocr_store.rs` | `search_text_in_image` 的结果 photos 关联 |
| `vector_store.rs` / `commands.rs` | `search_text`（语义搜索）的候选 photos |
| `face_cluster.rs` | 人物相册查询中 `JOIN photos` 的部分 |

**这是本模块最容易遗漏的点**：漏一处就会出现「移除后还能在搜索里看到」。L5 单测逐视图断言。

**线程与锁**：3 命令都锁 `state.conn`（事务级短锁）；写操作用 `db::with_retry` 包 BUSY 重试（CONVENTIONS §6）。

## 4. 核心算法 / 伪代码

```rust
pub fn apply_core(conn: &Connection, group_hash: &str, kind: &str,
                  keep_id: &str, remove_ids: &[String]) -> Result<DedupeApplyResult, String> {
    if remove_ids.is_empty() { return Err("没有需要移除的照片".into()); }
    if remove_ids.iter().any(|x| x == keep_id) { return Err("保留的照片不能同时移除".into()); }
    let ids = dedup_sorted(remove_ids);
    // 组成员校验（exact 示例）
    for id in &ids {
        let h: Option<String> = conn.query_row(
            "SELECT content_hash FROM photos WHERE id=?1", [id], |r| r.get(0))?;
        if h.as_deref() != Some(group_hash) { return Err("有照片不属于该分组".into()); }
    }
    let tx = conn.transaction()?;
    for id in &ids {
        tx.execute("UPDATE photos SET dedupe_removed=1 WHERE id=?1", [id])?;
    }
    let action_id = Ulid::new().to_string();
    tx.execute(
        "INSERT INTO dedupe_actions (id, group_hash, kind, keep_photo_id, removed_ids, created_at)
         VALUES (?1,?2,?3,?4,?5,?6)",
        params![action_id, group_hash, kind, keep_id, serde_json::to_string(&ids)?, now_iso()])?;
    tx.commit()?;
    Ok(DedupeApplyResult { action_id, removed: ids.len() as i64 })
}
```

⚠️ **绝对不要**在这段代码里出现 `std::fs::remove_file` / `rename` / `copy` 等文件操作——L2 单测用 SHA256 钉死原图不变。

## 5. 完整 SQL

```sql
-- 组成员校验（exact）
SELECT content_hash FROM photos WHERE id=?1;
-- similar：取 pHash 与组代表比较（复用 similar_groups_core 的汉明函数）
SELECT phash FROM photos WHERE id=?1;

-- apply
UPDATE photos SET dedupe_removed=1 WHERE id=?1;
INSERT INTO dedupe_actions (...) VALUES (...);

-- undo
SELECT removed_ids, undone_at FROM dedupe_actions WHERE id=?1;
UPDATE photos SET dedupe_removed=0 WHERE id=?1;
UPDATE dedupe_actions SET undone_at=?1 WHERE id=?2;

-- history
SELECT id, group_hash, kind, keep_photo_id, removed_ids, created_at, undone_at
FROM dedupe_actions ORDER BY created_at DESC;

-- 各视图过滤（示意）
SELECT ... FROM photos p WHERE p.dedupe_removed=0 AND ...;
```

## 6. 性能预算

| 操作 | 目标 | 测量方式 |
|---|---|---|
| apply（10 张一组） | < 50ms | 单测 `Instant` |
| undo（10 张） | < 50ms | 单测 |
| history（1000 条） | < 100ms | 单测 |
| 视图过滤对分页的影响 | P95 增加 < 10ms | `perf-report.py --op list_photos_page` |

## 7. 失败模式与处置

| 现象 | 检测点 | 处置 | 用户可见 |
|---|---|---|---|
| confirm=false | 命令层硬门槛 | Err，DB 无变化 | 是（前端应先弹窗） |
| 组成员校验失败 | core 遍历 | Err，整批回滚 | 是 |
| 事务中途失败 | `tx.commit` Err | 回滚，原标记不变 | 是（重试） |
| 某视图漏过滤 | L5 单测 | 补齐 WHERE；新增视图时同步 | 是（移除后仍可见） |
| 旧版本 exe 打开新库 | 旧代码不认识新列 | 显示全部照片（无去重视图） | 可接受降级 |

## 8. 实现顺序建议

1. 迁移 0008 + db.rs 分支 + 加列守卫（先把 schema 落地）。
2. `dedupe.rs` 结构与 apply/undo/history core + L1/L4 单测（confirm 硬门槛先钉死）。
3. 组成员校验 + L2/L3 单测（含真实文件 SHA256 不变验证）。
4. `commands.rs` 3 命令 + 注册。
5. **逐视图加 `dedupe_removed=0` 过滤**（§3.3 清单），L5 单测逐条断言。
6. 契约交叉校验 + 全量回归。

为什么把视图过滤放在命令之后：过滤改动分散在 4 个文件，需先有 apply/undo 能写入标记位，L5 才有可测的状态。
