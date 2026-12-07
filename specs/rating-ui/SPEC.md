# SPEC · 照片星级设置（P1-10）

| 项 | 值 |
|---|---|
| 规范 ID | P1-10 |
| 状态 | 已验收（2026-12-07：TASKS 11/11，Q1–Q5 自动化全过 + 真机 TC-Q4a～d/Q5 全过——点星/关闭重开持久化/再点回0/翻页隔离/归档预览含该照片 YYYY/MM 分层，见真机手册批次 2b） |
| 优先级 | P1（标签/评分基础能力） |
| 依赖 | 无（复用 0001 的 `photos.rating`） |
| 参考 | digiKam / Lightroom 的 loupe 视图评分（点当前星级清零） |
| 影响模块 | `src-tauri/src/rating.rs`（新增）、`src-tauri/src/commands.rs`、`src-tauri/src/lib.rs`、`src/ratingLogic.ts`（新增）、`src/App.vue`、`tests/ratingLogic.test.mjs`（新增） |
| 迁移编号 | 无（`photos.rating INTEGER DEFAULT 0` 自 0001 已存在） |
| 验收编号 | Q1–Q5 |

---

## 1. 问题与证据

`photos.rating` 从 `migrations/0001_init.sql:27` 就存在（`INTEGER DEFAULT 0`），且已有三个消费方：

- **归档规则**：`src-tauri/src/archive.rs:336` 的 `p.rating >= ?`（`min_rating` 条件）；
- **XMP 写回**：`src-tauri/src/xmp.rs` 把星级写进 `xmp:Rating`；
- **XMP 导入**：`xmp_import` 返回 `ratingsImported` 并回写该列。

但**没有任何命令或界面能设置它**：`grep -rn "rating" src-tauri/src/lib.rs` 无命中（无命令注册），
`src/` 里 `rating` 只出现在 `XmpPanel.vue` 的结果文案里。

后果：归档规则的「星级下限」只能靠 XMP 导入的照片才有意义；用户手工挑出的好照片无法标记，
`xmp:Rating` 写出去永远是 0。评分是照片管理最基础的元数据之一，这条链路必须补上。

## 2. 目标

1. 提供读命令 `photo_rating`：按 `photoId` 返回 0–5 的星级。
2. 提供写命令 `set_photo_rating`：只更新 `photos.rating`，校验 0–5，照片必须存在。
3. 查看器里显示并可点击设置星级；点当前星级清零（与 Lightroom/digiKam 一致）。
4. 写入失败时前端回滚显示值并提示，不静默吞掉。
5. 不改变 `Photo` 列表契约、不改 `FilterInput`、不动 `archive_rules` 表。

## 3. 非目标

- 不做网格卡片上的星级角标（留后续，需改 `list_photos_page` 的 JSON 契约）。
- 不做按星级筛选（`filter_photos` 增 `minRating` 属 P1-4 契约扩展，另立规范）。
- 不做批量评分、不做右键菜单评分入口（避免 `PhotoMenuTarget` 携带 rating 的契约变更）。
- 不写 EXIF、不碰原图字节；XMP 写回仍由 P1-8 面板显式触发。
- 不做 0–5 之外的半星/权重。

## 4. 用户故事

- 我翻到一张满意的照片，在查看器里点第 4 颗星，关掉再看还是 4 星。
- 我给某张打错了星级，再点一次同一颗星就回到 0。
- 我设了 3 星以上的照片，用归档规则的「星级下限 3」能命中它们（不再依赖 XMP 导入）。
- 数据库里这张照片不存在时（索引已删），界面提示「照片不存在」，而不是显示 0 星。

## 5. 设计

### 5.1 数据模型

复用 `photos.rating`，**无 schema 变更、无迁移**。取值范围 0–5，0 表示未评分。

### 5.2 接口

- `photo_rating({ photoId })` → `i64`（sync，短锁只读）
- `set_photo_rating({ photoId, rating })` → `RatingResult { photoId, rating }`（async）

`rating` 为整数 0–5；越界返回 `"星级只能是 0 到 5"`；照片不存在返回 `"照片不存在"`。

### 5.3 流程

**读**：`SELECT rating FROM photos WHERE id=?1` → 无行即 `"照片不存在"` → 返回 `COALESCE(rating,0)`。

**写**：校验范围 → `UPDATE photos SET rating=?2 WHERE id=?1` → `rows_affected==0` 即 `"照片不存在"`
（**不预先 SELECT**，用 UPDATE 的行数判定存在性，少一次查询也避免 TOCTOU）。

**前端**：查看器打开照片时 `photo_rating` 拉值（按 photoId 缓存）；点第 N 颗星时
`nextRating(current, N)` → 本地立即更新（乐观）→ `set_photo_rating` → 失败则回滚到旧值并提示。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| rating < 0 或 > 5 | 后端 `"星级只能是 0 到 5"`；前端控件本身只产生 0–5，属兜底 |
| 照片不存在 | 后端 `"照片不存在"`；前端回滚并提示 |
| 命令失败（锁/IO） | 回滚显示值 + 顶部提示原始错误 |
| 读失败 | 星级显示为 0 且不阻塞看图；不弹错误（避免打扰浏览） |

## 6. 红线与约束

- 只改 `photos.rating` 一列，**绝不**改 `files`、`content_hash`、原图字节。
- 不引入新依赖、不改既有命令签名、不改 `Photo` / `FilterInput` 契约。
- 不自动触发 XMP 写回（P1-8 的 sidecar 写入必须由用户显式确认）。
- 乐观更新必须有回滚路径，不允许「界面显示成功、库里没写」。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| Q1 | set/get 往返：写 0..=5 各值都能读回，且不影响同库其他照片与其他列 | `rating_roundtrip_all_values` |
| Q2 | 越界值（-1、6）被拒且零副作用；照片不存在报「照片不存在」 | `rating_rejects_out_of_range_and_missing` |
| Q3 | 点当前星级清零、点其他星级直接设值 | `nextRating` 单测 |
| Q4 | 查看器显示当前星级，设置后持久（重开仍在），失败回滚 | 纯逻辑 + 留用户真机 |
| Q5 | 设置 ≥3 星后归档规则「星级下限 3」能命中该照片 | `rating_feeds_archive_min_rating` |

## 8. 测试计划

- 后端：内存库建 2 张照片，覆盖 0–5 往返、越界、缺行、只改一列（`display_name`/`taken_at` 前后一致）。
- 前端：`ratingLogic.ts` 纯函数用 `node --experimental-strip-types --test tests/ratingLogic.test.mjs` 覆盖 Q3。
- Q5 用 `archive::resolve` 的 SQL 路径验证（内存库直接调 `resolve`，不移动任何文件）。
- 真机（点星、重开验证）留用户，见 TESTPLAN §4；不拿构建通过代替。

## 9. 任务拆分

1. 立规范。
2. `rating.rs` core + 3 单测；命令与注册。
3. `ratingLogic.ts` + node 测试。
4. 查看器星级控件与回滚。
5. 验收、文档回填、打包。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 误改其他列 | UPDATE 只列 `rating`，单测断言其他字段不变 |
| 乐观更新掩盖失败 | 失败回滚 + 提示，单测覆盖 `nextRating` 语义 |
| 与 XMP 导入互相覆盖 | 两者都写同一列，后写者生效；面板操作均显式确认，不自动触发 |
| 星级影响归档规则导致误移文件 | 归档本身有预览 + 二次确认 + 可撤销（P2-1），评分不自动触发归档 |
| 回滚 | 删两个命令与星级控件；`photos.rating` 列与已写值保留，不影响旧版本 |

**已知限制**：只在查看器里设置（网格角标与按星级筛选留后续）；不支持半星；不支持批量。
