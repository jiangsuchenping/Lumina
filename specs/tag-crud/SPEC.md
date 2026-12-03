# SPEC · 标签增删改与照片打标（P1-2）

| 项 | 值 |
|---|---|
| 规范 ID | P1-2 |
| 状态 | 已验收（2026-12-03：TASKS 14/14，H1–H7 由单测/契约覆盖，`test-all.sh` 12 组 0 失败；本模块无 UI，TESTPLAN §4 明确真机「创建→打标→筛选→删除」归 P1-4 标签面板，故本 spec 自动化即全部验收） |
| 优先级 | P1（标签链） |
| 依赖 | P1-1 |
| 参考 | PhotoPrism（人工/自动标签分离思路，不拷贝代码） |
| 影响模块 | `src-tauri/src/tags.rs`（新增）、`commands.rs`、`lib.rs`、前端类型 |
| 迁移编号 | 无（复用 0006） |
| 验收编号 | H1–H7 |

---

## 1. 问题与证据

P1-1 在既有 `tags` / `photo_tags` 上补齐展示色与时间列，但当前没有任何标签命令或前端入口。用户无法创建、重命名、删除标签，也无法给照片打标/去标。

`photo_tags` 主键是 `(photo_id,tag_id)`，`source` 区分人工与自动；自动写入不得覆盖人工来源。

## 2. 目标

1. 提供 7 个命令：列出、创建、重命名、删除、打标、去标、查询照片标签。
2. 标签名 trim；空名/大小写敏感重名拒绝。
3. 创建人工标签显式写 `kind='manual'`，不能依赖既有默认值 `auto`。
4. `tag_photos` 批量幂等；manual 可把 auto 升级为 manual，auto 不得覆盖 manual。
5. 删除标签与批量去标都属于数据删除操作，必须二次确认；服务端 `confirm=true` 兜底。
6. 返回字段 `camelCase`，契约双向校验。

## 3. 非目标

- 不做筛选查询或标签管理 UI（P1-4）。
- 不做自动打标算法、XMP 写回。
- 不删原图、不改 EXIF。
- 不做内置标签初始化。

## 4. 用户故事

- 我给一批照片打“海边”，重复执行不会产生重复关联。
- 自动标签不能覆盖我手工确认的标签。
- 删除标签或批量去标前，应用明确告诉我影响多少条关联。

## 5. 设计

### 5.1 数据模型

复用 P1-1 两表，无 schema 变更。

### 5.2 接口

- `list_tags()` → `TagInfo[]`
- `create_tag({ name, kind? })` → `TagInfo`
- `rename_tag({ id, name })` → `TagInfo`
- `delete_tag({ id, confirm })` → `DeleteTagResult`
- `tag_photos({ photoIds, tagId, source? })` → `TagChange`
- `untag_photos({ photoIds, tagId, source?, confirm })` → `TagChange`
- `tags_for_photo({ photoId })` → `TagInfo[]`

### 5.3 流程

**打标**：校验 1..500 个照片 ID 全部存在 → 校验 tag 存在 → 事务内逐对写入。manual 使用 upsert 升级来源；auto 使用 `INSERT OR IGNORE`。

**去标**：confirm 校验 → 校验照片/tag → 事务内 `DELETE`，可按 source 过滤 → 返回实际删除行数。

**删除标签**：confirm 校验 → 统计关联数 → `DELETE tags` 级联 → 返回关联数。

**重命名**：trim + 空名/重名校验 → UPDATE，ID/关联不变。

### 5.4 错误处理

| 场景 | 错误 |
|---|---|
| 空名 | `"标签名不能为空"` |
| 重名 | `"标签「X」已存在"` |
| 标签不存在 | `"标签不存在"` |
| 照片不存在 | `"有 N 张照片不存在，未执行操作"` |
| 删除/去标未确认 | `"删除标签需二次确认"` / `"移除标签关联需二次确认"` |
| source/kind 非法 | `"标签来源只能是 manual 或 auto"` |
| 超 500 张 | `"单次最多处理 500 张照片"` |

## 6. 红线与约束

- 删除标签、批量去标必须二次确认；取消/Esc/遮罩零调用。
- 原图不动，只改关联表。
- 写操作走 `db::with_retry`，批量事务失败整体回滚。
- 不引入新依赖。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| H1 | create/list 往返，字段齐全，人工标签 kind=manual | `tag_crud_create_then_list` |
| H2 | 空名/重名拒绝且不入库 | `tag_crud_rejects_empty_and_duplicate_name` |
| H3 | 批量打标幂等，重复调用 changed=0 | `tag_photos_is_idempotent` |
| H4 | auto 不覆盖 manual；manual 可升级 auto | `tag_source_precedence` |
| H5 | rename 保 ID/关联；delete 未确认被拒、确认后级联并回报关联数 | `rename_tag_keeps_id`、`delete_tag_requires_confirm_and_cascades` |
| H6 | untag 未确认被拒；确认后只删指定 source，changed 正确 | `untag_requires_confirm_and_filters_source` |
| H7 | Rust serde 与前端 TS interface 双向一致 | `contract.test.mjs` + `hardening.rs` |

## 8. 测试计划

- 内存库 v6，5 张照片；覆盖 manual/auto 混合来源。
- 所有写命令用 core 单测验证事务与确认门槛。
- 不碰真实库。

## 9. 任务拆分

1. `tags.rs` 类型与 7 个 core。
2. 命令封装、async、注册。
3. H1–H7 与契约。
4. 全量回归。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 自动标签覆盖人工 | PK + 来源优先级单测 |
| 批量中途失败 | 全量存在性校验 + 事务 |
| 去标绕过确认 | 服务端 confirm 硬门槛 |
| 重名冲突 | 捕获 UNIQUE 转中文 |
| 回滚 | 删命令与模块；已写入数据保留，不影响旧版本 |

**已知限制**：标签名大小写敏感；单批最多 500 张照片。
