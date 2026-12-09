# TASKS · 索引诊断与手动重建

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P0-5 |
| 当前进度 | **21 / 21** |
| 迁移编号占用 | **无** |
| 依赖 | 无（失败项展示可选依赖 P0-2） |
| 最后更新 | 2026-12-09 |

---

## 阶段 0 · 前置修订

- [x] **T0.1** 修 SPEC：§5.1 把 `storage.thumbBytes` 从 `index_report` 拆到独立 `storage_usage`；§7 的 E6 改为「`index_report` < 200ms」；§5.2 的 `ocr_store::rewrite` 更正为 `write_ocr_doc` / 新增 `delete_ocr_docs_by_engine` — `specs/index-diagnostics-and-rebuild/SPEC.md` — 验证：SPEC §5.1 jsonc 已去 `thumbBytes`/`missingFiles`、加 `activeDocs`，命令表拆出 `storage_usage`；§7 E6 为「index_report < 200ms」；§5.2 已注明删除路径。`check-specs.mjs` 过。

## 阶段 1 · 只读聚合

- [x] **T1.1** `index_report.rs`：`IndexReport` 结构 + 11 条聚合 SQL，**只读不写**，不调 `wal_checkpoint` — `src-tauri/src/index_report.rs`、`lib.rs`（`mod index_report;`） — 验收 E1 — 验证：`build_index_report` 已实现 11 条聚合（photos/files/files_missing/thumbs/embeddings 按版本分组/ocr/faces(空壳 WHERE EXISTS)/jobs/两个文件 metadata/last_scan_at/model_dir_ok），`cargo check --lib` 0 源码 warning
- [x] **T1.2** `storage_usage`：遍历 `thumb_dir` 累加 `metadata().len()`，返回 `{thumbBytes, thumbFiles, elapsedMs}` — `index_report.rs` — 验收 E6 — 验证：`storage_usage` 已实现（只统计普通文件、累加 `meta.len()`、记录 `elapsed_ms`），`cargo test --lib index_report::` 过
- [x] **T1.3** 单测：内存库造数（3 照片 / 2 向量含两个版本 / 2 OCR 文档 / 3 人脸含 1 排除 / 1 空壳 person），逐字段断言 — `index_report.rs` 内 — 依赖 T1.1 — 验收 E1 — 验证：`report_aggregates_match_direct_queries` 造 3 照片/2 向量/2 OCR/3 人脸/2 person/3 jobs 逐字段断言全过，`cargo test --lib index_report::` 3 passed
- [x] **T1.4** 单测：`faces.persons` **不**统计空壳簇（造一个无成员的 `persons` 行，断言 persons=0） — `index_report.rs` 内 — 依赖 T1.3 — 验收 E1 — 验证：`report_excludes_empty_person_clusters` 造 3 个无成员 `persons` 行断言 `persons=0`/`total=0`，`cargo test --lib index_report::` 3 passed

## 阶段 2 · OCR 批量删除（最易出错，单独隔离）

- [x] **T2.1** `ocr_store::delete_ocr_docs_by_engine(conn, engine_version)`：逐行 `INSERT INTO ocr_fts(ocr_fts,rowid,text) VALUES('delete',?,?)` 带 **bigram 文本**，再 `DELETE FROM ocr_docs`；每 500 行一个事务 — `src-tauri/src/ocr_store.rs` — 验收 E3 — 验证：已实现（先取该引擎 `(rowid,text)`，逐行 `'delete'` 带 `build_index_text` 再按 rowid 删内容表，`chunks(500)` 每批一事务），`cargo test --lib ocr_store::` 11 passed、`cargo check --lib` 0 源码 warning
- [x] **T2.2** 往返单测（**必须**）：写 2 条 OCR → 能搜到 → 按引擎删除 → **搜不到** → 再写 1 条 → **又能搜到** — `ocr_store.rs` 内 — 依赖 T2.1 — 验收 E3 — 验证：`delete_by_engine_roundtrip`（写 2 条 e1 → 搜到 → 删 e1 清零且搜不到、FTS 行数=内容表 → 写 1 条 e2 → 又能搜到）+ `delete_by_engine_only_removes_target_engine`（同名文本跨引擎不误删），`cargo test --lib ocr_store::` 11 passed
- [x] **T2.3** 反例断言：确认实现里**没有**使用 `INSERT INTO ocr_fts(ocr_fts) VALUES('rebuild')`（该写法会用原文重建、破坏 bigram 索引） — 代码审查项 — 依赖 T2.1 — `DESIGN.md` §0.1 — 验证：`no_fts_rebuild_command_in_source` 用 `include_str!` 读源码断言不存在单参数 rebuild 命令（危险片段拼接构造避免自引用），`cargo test --lib ocr_store::` 11 passed

## 阶段 3 · 缩略图检查与补生成

- [x] **T3.1** `verify_thumbnails(limit, offset)`：分页检查 `Path::exists()`，返回缺失 `photo_id` 与 `has_more` — `index_report.rs` — 验收 E2 — 验证：`verify_thumbnails` 已实现（`SELECT photo_id,path FROM thumbnails WHERE size='medium' ORDER BY photo_id LIMIT ? OFFSET ?` 逐条 `exists()`，返回 `VerifyThumbs{checked,missing,has_more,total}`，limit clamp 1..1000），`cargo test --lib index_report::` 4 passed
- [x] **T3.2** `regenerate_thumbs(photo_ids)`：跳过 `is_missing=1`，逐张 `RustThumbnailer.generate`，部分失败返回 `{ok, failed}` 而非 Err — `commands.rs` — 依赖 T3.1 — 验收 E2 — 验证：`commands::regenerate_thumbs`（async 命令，逐张调 `index_report::regenerate_one` 核心函数，成功才写 `thumbnails` 记录，失败计入 `failed` 不中断）；核心抽到 `index_report::regenerate_one`（取 primary 原图、跳过缺失、生成 400 缩略图、成功才 `INSERT OR REPLACE`），`cargo check --lib` 0 源码 warning
- [x] **T3.3** 单测：临时目录建 3 个缩略图记录但只留 1 个文件，`verify_thumbnails` 返回 2 个缺失；`regenerate_thumbs` 后缺失归零 — `index_report.rs` 内 — 依赖 T3.2 — 验收 E2 — 验证：`verify_then_regenerate_thumbs` 造 3 张照片 + primary files + 3 条 medium 记录，磁盘只留 p1，`verify_thumbnails` 返回 `missing=[p2,p3]`/`total=3`/`has_more=false`；对 p2/p3 调 `regenerate_one` 后文件出现、再查 `missing` 为空；另验分页语义（limit=2 → has_more=true，第二批查 1 条），`cargo test --lib index_report::` 4 passed

## 阶段 4 · 重建

- [x] **T4.1** `rebuild_index(kind, confirm)`：`confirm=false` → Err 且零副作用；`kind="face"` → Err 且零副作用；`embed` → 删当前版本 + 入队；`ocr` → 调 T2.1 + 入队 — `commands.rs` — 依赖 T2.1、P0-1 的 T1.2 — 验收 E3/E4 — 验证：`commands::rebuild_index`（薄封装）→ 核心抽到 `rebuild_index_core(conn,kind,confirm)`；face 无条件拒绝、`!confirm` 零副作用直接 Err、embed 删 `CLIP_MODEL_VERSION` 向量 + `enqueue_missing(Embed)`、ocr 调 `delete_ocr_docs_by_engine` + `enqueue_missing(Ocr)`，返回 `{deleted,enqueued}`；`cargo test --lib commands::` 2 passed
- [x] **T4.2** 单测：`confirm=false` 后 `embeddings` 行数**不变**；`kind="face"` 后 `faces`/`face_person` 行数**不变** — `commands.rs` 内 — 依赖 T4.1 — 验收 E4 — 验证：`rebuild_requires_confirm_and_rejects_face` 造 1 向量/1 人脸/1 归属，①`confirm=false`(embed)→Err 且向量仍 1；②`face`(confirm=true)→Err 且 faces/face_person 各 1 不变；③`embed`(confirm=true)→删 1 向量清零、入队 1 Embed、`v["enqueued"]==1`；④未知 kind→Err。`cargo test --lib commands::` 2 passed
- [x] **T4.3** `export_index_report`：把 `IndexReport` 转纯文本（不含文件路径，除非用户勾选），返回 `{text}` — `commands.rs` — 依赖 T1.1 — 验收 E1 — 验证：`commands::export_index_report`（sync，`include_paths` 默认 false）调 `build_index_report` 拼人类可读文本（照片/文件/向量分组+当前版本标记/OCR/人脸/任务/存储/模型目录），`include_paths=true` 才附 data_dir，返回 `{text}`；`cargo check --lib` 0 源码 warning

## 阶段 5 · 前端面板

- [x] **T5.1** `IndexHealth.vue` 抽屉：概览卡片 / 版本区（旧版本折叠）/ 异常区 / 操作区；打开时**先渲染 `index_report`**，`storage_usage` 异步补位 — `src/components/IndexHealth.vue` — 依赖 T4.3 — 验收 E5 — 验证：`IndexHealth.vue` 已实现（`onMounted` 先 `invoke("index_report")` 渲染概览卡片/版本区/索引明细/异常区/操作区，`storage_usage` 用独立 promise 异步补位、失败显示「无法计算」；旧版本 `<details>` 折叠、缩略图检查 `verify_thumbnails`、补生成 `regenerate_thumbs`），`npm run build`（vue-tsc）过
- [x] **T5.2** 侧栏入口「索引状态 · 正常 / N 项异常」，异常数 = `filesMissing + jobs.failed + (modelDirOk ? 0 : 1)` — `src/App.vue` — 依赖 T5.1 — 验收 E5 — 验证：`App.vue` 侧栏 `.index-health-entry` 按钮（异常时红色 `warn`）+ `refreshIndexAnomaly()` 读 `index_report` 算异常数（`filesMissing + jobs.failed + (modelDirOk?0:1)`），onMounted 首载 + 面板 `@changed` 时刷新，`<IndexHealth>` 挂载在 JobFailures 之后；`npm run build`（vue-tsc）过
- [x] **T5.3** 操作区三个按钮各带二次确认与影响说明；**人脸不提供重建按钮**，改为一行说明文字 — `IndexHealth.vue` — 依赖 T5.1 — `DESIGN.md` §0.3 — 验证：`rebuild(kind)` 先 `window.confirm`（embed/ocr 各带影响说明：清空当前版本+重入队、耗时、原图不受影响）；三按钮「重建语义/重建文字/导出报告」均 `busy||rebuildingKind` 时禁用；人脸无重建按钮，改 `.ih-face-note` 一行说明（重建会清空命名与锁定，去「人物」页「停用并清除」）；`npm run build`（vue-tsc）过
- [x] **T5.4** 重建后订阅 `job-progress`（按 kind 过滤）显示进度；完成后刷新 `index_report` — `IndexHealth.vue` — 依赖 T5.1、P0-1 的 T3.3 — 验收 E3 — 验证：`rebuild` 内 `rebuild_index` 后 `run_jobs` 拉起 runner，`listen("job-progress")` 按 `ev.payload.kind===kind` 过滤更新 `rebuildProgress`，`finished` 时 `loadReport()` 刷新 + unlisten + 复位 busy；`.ih-progress` 进度条（`progressPct` done+failed 占比）+ 已处理/待处理/失败/当前名；`npm run build`（vue-tsc）过

## 阶段 6 · 验收与收尾

- [x] **T6.1** 按 [`TESTPLAN.md`](./TESTPLAN.md) 跑 E1–E6，逐条留证据 — 依赖全部 — 验收 E1–E6 — 验证：自动化 10 用例全过（E1 report ×4 含 `report_handles_empty_db` / E2 verify+regen / E3 ocr 删除往返 ×2 / E4 rebuild 拒绝 ×2）；2026-12-09 真机 TC-E1/E2/E3/E5/E6 全过——E1/E5 批次 1 `C:\t\evidence\batch1-evidence.txt`（六数字 6/6、mtime 两次相同）、E2/E3 `C:\t\evidence\TC-E2-E3.txt`（补生成归零 + E2 计数文案 bug 修复 0fd383b 后复验、E3 清空 32ms/回填 32.9s 回 205）、E6 `C:\t\evidence\TC-E6.txt`（含 IPC 中位数 23ms）
- [x] **T6.2** 跑四条 DoD 命令，输出贴入「完成记录」 — 依赖 T6.1 — 验证：`cargo test --lib` **141 passed**；`cargo check --lib` 0 源码 warning（仅 Windows 增量锁 os error 5，`grep -E '--> src'` 为空）；`npm run build`（vue-tsc）过 39 modules；`npm run test:rank` 12 + `npm run test:lru` 4。证据见「最终 DoD」
- [x] **T6.3** 更新 `STATUS.md`；`SPEC.md` 状态改「已验收」；同步 `specs/README.md` — 依赖 T6.2 — 验证：2026-12-09 真机全过后 `SPEC.md` 状态行已翻「已验收（2026-12-09：…）」，`STATUS.md` 进度表已按真机手册 §0.6 回填，`specs/README.md` 实现状态段 P0-5 已同步

---

## 验收映射

| 验收编号 | 标准摘要 | 对应任务 | 证据位置 |
|---|---|---|---|
| E1 | `index_report` 各项与直接查库一致 | T1.1、T1.3、T4.3 | `index_report::tests::*` + TC-E1 |
| E2 | 删 2 个缩略图文件后能列出这 2 张 | T3.1–T3.3 | TC-E2（真机） |
| E3 | `rebuild_index(embed)` 后向量先归零再回升至照片数 | T2.1、T2.2、T4.1、T5.4 | TC-E3（真机） |
| E4 | `confirm=false` 被拒绝且零副作用 | T4.1、T4.2 | `commands::tests::rebuild_requires_confirm` |
| E5 | 面板打开时 DB mtime 不变 | T5.1、T5.2 | TC-E5（真机） |
| E6 | 10 万条时 `index_report` < 200ms | T1.2、T1.3 | TC-E6（压测） |

---

## 完成记录

### 阶段 1

```
T1.1 index_report.rs（IndexReport + 11 条只读聚合）：cargo check --lib 0 源码 warning；
     check-specs.mjs 过（进度 2/21）。
T1.2 storage_usage（遍历 thumb_dir 累加 metadata().len()，返回 {thumbBytes,thumbFiles,elapsedMs}）：
     cargo test --lib index_report:: 3 passed。
T1.3 单测 report_aggregates_match_direct_queries（3 照片 / 2 向量含两版本 / 2 OCR / 3 人脸含 1 排除 /
     2 person 含 1 空壳 / 3 jobs，逐字段断言）：cargo test --lib index_report:: 3 passed。
T1.4 单测 report_excludes_empty_person_clusters（3 个无成员 persons 行 → persons=0 / total=0）：
     cargo test --lib index_report:: 3 passed。
进度 5/21。唯一 warning 为 Windows 增量编译锁 os error 5（非源码级，grep -E '-> src' 为空）。
```

### 阶段 2（OCR 删除往返测试，重点）

```
T2.1 delete_ocr_docs_by_engine：先 SELECT 该引擎 (rowid,text)，逐行
     INSERT INTO ocr_fts(ocr_fts,rowid,text) VALUES('delete',?, build_index_text(text))
     再 DELETE FROM ocr_docs WHERE rowid=?；chunks(500) 每批包 BEGIN/COMMIT 一事务。
     严禁 'rebuild' 单参数命令（外部内容表 rebuild 会用 ocr_docs 原文重建、破坏 bigram）。
T2.2 往返单测 delete_by_engine_roundtrip：写 2 条 e1 → 搜到 → 删 e1 清零、
     旧词搜不到、FTS 行数=内容表 → 写 1 条 e2 → 又能搜到（证明删除没搞坏 FTS）。
     边界单测 delete_by_engine_only_removes_target_engine：同名 SHAREDWORD 跨引擎 e1/e2，
     删 e1 只删 1 条，e2 仍命中。
T2.3 反例断言 no_fts_rebuild_command_in_source：include_str! 读源码，
     危险片段 VALUES('rebuild') 用 format! 拼接构造（字面量不连续，避免自引用误判），
     断言生产代码不含该命令。
cargo test --lib ocr_store:: 11 passed（+3）；cargo check --lib 0 源码 warning。
进度 8/21。
```

### 阶段 3–4

```
阶段 3（缩略图检查与补生成）已收口：
T3.1 verify_thumbnails（index_report.rs，SELECT medium 记录 ORDER BY photo_id + 逐条
     Path::exists()，返回 {checked, missing, has_more, total}，limit clamp 1..1000，不并行）。
T3.2 regenerate_thumbs（commands.rs，async）→ 核心抽到 index_report::regenerate_one：
     取 files.role='primary' 且 is_missing=0 的原图路径，RustThumbnailer.generate(400) 到
     thumb_dir/{id}.jpg，成功才 INSERT OR REPLACE thumbnails（避免谎报有图）；
     一张坏图计入 failed 不中断，返回 {ok, failed}。
T3.3 单测 verify_then_regenerate_thumbs（index_report.rs）：3 照片 + 3 条 medium 记录
     但磁盘只留 p1 → verify 返回 missing=[p2,p3]/total=3；对 p2/p3 regenerate_one 后
     文件出现、再查 missing 为空；附分页语义（limit=2 → has_more，第二批 1 条）。
cargo test --lib index_report:: 4 passed；cargo check --lib 0 源码 warning。

阶段 4（重建 + 导出）已收口（U5）：
T4.1 rebuild_index（commands.rs 薄封装 → rebuild_index_core）：face 无条件拒绝（红线 §0.3）、
     !confirm 零副作用直接 Err（E4）；embed 删 CLIP_MODEL_VERSION 向量 + enqueue_missing(Embed)，
     ocr 调 delete_ocr_docs_by_engine（U3）+ enqueue_missing(Ocr)，返回 {deleted, enqueued}。
T4.2 单测 rebuild_requires_confirm_and_rejects_face：造 1 向量/1 人脸/1 归属，
     confirm=false→向量仍 1；face(confirm=true)→faces/face_person 各 1 不变；
     embed(confirm=true)→删 1 向量清零、入队 1 Embed、enqueued==1；未知 kind→Err。
T4.3 export_index_report（commands.rs，sync，include_paths 默认 false）：
     调 build_index_report 拼人类可读纯文本，仅 include_paths=true 才附 data_dir，返回 {text}。
cargo test --lib commands:: 2 passed；cargo check --lib 0 源码 warning。
进度 14/21。
```

### 阶段 5（前端诊断面板）已收口（U6）

```
T5.1 IndexHealth.vue（src/components/IndexHealth.vue，新增）：抽屉面板，onMounted 先
     invoke("index_report") 渲染概览卡片/版本区（旧版本 <details> 折叠）/索引明细/
     异常区/操作区；storage_usage 用独立 promise 异步补位（可能 1–2s），失败显示
     「无法计算」不影响其它数据；缩略图检查 verify_thumbnails + 补生成 regenerate_thumbs。
     E5 红线：面板只读命令（index_report/storage_usage/verify_thumbnails）不写库。
T5.2 App.vue 侧栏入口：.index-health-entry 按钮「索引状态 · 正常 / N 项异常」
     （异常时红色 warn），refreshIndexAnomaly() 调 index_report 算
     filesMissing + jobs.failed + (modelDirOk?0:1)；onMounted 首载 + 面板 @changed 时刷新；
     <IndexHealth> 挂载在 JobFailures 之后，@close 收起、@changed 刷新异常数。
T5.3 操作区三按钮各带二次确认与影响说明：rebuild(kind) 先 window.confirm（embed/ocr
     各写明「清空当前版本+重入队、耗时、原图不受影响」），busy/rebuilding 时禁用；
     导出报告调 export_index_report 复制到剪贴板。人脸无重建按钮，改 .ih-face-note
     一行说明（重建会清空人物命名与锁定，去「人物」页「停用并清除」）。DESIGN §0.3。
T5.4 重建后订阅 job-progress：rebuild 内 rebuild_index → run_jobs 拉起 runner，
     listen("job-progress") 按 ev.payload.kind===kind 过滤更新 rebuildProgress，
     finished 时 loadReport() 刷新 + unlisten + 复位；.ih-progress 进度条（progressPct
     done+failed 占比）显示已处理/待处理/失败/当前名。
验证：npm run build（vue-tsc）过、39 modules；cargo test --lib 140 passed（不变绿）；
     四条 DoD 全过。进度 14/21 → 18/21。
```

### 最终 DoD

```
四条 DoD（2026-12-02，U7 自动化部分）：
1. cargo test --lib          → 141 passed; 0 failed（含新增 report_handles_empty_db）
2. cargo check --lib         → 0 源码 warning（仅 Windows 增量编译锁 os error 5，
                              grep -E '\-\-> src' 为空）
3. npm run build             → vue-tsc 过，39 modules，dist 产物正常
4. npm run test:rank + lru   → 12 项 + 4 passed

进度 18/21 → 19/21（T6.2 勾选）。
剩 T6.1（真机 TC-E1/E2/E3/E5/E6）与 T6.3（SPEC→已验收）留用户执行；
真机过后再翻 SPEC 状态、勾 T6.1/T6.3、进度 → 21/21。
```

### 真机收口（2026-12-09）

```text
TC-E1/E2/E3/E5/E6 全过（真机手册批次 1 + 批次 3），进度 19/21 → 21/21：
- E1/E5（批次 1）：面板六数字与 sqlite3 两侧对照 6/6 一致；打开面板 5 秒
  lumina.db mtime 两次相同（raw=639322190994038287）。证据：
  C:\t\evidence\batch1-evidence.txt（+ e1-panel.png、e5-before.txt/e5-after.txt，见手册 §0.6）。
- E2：删 2 个缩略图 → verify 列出 → 点补生成 341ms 文件回盘、复检 missing=[] 归零；
  发现计数文案 bug（regenMsg 把 {ok:[ids],failed:[ids]} 数组 toString 渗进文案），
  修复 0fd383b 后真机复验「补生成 3 张，失败 0 张」正确。
- E3：重建语义索引 32ms 清空至 0，32.9s 回 205，重建后搜「猫」仍 2 张（66ms）。
- E6：真实库造 ir- 10 万条，CDP 含 IPC 计时 5 次 [22,20,23,24,24]ms 中位数 23ms < 200ms，
  测完造数已清理（photos 回 206、orphans=0）。
证据：C:\t\evidence\TC-E2-E3.txt、TC-E6.txt。
```
