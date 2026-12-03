# SPEC · 标签增删改与照片打标（P1-2）

| 项 | 值 |
|---|---|
| 规范 ID | P1-2 |
| 状态 | 草案 |
| 优先级 | P1（第一梯队，标签链） |
| 依赖 | P1-1（标签表与迁移） |
| 参考 | PhotoPrism（人工/自动标签分离，只借鉴思路不抄代码，AGPL-3.0） |
| 影响模块 | `src-tauri/src/commands.rs`、`src-tauri/src/tags.rs`（新增）、`src-tauri/src/lib.rs` |
| 迁移编号 | 无（复用 P1-1 的 0006） |
| 验收编号 | H1–H6 |

---

## 1. 问题与证据

P1-1 建好 `tags` / `photo_tags` 后，仍需回答「谁写、怎么写」。现状 `commands.rs` 无任何标签命令（`grep -n 'tag' src-tauri/src/commands.rs` 只命中 `rational_field` 等无关词）。

没有 CRUD 命令，前端无法：

- 创建/重命名/删除标签；
- 给一张或多张照片打标/去标；
- 区分人工标签与自动标签的来源。

证据：前端无标签 UI；`photo_tags` 表在 P1-1 落地后仍是空表。本模块补后端命令层，UI 归 P1-4（筛选面板含标签管理入口）。

## 2. 目标

1. 提供标签 CRUD：创建（含内置标签幂等初始化）、列出、重命名、删除。
2. 提供打标/去标：单张与批量（照片 ID 列表），支持 `manual` / `auto` 两种来源。
3. 标签名归一化：trim 首尾空白；同名（区分大小写与否按 CONTRACT 冻结）拒绝创建，返回中文错误。
4. 所有写命令带 `confirm` 兜底仅在**删除标签**时需要（删标签会清关联，属数据改动）；打标/去标不要求 confirm。
5. 全部命令返回 `Result<T, String>`，字段 `camelCase`，与 `hardening.rs` 契约快照双向校验。

## 3. 非目标

- 不做标签筛选查询（P1-4）。
- 不做标签 UI（P1-4）。
- 不做自动打标逻辑（如按 EXIF 相机自动打标）——本模块只提供 `source=auto` 的写入通道，调用方是未来模块。
- 不做 XMP 写回（P1-8）。
- 不删原图、不改 EXIF。

## 4. 用户故事

- 我给一批海边照片打上「海边」标签，下次想找时能按标签筛出来（筛选在 P1-4）。
- 我想把「海」改名成「海边」，已有照片的标签自动跟着改，不用逐张重打。
- 我删掉一个标签时希望被明确告知「这会从 N 张照片上移除该标签」，并需要二次确认。
- 程序自动打的标签被重新计算时，不会抹掉我手工打的「收藏」标签。

## 5. 设计

### 5.1 数据模型

复用 P1-1 的 `tags` / `photo_tags`，无 schema 变更。

### 5.2 接口

命令清单见 [`CONTRACT.md`](./CONTRACT.md) §1。核心命令：

- `list_tags()` → `TagInfo[]`（含每张标签的照片数）
- `create_tag({ name, kind? })` → `TagInfo`
- `rename_tag({ id, name, confirm? })` → `TagInfo`
- `delete_tag({ id, confirm })`
- `tag_photos({ photoIds, tagId, source? })` → `{ changed }`
- `untag_photos({ photoIds, tagId, source? })` → `{ changed }`
- `tags_for_photo({ photoId })` → `TagInfo[]`

### 5.3 流程

打标：校验 photoIds 全部存在（`SELECT 1 FROM photos WHERE id=?`）→ `INSERT OR IGNORE photo_tags` → 返回实际变更行数。去标：`DELETE FROM photo_tags WHERE photo_id=? AND tag_id=? [AND source=?]`，返回变更行数。重命名：`UPDATE tags SET name=? WHERE id=?`；`UNIQUE` 冲突转中文错误。删除：先查关联数 → confirm 校验 → `DELETE FROM tags`（级联清 photo_tags）。

### 5.4 错误处理

| 场景 | 错误 |
|---|---|
| 标签名为空/全空白 | `"标签名不能为空"` |
| 重名 | `"标签「X」已存在"` |
| 目标标签不存在 | `"标签不存在"` |
| 任一 photoId 不存在 | `"有 N 张照片不存在，未打标"`（整批回滚） |
| 删标签未确认 | `"删除标签需二次确认"` |
| `source` 非法 | `"标签来源只能是 manual 或 auto"` |

## 6. 红线与约束

- 遵守 `CONVENTIONS.md` §2：命令 `snake_case`、返回 `camelCase`、阻塞型加 `async`。
- 遵守 §6：写操作走 `db::with_retry`；主连接锁范围要短。
- **二次确认**：删标签（会清 N 条关联）必须 `confirm=true` 且前端弹窗；`confirm=false`/缺失一律拒绝，不改状态。
- 原图不动：只改 `photo_tags` 关联表，不写 EXIF、不动文件。
- 索引可抛弃：标签属衍生数据，但人工标签是有价值的用户输入——P1-8 提供 sidecar 写回作为可选保护，本模块不做。
- 不引入新依赖。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| H1 | `create_tag` + `list_tags` 往返：创建后立即可列出，字段齐全 | 单测：`tag_crud_create_then_list` |
| H2 | 空名/重名拒绝，返回中文错误且不入库 | 单测：`tag_crud_rejects_empty_and_duplicate_name` |
| H3 | `tag_photos` 批量打标幂等：重复调用 `changed=0`，无重复行 | 单测：`tag_photos_is_idempotent` |
| H4 | `rename_tag` 后所有关联照片的标签展示为新名，标签 ID 不变 | 单测：`rename_tag_keeps_id_and_relations` |
| H5 | `delete_tag` 未确认被拒；确认后级联清关联、照片仍在；关联数正确回报 | 单测：`delete_tag_requires_confirm_and_cascades` |
| H6 | 命令返回 JSON 键名与前端 TS interface 一致（双向校验） | `tests/contract.test.mjs` + `hardening.rs` 契约快照 |

## 8. 测试计划

- 内存库跑到 v6（P1-1），造 5 张照片。
- 7 个命令逐一单测，覆盖 H1–H5；H6 走现有契约双向测试扩条目。
- 回归：`cargo test --lib`、`npm run build`、`node scripts/check-specs.mjs`。

## 9. 任务拆分

1. 新增 `src-tauri/src/tags.rs`：纯 DB 函数（`create_tag_core` 等），返回结构定义。
2. `commands.rs`：7 个命令薄封装 + async 标注 + 注册。
3. `lib.rs`：注册命令；`main.rs`（如有）同步。
4. `tests/contract.test.mjs`：加 `TagInfo` 等前端 interface 断言。
5. `hardening.rs`：加 serde 键名快照。
6. 单测 H1–H5 + 全量回归。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 批量打标中途某 photoId 不存在导致半写入 | 先全量校验存在性再写；或在事务里写，失败回滚 |
| 重命名触发 UNIQUE 冲突 | 捕获 `rusqlite::Error` 转成中文错误，不 panic |
| 自动标签覆盖人工标签 | `source` 区分；`auto` 写入 `INSERT OR IGNORE` 不改 manual 行；未来自动打标逻辑须遵守此约束 |
| 契约字段漂移（已踩过 `undefined` 坑） | H6 双向校验：Rust 快照 + 前端 interface 反向读源码 |
| 回滚 | 删命令注册与 `tags.rs`；已写入的标签数据留在 DB 不影响旧版本（旧版本不查询这些表） |

**已知限制**：标签名大小写敏感（沿用 P1-1 的 SQLite 二进制 UNIQUE）；批量上限 500 张（与 `list_photos_page` 的 limit 上限一致），超过报错而非静默截断。
