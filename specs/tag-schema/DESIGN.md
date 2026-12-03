# DESIGN · 标签数据模型与迁移（P1-1）

> 上游：[`SPEC.md`](./SPEC.md)（P1-1）。本文件只写「怎么实现」，验收标准在 SPEC。
> 通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)，不重复。

| 项 | 值 |
|---|---|
| 对应规范 | P1-1 |
| 设计版本 | v1（2026-12-03） |
| 新增文件 | `migrations/0006_tag_schema.sql` |
| 修改文件 | `src-tauri/src/db.rs` |
| 新增依赖 | 无 |

---

## 1. 模块划分

| 文件 | 职责 | 可见性 |
|---|---|---|
| `migrations/0006_tag_schema.sql` | 纯 DDL：两张表 + 一个索引 | 文件级 |
| `db.rs::MIGRATION_0006` | `include_str!` 引入 DDL | `pub const` |
| `db.rs::run_migrations` | `if current < 6` 分支，守卫加列 | 已有 `pub fn`，改内部 |

无新模块，无新命令。

## 2. 数据结构

`migrations/0006_tag_schema.sql` 完整内容（可直接落盘）：

```sql
-- P1-1 标签数据模型。只建表/加列，不重建表（CONVENTIONS §5.2）。
CREATE TABLE IF NOT EXISTS tags (
  id         TEXT PRIMARY KEY,
  name       TEXT NOT NULL UNIQUE,
  kind       TEXT NOT NULL DEFAULT 'manual',
  color      TEXT,
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS photo_tags (
  photo_id   TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
  tag_id     TEXT NOT NULL REFERENCES tags(id)   ON DELETE CASCADE,
  source     TEXT NOT NULL DEFAULT 'manual',
  created_at TEXT NOT NULL,
  PRIMARY KEY (photo_id, tag_id)
);

CREATE INDEX IF NOT EXISTS idx_photo_tags_tag ON photo_tags(tag_id);
```

⚠️ `photos.color_bucket` 的 `ALTER TABLE ADD COLUMN` **不写进这个 SQL 文件**：SQLite 不支持 `IF NOT EXISTS`，幂等靠 Rust 侧 `table_has_column` 守卫，SQL 文件里写会导致重复执行报错。改在 `db.rs` 里用 `conn.execute_batch("ALTER TABLE photos ADD COLUMN color_bucket TEXT")` 包在守卫内。

Rust 侧对应结构（供 P1-2/P1-4 复用，本模块不定义命令）：

```rust
// 概念模型，P1-2 再落成 #[derive(serde::Serialize)] 的返回结构
// Tag { id, name, kind, color, created_at }
// PhotoTag { photo_id, tag_id, source, created_at }
```

## 3. 关键流程

`run_migrations(&conn)` 执行序列（在既有 v5 分支之后插入）：

1. `current = PRAGMA user_version`；若 `current >= 6` 直接返回。
2. `conn.execute_batch(MIGRATION_0006)` —— 建 `tags` / `photo_tags` / `idx_photo_tags_tag`，全部 `IF NOT EXISTS`。
3. `if !table_has_column(&conn, "photos", "color_bucket")` → `conn.execute("ALTER TABLE photos ADD COLUMN color_bucket TEXT")`。
4. `conn.pragma_update(None, "user_version", 6)`。
5. 全程在同一连接、同一事务内；失败整体回滚。

**线程与锁**：迁移只在启动 `try_init` 阶段执行，单线程、持有独占连接，不涉及并发。

## 4. 核心算法 / 伪代码

加列守卫（照 `db.rs:table_has_column` 现有用法）：

```rust
if current < 6 {
    conn.execute_batch(MIGRATION_0006)?;
    if !table_has_column(&conn, "photos", "color_bucket") {
        conn.execute("ALTER TABLE photos ADD COLUMN color_bucket TEXT", [])?;
    }
    current = 6;
}
```

注意：`current` 在既有代码里是逐步推进的局部变量（见 `db.rs:42-71`），新分支必须沿用同一变量，不要重新读 `PRAGMA`。

## 5. 完整 SQL

除 §2 的 DDL 外，单测造数用到：

```sql
INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES (?1, ?2, 't', 't');
INSERT INTO tags (id, name, kind, created_at) VALUES (?1, ?2, ?3, 't');
INSERT INTO photo_tags (photo_id, tag_id, source, created_at) VALUES (?1, ?2, ?3, 't');
-- 幂等验证：再次执行整个 0006 后以下三项数量不变
SELECT COUNT(*) FROM tags;
SELECT COUNT(*) FROM photo_tags;
SELECT COUNT(*) FROM pragma_table_info('photos') WHERE name='color_bucket';
-- 级联验证
DELETE FROM tags WHERE id=?1;               -- photo_tags 对应行应消失，photos 不动
DELETE FROM photos WHERE id=?1;             -- photo_tags 对应行应消失，tags 不动
```

## 6. 性能预算

| 操作 | 目标 | 测量方式 |
|---|---|---|
| v5→v6 迁移（空库） | < 50ms | `cargo test` 单测内 `Instant` 计时 |
| v5→v6 迁移（266 行 photos） | < 100ms | 临时库造数 266 行后计时 |
| 重复执行 0006 | < 20ms | 单测计时 |

## 7. 失败模式与处置

| 现象 | 检测点 | 处置 | 用户可见 |
|---|---|---|---|
| `tags` 表已存在但结构不同（旧版本残留） | 迁移前 `PRAGMA table_info(tags)` | 本阶段无历史版本，视为异常终止启动并报错 | 是（启动错误页） |
| 加列时数据库只读 | `execute` 返回 `readonly database` | 走 `startup.rs` 现有 Database 错误路径 | 是 |
| 重复执行导致 `UNIQUE constraint failed` | 单测 G2 | DDL 全 `IF NOT EXISTS`，不应发生 | 否 |

## 8. 实现顺序建议

1. 先写 SQL 文件与 `MIGRATION_0006` 常量（纯文本，无编译风险）。
2. 再改 `run_migrations` 分支 + `SCHEMA_VERSION`（这是唯一会破坏现有迁移测试的地方）。
3. 补 G1–G5 单测，跑 `cargo test --lib db::` 确认既有 3 个迁移测试仍过。
4. 最后扩 `hardening.rs` 迁移链到 v6，跑全量回归。

为什么这个顺序：`SCHEMA_VERSION` 一改，所有断言 `SCHEMA_VERSION` 的旧测试立即受影响；先让 SQL 与守卫就绪，可以把「编译失败」和「语义失败」分开定位。
