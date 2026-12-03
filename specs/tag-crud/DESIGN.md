# DESIGN · 标签增删改与照片打标（P1-2）

> 上游：[`SPEC.md`](./SPEC.md)（P1-2）。本文件只写「怎么实现」，验收标准在 SPEC。
> 通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)，不重复。

| 项 | 值 |
|---|---|
| 对应规范 | P1-2 |
| 设计版本 | v1（2026-12-03） |
| 新增文件 | `src-tauri/src/tags.rs` |
| 修改文件 | `commands.rs`、`lib.rs`、`tests/contract.test.mjs`、`src-tauri/tests/hardening.rs` |
| 新增依赖 | 无 |

---

## 1. 模块划分

| 文件 | 职责 | 可见性 |
|---|---|---|
| `tags.rs` | 7 个纯 DB 核心函数 + 2 个返回结构体 | `pub(crate)` 函数、`pub` 结构 |
| `commands.rs` | 7 个 `#[tauri::command]` 薄封装：加锁、调 core、转错误 | `pub` |
| `lib.rs` | 注册命令 | — |

分层理由：core 函数在内存库单测里直接调用（不需要 `AppState`），命令层只做 `state.conn.lock()` 与错误转换——与 `duplicate_groups_core` / `scan_directory_core` 现有模式一致。

## 2. 数据结构

```rust
// src-tauri/src/tags.rs
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagInfo {
    pub id: String,
    pub name: String,
    pub kind: String,        // "manual" | "auto"
    pub color: Option<String>, // NULL → null，不用 "" 冒充（CONVENTIONS §2.3）
    pub photo_count: i64,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagChange {
    pub changed: i64,        // 实际插入/删除行数
}

pub enum TagSource { Manual, Auto }  // 内部解析，不暴露
```

前端对应（`src/App.vue` 或新组件，P1-4 落地）：

```ts
export interface TagInfo {
  id: string; name: string; kind: string; color: string | null; photoCount: number;
}
export interface TagChange { changed: number }
```

## 3. 关键流程

### 3.1 `tag_photos`（批量打标）

1. 命令层：`let conn = state.conn.lock()` → 调 `tag_photos_core(&conn, ...)`。
2. core：`BEGIN` 事务。
3. 校验：`SELECT COUNT(*) FROM photos WHERE id IN (...)` 去重后数量 == 入参去重数量，否则回滚返回错误。
4. 校验 tag 存在：`SELECT 1 FROM tags WHERE id=?`。
5. 逐对 `INSERT OR IGNORE INTO photo_tags (photo_id, tag_id, source, created_at) VALUES (?,?,?,now_iso())`。
6. `changed = rows_affected` 累加；`COMMIT`。
7. 命令层返回 `Ok(TagChange { changed })`。

### 3.2 `delete_tag`（二次确认）

1. 命令层检查 `confirm != true` → 直接 `Err("删除标签需二次确认")`，**不碰 DB**。
2. core 查 `SELECT COUNT(*) FROM photo_tags WHERE tag_id=?` 得到关联数。
3. `DELETE FROM tags WHERE id=?`（外键级联清关联）。
4. 返回 `DeleteResult { removedRelations }`。

### 3.3 `rename_tag`

`UPDATE tags SET name=? WHERE id=?`；捕获 `UNIQUE constraint failed` → `Err(format!("标签「{}」已存在", name))`。

**线程与锁**：写命令锁 `state.conn` 全程（事务级短锁，批量 500 条约几十 ms）；读命令 `list_tags` / `tags_for_photo` 也走 `state.conn` 但立即释放。按 CONVENTIONS §6，批量打标 >5ms，标 `#[tauri::command(async)]`。

## 4. 核心算法 / 伪代码

```rust
pub fn tag_photos_core(conn: &Connection, ids: &[String], tag_id: &str, source: &str)
    -> Result<TagChange, String>
{
    let source = parse_source(source)?; // manual|auto，否则 Err
    let unique: HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    // 存在性校验：分批查（IN 参数上限 999）
    let found: i64 = tx.query_row(
        &format!("SELECT COUNT(*) FROM photos WHERE id IN ({})", placeholders(unique.len())),
        rusqlite::params_from_iter(unique.iter()), |r| r.get(0))?;
    if found != unique.len() as i64 {
        return Err(format!("有 {} 张照片不存在，未打标", unique.len() as i64 - found));
    }
    let mut changed = 0;
    for id in unique {
        changed += tx.execute(
            "INSERT OR IGNORE INTO photo_tags (photo_id, tag_id, source, created_at) VALUES (?1,?2,?3,?4)",
            rusqlite::params![id, tag_id, source, now_iso()])?;
    }
    tx.commit()?;
    Ok(TagChange { changed: changed as i64 })
}
```

⚠️ `INSERT OR IGNORE` 保证幂等（H3）；`auto` 写入遇已存在的 manual 行时 IGNORE，**不覆盖**来源。

## 5. 完整 SQL

```sql
-- 列出标签（带照片数）
SELECT t.id, t.name, t.kind, t.color, COUNT(pt.photo_id) AS photo_count
FROM tags t LEFT JOIN photo_tags pt ON pt.tag_id = t.id
GROUP BY t.id ORDER BY t.name COLLATE NOCASE;

-- 某照片的标签
SELECT t.id, t.name, t.kind, t.color
FROM tags t JOIN photo_tags pt ON pt.tag_id = t.id
WHERE pt.photo_id=?1 ORDER BY t.name COLLATE NOCASE;

-- 打标 / 去标
INSERT OR IGNORE INTO photo_tags (photo_id, tag_id, source, created_at) VALUES (?1,?2,?3,?4);
DELETE FROM photo_tags WHERE photo_id=?1 AND tag_id=?2;  -- 带 source 时追加 AND source=?3

-- 删标签前统计关联数
SELECT COUNT(*) FROM photo_tags WHERE tag_id=?1;
```

## 6. 性能预算

| 操作 | 目标 | 测量方式 |
|---|---|---|
| `list_tags`（100 个标签） | < 30ms | `log_duration!` 埋点（可选，本模块非热点） |
| `tag_photos`（500 张） | < 200ms | 单测 `Instant` 计时 |
| `tags_for_photo` | < 10ms | 单测计时 |

## 7. 失败模式与处置

| 现象 | 检测点 | 处置 | 用户可见 |
|---|---|---|---|
| 标签名为空 | core 入口 trim | `Err("标签名不能为空")`，前端显示 | 是 |
| 重名冲突 | `UPDATE/INSERT` 的 UNIQUE | 转中文错误 | 是 |
| photoId 不存在 | 批量存在性校验 | 整批回滚，报缺失数 | 是 |
| 写库 BUSY | `db::with_retry` | 退避重试 3 次（CONVENTIONS §6） | 否（重试后成功） |
| 删标签未确认 | 命令层 `confirm` | 拒绝，DB 不变 | 是（前端先弹窗，正常不会触发） |

## 8. 实现顺序建议

1. `tags.rs` 的 2 个结构体 + `parse_source` + 7 个 core 函数（先在内存库单测跑通）。
2. `commands.rs` 薄封装 + `lib.rs` 注册。
3. `tests/contract.test.mjs` 加 `TagInfo` / `TagChange` 期望键名（从前端 TS interface 抄）。
4. `hardening.rs` 加 serde 快照（双向校验，已踩过漂移坑）。
5. 单测 H1–H5 + 全量回归。

为什么先 core：`commands.rs` 依赖 `AppState`（难在单测里构造），core 只依赖 `Connection`（内存库即可），先测 core 能把业务错误与 Tauri 胶水错误分开。
