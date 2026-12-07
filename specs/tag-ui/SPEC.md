# SPEC · 标签管理面板与打标入口（P1-9）

| 项 | 值 |
|---|---|
| 规范 ID | P1-9 |
| 状态 | 已验收（2026-12-07：TASKS 16/16，P1–P7 自动化全过 + 真机 TC-P1～P7 全过——空态/trim+重名/行内改名+空名/打标保存+重开已勾/移除取消与确认两分支/筛选选项自动刷新/删除关联数提示，见真机手册批次 2a） |
| 优先级 | P1（标签链前端） |
| 依赖 | P1-2、P1-4 |
| 参考 | digiKam / PhotoPrism 的标签树交互（只借鉴思路，不拷贝代码） |
| 影响模块 | `src/components/TagPanel.vue`（新增）、`src/components/TagPicker.vue`（新增）、`src/tagLogic.ts`（新增）、`src/App.vue`、`src/components/PhotoContextMenu.vue`、`src/photoContextMenu.ts`、`tests/tagLogic.test.mjs`（新增） |
| 迁移编号 | 无（复用 0006） |
| 验收编号 | P1–P7 |

---

## 1. 问题与证据

P1-2 已实现并验收 7 个标签命令（`list_tags` / `create_tag` / `rename_tag` / `delete_tag` / `tag_photos` / `untag_photos` / `tags_for_photo`），全部注册在 `src-tauri/src/lib.rs:125-131`。

但前端**没有任何调用点**：全仓 `src/` 里只有 `ArchivePanel.vue:103` 读了一次 `list_tags` 当规则条件下拉，`App.vue:471-479` 只有三个 interface 声明（`TagInfo` / `TagChange` / `DeleteTagResult`）从未被使用。

后果：用户在界面上**无法创建标签、无法给照片打标**；P1-4 的筛选面板能按标签筛，可库里产生不了标签，标签链路是断的。P1-2 的 SPEC §3 把 UI 划为「非目标（P1-4）」，但 P1-4 只做了筛选条件，标签面板始终没落地。

## 2. 目标

1. 提供标签管理面板：列出全部标签（名称、来源 manual/auto、照片数、颜色点），支持新建、重命名、删除。
2. 提供单张照片打标入口：右键菜单「标签…」与查看器「标签」按钮，勾选式多选，保存时只提交差异。
3. 删除标签、移除照片标签属于数据删除，必须二次确认，文案写清影响多少条关联。
4. 空名、重名（大小写敏感）在前端就拦截，不发命令；后端错误原样展示中文。
5. 所有标签名 trim 后再提交，与后端 `normalize` 口径一致。
6. 不引入新依赖，不改后端命令与契约。

## 3. 非目标

- 不做标签树/层级标签、不做标签合并、不做批量跨照片打标（单批 500 张上限由后端兜底）。
- 不做自动打标算法、不做 XMP 写回（属 P1-8）。
- 不做标签颜色编辑（后端 `color` 只读展示；改色留后续规范）。
- 不删除原图、不改 EXIF、不改 `photos` / `files` 表。
- 不替换 P1-4 的筛选面板，两者共存。

## 4. 用户故事

- 我新建标签「海边」，然后在网格里右击几张照片逐个打上，筛选面板立刻能按它筛出照片。
- 我打错标签，取消勾选并确认后，该照片不再带这个标签，原图毫发无损。
- 我删掉一个不再用的标签，应用先告诉我它会移除 12 张照片的关联，取消则什么都没发生。
- 我输入一个已存在的标签名，界面直接提示重名，不必等后端报错。

## 5. 设计

### 5.1 数据模型

只消费 P1-2 的 `TagInfo`：`{ id, name, kind, color, photoCount }`。无 schema 变更、无迁移。

### 5.2 接口

消费既有 7 命令，不新增：

- `list_tags()` → `TagInfo[]`
- `create_tag({ name, kind })` → `TagInfo`
- `rename_tag({ id, name })` → `TagInfo`
- `delete_tag({ id, confirm })` → `DeleteTagResult`
- `tag_photos({ photoIds, tagId, source })` → `TagChange`
- `untag_photos({ photoIds, tagId, source, confirm })` → `TagChange`
- `tags_for_photo({ photoId })` → `TagInfo[]`

### 5.3 流程

**管理面板**：打开即 `list_tags` → 按 `photoCount` 降序、同数按名称排序 → 渲染。新建/重命名成功后局部更新列表并重新排序，不整表重拉（减少闪烁）；删除成功后从列表移除。

**打标**：打开 picker 时并行 `list_tags` + `tags_for_photo(photoId)` → 勾选状态初始化。用户改动只写本地 `selected`，点「保存」时 `diffTagSelection(current, selected)`：`toAdd` 非空先 `tag_photos`；`toRemove` 非空**先弹 ConfirmDialog**，确认后才 `untag_photos(confirm=true)`。diff 为空则直接关闭、不发任何命令。

**删除标签**：ConfirmDialog 文案含 `photoCount` → 确认后 `delete_tag({ confirm: true })` → 展示 `removedRelations`。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| 空名 | 前端禁用保存按钮 + 提示「标签名不能为空」 |
| 重名 | 前端提示「标签「X」已存在」，不发命令 |
| 命令 Err | 面板内红字提示后端中文错误，本地状态不变 |
| 照片无标签 | picker 全不勾选，保存按钮禁用 |
| 标签列表为空 | 管理面板空态「还没有标签」+ 新建入口 |
| 关联照片数 > 0 删除 | 确认框列出「将移除 N 张照片的关联，原图不受影响」 |

## 6. 红线与约束

- 删除标签、移除照片标签必须二次确认；取消 / Esc / 点遮罩**零命令调用**。
- 只改 `tags` / `photo_tags`，绝不碰原图、`photos`、`files`。
- 打标来源固定 `manual`：人工操作不得被标成 `auto`（auto 不得覆盖 manual 由后端保证）。
- 不引入新依赖、不新增后端命令、不改 CONTRACT v2。
- 单张照片打标一次最多 1 个 photoId；批量上限 500 由后端兜底，前端不自行放宽。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| P1 | 管理面板列出全部标签，名称/来源/照片数正确，空库显示空态 | 纯逻辑 + 留用户真机 |
| P2 | 新建标签 trim 后提交；空名、重名前端拦截且零命令调用 | `validateTagName` 单测 |
| P3 | 重命名只改名，ID 与关联不变；失败提示且列表不变 | 纯逻辑 + 留用户真机 |
| P4 | 删除必须二次确认，文案含关联数；取消/Esc/遮罩零调用 | 纯逻辑 + 留用户真机埋点 |
| P5 | 打标保存只提交 diff；无变化不发命令；新增用 `source=manual` | `diffTagSelection` 单测 |
| P6 | 移除标签先二次确认；取消后 `untag_photos` 零调用 | 纯逻辑 + 留用户真机埋点 |
| P7 | 前端 `TagInfo`/`TagChange`/`DeleteTagResult` 与 Rust serde 逐字一致 | `contract.test.mjs` |

## 8. 测试计划

- 纯逻辑抽到 `src/tagLogic.ts`，用 `node --experimental-strip-types --test tests/tagLogic.test.mjs` 覆盖 P2 / P5 / P6 的判定函数与 P4 文案。
- 类型契约并入 `tests/contract.test.mjs` 的 `PAIRS`（源文件由 `src/App.vue` 改为 `src/tagLogic.ts`），双向校验。
- 真机 GUI（点面板、勾选、确认框）因 data_dir 固定无临时 profile，标留用户，见 TESTPLAN §4；**不得拿构建通过代替真机**。
- 不碰真实库：单测全部是纯函数，无 IO。

## 9. 任务拆分

1. 立规范 + `tagLogic.ts` 纯逻辑与测试。
2. `TagPanel.vue` 管理面板 + 侧栏入口。
3. `TagPicker.vue` + 右键菜单 / 查看器接入。
4. 契约迁移、全量回归、文档回填。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 打标误把 auto 覆盖成 manual | 人工操作显式 `source=manual`，后端 H4 已保证方向 |
| 取消确认框仍发命令 | `confirm=true` 只在确认回调里构造，取消路径零调用 |
| 标签名前后空格造成「重名但看不出」 | 统一 `normalizeTagName` trim 后比较 |
| 面板与筛选面板数据不同步 | 打标成功后广播刷新事件，App 侧重拉 `filter_options` |
| 回滚 | 删两个组件与侧栏入口，后端 7 命令与数据保留，不影响旧版本 |

**已知限制**：标签名大小写敏感（`Tag` 与 `tag` 视为两个标签，与后端一致）；不支持层级标签；颜色只展示不可编辑。
