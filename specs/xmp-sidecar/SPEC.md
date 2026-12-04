# SPEC · XMP sidecar 写回（P1-8）

| 项 | 值 |
|---|---|
| 规范 ID | P1-8 |
| 状态 | 已验收（2026-12-04：TASKS 17/17，N1–N9 自动化全过；GUI 走查留用户，见 TESTPLAN §4） |
| 优先级 | P1（独立持久化模块） |
| 依赖 | P1-1、P1-2（标签 schema 与 tag core） |
| 参考 | Lap / digiKam（sidecar 兼容思路，不拷贝代码） |
| 影响模块 | `migrations/0009_xmp_synced_at.sql`、`src-tauri/src/xmp.rs`（新增）、`db.rs`、`commands.rs`、`lib.rs`、`watcher.rs`、前端设置、`THIRD_PARTY_NOTICES.md` |
| 迁移编号 | 0009 |
| 验收编号 | N1–N9 |

---

## 1. 问题与证据

当前仓库没有 XMP/sidecar 实现。用户标签与星级只存在索引库中，删库重建会丢失；需要在用户明确授权下旁路持久化。

原草案承诺“解析既有 sidecar 并保留未知字段”，但手写正则/重建 XML 做不到；直接 `fs::write` 也有截断风险。本模块引入两个宽松许可证依赖，并明确原子写入、备份和未知字段保留测试。

## 2. 目标

1. 把 manual 标签与星级写入 `<原图完整文件名>.xmp`。
2. 从 sidecar 导入标签与星级。
3. 默认关闭；开启、写回、导入均需 `confirm=true`。
4. 用 XML 事件树解析/序列化，只修改 `dc:subject` 与 `xmp:Rating`，保留其他元素、属性、注释、处理指令与命名空间前缀。
5. 用同目录临时文件 + 原子替换发布；覆盖已有 sidecar 前创建不覆盖旧备份的 `.xmp.bak-<UTC>`。
6. 原图 SHA256 永不变；watcher 排除 `.xmp` 与 `.xmp.bak-*`。

## 3. 非目标

- 不写 EXIF/IPTC 段，不改原图。
- 不删除 sidecar 或备份。
- 不自动后台写回。
- 不解释 Lightroom/Bridge 私有字段，只保留。
- 不做人物/GPS 写回。

## 4. 用户故事

- 我希望标签能跟着原图带走，重建索引后可以恢复。
- 我不希望应用覆盖已有 sidecar 里的人工字段。
- 我希望功能默认关闭，开启和写回都让我确认。

## 5. 设计

### 5.1 数据模型

0009 增加 `photos.xmp_synced_at TEXT`，加列守卫、事务、版本号 9。开关使用既有 `settings(key,value_json)`：`xmp_enabled` 默认缺省=false。

### 5.2 接口

- `xmp_set_enabled({enabled,confirm})` → `{enabled}`
- `xmp_status()` → `XmpStatus`
- `xmp_write({photoIds?,confirm})` → `XmpWriteResult`
- `xmp_import({photoIds?,confirm})` → `XmpImportResult`

### 5.3 写回流程

1. confirm + enabled 检查。
2. 选目标照片的可见主文件；photoIds 1..2000。
3. sidecar 路径=原图完整文件名 + `.xmp`。
4. 校验原图目录 canonical 路径；sidecar/备份不得越界或跟随符号链接到目录外。
5. 读取既有 sidecar 为 XML 事件树；无文件则新建最小 XMP。
6. 只替换/新增 `dc:subject` Bag 与 `xmp:Rating`，其他节点原样保留。
7. 若既有 sidecar 非空，先复制为 `<sidecar>.bak-<UTC>`（已存在则失败，不覆盖备份）。
8. 用 `AtomicFile(AllowOverwrite)` 写同目录临时文件并原子替换；失败时原 sidecar 不变或备份可恢复。
9. 更新 `xmp_synced_at`。

### 5.4 导入流程

confirm + enabled → 读 sidecar → XML 事件树提取标签/星级 → 调 P1-2 tag core 补 manual 标签 → 写 `photos.rating` → 返回计数。重复导入幂等。

### 5.5 错误处理

| 场景 | 处置 |
|---|---|
| 未开启/未确认 | Err，零文件/DB 变化 |
| 目录不可写 | failed，继续其他照片 |
| XML 非法 | failed，不覆盖 |
| 备份已存在 | failed，不覆盖备份/sidecar |
| 路径越界/符号链接越界 | failed |
| 原图 missing | skipped |

## 6. 红线与约束

- 默认关闭；开启/写回/导入双确认。
- 原图永不修改；所有写入仅 sidecar/备份。
- 未知 XML 字段必须保留。
- 原子替换 + 备份，禁止直接 `fs::write` 目标文件。
- watcher 排除 `.xmp` 与 `.xmp.bak-*`。
- 新依赖必须先完成 `.ai/prompts/02-引入依赖核查.md` 并更新 `THIRD_PARTY_NOTICES.md`。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| N1 | 默认关闭；未开启写/导入被拒 | `xmp_write_requires_enabled` |
| N2 | 开启 confirm=false 被拒，settings 不变 | `xmp_enable_requires_confirm` |
| N3 | 写/导入 confirm=false 被拒，零文件/DB 变化 | `xmp_commands_require_confirm` |
| N4 | 生成合法 XMP，标签/星级往返一致，特殊字符转义 | `xmp_roundtrip_and_escape` |
| N5 | 未知元素/属性/注释/PI/命名空间前缀保留 | `xmp_write_preserves_unknown_nodes` |
| N6 | 导入恢复标签/星级，缺失 sidecar 记 skipped | `xmp_import_restores_tags_and_ratings` |
| N7 | 覆盖前生成备份；原子替换失败不截断原 sidecar | `xmp_atomic_write_and_backup` |
| N8 | 写回后原图 SHA256 不变；watcher 忽略 sidecar/备份 | `xmp_never_changes_original` + watcher 单测 |
| N9 | Rust serde 与前端 TS interface 双向一致 | contract + hardening |

## 8. 测试计划

- 临时目录 3 张真实 PNG + 预置含 `lr:hierarchicalSubject` 的 sidecar。
- 故障注入：原子替换前失败，断言原 sidecar 字节不变、备份存在。
- 所有用例在临时库/临时目录；不碰真实库。

## 9. 任务拆分

1. 依赖核查、许可证声明、0009 迁移。
2. XML 事件树与 N4/N5。
3. 原子写入/备份与 N7/N8。
4. 命令、导入、watcher、前端确认。
5. N1–N9 与全量回归。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 覆盖人工 sidecar | 事件树保留未知节点 + 备份 |
| 写半截 | AtomicFile 同目录原子替换 |
| 路径越界 | canonical 校验 |
| watcher 循环 | 排除 .xmp/.xmp.bak-* |
| 新依赖合规 | 核查表 + NOTICE |
| 回滚 | 保留迁移与 sidecar/备份，不删用户文件 |

**已知限制**：只处理 `dc:subject` 与 `xmp:Rating`；其他 XMP 字段保留但不解释。备份文件不自动清理，避免二次确认的数据删除问题。
