# DESIGN · 标签增删改与照片打标（P1-2）

> 上游：[`SPEC.md`](./SPEC.md)。通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-2 |
| 设计版本 | v2（2026-12-03） |
| 新增文件 | `src-tauri/src/tags.rs` |
| 修改文件 | `commands.rs`、`lib.rs`、前端类型、契约测试 |
| 新增依赖 | 无 |

---

## 1. 模块划分

| 文件 | 职责 |
|---|---|
| `tags.rs` | 类型、source/kind 解析、7 个 DB core |
| `commands.rs` | confirm 硬门槛、加锁、薄封装 |
| `lib.rs` | 注册命令 |

## 2. 数据结构

```rust
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagInfo {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub color: Option<String>,
    pub photo_count: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagChange { pub changed: i64 }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteTagResult { pub removed_relations: i64 }
```

## 3. 关键流程

### 3.1 打标来源优先级

```sql
-- manual：可把 auto 升级为 manual
INSERT INTO photo_tags(photo_id,tag_id,source,created_at)
VALUES(?1,?2,'manual',?3)
ON CONFLICT(photo_id,tag_id) DO UPDATE SET
  source='manual', created_at=excluded.created_at;

-- auto：不得覆盖已有任何来源
INSERT OR IGNORE INTO photo_tags(photo_id,tag_id,source,created_at)
VALUES(?1,?2,'auto',?3);
```

### 3.2 去标与删除

```sql
DELETE FROM photo_tags
WHERE photo_id=?1 AND tag_id=?2
  AND (?3 IS NULL OR source=?3);

SELECT COUNT(*) FROM photo_tags WHERE tag_id=?1;
DELETE FROM tags WHERE id=?1;
```

`untag_photos` 的 confirm 在命令层最先检查，未确认不得查询/写库。

### 3.3 批量事务

1. 校验 IDs 非空、去重、≤500。
2. 事务内批量查照片存在性，数量不符回滚。
3. 查 tag 存在。
4. 逐对写入/删除，累加 `rows_affected`。
5. 提交。

**线程与锁**：所有写命令 `#[tauri::command(async)]`；读命令同步短锁。事务使用 `db::with_retry`。

## 4. 核心伪代码

```rust
pub fn tag_photos_core(conn: &Connection, ids: &[String], tag_id: &str, source: &str)
    -> Result<TagChange, String>
{
    let ids = normalize_photo_ids(ids)?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    ensure_all_photos_exist(&tx, &ids)?;
    ensure_tag_exists(&tx, tag_id)?;
    let mut changed = 0;
    for id in ids {
        changed += match source {
            "manual" => tx.execute(MANUAL_UPSERT_SQL, params![id, tag_id, now_iso()])?,
            "auto" => tx.execute(AUTO_INSERT_IGNORE_SQL, params![id, tag_id, now_iso()])?,
            _ => return Err("标签来源只能是 manual 或 auto".into()),
        };
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(TagChange { changed })
}
```

## 5. 完整 SQL

```sql
SELECT t.id,t.name,t.kind,t.color,COUNT(pt.photo_id) AS photo_count
FROM tags t LEFT JOIN photo_tags pt ON pt.tag_id=t.id
GROUP BY t.id ORDER BY t.name COLLATE NOCASE, t.id;

SELECT t.id,t.name,t.kind,t.color
FROM tags t JOIN photo_tags pt ON pt.tag_id=t.id
WHERE pt.photo_id=?1 ORDER BY t.name COLLATE NOCASE, t.id;
```

## 6. 性能预算

| 操作 | 目标 |
|---|---|
| list_tags（100 标签） | < 30ms |
| tag/untag（500 张） | < 200ms |
| tags_for_photo | < 10ms |

## 7. 失败模式与处置

| 现象 | 处置 |
|---|---|
| 照片不存在 | 整批回滚 |
| 重名 | 中文错误 |
| auto 覆盖 manual | SQL 层禁止 + H4 |
| 去标未确认 | 命令层拒绝，零副作用 |
| BUSY | 重试后仍失败则返回原文 |

## 8. 实现顺序建议

1. 类型与 core。
2. 命令/注册。
3. H1–H7。
4. 契约与全量回归。
