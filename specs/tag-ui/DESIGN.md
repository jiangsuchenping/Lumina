# DESIGN · 标签管理面板与打标入口（P1-9）

> 实现依据：P1-2 的 [`CONTRACT.md`](../tag-crud/CONTRACT.md) v2 已冻结，本模块**只消费、不修改**。
> 纯前端模块，零 Rust 改动、零迁移、零新依赖。

---

## 1. 模块划分

| 文件 | 职责 | 依赖 |
|---|---|---|
| `src/tagLogic.ts` | 类型定义 + 纯函数（校验/排序/差异/文案） | 无（无 IO、无 Vue） |
| `src/components/TagPanel.vue` | 标签管理面板：列表、新建、重命名、删除 | `tagLogic`、`ConfirmDialog` |
| `src/components/TagPicker.vue` | 单张照片打标弹层：勾选 + 差异保存 | `tagLogic`、`ConfirmDialog` |
| `src/components/PhotoContextMenu.vue` | 菜单新增「🏷 标签…」项 | `photoContextMenu` |
| `src/App.vue` | 侧栏入口、面板挂载、picker 挂载、查看器 chips | 上述全部 |

分层原则：**判定逻辑不进组件**。组件只负责渲染与 invoke，所有「该不该发命令」「发什么参数」都由 `tagLogic.ts` 的纯函数决定，这样能脱离 DOM 用 node 测。

---

## 2. 纯逻辑（`src/tagLogic.ts`）

```ts
export interface TagInfo {
  id: string;
  name: string;
  kind: "manual" | "auto";
  color: string | null;
  photoCount: number;
}
export interface TagChange { changed: number }
export interface DeleteTagResult { removedRelations: number }

/** trim + 折叠内部连续空白；结果为空返回 null。与后端 normalize 口径一致。 */
export function normalizeTagName(raw: string): string | null;

/** 前端预校验：返回中文错误或 null（可提交）。existing 为全量标签，selfId 为重命名时的自身 id。 */
export function validateTagName(
  raw: string,
  existing: TagInfo[],
  selfId?: string | null,
): string | null;

/** 排序：照片数降序 → 名称 localeCompare("zh-Hans-CN") → id（保证稳定）。不修改入参。 */
export function sortTags(tags: TagInfo[]): TagInfo[];

/** 勾选差异：返回需要新增/移除的 tagId，均保持 selected/current 的原始顺序。 */
export function diffTagSelection(
  current: string[],
  selected: string[],
): { toAdd: string[]; toRemove: string[] };

/** 删除标签确认框文案（逐条）。 */
export function deleteTagLines(tag: TagInfo): string[];

/** 打标保存按钮可用性：无差异则禁用。 */
export function canSaveTagSelection(current: string[], selected: string[]): boolean;
```

### 2.1 为什么校验放在前端

后端 `create_tag` / `rename_tag` 已经会拒空名与重名（H2、错误表），但每次都要一次 IPC 往返 + 用户看到的是「操作失败」而不是「输入有问题」。前端先拦能把错误提前到输入框旁，后端校验仍保留作为唯一权威（前端不替代它，只是减少无效往返）。

重名比较**大小写敏感**（与后端 `UNIQUE` 一致），且两侧都先 `normalizeTagName`，避免「`海边 ` 与 `海边`」这种看不出差别的重名。

### 2.2 为什么打标要「差异保存」

P1-2 的 `tag_photos` 幂等、`untag_photos` 需要 `confirm` 硬门槛。如果每勾一下就发一次命令，取消勾选就必然频繁触发确认框，打标这种高频操作会变得难用；而如果静默去标又违反红线。

折中：勾选状态先写本地，点「保存」时算差异——
- `toAdd` 非空 → `tag_photos({ photoIds: [photoId], tagId, source: "manual" })`，无确认（加标签不删数据）；
- `toRemove` 非空 → 先 `ConfirmDialog`，确认后 `untag_photos({ ..., confirm: true })`；
- 两者都空 → 直接关闭，**零命令**。

一次操作最多一个确认框，符合红线又可用。

---

## 3. 组件设计

### 3.1 `TagPanel.vue`

```
┌ 标签 ───────────────────────────── ✕ ┐
│ [新标签名________] [新建]             │
│ 共 N 个标签                            │
│ ┌───────────────────────────────────┐ │
│ │ ● 海边   manual   12 张  [改名][删]│ │
│ │ ● 旅行   auto      3 张  [改名][删]│ │
│ └───────────────────────────────────┘ │
└───────────────────────────────────────┘
```

- 打开：`list_tags` → `sortTags` → 渲染；失败显示红字并可重试。
- 新建：输入框回车或点「新建」→ `validateTagName` → 通过则 `create_tag({ name, kind: "manual" })` → 成功后把返回的 `TagInfo` 插入并重排；输入框清空、焦点保留。
- 重命名：行内 `input` 替换名称文本（`Enter` 提交 / `Esc` 取消）→ `validateTagName(raw, tags, tag.id)` → `rename_tag` → 用返回值替换该行。
- 删除：`ConfirmDialog` + `deleteTagLines(tag)` → 确认后 `delete_tag({ id, confirm: true })` → 从列表移除并提示 `removedRelations`。
- 空态：`tags.length === 0` 显示「还没有标签，先在上面新建一个」。
- 关闭：`emit("close")`；同时 `emit("changed")` 通知 App 侧刷新筛选选项。

### 3.2 `TagPicker.vue`

```
┌ 标签 · IMG_001.jpg ──────────────── ✕ ┐
│ [搜索标签________]                     │
│ ☑ 海边       ☐ 旅行      ☐ 家人        │
│ 已选 1 个 · 新增 0 · 移除 0            │
│                        [取消] [保存]   │
└────────────────────────────────────────┘
```

- props：`photoId`、`photoName`；打开时并行 `list_tags` + `tags_for_photo`。
- 本地 `selected: string[]`；顶部搜索框只过滤显示，不改变已选。
- 底部实时显示 `toAdd` / `toRemove` 数量（来自 `diffTagSelection`）；两者皆空时「保存」禁用。
- 保存：见 §2.2。成功后 `emit("saved")` 关闭，App 刷新查看器 chips 与筛选选项。
- Esc / 点遮罩 / 取消：关闭，**零命令**。

### 3.3 右键菜单扩展

`PhotoContextMenu.vue` 现有「📂 打开文件位置」一项。新增「🏷 标签…」，**仅在 `target.photoId` 存在时显示**（只有 path 的卡片没有可靠反查 photoId 的命令，不猜）。点击后 `emit("tag", photoId)` 并关菜单；`App.vue` 收到后打开 `TagPicker`。

菜单高度从 52px 变约 88px，`openPhotoMenu` 的视口收拢常量同步改为 `-96`，避免贴底溢出。

### 3.4 查看器接入

`viewer-caption` 增加一行标签 chips：打开某张照片时 `tags_for_photo` 拉取（缓存 `Record<photoId, TagInfo[]>`，切换照片按需拉），点击 chip 无操作，末尾一个「＋ 标签」按钮打开 `TagPicker`。无标签时只显示「＋ 标签」。

---

## 4. 数据流

```
用户操作 ──► 组件本地状态 ──► tagLogic 纯函数判定 ──► invoke 后端命令
                                    │                      │
                                    └── 差异为空则不调用 ◄──┘
后端返回 ──► 组件局部更新列表 / emit changed ──► App 刷新 filter_options
```

不做全局 store：标签数据量小（典型 < 200），两个组件各自拉取即可，避免引入跨组件同步复杂度。

---

## 5. 错误处理

| 位置 | 行为 |
|---|---|
| `list_tags` 失败 | 面板内红字 + 「重试」按钮 |
| 新建/重命名失败 | 输入框下方红字，输入内容保留供修改 |
| 删除失败 | 确认框关闭后红字提示，列表不变 |
| 打标失败 | picker 内红字，`selected` 保持用户选择，可重试 |
| 去标失败 | 同上，且不关闭确认框之外的状态 |

错误文案直接展示后端 `Err(String)`（已是中文），前端不二次包装，避免「后端说重名、前端说失败」的信息丢失。

---

## 6. 性能与交互

- 标签列表一次性渲染，不做虚拟滚动（实测标签数 < 200，DOM 开销可忽略）。
- 打标保存是串行两次命令（先 add 后 remove），单张照片最多各一次，耗时 < 10ms。
- 面板与 picker 都用 `position: fixed` 遮罩，`z-index` 与 `ConfirmDialog`（1000）错开：面板 900、picker 950，确认框始终最上。
- 焦点管理：新建输入框 `autofocus`；picker 打开时搜索框 `autofocus`；Esc 逐层关闭（确认框 → picker → 面板）。

---

## 7. 兼容性

- 老库由 P1-1 补齐 `tags` / `photo_tags` 列后命令才可用；本模块不额外做版本探测，命令报错即展示。
- 不改变任何既有命令签名，P1-2 契约 v2 不变。
- 与 P1-4 筛选面板共存：打标成功后 `filter_options` 重拉，标签条件里立刻能看到新标签。
