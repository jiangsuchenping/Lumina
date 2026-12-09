# SPEC · 索引诊断与手动重建

| 项 | 值 |
|---|---|
| 规范 ID | P0-5 |
| 状态 | 已验收（2026-12-09：真机 TC-E1/E2/E3/E5/E6 全过——E1/E5 六数字对照 6/6、mtime 两次相同（batch1-evidence.txt），E2 补生成归零且计数文案修复后复验「补生成 3 张，失败 0 张」（0fd383b），E3 清空 32ms/回填 32.9s 回 205（TC-E2-E3.txt），E6 含 IPC 中位数 23ms（TC-E6.txt）；U1–U7 自动化 10 用例与四条 DoD 保持全过，TASKS 21/21） |
| 优先级 | P0 |
| 依赖 | 无（失败项展示可选依赖 P0-2） |
| 参考 | digiKam（维护 / 重建缩略图）、PhotoPrism（索引状态与重建） |
| 影响模块 | `commands.rs`、`db.rs`、`jobs.rs`、`src/components/IndexHealth.vue`（新增） |

---

## 1. 问题与证据

- 现在索引是**全自动、无入口**的：`runAutoPipeline` 跑完就结束，用户看不到"索引了什么、缺什么、为什么搜不到"。
- 真实案例：库里 2 张照片因扩展名与内容不符一直没进索引，界面上没有任何提示——只能靠翻 stderr 日志发现（2026-12-02 排查启动卡顿才偶然看到）。
- 换模型版本时（`CLIP_MODEL_VERSION` bump）系统会自动全量重建，但用户不知道进度与影响；如果中途出问题也没有"重来"按钮。
- 缩略图文件与 DB 记录可能不一致（历史 bug 已修，但存量脏数据没有检测手段）。
- 用户遇到"搜不到某张图"时，唯一能做的动作是——什么都做不了。

## 2. 目标

1. 提供一个**只读**的诊断面板：一眼看清索引健康度（数量、版本、缺失、失败、体积）。
2. 提供**受控**的重建入口：向量索引 / OCR 索引可单独重建，且必须二次确认。
3. 缩略图一致性检查：能列出"有记录但文件缺失"的照片，并批量补生成。
4. 诊断结果可导出为文本（贴给他人排查），但不联网上报。

## 3. 非目标

- **不做人脸索引重建**：重建会删 `faces` → 级联删 `face_person` → 人物簇清空 → **用户命名与锁定全部丢失**。人脸重建复用现有「停用并清除」流程（明确告知会删数据），本规范不新增。
- 不做数据库压缩（`VACUUM`）——留到有明确需求时再评估（大库耗时长、需独占）。

## 4. 用户故事

- 我想知道"为什么搜不到这张图"：打开诊断，看到它没有向量 / OCR 文本，原因写在那。
- 我换了模型想重跑向量：点「重建语义索引」，确认后开始，进度可见。
- 我发现缩略图有空白：点「检查缩略图」，列出 3 张缺失，点「补生成」。

## 5. 设计

### 5.1 `index_report()` 返回结构

```jsonc
{
  "photos": 266,
  "files": 268,
  "thumbs": { "records": 266 },                    // 缩略图记录数（DB 有记录，medium 尺寸）
  "embeddings": [                                     // 按 model_version 分组
    { "version": "cn-clip-vit-b16-onnx-v2-preproc2", "count": 266, "active": true },
    { "version": "cn-clip-vit-b16-onnx-v1", "count": 264, "active": false }
  ],
  "ocr": { "docs": 266, "activeDocs": 266, "engine": "ppocrv5-mobile-onnx-v1" },
  "faces": { "total": 72, "excluded": 19, "persons": 0, "engine": "yunet-sface-onnx-v1" },
  "jobs": { "pending": 0, "running": 0, "failed": 2 }, // 若 P0-1 未落地则全 0
  "storage": { "dbBytes": 5242880, "walBytes": 0 },  // 只放两个文件 metadata()，不含 thumbBytes
  "lastScanAt": "2026-12-02T02:12:31Z",
  "modelDirOk": true
}
```

> **2026-12-02 修订（对齐 DESIGN §0.2）**：`thumbBytes` 已从 `storage` 拆到独立命令 `storage_usage`
> 返回 `{ thumbBytes, thumbFiles, elapsedMs }`——遍历缩略图目录 10 万文件要 400–900ms，
> 与 `index_report` 的 <200ms 预算不可兼得。面板先渲染 `index_report`，`storage_usage` 后台补位。
> `thumbs` 只保留 `records`（DB 记录数）；"文件缺失" 检查走 `verify_thumbnails(limit)` 按需触发。

实现要点：

- 全部用 `COUNT(*)` / `PRAGMA page_count*page_size` / 文件 `metadata().len()`，**不扫全表数据**。
- 缩略图一致性检查用 `COUNT(*)` + 逐条 `exists()`？不行（266 次 IO 可接受，10 万次不可接受）。改为**按需触发**：`verify_thumbnails(limit)` 只检查前 N 条并返回缺失清单，面板上显示「已检查 200/266」。

### 5.2 命令

| 命令 | 语义 | 约束 |
|---|---|---|
| `index_report()` | 只读诊断（纯 SQL + 两个文件 metadata()，不含目录遍历） | async |
| `storage_usage()` | 缩略图目录占用（遍历 thumb_dir，按需触发，与 index_report 拆分） | async，只读 |
| `verify_thumbnails(limit, offset)` | 分页检查缩略图文件是否存在，返回缺失 photo_id 列表 | 只读 |
| `regenerate_thumbs(photo_ids)` | 为指定照片重生成缩略图 | 只写缩略图目录 |
| `rebuild_index(kind, confirm)` | `kind ∈ {embed, ocr}`；删除该 kind 的当前版本数据并重新入队 | `confirm=true` 必须；二次确认弹窗 |
| `export_index_report()` | 返回纯文本报告（前端复制/保存） | 只读 |

`rebuild_index` 的具体动作：

```
embed: DELETE FROM embeddings WHERE model_version = <current>;  → enqueue_jobs(embed)
ocr:   DELETE FROM ocr_docs WHERE ...（含 FTS 索引同步删除）;  → enqueue_jobs(ocr)
```

> OCR 删除必须同步维护 `ocr_fts`（外部内容表），沿用 `ocr_store::rewrite` 的既有删除路径，不能直接 `DELETE FROM ocr_docs` 了事。

### 5.3 前端：侧栏「索引状态」

- 入口：侧栏底部一行「索引状态 · 正常 / 2 项异常」，点击打开抽屉。
- 抽屉内容（从上到下）：
  1. **概览卡片**：照片数 / 已向量化 / 已 OCR / 人脸数 / 索引体积；
  2. **版本区**：当前 CLIP 版本、OCR 引擎、人脸引擎；旧版本条目折叠显示（可提示「旧版本占 512KB，可清理」——清理列为后续项）；
  3. **异常区**：失败任务（P0-2）、缩略图缺失、模型目录缺失；
  4. **操作区**：「重建语义索引」「重建文字索引」「检查缩略图」，每个按钮都要二次确认并说明影响。
- 只读优先：进入面板默认不发任何写操作。

### 5.4 与"自动流水线"的关系

- `runAutoPipeline` 保持不变（自动建索引），但每次跑完后刷新一次 `index_report`，把异常数展示在侧栏（不弹窗）。
- 用户手动重建后，同样走 P0-1 的队列，进度复用 `job-progress`。

## 6. 红线

- 重建只动衍生数据；**绝不触碰原图**。
- 人脸重建不在本规范内（会丢用户命名/锁定）。
- 诊断报告不含文件内容、不含人脸特征向量，只有计数与路径（路径可选，默认不导出以免泄露目录结构——导出时提示）。
- 不联网。

## 7. 验收标准

| 编号 | 标准 | 判定方式 |
|---|---|---|
| E1 | `index_report` 在真实库返回的 photos/embeddings/ocr/faces 数量与直接查库一致 | 单测 + 真机对比 |
| E2 | 删掉 2 个缩略图文件后，`verify_thumbnails` 能列出这 2 张 | 真机 |
| E3 | `rebuild_index(embed)` 后向量数先归零再逐步回升，最终 = 照片数 | 真机 |
| E4 | `rebuild_index(embed, confirm=false)` 被拒绝，不执行任何删除 | 单测 |
| E5 | 面板打开时无写操作（DB mtime 不变） | 真机 |
| E6 | 10 万条 `photos` 时 `index_report` 耗时 < 200ms | 造数压测 |

## 8. 测试计划

- 单测：报告聚合 SQL（内存库造数）、`confirm=false` 拒绝、缩略图缺失检测。
- 集成：重建 embed → 断言 embeddings 归零 → 入队条数 = 缺向量照片数。
- 真机：真实库对照 `sqlite3` 查询结果逐项核对。

## 9. 任务拆分

1. `index_report` 聚合 SQL + 存储体积统计。
2. `verify_thumbnails` / `regenerate_thumbs`。
3. `rebuild_index(kind, confirm)` + 二次确认语义。
4. `IndexHealth.vue` 抽屉 + 侧栏入口。
5. 报告导出（纯文本）。
6. 与 P0-1/P0-2 联调（进度与失败展示）。

## 10. 风险与回滚

| 风险 | 应对 |
|---|---|
| 重建期间搜索不可用（向量被删） | 面板明确提示「重建期间搜索结果会变少」；重建走队列，可取消 |
| 用户误点重建 | 二次确认 + 文案写清"会重跑数小时"；按钮非主色 |
| 缩略图补生成与原图缺失冲突 | 跳过 `is_missing=1` 的照片，并在报告里单列 |
| 回滚 | 面板纯增量，隐藏入口即可；后端命令只读为主，`rebuild` 有 confirm 保护 |
