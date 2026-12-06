# TASKS · 标签管理面板与打标入口（P1-9）

| 项 | 值 |
|---|---|
| 对应规范 | P1-9 |
| 当前进度 | **16 / 16** |
| 迁移编号占用 | 无（复用 0006） |
| 前置 | P1-2（后端 7 命令已验收）、P1-4（筛选面板已验收） |
| 验收编号 | P1–P7，见 [`TESTPLAN.md`](./TESTPLAN.md) |

> 勾选规则：完成一项就勾一项并写「验证：」证据（CONVENTIONS §9 硬要求）。
> 真机项（点面板、点确认框）标「留用户」，不得用构建通过代替。

---

## 阶段 1 · 纯逻辑与类型（可独立提交）

- [x] **T1.1** `src/tagLogic.ts`：迁入 `TagInfo` / `TagChange` / `DeleteTagResult`，实现 `normalizeTagName` / `validateTagName` / `sortTags` / `diffTagSelection` / `deleteTagLines` / `canSaveTagSelection`（纯函数、无 IO、无 Vue）— 验证：`npm run test:tag` → 8 tests / 8 pass / 0 fail（TC-P1a、P2a–c、P4a、P5a–b + 徽标映射）
- [x] **T1.2** `tests/tagLogic.test.mjs` + `package.json` 加 `test:tag` + `scripts/test-all.sh` 的 L2 组接入 — 验证：`npm run test:tag` 8/8 通过；`scripts/test-all.sh` 的 `for task in ... test:tag ...` 已含该项
- [x] **T1.3** `tests/contract.test.mjs` 的 `PAIRS` 把 `TagInfo`/`TagChange`/`DeleteTagResult` 源文件从 `src/App.vue` 改为 `src/tagLogic.ts`，删除 `App.vue` 里三个未使用 interface — 验证：`npm run test:contract` → 2 passed / 0 failed；`grep -n "TagInfo" src/App.vue` 只剩一行指向 tagLogic 的说明注释与 `import type`

## 阶段 2 · 标签管理面板

- [x] **T2.1** `src/components/TagPanel.vue`：`list_tags` → `sortTags` 渲染列表（名称 / manual·auto 徽标 / 照片数 / 颜色点）+ 空态 + 加载失败重试 — 验证：`npm run build` ✓（vue-tsc 0 错误，69 modules）；空态文案「还没有标签…」与失败重试按钮均在模板中
- [x] **T2.2** 新建标签：输入框 + `validateTagName` 前端拦截空名/重名 → `create_tag({name, kind:"manual"})` → 局部插入并重排 — 验证：TC-P2a/b/c 覆盖归一化与重名判定；`create_tag` 调用显式传 `kind: "manual"`（后端缺省会落 `auto`，不能依赖默认）
- [x] **T2.3** 行内重命名：`Enter` 提交 / `Esc` 取消 → `validateTagName(raw, tags, id)` → `rename_tag` → 替换该行 — 验证：TC-P2b 覆盖「重命名排除自身」；`npm run build` ✓（v-for 内 ref 收成数组已做兼容）
- [x] **T2.4** 删除标签：`ConfirmDialog` + `deleteTagLines` → `delete_tag({confirm:true})` → 移除并提示 `removedRelations`；取消/Esc/遮罩零调用 — 验证：TC-P4a 断言文案含标签名、关联数、「原图不受影响」「不可撤销」；`grep -n "confirm: true" TagPanel.vue` 仅 `doDelete` 一处
- [x] **T2.5** `App.vue` 侧栏「标签」入口 + 面板挂载 + `changed` 事件重拉 `filter_options` — 验证：`npm run build` ✓；侧栏 `.index-health-entry` 按钮 + `<TagPanel @changed="onTagsChanged">`，`onTagsChanged` 内 `invoke("filter_options")`

## 阶段 3 · 打标入口

- [x] **T3.1** `src/components/TagPicker.vue`：并行 `list_tags` + `tags_for_photo` 初始化勾选，本地 `selected`，保存时 `diffTagSelection` → `toAdd` 走 `tag_photos`、`toRemove` 先确认再 `untag_photos(confirm:true)`，无差异不发命令 — 验证：TC-P5a/b 覆盖差异与「无差异禁用保存」；`npm run build` ✓；去标传 `source: null`（否则自动标签取消不掉，已在 CONTRACT §1.1 记录）
- [x] **T3.2** `PhotoContextMenu.vue` 加「🏷 标签…」项（仅 `photoId` 存在时）+ `emit("tag", photoId)`；`openPhotoMenu` 视口收拢常量适配两行菜单 — 验证：`npm run build` ✓；菜单项 `v-if="photoMenuState.target?.photoId"`；`photoContextMenu.ts` 的 `-52` 改 `-96`
- [x] **T3.3** `App.vue` 监听菜单 `tag` 事件 → 打开 `TagPicker`，挂载 picker 组件并处理 `saved` — 验证：`npm run build` ✓；`<PhotoContextMenu @tag="openTagPicker">` + `<TagPicker @saved="onTagsChanged">`
- [x] **T3.4** 查看器 caption 显示标签 chips（按 `photoId` 缓存 `tags_for_photo`）+「＋ 标签」按钮 — 验证：`npm run build` ✓；`viewerTagList` computed + `viewerTags` 缓存 + 切图 `watch` 按需拉取

## 阶段 4 · 验收与收尾

- [x] **T4.1** P1–P7 逐条对证据（自动化 + 留用户真机清单入 TESTPLAN §4） — 验证：TESTPLAN §1 的 8 条自动化用例全过（`test:tag` 8 + `test:contract` 2）；§4 的 7 条真机用例（TC-P1～P7）标「留用户」
- [x] **T4.2** 四条 DoD：`cargo test --lib` / `cargo check --lib`（0 源码 warning）/ `npm run build` / `test:rank` + `test:lru`；`node scripts/check-specs.mjs` 16 目录 0 警告 — 验证：`cargo test --lib` **261 passed / 0 failed**；`cargo check --lib` Finished 且无 `--> src` 行（0 error / 0 源码 warning）；`npm run build` ✓（69 modules / 214.76 kB / gzip 75.57 kB）；`test:rank` 12 项、`test:lru` 4 项、`test:filter` 全过、`test:dedupe` 10 项；`check-specs` 16 目录 0 警告
- [x] **T4.3** 文档回填：本文件进度、`SPEC.md` 状态、`specs/README.md` P1 清单、`STATUS.md` — 验证：本文件 16/16；SPEC 状态改「实现中（自动化全过，真机留用户）」；README P1 表新增 `tag-ui/` 行 + P1-9 补立说明；STATUS 已完成表新增一行
- [x] **T4.4** 构建 release 并压缩 `release/Lumina-0.1.0-win-x64.zip` — 验证：`npm run tauri build` 成功（release 2m08s，`lumina.exe` 27,037,184 B @23:23:16）；zip 9,789,477 B @23:23:42

---

## 完成记录

### 阶段 1–4（2026-12-06，一轮收口）

**背景**：P1-2 的 7 个标签命令早已实现并验收，但前端零入口（只有 `ArchivePanel.vue:103` 读了一次
`list_tags` 做下拉），用户无法创建标签、无法给照片打标 —— 标签链路是断的。本模块补前端，不动后端。

**新增文件**
- `specs/tag-ui/` 五件套（SPEC/DESIGN/CONTRACT/TASKS/TESTPLAN），验收编号 P1–P7
- `src/tagLogic.ts`：3 个契约类型 + 6 个纯函数（归一化/校验/排序/差异/文案/按钮可用性）
- `src/components/TagPanel.vue`：管理面板（列表/新建/行内改名/删除确认/空态/失败重试）
- `src/components/TagPicker.vue`：打标弹层（搜索/勾选/差异保存/移除确认）
- `tests/tagLogic.test.mjs`：8 条用例

**改动文件**
- `src/App.vue`：侧栏「标签」入口、两个组件挂载、`openTagPicker`/`loadViewerTags`/`onTagsChanged`、
  查看器标签 chips + 「＋ 标签」、`PhotoContextMenu @tag`
- `src/components/PhotoContextMenu.vue`：新增「🏷 标签…」（仅 photoId 存在时）
- `src/photoContextMenu.ts`：菜单高度收拢常量 52 → 96
- `tests/contract.test.mjs`：三个标签类型的源文件改为 `src/tagLogic.ts`（断言不变）
- `package.json` / `scripts/test-all.sh`：接入 `test:tag`
- `specs/README.md`：P1 清单新增 `tag-ui/` + P1-9 补立说明

**关键设计决策**
1. **差异保存**：勾选只改本地状态，点保存才提交；只有「移除」才弹确认，避免高频打标每次弹窗。
2. **去标不传 source**：后端 `untag_photos` 的 `source=None` 会删除任意来源关联；若按 `manual` 过滤，
   自动标签在界面上「取消不掉」。打标仍固定 `source="manual"`。
3. **类型唯一化**：三个 interface 从 `App.vue` 迁到 `tagLogic.ts`，契约测试源文件同步迁移，避免两处漂移。

**验证汇总**：`cargo test --lib` 261 passed / `cargo check --lib` 0 error 0 warning / `npm run build` ✓ /
`test:tag` 8 + `test:contract` 2 + `test:rank` 12 + `test:lru` 4 + `test:dedupe` 10 + `test:filter` 全过 /
`check-specs` 16 目录 0 警告 / release 构建成功并打包。

**遗留**：真机 TC-P1～P7（点面板、勾选、确认框、筛选联动）留用户执行，见 TESTPLAN §4；全过后把 SPEC 翻「已验收」。
