# SPEC · 标签数据模型与迁移（P1-1）

| 项 | 值 |
|---|---|
| 规范 ID | P1-1 |
| 状态 | 草案 |
| 优先级 | P1（第一梯队，标签链前置） |
| 依赖 | 无 |
| 参考 | PhotoPrism（相机/镜头/主色/标签多维模型，只借鉴思路不抄代码，AGPL-3.0） |
| 影响模块 | `migrations/0006_tag_schema.sql`、`src-tauri/src/db.rs` |
| 迁移编号 | 0006（已登记，未落地） |
| 验收编号 | G1–G5 |

---

## 1. 问题与证据

`grep -nE 'CREATE TABLE.*(tags|photo_tags)|color_bucket' migrations/*.sql src-tauri/src/*.rs` 无匹配：当前索引模型只有 `photos / files / faces / embeddings / ocr_docs / jobs` 等表，**没有任何标签或颜色维度**。

`photos` 表已有 `camera_make / camera_model / lens_model / taken_at`（`exif_reader.rs:57-59`），但：

- `taken_at` 已有年份尺消费（`scanner.rs::list_years`），相机/镜头字段只进 JSON 从未被筛选；
- 没有「用户自定义标签」的落点，也没有「自动标签 vs 人工标签」的来源区分；
- 主色无列，P1-3 需要往 `photos` 加列，必须先有统一的 schema 变更入口。

因此 P1-1 只做**数据模型与迁移**，不涉及任何命令或 UI。它是 P1-2（打标）/ P1-3（主色）/ P1-4（筛选）的共同前置。

## 2. 目标

1. 建立 `tags` 表：全局唯一的标签名 + 来源类型（manual/auto）+ 可选展示色。
2. 建立 `photo_tags` 表：照片与标签的多对多关联，记录打标来源与时间，级联删除走外键。
3. 给 `photos` 增加 `color_bucket` 列（粗粒度色桶，供 P1-3 回填），默认 `NULL`。
4. 迁移 0006 满足 `CONVENTIONS.md` §5 全部约定：`IF NOT EXISTS`、加列用 `table_has_column` 守卫、可重复执行、数据不丢。
5. `SCHEMA_VERSION` 从 5 升到 6，补 v5→v6 迁移单测。

## 3. 非目标

- 不做任何 `#[tauri::command]`（那是 P1-2 / P1-3 / P1-4）。
- 不做前端界面。
- 不做主色算法（P1-3），本模块只预留列。
- 不写 sidecar、不删原图、不改任何已有表结构。
- 不预置任何标签数据（初始化标签属于 P1-2 的 `ensure_builtin_tags`）。

## 4. 用户故事

- 作为用户，我给照片打上「海边」标签后，希望它存在索引库里、重建索引时按 P1-8 的策略可恢复，而不是写死在我的原图上。
- 作为用户，我希望能区分「我自己打的标签」和「程序自动打的标签」，自动标签被重新计算时不会抹掉我手工打的。
- 作为开发者，我希望能一次迁移加齐标签相关表，而不是每条链各加一次导致 SCHEMA_VERSION 打架。

## 5. 设计

### 5.1 数据模型

```sql
CREATE TABLE IF NOT EXISTS tags (
  id         TEXT PRIMARY KEY,          -- ULID
  name       TEXT NOT NULL UNIQUE,      -- 展示名，去首尾空白后比较（应用层归一化）
  kind       TEXT NOT NULL DEFAULT 'manual', -- manual | auto
  color      TEXT,                      -- 可选 #RRGGBB，筛选面板色块
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS photo_tags (
  photo_id   TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
  tag_id     TEXT NOT NULL REFERENCES tags(id)   ON DELETE CASCADE,
  source     TEXT NOT NULL DEFAULT 'manual',     -- manual | auto
  created_at TEXT NOT NULL,
  PRIMARY KEY (photo_id, tag_id)
);
CREATE INDEX IF NOT EXISTS idx_photo_tags_tag ON photo_tags(tag_id);
```

`photos.color_bucket TEXT`（NULL 允许）—— 用 ALTER TABLE ADD COLUMN，先查 `table_has_column`。

### 5.2 接口

无命令。仅 `db::run_migrations` 内部变更。

### 5.3 流程

迁移执行：读 `PRAGMA user_version` → 若 `current < 6` 按序执行 0006 → 加列前查列存在性 → `user_version=6`。

### 5.4 错误处理

迁移失败时 `run_migrations` 返回 `Err`，沿用 `startup.rs` 的 `StartupError::Database` 展示，不新增错误类型。

## 6. 红线与约束

- 遵守 `CONVENTIONS.md` §5：**禁止重建表**。只 `CREATE TABLE IF NOT EXISTS` / `CREATE INDEX IF NOT EXISTS` / `ALTER TABLE ADD COLUMN`。
- 索引可抛弃：删库后从原图重建，`photo_tags` 与 `tags` 是衍生数据，原图不动。
- 不引入新依赖（只用 rusqlite）。
- 外键 `ON DELETE CASCADE`：删标签只清关联，不删照片；删照片（索引移除）只清关联，不删标签。
- 隐私：标签是用户数据，但本模块只建表不采集、不读原图。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| G1 | 空库执行 0006 后 `tags` / `photo_tags` 存在，`photos.color_bucket` 列存在 | 单测：`migration_0006_from_v5_creates_tag_schema` |
| G2 | 重复执行 0006 两次不报错，表/列/索引不重复，数据不丢 | 单测：`migration_0006_is_idempotent_and_keeps_data` |
| G3 | `PRAGMA user_version` 从 5 升到 6，`SCHEMA_VERSION = 6` | 单测：`migration_0006_bumps_schema_version` |
| G4 | 删 `tags` 行级联清 `photo_tags`；删 `photos` 行级联清 `photo_tags`；二者互不影响对方主表 | 单测：`photo_tags_cascade_both_directions` |
| G5 | 迁移前后 `photos` 行数与已有列值完全一致 | 单测：`migration_0006_preserves_existing_photos` |

## 8. 测试计划

- 内存库从 v5（`0001`+`0002`+`0003`+`0004`+`0005`）起跑，执行 0006。
- 造数：插入 3 条 `photos` + 2 条 `tags` + 2 条 `photo_tags`，重复迁移后逐项比对。
- 回归范围：`db.rs` 现有 3 个迁移单测 + `hardening.rs` 的迁移链幂等测试（TESTPLAN 已覆盖 v0→v5，需扩到 v6）。

## 9. 任务拆分

1. `migrations/0006_tag_schema.sql`（建表 + 索引；加列语句单列，供 db.rs 守卫调用）。
2. `db.rs`：`MIGRATION_0006` 常量 + `run_migrations` 分支 + `SCHEMA_VERSION=6` + 加列守卫。
3. `db.rs` 测试模块：G1–G5 五个单测。
4. `hardening.rs` 迁移链测试扩到 v6。
5. 契约快照：`tags` / `photo_tags` 非命令结构无需快照，但 `SCHEMA_VERSION` 常量加断言。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| `ALTER TABLE ADD COLUMN` 不支持 `IF NOT EXISTS` | 用 `db::table_has_column` 守卫，见 `CONVENTIONS.md` §5.3 |
| `color_bucket` 与 P1-3 的 `dominant_color` 职责重叠 | 本模块只预留空列，精确值/算法一律归 P1-3；两列用途在 DESIGN 写死防止漂移 |
| 迁移中途失败导致 schema 半更新 | SQLite DDL 在事务中执行，`run_migrations` 整体回滚；补单测验证 |
| 回滚 | 本模块只有 schema，无数据产出；删除 0006 文件、回退 `SCHEMA_VERSION` 即可（仅适用于未发布阶段，发布后须保留迁移文件） |

**已知限制**：标签名唯一性只在应用层归一化（trim + 大小写保留）后比较，SQLite 层是二进制 UNIQUE；`Foo` 与 `foo` 目前视为两个标签。是否需要不区分大小写由 P1-2 决定，本模块不预设排序规则。
