# DESIGN · 标签数据模型与迁移（P1-1）

> 上游：[`SPEC.md`](./SPEC.md)。通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-1 |
| 设计版本 | v2（2026-12-03） |
| 新增文件 | `migrations/0006_tag_schema.sql` |
| 修改文件 | `src-tauri/src/db.rs` |
| 新增依赖 | 无 |

---

## 1. 模块划分

| 文件 | 职责 |
|---|---|
| `migrations/0006_tag_schema.sql` | 可重复执行的索引 DDL |
| `db.rs` | 迁移常量、事务、加列守卫、版本号 |

## 2. 数据结构

`migrations/0006_tag_schema.sql`：

```sql
CREATE INDEX IF NOT EXISTS idx_tags_name ON tags(name);
CREATE INDEX IF NOT EXISTS idx_photo_tags_tag ON photo_tags(tag_id);
```

加列语句不写入 SQL 文件，由 Rust 守卫执行：

```rust
let tx = conn.unchecked_transaction()?;
tx.execute_batch(MIGRATION_0006)?;
if !table_has_column(&tx, "tags", "color")? {
    tx.execute("ALTER TABLE tags ADD COLUMN color TEXT", [])?;
}
if !table_has_column(&tx, "tags", "created_at")? {
    tx.execute("ALTER TABLE tags ADD COLUMN created_at TEXT NOT NULL DEFAULT ''", [])?;
}
if !table_has_column(&tx, "photo_tags", "created_at")? {
    tx.execute("ALTER TABLE photo_tags ADD COLUMN created_at TEXT NOT NULL DEFAULT ''", [])?;
}
tx.pragma_update(None, "user_version", 6)?;
tx.commit()?;
```

> 0001 含 `PRAGMA journal_mode=WAL`，不能把整条 v0→v6 迁移链简单包进一个事务。本规范只承诺 **0006 自身原子性**；此前迁移各自幂等，失败后可重跑。

## 3. 关键流程

1. 读取 `user_version`，`>=6` 直接返回。
2. 开启 0006 事务。
3. 建索引、守卫加列、写版本号。
4. 提交。
5. 失败回滚并由启动错误页展示。

## 4. 核心伪代码

```rust
if current < 6 {
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(MIGRATION_0006)?;
    add_column_if_missing(&tx, "tags", "color", "TEXT")?;
    add_column_if_missing(&tx, "tags", "created_at", "TEXT NOT NULL DEFAULT ''")?;
    add_column_if_missing(&tx, "photo_tags", "created_at", "TEXT NOT NULL DEFAULT ''")?;
    tx.pragma_update(None, "user_version", 6)?;
    tx.commit()?;
    current = 6;
}
```

## 5. 完整 SQL

```sql
-- 验证列
SELECT name FROM pragma_table_info('tags') WHERE name IN ('color','created_at');
SELECT name FROM pragma_table_info('photo_tags') WHERE name='created_at';

-- 验证既有数据
SELECT id,name,kind,source,confidence FROM tags ORDER BY id;
SELECT photo_id,tag_id,source,confidence FROM photo_tags ORDER BY photo_id,tag_id;
```

## 6. 性能预算

| 操作 | 目标 |
|---|---|
| v5→v6（266 photos、少量标签） | < 100ms |
| 重复执行 | < 20ms |

## 7. 失败模式与处置

| 现象 | 处置 |
|---|---|
| 列已存在 | 守卫跳过 |
| 索引创建失败 | 事务回滚全部 0006 改动 |
| 旧表结构异常 | 启动失败，不重建、不覆盖 |
| 历史行无创建时间 | 保留空字符串，不伪造 |

## 8. 实现顺序建议

1. 写 0006 SQL 与事务分支。
2. G1–G6 单测。
3. hardening 迁移链扩到 v6。
4. 全量回归。
