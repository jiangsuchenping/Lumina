# SPEC · XMP sidecar 写回（P1-8）

| 项 | 值 |
|---|---|
| 规范 ID | P1-8 |
| 状态 | 草案 |
| 优先级 | P1（第一梯队，独立可并行） |
| 依赖 | 无（可选消费 P1-2 标签数据） |
| 参考 | Lap（XMP sidecar 写回，GPL-3.0，只借鉴思路不抄代码）、digiKam（sidecar 兼容，GPL-2.0+） |
| 影响模块 | `migrations/0009_xmp_synced_at.sql`（新增）、`src-tauri/src/xmp.rs`（新增）、`commands.rs`、`db.rs`、`src/components/SettingsPanel.vue` 或 App.vue |
| 迁移编号 | 0009（已登记，未落地） |
| 验收编号 | N1–N7 |

---

## 1. 问题与证据

项目核心卖点是「索引可抛弃」——但现状用户输入（标签、星级）只存在 `photo_tags` 表里，一旦删库重建就全丢。技术方案 `docs/Lumina-技术评审与修订方案.md:184` 已规划「EXIF/IPTC/XMP 读取与 sidecar 写回」，但没有落地。

`grep -rniE 'xmp|sidecar' src-tauri/src` 无匹配。同时注意 sidecar 会在**用户原图目录新增 `.xmp` 文件**——这触碰「原图永不移动/重命名/删除」红线的边界（不删不改原图，但在旁边加文件），必须默认关闭 + 显式开启 + 二次确认。

本模块做的是**标准 XMP sidecar**：与图片同名的 `.xmp` 文件（如 `IMG_001.jpg.xmp` 或 `IMG_001.xmp`，DESIGN 定稿后缀），只写标签与星级，不写 EXIF 原字段。

## 2. 目标

1. 提供 XMP sidecar 写回：把 `photo_tags`（manual 来源）与星级写进标准 XMP XML 文件，旁存于原图目录。
2. 提供 XMP 读取/导入：从已有 sidecar 读回标签与星级（用于重建索引后恢复人工输入）。
3. **默认关闭**：sidecar 写回开关默认 false，用户显式开启后才生效。
4. **二次确认**：开启功能与执行批量写回都要弹窗确认；服务端 `confirm=true` 兜底；取消/Esc/遮罩视为未确认。
5. 迁移 0009 加 `photos.xmp_synced_at`（记录最后写回时间，`NULL` = 未写回），幂等守卫。

## 3. 非目标

- 不修改原图文件本身（EXIF/IPTC 段不写入 JPEG）——只写独立 sidecar 文件。
- 不删除任何文件（包括 sidecar 的清理也只标记不删）。
- 不写 GPS / 人物 / 评分之外的字段（先做标签 + 星级最小集）。
- 不自动后台写回（用户显式触发，不是每次打标都写）。
- 不做 sidecar 与主图的时间戳自动同步监听（P0-6 的 watcher 可能检测到新增 `.xmp`，需排除，见 DESIGN）。
- 不引入新依赖（手写最小 XMP XML，避免引入 `xmp-toolkit` 等需核查的重依赖）。

## 4. 用户故事

- 我打了很多标签，担心哪天重建索引就丢了，希望能导出成 sidecar 文件放在原图旁边。
- 我换了电脑，原图还在，希望从 sidecar 把标签读回来，不用重新打。
- 我担心应用乱动我的文件，希望这个功能默认关闭，且开启和写回都要我确认。

## 5. 设计

### 5.1 数据模型

迁移 0009：`ALTER TABLE photos ADD COLUMN xmp_synced_at TEXT`（`NULL` 允许），在 db.rs 用 `table_has_column` 守卫。

### 5.2 接口

- `xmp_set_enabled({ enabled, confirm })` → `{ enabled }`——开关，需确认
- `xmp_status({ photoId? })` → `XmpStatus`（sidecar 是否存在、最后写回时间、文件数）
- `xmp_write({ photoIds?, confirm })` → `XmpWriteResult { written, skipped, failed }`——批量写回，需确认
- `xmp_import({ photoIds?, confirm })` → `XmpImportResult { tagsImported, ratingsImported, skipped, failed }`——从 sidecar 读回，需确认

### 5.3 流程

**写回**：`confirm` 校验 → 开关检查（关闭则拒）→ 遍历目标照片 → 收集 `photo_tags`（manual）+ 星级 → 生成 XMP XML → 写 `.xmp` 文件（**不覆盖已有人工编辑的字段**：解析已有 sidecar，合并而非覆盖）→ `UPDATE photos SET xmp_synced_at=now`。

**导入**：`confirm` 校验 → 遍历 → 读 sidecar XML（简单 XML 解析或正则，DESIGN 定稿）→ 补齐缺失的标签（调用 P1-2 的 tag core）→ 写星级。

### 5.4 错误处理

| 场景 | 处置 |
|---|---|
| 开关未开启 | `Err("XMP 写回未开启")`，不改状态 |
| confirm != true | `Err("写回 XMP 需二次确认")`，不改状态 |
| 原图目录不可写 | 记 `failed`，提示检查权限 |
| 已有 sidecar 格式异常 | 不覆盖，记 `failed`，提示人工检查 |
| 文件不存在 | 记 `skipped` |

## 6. 红线与约束

- **默认关闭**：开关默认 false；开启需 `confirm=true` + 前端弹窗。这是用户「隐私启用必须二次确认」的直接应用。
- **二次确认**：写回与导入都要 `confirm=true` 兜底；取消/Esc/遮罩不改状态。
- **原图永不移动/重命名/删除**：sidecar 是**新增**旁存文件，不修改原图；写回前校验目标路径是原图同目录，不跟随符号链接写到别处（DESIGN 定稿路径规则）。
- **不覆盖人工编辑**：已有 sidecar 含未知字段时合并保留，不整文件覆盖。
- 索引可抛弃：sidecar 是用户数据的持久化出口，强化卖点。
- 迁移遵守 `CONVENTIONS.md` §5：加列守卫、禁止重建表。
- 不引入新依赖（手写最小 XMP）。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| N1 | 开关默认关闭：`xmp_status` 初始 `enabled=false`，`xmp_write(confirm=true)` 在未开启时被拒 | 单测：`xmp_write_requires_enabled` |
| N2 | `xmp_set_enabled(enabled=true, confirm=false)` 被拒；confirm=true 才生效 | 单测：`xmp_enable_requires_confirm` |
| N3 | `xmp_write(confirm=false)` 被拒，不产生任何 sidecar 文件 | 单测：`xmp_write_requires_confirm` |
| N4 | 写回生成合法 XMP XML（可被解析），标签与星级正确；`xmp_synced_at` 更新 | 单测：`xmp_write_produces_valid_xml` |
| N5 | 已有 sidecar 含人工字段时写回保留该字段（合并不覆盖） | 单测：`xmp_write_merges_existing_fields` |
| N6 | `xmp_import` 从 sidecar 恢复标签与星级；缺失 sidecar 记 skipped | 单测：`xmp_import_restores_tags_and_ratings` |
| N7 | 契约键名双向校验（Rust serde + 前端 TS interface） | `tests/contract.test.mjs` + `hardening.rs` |

## 8. 测试计划

- 临时目录造 3 张真实图片 + sidecar；内存库跑到 v9。
- 单测 N1–N6；N4 用 XML 解析断言内容；N5 预置含人工字段的 sidecar。
- **不碰真实库、不碰用户原图**。

## 9. 任务拆分

1. `migrations/0009_xmp_synced_at.sql` + `db.rs` 常量/分支/守卫/`SCHEMA_VERSION=9`。
2. `xmp.rs`：XMP XML 生成/解析（最小实现）+ 路径规则 + 合并逻辑。
3. `commands.rs`：4 命令 + 注册（confirm 硬门槛 + 开关检查）。
4. `xmp.rs` core：`write_core` / `import_core` / `status_core`。
5. 前端开关与确认弹窗（复用 ConfirmDialog）。
6. 单测 N1–N7 + 契约 + 全量回归。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| **在用户目录新增文件** | 默认关闭 + 二次确认 + 文案说明；只写 sidecar 不碰原图 |
| 覆盖人工编辑的 sidecar | 合并写回（N5），保留未知字段 |
| 符号链接把文件写到别处 | 路径规则：只用原图同目录固定后缀，解析符号链接目标校验在目录内 |
| XMP XML 格式不兼容 | 用标准 dc:subject / xmp:Rating 最小集，N4 解析验证 |
| watcher 检测新增 .xmp | DESIGN 定稿：watcher 排除 `*.xmp`（扩展 P0-6 的 thumb_dir 排除逻辑） |
| 回滚 | 删迁移、回退 SCHEMA_VERSION、删命令；已生成的 sidecar 文件保留（用户数据，不删） |

**已知限制**：只支持标准 XMP 的标签（`dc:subject`）与星级（`xmp:Rating`）最小集；不读取 IPTC/EXIF 内嵌字段，复杂的 Lightroom/Bridge 私有字段只会保留不解释。sidecar 后缀与命名规则在 DESIGN 定稿，实现后不可随意更改（已生成的文件要能读回）。
