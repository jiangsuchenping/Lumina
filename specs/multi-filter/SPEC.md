# SPEC · 多维筛选查询与面板（P1-4）

| 项 | 值 |
|---|---|
| 规范 ID | P1-4 |
| 状态 | 已验收（2026-12-04：TASKS 15/15，J1–J7 自动化全过、`test-all.sh` 13 组 0 失败；真机 TC-J7e 留用户隔离走查） |
| 优先级 | P1（标签链消费端） |
| 依赖 | P1-1、P1-2、P1-3、P1-6（统一照片可见性规则） |
| 参考 | PhotoPrism（多维筛选思路，不拷贝代码） |
| 影响模块 | `src-tauri/src/filter.rs`（新增）、`commands.rs`、`lib.rs`、`src/components/FilterPanel.vue`（新增）、`src/App.vue` |
| 迁移编号 | 无 |
| 验收编号 | J1–J7 |

---

## 1. 问题与证据

现有查询只支持年份单一维度。相机/镜头字段实际在 `metadata` 表，不在 `photos`；主色由 P1-3 提供，标签由 P1-1/P1-2 提供，去重可见性由 P1-6 提供。

原草案直接引用 `photos.camera_make/camera_model/lens_model` 会执行失败；日期范围若把无时区 EXIF 时间与 RFC3339 混用也会漏掉边界照片。

## 2. 目标

1. `filter_photos` 支持 year、cameraMake、cameraModel、lensModel、colorBucket、tagIds、takenFrom、takenTo 任意 AND 组合；tagIds 内部 OR。
2. 复用 `PhotoPage` 与稳定排序 `taken_at DESC,id DESC`。
3. `filter_options` 返回年份、相机组合、镜头、色桶、标签计数。
4. 相机/镜头 SQL 显式 `JOIN metadata`；所有照片查询复用 P1-6 可见性规则。
5. 日期输入统一 `YYYY-MM-DD`，按 `substr(taken_at,1,10)` 做包含两端的字典序比较，不进行时区转换。
6. 筛选态禁用年份尺，只显示筛选 chips；清空后恢复原年份尺，避免两套年份语义混用。

## 3. 非目标

- 不做保存方案、自然语言筛选、地图筛选。
- 不做跨维度 OR。
- 不做标签 CRUD UI。
- 不改 `list_photos_page` / `list_years` 既有语义。
- 不在筛选面板执行删除操作，因此“清空筛选”无需二次确认。

## 4. 用户故事

- 我想找“2025 年 + 索尼 + 蓝色 + 海边标签”的照片。
- 我希望下拉选项带数量，避免选到零结果。
- 我清空筛选后回到完整浏览。

## 5. 设计

### 5.1 数据模型

无新表。查询涉及 `photos`、`metadata`、`photo_tags`、`tags`，并复用 P1-6 可见性 SQL。

### 5.2 接口

- `filter_photos(FilterInput)` → `PhotoPage`
- `filter_options()` → `FilterOptions`

### 5.3 流程

1. normalize：trim、tagIds 去重、year 1900..2100、limit 1..500、offset≥0、日期格式与 from≤to 校验、colorBucket 白名单。
2. 动态 SQL 从固定列名白名单开始，所有值参数绑定。
3. 相机/镜头条件使用 `m.camera_make/model/lens_model`。
4. 日期条件使用 `substr(p.taken_at,1,10) >= ?` / `<= ?`。
5. total 与 items 使用同一 WHERE，两次短查询。
6. 前端变化后重置分页、清网格、调命令；清空走原 `list_photos_page`。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| 日期格式错误/from>to | Err「日期格式应为 YYYY-MM-DD」/「开始日期不能晚于结束日期」 |
| tagIds >500 | Err |
| colorBucket 非法 | Err |
| 组合无结果 | 空 PhotoPage，不报错 |

## 6. 红线与约束

- 动态 SQL 只拼占位符，不拼值。
- 原图只读，索引可抛弃。
- DOM ≤300，复用 P0-4 虚拟网格。
- 不引入新依赖。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| J1 | year 单维正确 | `filter_by_single_dimension` |
| J2 | 年+相机+色桶 AND 正确，相机列来自 metadata | `filter_combines_dimensions_with_and` |
| J3 | tagIds 内部 OR 且无重复 | `filter_tag_ids_use_or_no_duplicates` |
| J4 | 分页稳定，与 list_photos_page 排序一致 | `filter_pagination_is_stable` |
| J5 | 空条件与 list_photos_page 总数/顺序一致，且遵守去重可见性 | `empty_filter_equals_list_photos_page` |
| J6 | filter_options 的相机/镜头/色桶/标签计数正确 | `filter_options_aggregates_metadata` |
| J7 | 前端清空恢复全量；契约键名双向一致 | 纯逻辑测试 + contract + 留用户真机 |

## 8. 测试计划

- 内存库 30 张照片，metadata 单独插入，覆盖 2 年×2 相机×3 色桶×3 标签。
- 日期用例覆盖 takenFrom/takenTo 当天两端。
- 真机 GUI 因 data_dir 固定、无临时 profile 入口，不冒充已执行；留用户隔离验证。

## 9. 任务拆分

1. `filter.rs` 类型、normalize、动态 SQL。
2. filter_options 聚合。
3. 命令与注册。
4. FilterPanel/App.vue。
5. J1–J7、契约与全量回归。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 相机列不存在 | 显式 JOIN metadata + J2/J6 |
| 日期边界漏照片 | YYYY-MM-DD 子串包含两端 |
| 去重视图不一致 | 复用 P1-6 SQL |
| 年份尺语义冲突 | 筛选态禁用年份尺 |
| 回滚 | 删组件/命令，App.vue 保留无筛选分支 |

**已知限制**：条件间固定 AND；筛选态年份尺禁用；相机/镜头选项来自已索引 metadata，缺失 EXIF 的照片不出现。

---

## 11. 后续扩展记录

**P1-11 `rating-filter`（2026-12-06）**：本模块的 `filter_photos` 入参 `FilterInput` 新增**可选**字段
`minRating`（1–5，语义 `p.rating >= N`；缺省或 0 = 不限）。属向后兼容扩展：不传该字段时 SQL 与结果
与本规范定稿时逐行一致（由 `filter_min_rating_absent_matches_baseline` 钉死）。
契约细节见 [`../rating-filter/CONTRACT.md`](../rating-filter/CONTRACT.md)，本模块的 J1–J7 验收结论不受影响。

**P1-12 `rating-badge`（2026-12-07）**：`filter_photos` 返回的 item 与 `list_photos_page`
同步新增 `rating` 键（`COALESCE(p.rating,0)`，0–5，未评分为 0），以维持 J5「筛选结果与分页
结果同构」的约束。属纯增量扩展：既有键、查询条件、`total` / `items` 语义均不变，
S1 单测直接断言 `filter_photos` 与分页同构。契约细节见
[`../rating-badge/CONTRACT.md`](../rating-badge/CONTRACT.md)，J1–J7 结论不受影响。
