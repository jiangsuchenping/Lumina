# SPEC · 标签数据模型与迁移（P1-1）

| 项 | 值 |
|---|---|
| 规范 ID | P1-1 |
| 状态 | 已验收（2026-12-03：TASKS 11/11，G1–G6 由单测/集成全覆盖，`test-all.sh` 12 组 0 失败；本模块无 UI/命令，TESTPLAN §4 明确「不在真实库手工迁移」，故无真机用例，自动化即全部验收） |
| 优先级 | P1（标签链前置） |
| 依赖 | 无 |
| 参考 | PhotoPrism（标签体系思路，AGPL-3.0，不拷贝代码） |
| 影响模块 | `migrations/0006_tag_schema.sql`、`src-tauri/src/db.rs` |
| 迁移编号 | 0006 |
| 验收编号 | G1–G6 |

---

## 1. 问题与证据

`migrations/0001_init.sql` **已经创建** `tags` 与 `photo_tags`：

- `tags(id, name UNIQUE, kind DEFAULT 'auto', source, confidence)`
- `photo_tags(photo_id, tag_id, confidence, source, PRIMARY KEY(photo_id,tag_id))`

因此 P1-1 不能重复建表，也不能重建表。真实缺口是：`tags` 缺展示色与创建时间，`photo_tags` 缺创建时间；现有 `kind` 默认值为 `auto`，新建人工标签必须由 P1-2 显式写 `manual`。

`photos.color_bucket` 当前不存在，但为避免 P1-1/P1-3 职责重叠，统一放到 P1-3 的 0007 迁移。

## 2. 目标

1. 在既有 `tags` 上增量增加 `color`、`created_at`。
2. 在既有 `photo_tags` 上增量增加 `created_at`。
3. 保留既有 `name/kind/source/confidence` 列与全部数据，不重建表。
4. 0006 的 DDL、加列、`user_version=6` 在同一事务内执行，失败整体回滚。
5. `SCHEMA_VERSION` 从 5 升到 6。

## 3. 非目标

- 不创建 `tags` / `photo_tags`（已存在）。
- 不增加 `photos.color_bucket`（归 P1-3）。
- 不做命令、UI、主色算法或标签初始化。
- 不改既有列类型、默认值或外键。

## 4. 用户故事

- 老用户升级后已有标签/关联不丢。
- 新代码能给标签配置展示色并记录创建时间。
- 迁移中途失败不会留下半套 schema。

## 5. 设计

### 5.1 数据模型

```sql
-- 0006 SQL 文件只包含可重复执行的索引/占位语句；
-- ALTER ADD COLUMN 由 db.rs 的 table_has_column 守卫执行。
CREATE INDEX IF NOT EXISTS idx_tags_name ON tags(name);
CREATE INDEX IF NOT EXISTS idx_photo_tags_tag ON photo_tags(tag_id);
```

Rust 守卫内：

```sql
ALTER TABLE tags ADD COLUMN color TEXT;
ALTER TABLE tags ADD COLUMN created_at TEXT NOT NULL DEFAULT '';
ALTER TABLE photo_tags ADD COLUMN created_at TEXT NOT NULL DEFAULT '';
```

历史行 `created_at=''` 表示“升级前未知”，不得伪造时间；新写入必须使用 RFC3339。

### 5.2 接口

无 Tauri 命令，只改 `db::run_migrations`。

### 5.3 流程

1. `current = PRAGMA user_version`。
2. 若 `current < 6`，开启事务。
3. 执行 0006 索引 SQL。
4. 三列分别用 `table_has_column` 守卫后 ADD。
5. `PRAGMA user_version=6`。
6. 提交；任一步失败回滚并返回错误。

### 5.4 错误处理

迁移失败沿用 `StartupError::Database`，保留原库，不覆盖、不重建。

## 6. 红线与约束

- 禁止重建表；`photo_tags` 外键级联关系必须保留。
- 只做增量加列与索引。
- 不引入新依赖。
- 既有标签名保持大小写敏感；trim 归一化由 P1-2 应用层执行。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| G1 | v5→v6 后既有两表存在，新增 3 列与 2 个索引 | `migration_0006_from_v5_extends_tag_schema` |
| G2 | 重复执行不报错，既有标签/关联/列值不丢 | `migration_0006_is_idempotent_and_keeps_data` |
| G3 | `user_version` 与 `SCHEMA_VERSION` 均为 6 | `migration_0006_bumps_schema_version` |
| G4 | 删 tag/photo 仍级联清 `photo_tags`，主表互不影响 | `photo_tags_cascade_both_directions` |
| G5 | 迁移前后既有 `tags` / `photo_tags` 行数与字段完全一致 | `migration_0006_preserves_existing_tags` |
| G6 | 注入中途失败后，新增列/索引/版本号全部回滚 | `migration_0006_rolls_back_on_failure` |

## 8. 测试计划

- 从 v5 起跑，预置 3 照片、2 标签、2 关联。
- G6 预建不兼容的 `photo_tags` 结构，使索引创建失败，断言事务回滚。
- 回归 `hardening.rs` 迁移链到 v6。

## 9. 任务拆分

1. 0006 SQL 与 db.rs 事务/守卫/版本。
2. G1–G6 单测。
3. hardening 迁移链扩展。
4. 全量回归。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 重复建表 | 迁移只加列/索引，先查 `sqlite_master` |
| 半更新 | 0006 全流程单事务 + G6 故障注入 |
| 历史创建时间被伪造 | 空字符串表示未知 |
| 回滚 | 保留迁移文件；旧版本忽略新列 |

**已知限制**：既有 `tags.kind` 默认值仍是 `auto`，P1-2 创建人工标签时必须显式传 `manual`。
