# SPEC · 去重前端流程与二次确认（P1-7）

| 项 | 值 |
|---|---|
| 规范 ID | P1-7 |
| 状态 | 已验收（2026-12-04：TASKS 12 / 12，test-all 14 组 0 失败；真机 TC-M* 留用户） |
| 优先级 | P1（去重链前端） |
| 依赖 | P1-6 |
| 参考 | imgdd / digiKam（交互思路，不拷贝代码） |
| 影响模块 | `src/components/DuplicateFinder.vue`（原定新建 DuplicatesPanel.vue，实现时经用户确认扩展现有面板，见 §11）、`src/dedupeLogic.ts`（新增）、`src/App.vue`、`ConfirmDialog.vue`（复用不改）、前端类型 |
| 迁移编号 | 无 |
| 验收编号 | M1–M6 |

---

## 1. 问题与证据

P1-6 已定义 exact 文件级、similar 照片级两种去重契约。前端必须使用 `DuplicateGroup.files[].fileId`，不能把 paths 或 photoId 当作文件 ID。

当前 `ConfirmDialog.vue` 已有取消/Esc/遮罩不触发确认的实测行为，本模块复用而不修改。

## 2. 目标

1. exact 组展示同照片下的文件副本，用户选一个保留文件。
2. similar 组展示不同照片，用户选一张保留照片。
3. apply 与 undo 均弹确认框，文案明确“仅从索引移除，不删除原图”。
4. 取消/Esc/遮罩一律不调用命令。
5. 操作成功后刷新分组、历史与主视图。
6. 分组与组内文件分页，DOM ≤300。

## 3. 非目标

- 不自动选择保留项。
- 不提供物理删除文件入口。
- 不做 redo。
- 不修改 ConfirmDialog 通用契约。
- 不在真实库/真实原图上自动执行测试。

## 4. 用户故事

- 我看到 3 个相同文件，保留 1 个，其余不再出现在索引视图。
- 我误隐藏了相似照片，可以从历史撤销。
- 我按 Esc 关闭弹窗，什么都没发生。

## 5. 设计

### 5.1 数据模型

消费 P1-6 的 `DuplicateGroup.files`、`SimilarGroup`、`DedupeAction.targets`。

### 5.2 接口

消费：`duplicate_groups`、`similar_groups`、`dedupe_apply`、`dedupe_undo`、`dedupe_history`。

### 5.3 流程

1. 并行加载 exact/similar，按 kind 分开展示。
2. exact：保留单选绑定 fileId；removeFileIds=其余 fileId。
3. similar：保留单选绑定 photoId；removePhotoIds=其余 photoId。
4. 点操作→ConfirmDialog→仅确认回调 invoke(confirm=true)。
5. undo 同样二次确认。
6. 成功后刷新。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| 未选保留项 | 按钮 disabled |
| 命令 Err | toast 中文错误，本地状态不变 |
| 分组已变化 | 提示刷新 |
| 缩略图缺失 | 占位 |
| 分组过多 | 每页 20 组、组内每页最多 50 文件 |

## 6. 红线与约束

- apply/undo 双确认；取消路径零调用。
- 不包含任何文件删除/移动 API。
- DOM ≤300。
- 不引入新依赖。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| M1 | exact/similar 分组与缩略图/占位正确 | 纯逻辑 + 留用户真机 |
| M2 | 未选保留项按钮禁用；exact 使用 fileId、similar 使用 photoId | 纯逻辑测试 |
| M3 | 取消/Esc/遮罩均零 apply 调用 | 留用户真机埋点 |
| M4 | 确认后 apply 一次；undo 一次并恢复 | 契约 + 留用户真机 |
| M5 | 操作后刷新分组/历史/主视图 | 纯逻辑 + 留用户真机 |
| M6 | 前端 interface 与 P1-6 Rust serde 双向一致 | contract + hardening |

## 8. 测试计划

- 不引入 Vitest；将“构造 apply 入参、取消路径、分页”抽为 `src/dedupeLogic.ts`，用 Node test 覆盖。
- 真机 GUI 因 data_dir 固定、无临时 profile 入口，标留用户；不得拿构建代替。
- 契约走现有双向测试。

## 9. 任务拆分

1. `dedupeLogic.ts` 与纯逻辑测试。
2. DuplicatesPanel 只读展示。
3. exact/similar 保留选择与 apply 确认。
4. history/undo。
5. App.vue 刷新、契约与回归。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| exact 误传 photoId | 类型分派 + M2 测试 |
| 取消误发命令 | confirm=true 只在确认回调 |
| DOM 超限 | 双层分页 |
| 真机不可隔离 | 明确留用户，不伪造 |
| 回滚 | 删组件/入口，后端命令保留 |

**已知限制**：不显示完整文件路径，避免误导用户物理删文件；磁盘空间由用户自行管理。

## 11. 实现偏差记录（2026-12-04）

规范写定时仓库尚无重复检测面板，原定新建 `DuplicatesPanel.vue`。实现时 `DuplicateFinder.vue`
已存在（检测 + 缩略图 + 灯箱），且 P1-6 的 6 个去重 TS interface 与契约 PAIRS 均指向它。
经用户确认：**不新建面板，在 DuplicateFinder.vue 内扩展**（保留选择、双层分页、apply/undo
二次确认、操作历史 Tab），避免两块重复分组 UI。`dedupeLogic.ts` 纯逻辑与全部验收标准不变。
