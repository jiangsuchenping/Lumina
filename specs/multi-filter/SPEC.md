# SPEC · 多维筛选查询与面板（P1-4）

| 项 | 值 |
|---|---|
| 规范 ID | P1-4 |
| 状态 | 草案 |
| 优先级 | P1（第一梯队，标签链消费端） |
| 依赖 | P1-1（标签表）、P1-2（打标）、P1-3（主色） |
| 参考 | PhotoPrism（相机/镜头/日期/主色/标签多维筛选，只借鉴思路不抄代码，AGPL-3.0） |
| 影响模块 | `src-tauri/src/filter.rs`（新增）、`commands.rs`、`src/components/FilterPanel.vue`（新增）、`src/App.vue` |
| 迁移编号 | 无 |
| 验收编号 | J1–J6 |

---

## 1. 问题与证据

`grep -n 'list_photos_page\|list_years' src-tauri/src/commands.rs` 显示现有查询只支持**年份单一维度**（`list_years` + `photo_offset_for_year`，P0-4）。

`photos` 表已有 `camera_make / camera_model / lens_model / taken_at`（`exif_reader.rs:57-59`），P1-2/P1-3 又加了 `tags` / `color_bucket`，但**没有把它们组合起来的查询**：用户无法回答「2025 年 + 索尼相机 + 蓝色 + 扲了『海边』标签的照片有哪些」。

前端 `App.vue` 只有年份 tab 与搜索框，没有筛选面板。本模块补后端组合查询 + 前端筛选 UI。

## 2. 目标

1. 提供 `filter_photos` 命令：支持 `year / cameraMake / cameraModel / lensModel / colorBucket / tagIds / takerange` 任意组合（AND 关系，`tagIds` 内部 OR）。
2. 复用 P0-4 的分页：`limit / offset` + 稳定排序 `taken_at DESC, id DESC`，返回 `PhotoPage`（与 `list_photos_page` 同结构），不引入第二套返回类型。
3. 提供 `filter_options()` 命令：返回各维度可选值 + 计数（相机/镜头/年份/色桶/标签），供面板下拉填充。
4. 前端 `FilterPanel.vue`：侧栏可折叠面板，每个维度一个控件，显示「已选 N 个条件」，支持一键清空。
5. 筛选结果与年份尺、虚拟网格（P0-4）协同：筛选后网格只渲染命中项，年份尺切换到筛选范围。

## 3. 非目标

- 不做保存的筛选方案（用户自定义视图）——V2。
- 不做自然语言筛选（「去年夏天的海边」）——那是 CLIP 搜索。
- 不做地图筛选（阶段 7）。
- 不做多条件 OR 跨维度（维度之间固定 AND）——只在 `tagIds` 内部 OR。
- 不做标签创建/删除 UI（P1-2 只提供命令，面板提供「管理标签」入口调用 P1-2 命令，但标签 CRUD 的完整 UI 在后续迭代）。
- 不改 `list_photos_page` / `list_years` 的既有语义。

## 4. 用户故事

- 我想找「2025 年用索尼相机拍的、蓝色调、打过『海边』标签的照片」，一次筛选定位。
- 我想在筛选面板看到每个相机型号有多少张，避免选了之后零结果。
- 我清空筛选后能回到完整的年份尺浏览，不需要刷新应用。

## 5. 设计

### 5.1 数据模型

无新表。查询涉及：`photos`（`taken_at / camera_make / camera_model / lens_model / color_bucket`）、`tags`、`photo_tags`（P1-1/2/3）。

### 5.2 接口

- `filter_photos({ limit, offset, year?, cameraMake?, cameraModel?, lensModel?, colorBucket?, tagIds?, takenFrom?, takenTo? })` → `PhotoPage`
- `filter_options()` → `FilterOptions`（各维度值 + 计数）

### 5.3 流程

1. **条件归一化**：空字符串/`null`/全空白的维度视为「未选」；`tagIds` 去重；`year` 范围 1900–2100。
2. **动态 SQL**：从固定 `SELECT ... FROM photos p WHERE 1=1` 开始，按已选维度追加 `AND p.camera_make = ?` 等参数化子句。`tagIds` 用 `EXISTS (SELECT 1 FROM photo_tags pt WHERE pt.photo_id=p.id AND pt.tag_id IN (?,...))` 实现 OR。
3. **计数**：`SELECT COUNT(*) OVER()` 窗口函数一次拿 total，与 items 同一查询（避免两次查表），或沿用 P0-4 的两查询模式。
4. **排序**：`ORDER BY p.taken_at DESC, p.id DESC LIMIT ? OFFSET ?`（与 P0-4 一致）。
5. **前端**：`FilterPanel.vue` emit `change` → `App.vue` 重置分页到第 0 页 → 调 `filter_photos` → 填充网格；筛选态下年份尺的 `list_years` 改为从筛选结果聚合（或禁用年份尺，见「已知限制」）。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| `tagIds` 含不存在 ID | 忽略并继续（不报错），前端已过滤 |
| 组合无结果 | 返回空 `PhotoPage`（`total=0`），前端显示「没有符合条件的照片」 |
| limit/offset 非法 | 照 P0-4 clamp（limit 1..500，offset ≥0） |
| SQL 参数超限（tagIds > 500） | 拒绝，提示「最多 500 个标签」 |

## 6. 红线与约束

- 遵守 `CONVENTIONS.md` §2：命令 camelCase、参数绑定（**禁止字符串拼值防注入**）。
- 遵守 §6：组合查询走 `state.conn`，锁范围短；`filter_photos` 标 async。
- 遵守 §7：DOM ≤ 300，筛选结果走 P0-4 的虚拟网格，不另起渲染。
- 遵守 §8 验证口径：单测 + 真机对比。
- 原图不动、索引可抛弃：筛选是纯读查询。
- 不引入新依赖。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| J1 | 单维筛选正确：`year=2025` 只返回 2025 年照片 | 单测：`filter_by_single_dimension` |
| J2 | 多维 AND 正确：年 + 相机 + 色桶三条件同时满足 | 单测：`filter_combines_dimensions_with_and` |
| J3 | `tagIds` 内部 OR：选 2 个标签返回含任一的照片（不重复） | 单测：`filter_tag_ids_use_or_no_duplicates` |
| J4 | 分页稳定：同条件翻页无重无漏，与 `list_photos_page` 排序一致 | 单测：`filter_pagination_is_stable` |
| J5 | 空条件等价于 `list_photos_page`（总数与顺序一致） | 单测：`empty_filter_equals_list_photos_page` |
| J6 | 前端面板二次确认/清空行为：点「清空」恢复全量；DOM ≤ 300 | 真机 + 契约测试 |

## 8. 测试计划

- 内存库造 30 张照片，覆盖 2 年 × 2 相机 × 3 色桶 × 3 标签组合。
- 单测 J1–J5；J6 走真机（临时造数库）+ `contract.test.mjs` 反向校验 interface。
- 回归 P0-4 虚拟网格与年份尺。

## 9. 任务拆分

1. `filter.rs`：`FilterInput` 解析 + 动态 SQL 构造 + `filter_photos_core` / `filter_options_core`。
2. `commands.rs`：2 命令 + 注册；复用 `PhotoPage` 类型。
3. `lib.rs` 注册。
4. `FilterPanel.vue`：控件 + 计数 + 清空；emit change。
5. `App.vue`：接筛选态、重置分页、与虚拟网格协同。
6. 单测 J1–J5 + 契约 + 真机 J6 + 全量回归。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 动态 SQL 注入 | 所有条件值走参数绑定（`?`），列名写死白名单，不接收前端传列名 |
| 筛选态与年份尺冲突 | 方案 A：筛选后年份尺显示筛选结果的年份（推荐）；方案 B：筛选态禁用年份尺。SPEC 未定，DESIGN 定稿时二选一并写明 |
| 空条件返回顺序与 `list_photos_page` 不一致 | 共用同一 `ORDER BY` 与 tie-breaker（J5 钉死） |
| 标签 OR 导致重复行 | 用 `EXISTS` 不用 `JOIN`，天然无重复（J3） |
| 回滚 | 删命令注册与组件；`App.vue` 保留「无筛选」分支即可回到原行为 |

**已知限制**：条件之间固定 AND，不支持跨维度 OR（如「2024 或索尼」）；这类需求用多次筛选或搜索。筛选面板不管理标签的增删改，只消费 P1-2 已创建的标签。
